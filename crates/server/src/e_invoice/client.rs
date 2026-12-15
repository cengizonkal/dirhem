//! Maliye'nin e-Fatura servisine bağlantı.
//!
//! İstek `curl` ile gider (Pi'de kuruludur; sunucuya TLS kütüphanesi eklemek gerekmez,
//! `rates.rs` ile aynı yol). Parola, token ve gövde komut satırına değil `curl`'ün standart
//! girdisine yazılır: süreç listesinde görünmez. Bu modüldeki hiçbir tip bunları `Debug` ile
//! yazdırmaz.
//!
//! Gönderimin sonucu üç türlüdür ve ayrım önemlidir: istek hiç gitmedi
//! ([`Failure::Unreachable`]), gitti ama cevap gelmedi ([`Failure::NoAnswer`]), Maliye cevap
//! verdi ([`Failure::Refused`]). İkincisinde fatura Maliye'de kesilmiş olabilir.

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dirhem_api_types::EInvoiceEnvironment;
use serde::de::DeserializeOwned;
use time::{Date, Month, OffsetDateTime, Time};
use uuid::Uuid;

use super::wire;

/// Bir isteğin en uzun süresi (bağlantı dahil), saniye.
const TIMEOUT_SECONDS: u32 = 20;
/// Bağlantı kurma süresi, saniye.
const CONNECT_SECONDS: u32 = 8;
/// `curl` ayar satırının sınırı (eski sürümlerde 100 KB).
const MAX_CONFIG_BYTES: usize = 100 * 1024;

pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub token: Option<String>,
    /// Gövdenin türü ve metni.
    pub body: Option<(&'static str, String)>,
}

pub struct Reply {
    pub status: u16,
    /// Başlıklar; adları küçük harf.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Bağlantı kurulamadı: istek gitmedi.
    NotSent(String),
    /// Bağlantı kuruldu, cevap alınamadı: istek gitmiş olabilir.
    NoAnswer(String),
}

/// İsteği götüren; testlerde yerine sahte Maliye konur.
pub trait Transport: Send + Sync {
    fn send(&self, request: &Request) -> Result<Reply, TransportError>;
}

/// `curl` ile.
pub struct Curl;

impl Transport for Curl {
    fn send(&self, request: &Request) -> Result<Reply, TransportError> {
        let config = curl_config(request);
        if config.len() > MAX_CONFIG_BYTES {
            return Err(TransportError::NotSent("istek çok büyük".to_owned()));
        }
        let mut child = Command::new("curl")
            .args(["--disable", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| TransportError::NotSent(format!("curl çalıştırılamadı: {error}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(config.as_bytes())
                .map_err(|error| TransportError::NotSent(format!("curl: {error}")))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|error| TransportError::NoAnswer(format!("curl: {error}")))?;
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        // Son satır `--write-out`: isteğin gönderilmeye başlandığı an. Sıfırsa bağlantı (TLS
        // dahil) tamamlanmadı, istek gitmedi.
        let (message, started) = errors.rsplit_once(STARTED).unwrap_or((&errors, ""));
        let sent = started.bytes().any(|b| (b'1'..=b'9').contains(&b));
        if !output.status.success() {
            let message = message.trim().trim_start_matches("curl: ").to_owned();
            return Err(if sent {
                TransportError::NoAnswer(message)
            } else {
                TransportError::NotSent(message)
            });
        }
        parse_reply(&output.stdout)
            .ok_or_else(|| TransportError::NoAnswer("cevap okunamadı".to_owned()))
    }
}

/// `--write-out` satırının başı.
const STARTED: &str = "dirhem-started:";

/// `curl` ayar dosyası. Değerler çift tırnak içindedir; ters bölü, tırnak ve satır sonu
/// kaçırılır.
fn curl_config(request: &Request) -> String {
    let mut config = String::new();
    let mut set = |key: &str, value: &str| {
        config.push_str(key);
        config.push_str(" = \"");
        for ch in value.chars() {
            match ch {
                '\\' => config.push_str("\\\\"),
                '"' => config.push_str("\\\""),
                '\n' => config.push_str("\\n"),
                '\r' => config.push_str("\\r"),
                '\t' => config.push_str("\\t"),
                other => config.push(other),
            }
        }
        config.push_str("\"\n");
    };
    set("url", &request.url);
    set("request", request.method);
    set("max-time", &TIMEOUT_SECONDS.to_string());
    set("connect-timeout", &CONNECT_SECONDS.to_string());
    set(
        "write-out",
        &format!("%{{stderr}}{STARTED}%{{time_pretransfer}}"),
    );
    set("header", "Accept: application/json, application/xml");
    // Gövde büyükse curl önce izin ister ve bir saniye bekler; gerek yok.
    set("header", "Expect:");
    if let Some(token) = &request.token {
        set("header", &format!("Authorization: Bearer {token}"));
    }
    if let Some((content_type, body)) = &request.body {
        set("header", &format!("Content-Type: {content_type}"));
        set("data-raw", body);
    }
    config.push_str("silent\nshow-error\ninclude\n");
    config
}

/// `curl --include` çıktısı: başlık blokları, boş satır, gövde. Ara cevaplar (1xx) atlanır.
fn parse_reply(output: &[u8]) -> Option<Reply> {
    let mut rest = output;
    loop {
        let end = rest.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&rest[..end]).ok()?;
        rest = &rest[end + 4..];
        let mut lines = head.split("\r\n");
        let status: u16 = lines.next()?.split(' ').nth(1)?.parse().ok()?;
        if (100..200).contains(&status) {
            continue;
        }
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        return Some(Reply {
            status,
            headers,
            body: String::from_utf8_lossy(rest).into_owned(),
        });
    }
}

/// Bir isteğin neden sonuçlanmadığı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Bağlantı kurulamadı; istek gitmedi.
    Unreachable(String),
    /// İstek gitti, cevap gelmedi ya da ara sunucu cevap verdi (502, 504).
    NoAnswer(String),
    /// Kullanıcı adı ya da parola yanlış.
    Login,
    /// Maliye hata döndürdü.
    Refused(Refusal),
    /// Cevap beklenen biçimde değil.
    Unreadable(String),
}

/// Maliye'nin hata cevabı. Ayrım `code` ile yapılır; metin değişebilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub faults: Vec<wire::Fault>,
}

impl Refusal {
    /// Hatanın kendisi ya da ayrıntılarından biri bu kod mu.
    pub fn has(&self, code: &str) -> bool {
        self.code == code || self.faults.iter().any(|fault| fault.kod == code)
    }
}

impl Failure {
    /// Kullanıcıya gösterilecek cümle: ne oldu.
    pub fn sentence(&self) -> String {
        match self {
            Self::Unreachable(_) => "Maliye'ye ulaşılamadı.".to_owned(),
            Self::NoAnswer(_) => "Maliye cevap vermedi.".to_owned(),
            Self::Login => "Maliye kullanıcı adını ya da parolayı kabul etmedi.".to_owned(),
            Self::Refused(refusal) => format!(
                "Maliye isteği reddetti: {}",
                with_stop(&faults_text(&refusal.faults).unwrap_or_else(|| refusal.message.clone()))
            ),
            Self::Unreadable(_) => "Maliye'nin cevabı okunamadı.".to_owned(),
        }
    }

    /// Günlük için ayrıntı.
    pub fn detail(&self) -> String {
        match self {
            Self::Unreachable(text) | Self::NoAnswer(text) | Self::Unreadable(text) => {
                format!("{} ({text})", self.sentence())
            }
            Self::Login => self.sentence(),
            Self::Refused(refusal) => {
                format!("{} [{} {}]", self.sentence(), refusal.status, refusal.code)
            }
        }
    }
}

fn faults_text(faults: &[wire::Fault]) -> Option<String> {
    let mut texts: Vec<&str> = Vec::new();
    for fault in faults {
        let text = fault.mesaj.trim();
        if !text.is_empty() && !texts.contains(&text) {
            texts.push(text);
        }
    }
    (!texts.is_empty()).then(|| texts.join(" "))
}

fn with_stop(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

struct Token {
    username: String,
    text: String,
    expires: Instant,
}

/// Bağlantının ortak durumu: taşıyıcı, tokenlar ve saat farkı. Sunucuda tektir.
pub struct Client {
    transport: Arc<dyn Transport>,
    /// Sahte Maliye'nin adresi; yalnız denemede (`DIRHEM_E_INVOICE_URL`).
    base: Option<String>,
    tokens: Mutex<HashMap<EInvoiceEnvironment, Token>>,
    /// Maliye'nin saati eksi cihazın saati, saniye (son cevaptan).
    skew: AtomicI64,
}

impl Client {
    pub fn new(transport: Arc<dyn Transport>, base: Option<String>) -> Self {
        Self {
            transport,
            base,
            tokens: Mutex::new(HashMap::new()),
            skew: AtomicI64::new(0),
        }
    }

    /// Maliye'nin saatinden fark, saniye; artıysa cihaz geridedir.
    pub fn skew_seconds(&self) -> i64 {
        self.skew.load(Ordering::Relaxed)
    }

    fn site(&self, environment: EInvoiceEnvironment) -> String {
        match (&self.base, environment) {
            (Some(base), _) => base.trim_end_matches('/').to_owned(),
            (None, EInvoiceEnvironment::Production) => {
                "https://efatura.maliye.gov.ct.tr".to_owned()
            }
            (None, EInvoiceEnvironment::Test) => "https://test-efatura.maliye.gov.ct.tr".to_owned(),
        }
    }

    fn token_url(&self, environment: EInvoiceEnvironment) -> String {
        let host = match &self.base {
            Some(base) => base.trim_end_matches('/'),
            None => "https://keycloak.maliye.gov.ct.tr",
        };
        format!(
            "{host}/realms/{}/protocol/openid-connect/token",
            environment.as_str()
        )
    }

    /// Hesabın oturumu. Parola yalnız token alırken kullanılır.
    pub fn session(
        self: &Arc<Self>,
        environment: EInvoiceEnvironment,
        username: String,
        password: String,
    ) -> Session {
        Session {
            client: Arc::clone(self),
            environment,
            username,
            password,
        }
    }

    /// Hesap değişince eski token unutulur.
    pub fn forget(&self, environment: EInvoiceEnvironment) {
        self.lock_tokens().remove(&environment);
    }

    fn lock_tokens(&self) -> std::sync::MutexGuard<'_, HashMap<EInvoiceEnvironment, Token>> {
        self.tokens.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn send(self: &Arc<Self>, request: Request) -> Result<Reply, Failure> {
        let client = Arc::clone(self);
        let reply = tokio::task::spawn_blocking(move || client.transport.send(&request))
            .await
            .map_err(|error| Failure::NoAnswer(error.to_string()))?
            .map_err(|error| match error {
                TransportError::NotSent(text) => Failure::Unreachable(text),
                TransportError::NoAnswer(text) => Failure::NoAnswer(text),
            })?;
        if let Some(theirs) = reply.header("date").and_then(parse_http_date) {
            let skew = (theirs - OffsetDateTime::now_utc()).whole_seconds();
            self.skew.store(skew, Ordering::Relaxed);
        }
        Ok(reply)
    }

    /// Token istemeyen servis (gelen faturanın ayrıntısı).
    pub async fn open(
        self: &Arc<Self>,
        environment: EInvoiceEnvironment,
        path: &str,
    ) -> Result<String, Failure> {
        let reply = self
            .send(Request {
                method: "GET",
                url: format!("{}/api{path}", self.site(environment)),
                token: None,
                body: None,
            })
            .await?;
        success(reply).map(|reply| reply.body)
    }

    /// Gelir ve Vergi Dairesi amblemi.
    pub async fn emblem(self: &Arc<Self>) -> Result<String, Failure> {
        let url = match &self.base {
            Some(base) => format!("{}/amblem.svg", base.trim_end_matches('/')),
            None => "https://maliye.gov.ct.tr/images/logo.svg".to_owned(),
        };
        let reply = self
            .send(Request {
                method: "GET",
                url,
                token: None,
                body: None,
            })
            .await?;
        let body = success(reply)?.body;
        if body.len() > 512 * 1024 || !body.contains("<svg") {
            return Err(Failure::Unreadable("amblem SVG değil".to_owned()));
        }
        Ok(body)
    }
}

/// Bir hesabın bağlantısı.
pub struct Session {
    client: Arc<Client>,
    environment: EInvoiceEnvironment,
    username: String,
    password: String,
}

impl Session {
    async fn token(&self) -> Result<String, Failure> {
        {
            let tokens = self.client.lock_tokens();
            if let Some(token) = tokens.get(&self.environment)
                && token.username == self.username
                && token.expires > Instant::now()
            {
                return Ok(token.text.clone());
            }
        }
        let form = [
            ("grant_type", "password"),
            ("client_id", "efatura-frontend"),
            ("username", self.username.as_str()),
            ("password", self.password.as_str()),
        ]
        .iter()
        .map(|(key, value)| format!("{key}={}", percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
        let reply = self
            .client
            .send(Request {
                method: "POST",
                url: self.client.token_url(self.environment),
                token: None,
                body: Some(("application/x-www-form-urlencoded", form)),
            })
            .await
            // Token isteğinde cevapsızlık faturayı etkilemez: fatura gitmedi.
            .map_err(|failure| match failure {
                Failure::NoAnswer(text) => Failure::Unreachable(text),
                other => other,
            })?;
        match reply.status {
            200 => {}
            // Keycloak yanlış parolada 401 (invalid_grant), pasif hesapta 400 döndürür.
            400 | 401 | 403 => return Err(Failure::Login),
            status => return Err(Failure::Unreachable(format!("giriş servisi: {status}"))),
        }
        let token: wire::Token = read(&reply.body)?;
        // Süresi dolmak üzere olan token gönderim ortasında geçersiz kalmasın.
        let lifetime = Duration::from_secs(token.expires_in.saturating_sub(30));
        self.client.lock_tokens().insert(
            self.environment,
            Token {
                username: self.username.clone(),
                text: token.access_token.clone(),
                expires: Instant::now() + lifetime,
            },
        );
        Ok(token.access_token)
    }

    async fn call(
        &self,
        method: &'static str,
        path: &str,
        body: Option<String>,
    ) -> Result<Reply, Failure> {
        let url = format!("{}/api{path}", self.client.site(self.environment));
        let mut retried = false;
        loop {
            let token = self.token().await?;
            let reply = self
                .client
                .send(Request {
                    method,
                    url: url.clone(),
                    token: Some(token),
                    body: body.clone().map(|body| ("application/json", body)),
                })
                .await?;
            // Token süresinden önce geçersiz kalmış olabilir: bir kez yenilenir. 401'i
            // yetkilendirme katmanı verir; istek işlenmemiştir.
            if reply.status == 401 {
                self.client.forget(self.environment);
                if !retried {
                    retried = true;
                    continue;
                }
                return Err(Failure::Login);
            }
            return success(reply);
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Failure> {
        read(&self.call("GET", path, None).await?.body)
    }

    pub async fn taxpayers(&self) -> Result<Vec<wire::Taxpayer>, Failure> {
        self.get("/mukellefler").await
    }

    pub async fn taxpayer(&self, vkn: &str) -> Result<wire::Taxpayer, Failure> {
        self.get(&format!("/mukellefler/{vkn}")).await
    }

    pub async fn branches(&self, vkn: &str) -> Result<Vec<wire::Branch>, Failure> {
        self.get(&format!("/mukellefler/{vkn}/subeler")).await
    }

    pub async fn create_branch(&self, vkn: &str, branch: &wire::Branch) -> Result<(), Failure> {
        self.call(
            "POST",
            &format!("/mukellefler/{vkn}/subeler"),
            Some(write(branch)?),
        )
        .await
        .map(|_| ())
    }

    pub async fn stamp_fee(&self, vkn: &str) -> Result<wire::StampFee, Failure> {
        self.get(&format!("/mukellefler/{vkn}/pullar/ucret")).await
    }

    pub async fn tax_codes(&self) -> Result<Vec<wire::TaxCode>, Failure> {
        self.get("/vergiler").await
    }

    pub async fn unit_codes(&self) -> Result<Vec<wire::CodeRow>, Failure> {
        self.get("/birim-turleri").await
    }

    pub async fn currencies(&self) -> Result<Vec<wire::CodeRow>, Failure> {
        self.get("/para-birimleri").await
    }

    /// Faturayı gönderir. `Ok` Maliye'nin fatura bazlı sonucudur: kabul ya da ret.
    pub async fn post_invoice(
        &self,
        vkn: &str,
        invoice: &wire::Invoice,
    ) -> Result<wire::PostResult, Failure> {
        let body = write(&wire::PostRequest {
            faturalar: vec![invoice.clone()],
        })?;
        let path = format!("/mukellefler/{vkn}/faturalar");
        match self.call("POST", &path, Some(body)).await {
            Ok(reply) => {
                let mut answer: wire::PostReply = read(&reply.body)?;
                answer
                    .sonuclar
                    .pop()
                    .ok_or_else(|| Failure::Unreadable("sonuç yok".to_owned()))
            }
            Err(failure) => Err(failure),
        }
    }

    /// Kendi faturamız; yoksa `None`.
    pub async fn invoice(
        &self,
        vkn: &str,
        code: Uuid,
    ) -> Result<Option<wire::InvoiceDetail>, Failure> {
        match self
            .get(&format!("/mukellefler/{vkn}/faturalar/{code}"))
            .await
        {
            Ok(detail) => Ok(Some(detail)),
            Err(Failure::Refused(refusal)) if refusal.has("FATURA_BULUNAMADI") => Ok(None),
            Err(failure) => Err(failure),
        }
    }

    pub async fn ubl(&self, vkn: &str, code: Uuid) -> Result<String, Failure> {
        let reply = self
            .call(
                "GET",
                &format!("/mukellefler/{vkn}/faturalar/{code}/ubl"),
                None,
            )
            .await?;
        Ok(reply.body)
    }

    /// Faturayı Maliye'de iptal eder. Zaten iptal edilmişse de başarılıdır.
    pub async fn cancel(&self, vkn: &str, code: Uuid) -> Result<(), Failure> {
        match self
            .call(
                "DELETE",
                &format!("/mukellefler/{vkn}/faturalar/{code}"),
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(Failure::Refused(refusal)) if refusal.has("FATURA_ZATEN_IPTAL") => Ok(()),
            Err(failure) => Err(failure),
        }
    }

    /// Bu önekle kesilmiş en büyük numaralı fatura (`VKN-YIL-ŞUBE-`).
    pub async fn last_number(&self, vkn: &str, prefix: &str) -> Result<Option<String>, Failure> {
        let page: wire::Page = self
            .get(&format!(
                "/mukellefler/{vkn}/faturalar?faturaNo={}&sort=faturaNo&direction=Descending&page=0&size=1",
                percent_encode(prefix)
            ))
            .await?;
        Ok(page.data.into_iter().next().map(|row| row.fatura_no))
    }

    /// Adımıza kesilen faturalar, sisteme en son girenden başlayarak.
    pub async fn incoming(&self, vkn: &str, page: u32) -> Result<wire::Page, Failure> {
        self.get(&format!(
            "/mukellefler/{vkn}/gelen-faturalar?sort=olusturmaTarihi&direction=Descending&page={page}&size=50"
        ))
        .await
    }
}

/// Başarısız HTTP cevabını hataya çevirir. Fatura gönderiminde 422 iki biçimde gelir: gövdede
/// `sonuclar` varsa fatura bazlı sonuçtur ve başarılı cevap gibi okunur.
fn success(reply: Reply) -> Result<Reply, Failure> {
    if (200..300).contains(&reply.status) {
        return Ok(reply);
    }
    let body: wire::Problem = serde_json::from_str(&reply.body).unwrap_or_default();
    if reply.status == 422 && body.sonuclar.is_some() {
        return Ok(reply);
    }
    match body.kod {
        Some(code) => Err(Failure::Refused(Refusal {
            status: reply.status,
            message: body.mesaj.unwrap_or_else(|| format!("hata kodu {code}")),
            code,
            faults: body.hatalar,
        })),
        // Kod yoksa cevabı Maliye'nin uygulaması değil ara katman verdi. 5xx'te istek
        // uygulamaya ulaşmış olabilir.
        None if reply.status >= 500 => Err(Failure::NoAnswer(format!("HTTP {}", reply.status))),
        None => Err(Failure::Refused(Refusal {
            status: reply.status,
            code: String::new(),
            message: format!("HTTP {}", reply.status),
            faults: Vec::new(),
        })),
    }
}

fn read<T: DeserializeOwned>(body: &str) -> Result<T, Failure> {
    serde_json::from_str(body).map_err(|error| Failure::Unreadable(error.to_string()))
}

fn write<T: serde::Serialize>(body: &T) -> Result<String, Failure> {
    serde_json::to_string(body).map_err(|error| Failure::Unreachable(error.to_string()))
}

/// `application/x-www-form-urlencoded` ve sorgu değeri için.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `Tue, 15 Dec 2026 18:24:01 GMT`
fn parse_http_date(text: &str) -> Option<OffsetDateTime> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = text.split_once(", ")?.1.split(' ');
    let day: u8 = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == name)?;
    let month = Month::try_from(u8::try_from(month + 1).ok()?).ok()?;
    let year: i32 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(|part| part.parse::<u8>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    (parts.next()? == "GMT").then_some(())?;
    Some(
        Date::from_calendar_date(year, month, day)
            .ok()?
            .with_time(Time::from_hms(hour, minute, second).ok()?)
            .assume_utc(),
    )
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    use super::*;

    fn request(url: String) -> Request {
        Request {
            method: "POST",
            url,
            token: Some("jeton".to_owned()),
            body: Some((
                "application/json",
                "{\"ad\":\"Şişe \\\"A\\\" \\\\ 5\"}".to_owned(),
            )),
        }
    }

    /// Tek istek karşılayan sunucu; gelen isteğin metnini döndürür.
    fn serve(answer: Option<&'static str>) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api/deneme", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut text = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                text.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            text.push_str(&String::from_utf8(body).unwrap());
            if let Some(answer) = answer {
                stream.write_all(answer.as_bytes()).unwrap();
            }
            text
        });
        (url, handle)
    }

    #[test]
    fn curl_sends_the_body_unchanged_and_reads_the_answer() {
        let (url, server) = serve(Some(
            "HTTP/1.1 201 Created\r\nDate: Tue, 15 Dec 2026 18:24:01 GMT\r\nContent-Length: 10\r\n\r\n{\"a\":\"ş\"}",
        ));
        let reply = Curl.send(&request(url)).unwrap_or_else(|e| panic!("{e:?}"));
        let seen = server.join().unwrap();
        assert_eq!(reply.status, 201);
        assert_eq!(reply.header("date"), Some("Tue, 15 Dec 2026 18:24:01 GMT"));
        assert_eq!(reply.body, "{\"a\":\"ş\"}");
        assert!(seen.starts_with("POST /api/deneme HTTP/1.1\r\n"), "{seen}");
        assert!(seen.contains("Authorization: Bearer jeton\r\n"), "{seen}");
        assert!(
            seen.ends_with("\r\n\r\n{\"ad\":\"Şişe \\\"A\\\" \\\\ 5\"}"),
            "{seen}"
        );
    }

    #[test]
    fn a_closed_port_means_the_request_was_not_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        assert!(matches!(
            Curl.send(&request(url)),
            Err(TransportError::NotSent(_))
        ));
    }

    #[test]
    fn a_dropped_connection_means_the_request_may_have_been_sent() {
        let (url, server) = serve(None);
        assert!(matches!(
            Curl.send(&request(url)),
            Err(TransportError::NoAnswer(_))
        ));
        server.join().unwrap();
    }

    #[test]
    fn interim_answers_are_skipped() {
        let reply = parse_reply(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200 \r\nX-A: 1\r\n\r\nmetin")
            .unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body, "metin");
        assert!(parse_reply(b"bozuk").is_none());
    }

    #[test]
    fn http_dates() {
        let date = parse_http_date("Tue, 15 Dec 2026 18:24:01 GMT").unwrap();
        assert_eq!(date.unix_timestamp(), 1_797_359_041);
        assert_eq!(parse_http_date("dün"), None);
    }

    #[test]
    fn form_values_are_encoded() {
        assert_eq!(percent_encode("a b&ş=+"), "a%20b%26%C5%9F%3D%2B");
    }

    #[test]
    fn an_error_without_a_code_from_a_gateway_is_not_a_refusal() {
        let reply = |status, body: &str| Reply {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        };
        assert!(matches!(
            success(reply(504, "<html>")),
            Err(Failure::NoAnswer(_))
        ));
        assert!(matches!(
            success(reply(
                503,
                r#"{"kod":"SERVIS_KULLANILAMIYOR","mesaj":"Kapalı"}"#
            )),
            Err(Failure::Refused(_))
        ));
        assert!(success(reply(422, r#"{"ozet":{},"sonuclar":[]}"#)).is_ok());
    }
}
