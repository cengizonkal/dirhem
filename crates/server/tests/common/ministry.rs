//! Sahte Maliye: e-Fatura servisinin bellekteki taklidi (API v2.6.1'in davranışı,
//! docs/e-fatura-plani.md 2). Gerçek sunucu gibi toplamları kendisi de hesaplar, tekrar eden
//! numarayı ve kodu reddeder. `Trouble` ile bağlantı her adımda kesilebilir.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use dirhem_server::AppState;
use dirhem_server::e_invoice::EInvoice;
use dirhem_server::e_invoice::client::{Reply, Request, Transport, TransportError};
use rust_decimal::{Decimal, RoundingStrategy, dec};
use serde_json::{Value, json};
use sqlx::PgPool;

pub const VKN: &str = "123456789";
pub const PASSWORD: &str = "çok+gizli&parola";

/// Sonraki fatura gönderiminde (ya da iptalde) ne ters gidecek.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Bağlantı kurulamaz; istek gitmez.
    Offline,
    /// İstek kaybolur: gitti sanılır, Maliye görmez.
    LostRequest,
    /// Maliye işler, cevabı kaybolur.
    LostReply,
    /// Maliye 500 döndürür, kaydetmez.
    ServerError,
    /// Maliye faturayı bu kodla reddeder.
    Refuse(&'static str, &'static str),
}

#[derive(Default)]
pub struct World {
    /// Kod → kayıtlı fatura.
    pub invoices: BTreeMap<String, Value>,
    pub cancelled: Vec<String>,
    /// Sıradaki gönderim ve iptal isteklerinin sorunları.
    pub troubles: Vec<Trouble>,
    /// Bütün istekler bağlantı kuramaz.
    pub offline: bool,
    pub stamps: Decimal,
    pub branches: Vec<Value>,
    /// Gelen faturalar: ayrıntı.
    pub incoming: Vec<Value>,
    /// Gelen her istek: `POST /mukellefler/…`.
    pub log: Vec<String>,
    /// Maliye'nin saati cihazdan bu kadar saniye ileride.
    pub skew: i64,
}

pub struct Ministry {
    world: Mutex<World>,
}

impl Ministry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            world: Mutex::new(World {
                stamps: dec!(100),
                branches: vec![branch("MERKEZ"), branch("DIRHEM")],
                ..World::default()
            }),
        })
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    /// Bu Maliye'ye bağlı sunucu durumu; anahtar dizini teste özeldir.
    pub fn state(self: &Arc<Self>, db: &PgPool) -> AppState {
        AppState::new(db.clone())
            .with_e_invoice(EInvoice::new(self.clone(), None))
            .with_secret_dir(
                std::env::temp_dir()
                    .join("dirhem-test-gizli")
                    .join(uuid::Uuid::now_v7().to_string()),
            )
    }

    pub fn numbers(&self) -> Vec<String> {
        self.world()
            .invoices
            .values()
            .map(|invoice| invoice["faturaNo"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn branch(code: &str) -> Value {
    json!({"subeKod": code, "ulkeKodu": "XCT", "sehir": "Lefkoşa", "adresSatir1": "Örnek Sokak 1",
           "adresSatir2": null, "telefon": "0392 000 00 00", "email": null,
           "pasifEdilmeTarihi": null})
}

fn decimal(value: &Value) -> Decimal {
    match value {
        Value::String(text) => text.parse().unwrap(),
        other => other.to_string().parse().unwrap(),
    }
}

fn round(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Maliye'nin denetimleri. Toplamlar kılavuzdaki gibi hesaplanır: miktar × fiyat satır satır
/// yuvarlanır (iki basamak, yarım yukarı); iskonto ve vergi gönderilen tutarların toplamıdır,
/// orandan yeniden hesaplanmaz.
fn fault_of(invoice: &Value, world: &World) -> Option<(&'static str, String)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let supplier = &invoice["tedarikci"];
    if text(&supplier["unvan"]) != "ÖRNEK  MEDİKAL LTD." {
        return Some(("TEDARIKCI_UNVAN_UYUSMUYOR", "Unvan uyuşmuyor.".to_owned()));
    }
    for key in [
        "vkn",
        "belgeNo",
        "belgeTipi",
        "sehir",
        "adresSatir1",
        "ulkeKodu",
    ] {
        if text(&supplier[key]).is_empty() {
            return Some(("ZORUNLU_ALAN", format!("tedarikci.{key} boş olamaz.")));
        }
    }
    if !invoice["musteri"].is_object() {
        return Some(("ZORUNLU_ALAN", "musteri boş olamaz.".to_owned()));
    }
    let code = text(&invoice["subeKod"]);
    if !world.branches.iter().any(|b| text(&b["subeKod"]) == code) {
        return Some(("GECERSIZ_SUBE_KODU", "Geçersiz şube kodu.".to_owned()));
    }
    let year = &text(&invoice["faturaTarihi"])[..4];
    let number = text(&invoice["faturaNo"]);
    let prefix = format!("{VKN}-{year}-{code}-");
    if number
        .strip_prefix(&prefix)
        .is_none_or(|rest| rest.len() != 11)
    {
        return Some((
            "FATURA_NO_FORMATI_GECERSIZ",
            "Fatura no formatı doğru değil.".to_owned(),
        ));
    }
    let (mut list, mut discount, mut vat) = (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    for item in invoice["malHizmetler"].as_array().unwrap() {
        let price = decimal(&item["fiyat"]);
        if price <= Decimal::ZERO {
            return Some((
                "GECERSIZ_DEGER",
                "Birim fiyat sıfırdan büyük olmalı.".to_owned(),
            ));
        }
        let amount = round(price * decimal(&item["birimMiktari"]));
        for cut in item["iskontoVeEkUcretler"].as_array().unwrap() {
            discount += decimal(&cut["tutar"]);
        }
        for tax in item["vergiler"].as_array().unwrap() {
            vat += decimal(&tax["vergiTutari"]);
        }
        list += amount;
    }
    let gross = list - discount + vat;
    for (key, value) in [
        ("faturaToplami", list),
        ("iskontoToplami", discount),
        ("kdvToplami", vat),
        ("vergiDahilToplam", gross),
        ("odenecekToplam", gross),
    ] {
        if decimal(&invoice[key]) != value {
            return Some(("TOPLAM_TUTARSIZ", format!("{key} tutmuyor.")));
        }
    }
    None
}

impl World {
    fn post(&mut self, body: &str) -> Reply {
        let request: Value = serde_json::from_str(body).unwrap();
        let invoice = request["faturalar"][0].clone();
        let code = invoice["dogrulamaKodu"].as_str().unwrap().to_owned();
        let number = invoice["faturaNo"].clone();
        let fault = if self.invoices.contains_key(&code) {
            Some((
                "DOGRULAMA_KODU_ZATEN_KULLANILMIS",
                "Doğrulama kodu zaten kullanılmakta.".to_owned(),
            ))
        } else if self.invoices.values().any(|i| i["faturaNo"] == number) {
            Some((
                "FATURA_NO_ZATEN_KULLANILMIS",
                "Fatura numarası zaten kullanılmakta.".to_owned(),
            ))
        } else if self.stamps < dec!(2.50) {
            return reply(
                422,
                json!({"kod": "YETERSIZ_PUL_BAKIYESI", "mesaj": "Yetersiz pul bakiyesi.",
                       "hatalar": [{"alan": null, "kod": "YETERSIZ_PUL_BAKIYESI", "mesaj": "Yetersiz.",
                                    "parametreler": {"gerekli": "2.50", "mevcut": self.stamps.to_string()}}]}),
            );
        } else {
            fault_of(&invoice, self)
        };
        match fault {
            Some((kod, mesaj)) => reply(
                422,
                json!({"sonuclar": [{"basarili": false, "faturaNo": number,
                                     "hatalar": [{"alan": null, "kod": kod, "mesaj": mesaj}]}]}),
            ),
            None => {
                self.invoices.insert(code, invoice);
                self.stamps -= dec!(2.50);
                reply(
                    201,
                    json!({"sonuclar": [{"basarili": true, "faturaNo": number, "hatalar": []}]}),
                )
            }
        }
    }

    fn detail(&self, code: &str) -> Reply {
        let Some(invoice) = self.invoices.get(code) else {
            return refusal(404, "FATURA_BULUNAMADI", "Fatura bulunamadı.");
        };
        let mut detail = invoice.clone();
        for item in detail["malHizmetler"].as_array_mut().unwrap() {
            item["birimFiyat"] = item["fiyat"].clone();
        }
        detail["pulUcreti"] = json!(2.5);
        detail["iptalEdildigiTarih"] = if self.cancelled.iter().any(|c| c == code) {
            json!("2026-12-15T10:00:00Z")
        } else {
            Value::Null
        };
        reply(200, detail)
    }

    fn answer(&mut self, request: &Request, path: &str) -> Reply {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (request.method, parts.as_slice()) {
            ("GET", ["mukellefler"]) => {
                reply(200, json!([{"vkn": VKN, "unvan": "ÖRNEK  MEDİKAL LTD."}]))
            }
            ("GET", ["vergiler"]) => reply(
                200,
                json!([{"ad": "KDV", "vergiKodu": "0002"}, {"ad": "Stopaj", "vergiKodu": "0003"}]),
            ),
            ("GET", ["birim-turleri"]) => reply(
                200,
                json!([{"kod": "C62", "aciklama": "Adet"}, {"kod": "KGM"}]),
            ),
            ("GET", ["para-birimleri"]) => {
                reply(200, json!([{"kod": "TRY"}, {"kod": "EUR"}, {"kod": "USD"}]))
            }
            ("GET", ["mukellefler", VKN]) => reply(
                200,
                json!({"vkn": VKN, "unvan": "ÖRNEK  MEDİKAL LTD.", "belgeNo": "12345",
                       "belgeTipi": "VERGI_SICILNO", "pulBakiyesi": self.stamps}),
            ),
            ("GET", ["mukellefler", VKN, "subeler"]) => reply(200, json!(self.branches)),
            ("POST", ["mukellefler", VKN, "subeler"]) => {
                let (_, body) = request.body.as_ref().unwrap();
                let mut branch: Value = serde_json::from_str(body).unwrap();
                branch["pasifEdilmeTarihi"] = Value::Null;
                self.branches.push(branch);
                reply(201, json!({}))
            }
            ("GET", ["mukellefler", VKN, "pullar", "ucret"]) => {
                reply(200, json!({"muaf": false, "birimUcret": 2.5}))
            }
            ("POST", ["mukellefler", VKN, "faturalar"]) => {
                let (_, body) = request.body.as_ref().unwrap();
                self.post(body)
            }
            ("GET", ["mukellefler", VKN, "faturalar"]) => {
                let prefix = query
                    .split('&')
                    .find_map(|part| part.strip_prefix("faturaNo="))
                    .unwrap();
                let mut rows: Vec<&Value> = self
                    .invoices
                    .values()
                    .filter(|i| i["faturaNo"].as_str().unwrap().contains(prefix))
                    .collect();
                rows.sort_by_key(|i| std::cmp::Reverse(i["faturaNo"].as_str().unwrap().to_owned()));
                reply(200, json!({"data": rows, "toplamSayfa": 1}))
            }
            ("GET", ["mukellefler", VKN, "faturalar", code]) => self.detail(code),
            ("GET", ["mukellefler", VKN, "faturalar", code, "ubl"]) => {
                if self.invoices.contains_key(*code) {
                    Reply {
                        status: 200,
                        headers: Vec::new(),
                        body: format!("<Invoice><UUID>{code}</UUID></Invoice>"),
                    }
                } else {
                    refusal(404, "FATURA_BULUNAMADI", "Fatura bulunamadı.")
                }
            }
            ("DELETE", ["mukellefler", VKN, "faturalar", code]) => {
                if !self.invoices.contains_key(*code) {
                    refusal(404, "FATURA_BULUNAMADI", "Fatura bulunamadı.")
                } else if self.cancelled.iter().any(|c| c == code) {
                    refusal(409, "FATURA_ZATEN_IPTAL", "Fatura zaten iptal edilmiş.")
                } else {
                    self.cancelled.push((*code).to_owned());
                    reply(200, json!({}))
                }
            }
            ("GET", ["mukellefler", VKN, "gelen-faturalar"]) => {
                let mut rows = self.incoming.clone();
                rows.reverse();
                reply(200, json!({"data": rows, "toplamSayfa": 1}))
            }
            ("GET", ["open", "faturalar", code]) => {
                match self.incoming.iter().find(|i| i["dogrulamaKodu"] == *code) {
                    Some(invoice) => reply(200, invoice.clone()),
                    None => refusal(404, "FATURA_BULUNAMADI", "Fatura bulunamadı."),
                }
            }
            ("GET", ["open", "faturalar", code, "ubl"]) => Reply {
                status: 200,
                headers: Vec::new(),
                body: format!("<Invoice><UUID>{code}</UUID></Invoice>"),
            },
            (method, _) => panic!("sahte Maliye bu isteği bilmiyor: {method} {path}"),
        }
    }
}

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body: body.to_string(),
    }
}

fn refusal(status: u16, code: &str, message: &str) -> Reply {
    reply(
        status,
        json!({"kod": code, "mesaj": message, "hatalar": []}),
    )
}

/// `Tue, 15 Dec 2026 18:24:01 GMT`
fn http_date(skew: i64) -> String {
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(skew);
    let month = now.month().to_string();
    let weekday = now.weekday().to_string();
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        &weekday[..3],
        now.day(),
        &month[..3],
        now.year(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

impl Transport for Ministry {
    fn send(&self, request: &Request) -> Result<Reply, TransportError> {
        let mut world = self.world();
        if world.offline {
            return Err(TransportError::NotSent("bağlantı yok".to_owned()));
        }
        let date = ("date".to_owned(), http_date(world.skew));
        let finish = |mut reply: Reply| {
            reply.headers.push(date.clone());
            Ok(reply)
        };
        if request.url.contains("keycloak") {
            let (_, form) = request.body.as_ref().unwrap();
            assert!(form.contains("client_id=efatura-frontend"));
            return finish(if form.contains("password=%C3%A7ok%2Bgizli%26parola") {
                reply(200, json!({"access_token": "belirtec", "expires_in": 300}))
            } else {
                reply(401, json!({"error": "invalid_grant"}))
            });
        }
        if request.url.ends_with("/images/logo.svg") {
            return finish(Reply {
                status: 200,
                headers: Vec::new(),
                body: "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\"/></svg>".to_owned(),
            });
        }
        let path = request.url.split_once("/api").unwrap().1.to_owned();
        if !path.starts_with("/open/") {
            assert_eq!(request.token.as_deref(), Some("belirtec"), "{path}");
        }
        world.log.push(format!("{} {path}", request.method));
        let guarded = request.method == "DELETE"
            || (request.method == "POST" && path.ends_with("/faturalar"));
        if guarded && !world.troubles.is_empty() {
            match world.troubles.remove(0) {
                Trouble::Offline => {
                    return Err(TransportError::NotSent("bağlantı yok".to_owned()));
                }
                Trouble::LostRequest => {
                    return Err(TransportError::NoAnswer("zaman aşımı".to_owned()));
                }
                Trouble::LostReply => {
                    world.answer(request, &path);
                    return Err(TransportError::NoAnswer("zaman aşımı".to_owned()));
                }
                Trouble::ServerError => {
                    return finish(refusal(500, "BEKLENMEYEN_HATA", "Beklenmeyen hata."));
                }
                Trouble::Refuse(code, message) => {
                    return finish(reply(
                        422,
                        json!({"sonuclar": [{"basarili": false,
                                             "hatalar": [{"alan": null, "kod": code, "mesaj": message}]}]}),
                    ));
                }
            }
        }
        let answer = world.answer(request, &path);
        finish(answer)
    }
}
