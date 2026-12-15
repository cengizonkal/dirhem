use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use dirhem_api_types::{FieldError, Permission, Problem, ProblemAction, ProblemCode};

/// API'nin döndürdüğü hatalar. Hepsi `application/problem+json` olarak yazılır.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Oturumunuzun süresi doldu. Yeniden giriş yapın, sonra işi yeniden deneyin.")]
    Unauthenticated,
    /// Kullanıcının var olup olmadığı belli olmasın diye iki durum için tek mesaj.
    #[error("Kullanıcı adı ya da parola hatalı.")]
    InvalidCredentials,
    #[error("Çok fazla hatalı deneme yapıldı. Hesap geçici olarak kilitlendi.")]
    AccountLocked,
    #[error("İstek anlaşılamadı.")]
    BadRequest(String),
    #[error("Aranan şey bulunamadı.")]
    NotFound,
    /// Adı bilinen kayıt yok (silinmiş taslak, eski bağlantı). Kullanıcı neyin olmadığını okur
    /// ve düğmeyle listesine döner.
    #[error("{} bulunamadı. Silinmiş olabilir.", .0.what)]
    Missing(Missing),
    #[error("Bu işlem için yetkiniz yok.")]
    Forbidden,
    /// Rolde eksik olan izin: kullanıcı yöneticisinden neyi isteyeceğini bilir.
    #[error("Bu işlem için rolünüzde \"{}\" izni gerekir. Yöneticinize sorun.", .0.label())]
    Needs(Permission),
    #[error("Girilen bilgilerde düzeltilmesi gereken yerler var.")]
    Validation(Vec<FieldError>),
    /// Çakışmanın ne olduğunu söyleyen, kullanıcıya gösterilecek cümle.
    #[error("{0}")]
    Conflict(String),
    /// Çakışma ve ardından yapılabilecek işler: arayüz bunları hata kutusunda düğme olarak
    /// gösterir ("Kuru gir", "Dönem kilidini aç"). Cümle yine de ne yapılacağını söyler.
    #[error("{0}")]
    Guided(String, Vec<ProblemAction>),
    #[error(
        "Sunucuda beklenmeyen bir hata oluştu. Yeniden deneyin. Sorun sürerse hata kodunu yöneticinize bildirin."
    )]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Bulunamayan kayıt: adı ve listesine dönen düğmeler.
#[derive(Debug)]
pub struct Missing {
    /// Kaydın adı, cümlenin başında: "Fatura", "Cari".
    what: &'static str,
    /// Düğmelerin metni ve adresi: ("Satış faturalarını aç", "/satis").
    lists: &'static [(&'static str, &'static str)],
}

/// Bulunamayan kayıtların hataları, kaydın türüne göre. Kullanıcı bunları silinmiş bir taslağın
/// ya da eski bir bağlantının sayfasında görür: cümle neyin olmadığını söyler, düğme listeye
/// döner. Adlar ekrandaki adlardır (`help_text.rs` sözlüğü).
pub mod missing {
    use super::{ApiError, Missing};

    const fn of(what: &'static str, lists: &'static [(&'static str, &'static str)]) -> ApiError {
        ApiError::Missing(Missing { what, lists })
    }

    pub fn sales_invoice() -> ApiError {
        of("Fatura", &[("Satış faturalarını aç", "/satis")])
    }
    pub fn purchase_invoice() -> ApiError {
        of("Alış faturası", &[("Alış faturalarını aç", "/alis")])
    }
    pub fn quote() -> ApiError {
        of("Teklif", &[("Teklifleri aç", "/teklifler")])
    }
    pub fn payment() -> ApiError {
        of(
            "Tahsilat ya da ödeme",
            &[
                ("Tahsilatları aç", "/tahsilat"),
                ("Ödemeleri aç", "/odemeler"),
            ],
        )
    }
    pub fn cheque() -> ApiError {
        of("Çek", &[("Çekleri aç", "/cekler")])
    }
    pub fn incoming_e_invoice() -> ApiError {
        of(
            "Gelen e-Fatura",
            &[("Gelen e-Faturaları aç", "/gelen-faturalar")],
        )
    }
    pub fn party() -> ApiError {
        of("Cari", &[("Carileri aç", "/cariler")])
    }
    pub fn product() -> ApiError {
        of("Ürün", &[("Ürünleri aç", "/urunler")])
    }
    pub fn money_account() -> ApiError {
        of(
            "Kasa ya da banka hesabı",
            &[("Kasa ve bankayı aç", "/kasa-banka")],
        )
    }
    pub fn money_transfer() -> ApiError {
        of("Virman", &[("Kasa ve bankayı aç", "/kasa-banka")])
    }
    pub fn owner_movement() -> ApiError {
        of("Sahip hareketi", &[("Kasa ve bankayı aç", "/kasa-banka")])
    }
    pub fn expense() -> ApiError {
        of("Masraf fişi", &[("Giderleri aç", "/giderler")])
    }
    pub fn recurring_expense() -> ApiError {
        of(
            "Tekrarlayan gider",
            &[("Tekrarlayan giderleri aç", "/giderler?sekme=tekrarlayan")],
        )
    }
    pub fn import_file() -> ApiError {
        of("İthalat dosyası", &[("İthalat dosyalarını aç", "/ithalat")])
    }
    pub fn stock_count() -> ApiError {
        of("Sayım", &[("Sayımları aç", "/sayim")])
    }
    pub fn stock_issue() -> ApiError {
        of(
            "Çıkış kaydı",
            &[("Hediye ve imha sayfasını aç", "/stok-cikis")],
        )
    }
    pub fn production_entry() -> ApiError {
        of("Üretim girişi", &[("Üretim sayfasını aç", "/uretim")])
    }
    pub fn fixed_asset() -> ApiError {
        of("Demirbaş", &[("Demirbaşları aç", "/demirbaslar")])
    }
    pub fn loan() -> ApiError {
        of("Kredi", &[("Kredileri aç", "/krediler")])
    }
    pub fn loan_payment() -> ApiError {
        of("Kredi ödemesi", &[("Kredileri aç", "/krediler")])
    }
    pub fn employee() -> ApiError {
        of("Personel kartı", &[("Personel sayfasını aç", "/personel")])
    }
    pub fn payroll_accrual() -> ApiError {
        of("Yazılan maaş", &[("Personel sayfasını aç", "/personel")])
    }
    pub fn salary_payment() -> ApiError {
        of("Maaş ödemesi", &[("Personel sayfasını aç", "/personel")])
    }
    pub fn user() -> ApiError {
        of("Kullanıcı", &[("Kullanıcıları aç", "/kullanicilar")])
    }
    pub fn legacy_invoice() -> ApiError {
        of("Eski fatura", &[("Eski faturaları aç", "/eski-faturalar")])
    }
}

impl ApiError {
    pub fn internal(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Internal(error.into())
    }

    /// Çakışma ve ardından yapılabilecek işler.
    pub fn guided(
        message: impl Into<String>,
        actions: impl IntoIterator<Item = ProblemAction>,
    ) -> Self {
        Self::Guided(message.into(), actions.into_iter().collect())
    }

    /// Hatanın düğmeleri; düğmesiz hatada boş.
    pub fn actions(&self) -> &[ProblemAction] {
        match self {
            Self::Guided(_, actions) => actions,
            _ => &[],
        }
    }

    /// Çakışmanın kullanıcıya gösterilen cümlesi; başka hatada yok.
    pub fn conflict_message(&self) -> Option<&str> {
        match self {
            Self::Conflict(message) | Self::Guided(message, _) => Some(message),
            _ => None,
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::Unauthenticated | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::AccountLocked => StatusCode::TOO_MANY_REQUESTS,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound | Self::Missing(_) => StatusCode::NOT_FOUND,
            Self::Forbidden | Self::Needs(_) => StatusCode::FORBIDDEN,
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Conflict(_) | Self::Guided(..) => StatusCode::CONFLICT,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> ProblemCode {
        match self {
            Self::Unauthenticated => ProblemCode::Unauthenticated,
            Self::InvalidCredentials => ProblemCode::InvalidCredentials,
            Self::AccountLocked => ProblemCode::AccountLocked,
            Self::BadRequest(_) => ProblemCode::BadRequest,
            Self::NotFound | Self::Missing(_) => ProblemCode::NotFound,
            Self::Forbidden | Self::Needs(_) => ProblemCode::Forbidden,
            Self::Validation(_) => ProblemCode::Validation,
            Self::Conflict(_) | Self::Guided(..) => ProblemCode::Conflict,
            Self::Internal(_) => ProblemCode::Internal,
        }
    }
}

/// Beklenmeyen hatanın izi: cevaba eklenir, `failures::record` "Hata kayıtları"na yazar.
#[derive(Debug, Clone)]
pub struct Failure {
    /// Kullanıcının gördüğü kod.
    pub reference: String,
    /// Hatanın ayrıntısı; kullanıcıya gösterilmez.
    pub detail: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        // İç hatanın ayrıntısı günlüğe ve "Hata kayıtları"na yazılır, kullanıcıya gösterilmez.
        // Kullanıcı yalnız kodu görür ve destek isterken onu yollar.
        let mut failure = None;
        let detail = match &self {
            Self::BadRequest(detail) => Some(detail.clone()),
            Self::Internal(source) => {
                let reference = new_reference();
                let detail = chain(source.as_ref());
                tracing::error!(kod = %reference, error = %detail, "istek işlenemedi");
                failure = Some(Failure { reference, detail });
                None
            }
            _ => None,
        };
        let title = self.to_string();
        let code = self.code();
        let (errors, actions) = match self {
            Self::Validation(errors) => (errors, Vec::new()),
            Self::Guided(_, actions) => (Vec::new(), actions),
            Self::Missing(missing) => (
                Vec::new(),
                missing
                    .lists
                    .iter()
                    .map(|(label, href)| ProblemAction::new(*label, *href))
                    .collect(),
            ),
            _ => (Vec::new(), Vec::new()),
        };
        let problem = Problem {
            kind: "about:blank".to_owned(),
            title,
            status: status.as_u16(),
            code,
            detail,
            errors,
            actions,
            reference: failure.as_ref().map(|failure| failure.reference.clone()),
        };
        let mut response = (status, Json(problem)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        if let Some(failure) = failure {
            response.extensions_mut().insert(failure);
        }
        response
    }
}

/// Hata kodu: karışmayan harf ve rakamlardan (0/O, 1/I yok) altı hane, ör. `K7Q2M9`.
/// Telefonda okunup söylenebilecek kadar kısadır; son 200 kayıt içinde çakışması beklenmez.
fn new_reference() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).expect("işletim sistemi rastgele sayı üretebilmeli");
    bytes
        .iter()
        .map(|byte| ALPHABET[usize::from(*byte) % ALPHABET.len()] as char)
        .collect()
}

/// Hatanın kendisi ve nedenleri, baştan sona tek satırda.
fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        // Çoğu hata nedenini kendi metninde de yazar; aynı cümle iki kez yazılmaz.
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

impl From<sqlx::Error> for ApiError {
    /// Veritabanının iş kuralı hataları (göçlerdeki `DH…` kodları ve eksi stok kısıtı)
    /// kullanıcıya gösterilecek çakışmaya çevrilir; geri kalanı beklenmeyen hatadır.
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &error {
            match db.code().as_deref() {
                // Kesinleşmiş kayıt değiştirilemez; dönem kilidi; kasa eksiye düşemez.
                Some("DH001" | "DH003" | "DH004") => {
                    let detail = db
                        .try_downcast_ref::<sqlx::postgres::PgDatabaseError>()
                        .and_then(|pg| pg.detail());
                    return business_rule(db.message(), detail);
                }
                // Eksi stok: lot_balances.quantity >= 0.
                Some("23514") if db.table() == Some("lot_balances") => {
                    return Self::Conflict(
                        "Partide yeterli stok yok; başka bir işlem aynı anda stoğu düşürmüş olabilir."
                            .to_owned(),
                    );
                }
                _ => {}
            }
        }
        Self::internal(error)
    }
}

/// Veritabanının iş kuralı hatası: cümle kullanıcının diline çevrilir (`plain`) ve çıkış yolu
/// belliyse düğmesi eklenir. `detail`, kuralın eklediği kimliktir (eksi kasada kasanın kimliği).
fn business_rule(message: &str, detail: Option<&str>) -> ApiError {
    let text = sentence(&plain(message));
    let actions = if message.starts_with("dönem kilitli") {
        vec![period_lock_action()]
    } else if message.starts_with("Kasa eksiye düşer") {
        cash_actions(detail.and_then(|id| uuid::Uuid::parse_str(id).ok()))
    } else {
        Vec::new()
    };
    if actions.is_empty() {
        ApiError::Conflict(text)
    } else {
        ApiError::Guided(text, actions)
    }
}

/// Dönem kilidinin açıldığı sayfanın düğmesi; yalnız kilidi değiştirebilen görür.
pub fn period_lock_action() -> ProblemAction {
    ProblemAction::new("Dönem kilidini aç", "/kdv").needs(Permission::PeriodLock)
}

/// Firma ayarları sayfasının düğmesi; yalnız ayarları değiştirebilen görür.
pub fn settings_action() -> ProblemAction {
    ProblemAction::new("Firma ayarlarını aç", "/ayarlar").needs(Permission::SettingsEdit)
}

/// Eksiye düşen kasaya para girişinin yolları (`money_accounts.rs`, `ShortCash` ile aynı sıra).
/// Kasa biliniyorsa virman ve sahip hareketi o kasa seçili açılır.
pub fn cash_actions(cash: Option<uuid::Uuid>) -> Vec<ProblemAction> {
    let Some(cash) = cash else {
        return vec![
            ProblemAction::new("Tahsilat gir", "/tahsilat/yeni"),
            ProblemAction::new("Kasa ve bankayı aç", "/kasa-banka"),
        ];
    };
    vec![
        ProblemAction::new("Tahsilat gir", "/tahsilat/yeni"),
        ProblemAction::new("Virman / bozdurma", format!("/kasa-banka?virman={cash}")),
        ProblemAction::new("Kasaya koy", format!("/kasa-banka?koy={cash}")),
    ]
}

/// Veritabanı mesajını kullanıcının diline çevirir: tablo adının yerine belgenin adı yazar,
/// tarihler gün.ay.yıl olur. Kurallar mesajı `TG_TABLE_NAME` ile yazar ("sales_invoices:
/// kesinleşmiş belge silinemez"); kullanıcı tablo adını bilmez.
fn plain(message: &str) -> String {
    let message = message.trim();
    // "journal_lines tablosunda UPDATE yapılamaz: kayıtlar değiştirilemez"
    if let Some((table, rest)) = message.split_once(" tablosunda ")
        && is_identifier(table)
        && rest.contains("yapılamaz")
    {
        return format!("{} değiştirilemez ve silinemez", table_label(table));
    }
    // "lot_balances tablosuna doğrudan yazılamaz; stok hareketi ekleyin"
    if let Some((table, _)) = message.split_once(" tablosuna doğrudan yazılamaz")
        && is_identifier(table)
    {
        return format!("{} doğrudan değiştirilemez", table_label(table));
    }
    // "sales_invoices: kesinleşmiş belge silinemez"
    let text = match message.split_once(": ") {
        Some((table, rest)) if is_identifier(table) => {
            format!("{}: {rest}", table_label(table))
        }
        _ => message.to_owned(),
    };
    local_dates(&text)
}

/// Tablo adı mı: yalnız küçük Latin harfi ve alt çizgi.
fn is_identifier(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Tablonun kullanıcıya görünen adı. Bilinmeyen tablo "Kayıt" olur: tablo adı ekrana çıkmaz.
fn table_label(table: &str) -> &'static str {
    match table {
        "sales_invoices" | "sales_invoice_lines" => "Satış faturası",
        "purchase_invoices" | "purchase_invoice_lines" => "Alış faturası",
        "quotes" | "quote_lines" => "Teklif",
        "payments" => "Tahsilat ya da ödeme",
        "expenses" => "Masraf fişi",
        "money_transfers" => "Virman",
        "owner_movements" => "Sahip hareketi",
        "production_entries" | "production_inputs" => "Üretim girişi",
        "stock_counts" | "stock_count_lines" => "Sayım",
        "stock_issues" | "stock_issue_lines" => "Hediye ya da imha çıkışı",
        "stock_loans" | "stock_loan_lines" => "Ödünç kaydı",
        "stock_loan_settlements" => "Ödünç kapaması",
        "loan_disbursements" => "Kredi kullandırımı",
        "loan_payments" => "Kredi ödemesi",
        "loan_installments" => "Kredi taksiti",
        "journal_entries" | "journal_lines" => "Yevmiye kaydı",
        "stock_movements" => "Stok hareketi",
        "lot_balances" => "Parti bakiyesi",
        "audit_log" => "Değişiklik geçmişi",
        "fx_revaluation_lines" => "Kur değerlemesi",
        "year_end_closings" => "Yıl kapanışı",
        _ => "Kayıt",
    }
}

/// Metindeki `2026-11-30` biçimli tarihleri `30.11.2026` yapar.
fn local_dates(text: &str) -> String {
    let bytes = text.as_bytes();
    let is_date = |at: usize| {
        bytes.len() >= at + 10
            && bytes[at..at + 10].iter().enumerate().all(|(i, b)| match i {
                4 | 7 => *b == b'-',
                _ => b.is_ascii_digit(),
            })
            && (at == 0 || !bytes[at - 1].is_ascii_digit())
            && bytes.get(at + 10).is_none_or(|b| !b.is_ascii_digit())
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        if is_date(at) {
            // Tarih yalnız ASCII'dir: dilimler harf sınırındadır.
            out.push_str(&text[at + 8..at + 10]);
            out.push('.');
            out.push_str(&text[at + 5..at + 7]);
            out.push('.');
            out.push_str(&text[at..at + 4]);
            at += 10;
        } else {
            let ch = text[at..].chars().next().expect("sınırın içinde");
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    out
}

/// Veritabanı mesajını cümleye çevirir: ilk harf büyük, sonda nokta.
fn sentence(message: &str) -> String {
    let mut chars = message.trim().chars();
    let mut text: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !text.ends_with('.') {
        text.push('.');
    }
    text
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

/// `axum::Json` gibi çalışır; gövde okunamazsa hata `problem+json` olarak döner.
#[derive(axum::extract::FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct ApiJson<T>(pub T);

impl ApiError {
    /// Tek alanlı doğrulama hatası.
    pub fn field(field: &str, message: &str) -> Self {
        Self::Validation(vec![FieldError {
            field: field.to_owned(),
            message: message.to_owned(),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_messages_name_the_document_not_the_table() {
        assert_eq!(
            sentence(&plain("sales_invoices: kesinleşmiş belge silinemez")),
            "Satış faturası: kesinleşmiş belge silinemez."
        );
        assert_eq!(
            sentence(&plain(
                "journal_lines tablosunda UPDATE yapılamaz: kayıtlar değiştirilemez"
            )),
            "Yevmiye kaydı değiştirilemez ve silinemez."
        );
        assert_eq!(
            sentence(&plain(
                "lot_balances tablosuna doğrudan yazılamaz; stok hareketi ekleyin"
            )),
            "Parti bakiyesi doğrudan değiştirilemez."
        );
        // Bilinmeyen tablonun adı da ekrana çıkmaz.
        assert_eq!(
            sentence(&plain("yeni_tablo: kesinleşmiş belge silinemez")),
            "Kayıt: kesinleşmiş belge silinemez."
        );
    }

    #[test]
    fn database_dates_are_written_day_first() {
        assert_eq!(
            sentence(&plain(
                "dönem kilitli: 2026-11-30 tarihine kayıt atılamaz (kilit: 2026-11-30)"
            )),
            "Dönem kilitli: 30.11.2026 tarihine kayıt atılamaz (kilit: 30.11.2026)."
        );
        // Tarih olmayan sayılar değişmez.
        assert_eq!(local_dates("no 12026-11-301"), "no 12026-11-301");
        assert_eq!(local_dates("Kasa -1.250,00 TL"), "Kasa -1.250,00 TL");
    }

    #[test]
    fn period_lock_and_short_cash_carry_buttons() {
        let lock = business_rule(
            "dönem kilitli: 2026-11-30 tarihine kayıt atılamaz (kilit: 2026-11-30)",
            None,
        );
        let ApiError::Guided(_, actions) = lock else {
            panic!("dönem kilidi düğmesiz: {lock:?}");
        };
        assert_eq!(actions[0].href, "/kdv");
        assert_eq!(actions[0].needs, Some(Permission::PeriodLock));

        let cash = uuid::Uuid::nil();
        let short = business_rule(
            "Kasa eksiye düşer: \"KASA TL\" bakiyesi 09.12.2026 günü -10,00 TL olur.",
            Some(&cash.to_string()),
        );
        let ApiError::Guided(text, actions) = short else {
            panic!("eksi kasa düğmesiz");
        };
        assert!(text.starts_with("Kasa eksiye düşer"));
        let labels: Vec<&str> = actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Tahsilat gir", "Virman / bozdurma", "Kasaya koy"]);
        assert_eq!(actions[1].href, format!("/kasa-banka?virman={cash}"));

        // Öteki kurallar düğmesiz çakışmadır.
        assert!(matches!(
            business_rule("payments: kesinleşmiş belge silinemez", None),
            ApiError::Conflict(_)
        ));
    }

    #[test]
    fn reference_is_six_unambiguous_characters() {
        let reference = new_reference();
        assert_eq!(reference.len(), 6);
        assert!(reference.chars().all(|c| !"01OI".contains(c)));
    }
}
