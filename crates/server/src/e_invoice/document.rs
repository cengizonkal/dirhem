//! Satış faturasından Maliye'nin metnine çevirme ve göndermeden önceki denetimler.

use dirhem_api_types::{EInvoiceEnvironment, ProblemAction, SalesInvoice};
use dirhem_domain::e_invoice::{Number, cancel_until, is_vkn, oldest_date};
use dirhem_domain::{e_invoice, format, invoice as totals};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use super::account::Seller;
use super::wire;
use crate::error::ApiError;
use crate::sales;

/// Faturanın alıcısı, karttan.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Customer {
    pub id: Uuid,
    pub name: String,
    pub tax_no: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub is_e_invoice_user: bool,
}

impl Customer {
    pub async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Self, ApiError> {
        sqlx::query_as(
            "SELECT id, name, tax_no, address, phone, email, is_e_invoice_user
               FROM parties WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(connection)
        .await?
        .ok_or_else(crate::error::missing::party)
    }

    /// Kartın vergi numarası dokuz haneli VKN ise o; değilse `None`.
    pub fn vkn(&self) -> Option<String> {
        let digits: String = self
            .tax_no
            .as_deref()?
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        is_vkn(&digits).then_some(digits)
    }

    fn card_action(&self) -> ProblemAction {
        ProblemAction::new("Müşteri kartını aç", format!("/cariler/{}", self.id))
    }
}

/// e-Fatura kesmeyi engelleyen ilk sorun ve düzeltme düğmeleri.
pub struct Problem {
    pub text: String,
    pub actions: Vec<ProblemAction>,
}

impl Problem {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            actions: Vec::new(),
        }
    }

    pub fn into_error(self) -> ApiError {
        ApiError::guided(self.text, self.actions)
    }
}

/// Maliye'nin reddedeceği bilinen durumlar: göndermeden önce söylenir.
pub fn problem(
    invoice: &SalesInvoice,
    customer: &Customer,
    seller: &Seller,
    today: Date,
) -> Option<Problem> {
    if invoice.invoice_date > today {
        return Some(Problem::new(
            "Fatura tarihi ileri bir gün. e-Fatura için tarihi bugün ya da önceki bir gün yapın.",
        ));
    }
    if invoice.invoice_date < oldest_date(today) {
        return Some(Problem::new(format!(
            "Fatura tarihi {} günden eski. e-Fatura için tarihi en erken {} yapın.",
            e_invoice::MAX_AGE_DAYS,
            format::date(oldest_date(today))
        )));
    }
    if invoice.lines.len() > e_invoice::MAX_LINES {
        return Some(Problem::new(format!(
            "Bir e-Fatura'da en çok {} kalem olabilir. Kalanını ikinci faturayla kesin.",
            e_invoice::MAX_LINES
        )));
    }
    if let Some(line) = invoice
        .lines
        .iter()
        .find(|line| line.input.unit_price.is_zero())
    {
        return Some(Problem::new(format!(
            "\"{}\" kaleminin fiyatı sıfır; e-Fatura sıfır fiyat kabul etmez. Bedelsiz verilen mala liste fiyatını ve %100 iskontoyu yazın.",
            line.input.description
        )));
    }
    if invoice
        .notes
        .as_ref()
        .is_some_and(|notes| notes.chars().count() > 500)
    {
        return Some(Problem::new(
            "Not e-Fatura için çok uzun. Notu en çok 500 karakter yapın.",
        ));
    }
    if !seller.currencies.is_empty()
        && !seller
            .currencies
            .iter()
            .any(|code| code == invoice.currency.code())
    {
        return Some(Problem::new(format!(
            "Maliye {} ile e-Fatura kabul etmiyor. Faturayı başka para birimiyle ya da matbu forma kesin.",
            invoice.currency
        )));
    }
    if customer.is_e_invoice_user && customer.vkn().is_none() {
        return Some(Problem {
            text: format!(
                "{} e-Fatura kullanıyor ama kartında 9 haneli VKN yok. Karttaki vergi numarasını düzeltin.",
                customer.name
            ),
            actions: vec![customer.card_action()],
        });
    }
    None
}

/// Kesmeye engel olmayan uyarılar.
pub fn notes(customer: &Customer) -> Vec<String> {
    if customer.vkn().is_none() {
        vec![
            "Müşteri kartında 9 haneli VKN yok. Fatura kesilir ama müşterinin e-Fatura sayfasında görünmez."
                .to_owned(),
        ]
    } else {
        Vec::new()
    }
}

/// Faturanın kesilme anı: fatura tarihi ve şu anki saat, firmanın saat dilimiyle.
/// İkinci değer bugündür.
pub async fn issue_time(
    connection: &mut PgConnection,
    date: Date,
) -> Result<(String, Date), ApiError> {
    Ok(sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz),
         moment AS (
             SELECT $1::date + (now() AT TIME ZONE tz)::time AS at,
                    (now() AT TIME ZONE tz)::date AS today, tz
               FROM zone),
         shifted AS (
             SELECT at, today, at - ((at AT TIME ZONE tz) AT TIME ZONE 'UTC') AS gap FROM moment)
         SELECT to_char(at, 'YYYY-MM-DD\"T\"HH24:MI:SS')
                || CASE WHEN gap < interval '0' THEN '-' ELSE '+' END
                || to_char(greatest(gap, -gap), 'HH24:MI'),
                today
           FROM shifted",
    )
    .bind(date)
    .fetch_one(connection)
    .await?)
}

/// Sıradaki e-Fatura numarası. Gönderilemeyen denemeler numara harcamaz. `document_series`
/// satırı yalnız Maliye'deki son numara programdakinden büyük çıkınca yazılır ([`set_floor`]).
pub async fn next_number(
    connection: &mut PgConnection,
    environment: EInvoiceEnvironment,
    seller: &Seller,
    year: i32,
) -> Result<Number, ApiError> {
    let next: i32 = sqlx::query_scalar(
        "SELECT greatest(
                    coalesce((SELECT max(sequence) FROM e_invoices
                               WHERE environment = $1 AND branch = $2 AND year = $3
                                 AND status <> 'failed'), 0),
                    coalesce((SELECT last_number FROM document_series
                               WHERE doc_type = $4 AND year = $3), 0)) + 1",
    )
    .bind(environment.as_str())
    .bind(&seller.branch.code)
    .bind(year)
    .bind(series(environment, &seller.branch.code))
    .fetch_one(connection)
    .await?;
    Ok(Number {
        vkn: seller.vkn.clone(),
        year,
        branch: seller.branch.code.clone(),
        sequence: u32::try_from(next).map_err(ApiError::internal)?,
    })
}

fn series(environment: EInvoiceEnvironment, branch: &str) -> String {
    format!("e_invoice:{}:{branch}", environment.as_str())
}

/// Maliye'de bu numaraya kadar kullanılmış: sonraki numara bundan büyük olur.
pub async fn set_floor(
    db: &sqlx::PgPool,
    environment: EInvoiceEnvironment,
    last: &Number,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO document_series (doc_type, year, prefix, last_number) VALUES ($1, $2, $3, $4)
         ON CONFLICT (doc_type, year) DO UPDATE
            SET last_number = greatest(document_series.last_number, $4)",
    )
    .bind(series(environment, &last.branch))
    .bind(last.year)
    .bind(&last.branch)
    .bind(i32::try_from(last.sequence).map_err(ApiError::internal)?)
    .execute(db)
    .await?;
    Ok(())
}

/// Metindeki görünmeyen denetim karakterlerini boşluğa çevirir (Maliye bunları reddeder) ve
/// kırpar; boşsa `None`.
fn clean(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Adresi 255 karakterlik iki satıra böler; sözcük ortasından bölünmez.
fn address_lines(address: Option<&str>) -> (Option<String>, Option<String>) {
    const LIMIT: usize = 255;
    let Some(text) = address.and_then(clean) else {
        return (None, None);
    };
    if text.chars().count() <= LIMIT {
        return (Some(text), None);
    }
    let end = text
        .char_indices()
        .nth(LIMIT)
        .map_or(text.len(), |(index, _)| index);
    let cut = text[..end].rfind(' ').unwrap_or(end);
    let (first, second) = text.split_at(cut);
    (
        Some(first.to_owned()),
        clean(second).map(|rest| rest.chars().take(LIMIT).collect()),
    )
}

pub struct Issue<'a> {
    pub number: &'a Number,
    pub code: Uuid,
    /// [`issue_time`]
    pub issued_at: String,
    /// Fatura para biriminin TL kuru; TL'de 1.
    pub rate: Decimal,
}

/// Maliye'ye gidecek metin.
pub fn build(
    invoice: &SalesInvoice,
    customer: &Customer,
    seller: &Seller,
    issue: Issue<'_>,
) -> Result<wire::Invoice, ApiError> {
    let mut amounts = Vec::with_capacity(invoice.lines.len());
    let mut items = Vec::with_capacity(invoice.lines.len());
    for line in &invoice.lines {
        let own = sales::invoice_line(&line.input)
            .and_then(|l| l.amounts(invoice.currency).map_err(|e| e.to_string()))
            .map_err(ApiError::internal)?;
        items.push(wire::Item {
            adi: clean(&line.input.description).unwrap_or_else(|| line.product_code.clone()),
            satici_urun_kodu: clean(&line.product_code),
            birim_miktari: Decimal::from(line.input.quantity),
            birim_tur_kod: seller.unit_code.clone(),
            fiyat: line.input.unit_price.normalize(),
            iskonto_ve_ek_ucretler: if own.discount.is_zero() {
                Vec::new()
            } else {
                vec![wire::Adjustment {
                    indirim_mi: true,
                    neden: Some("İskonto".to_owned()),
                    oran: Some(line.input.discount_percent.normalize()),
                    tutar: own.discount.amount(),
                }]
            },
            vergiler: vec![wire::Tax {
                vergi_kodu: seller.tax_code.clone(),
                vergi_orani: line.input.vat_percent.normalize(),
                vergi_tutari: own.vat.amount(),
            }],
        });
        amounts.push(own);
    }
    let sums = totals::totals(invoice.currency, &amounts).map_err(ApiError::internal)?;
    let (address, address2) = address_lines(customer.address.as_deref());
    let vkn = customer.vkn();
    Ok(wire::Invoice {
        fatura_no: issue.number.to_string(),
        dogrulama_kodu: issue.code,
        sube_kod: seller.branch.code.clone(),
        fatura_tarihi: issue.issued_at,
        fatura_turu: "SATIS".to_owned(),
        para_birimi: invoice.currency.code().to_owned(),
        kur: issue.rate.normalize(),
        aciklama: invoice.notes.as_deref().and_then(clean),
        tedarikci: wire::Party {
            unvan: Some(seller.title.clone()),
            vkn: Some(seller.vkn.clone()),
            belge_no: Some(seller.document_no.clone()),
            belge_tipi: Some(seller.document_type.clone()),
            ulke_kodu: Some("XCT".to_owned()),
            sehir: Some(seller.branch.city.clone()),
            adres_satir1: Some(seller.branch.address.clone()),
            adres_satir2: seller.branch.address2.clone(),
            telefon: seller.branch.phone.clone(),
            email: seller.branch.email.clone(),
        },
        musteri: wire::Party {
            unvan: clean(&customer.name),
            // VKN'yi Maliye verir: VKN'si olan müşteri KKTC mükellefidir.
            ulke_kodu: vkn.is_some().then(|| "XCT".to_owned()),
            vkn,
            adres_satir1: address,
            adres_satir2: address2,
            telefon: customer.phone.as_deref().and_then(clean),
            email: customer.email.as_deref().and_then(clean),
            ..wire::Party::default()
        },
        mal_hizmetler: items,
        fatura_toplami: sums.list.amount(),
        iskonto_toplami: sums.discount.amount(),
        kdv_toplami: sums.vat.amount(),
        vergi_dahil_toplam: sums.gross.amount(),
        odenecek_toplam: sums.gross.amount(),
    })
}

/// İptal süresi geçtiyse kullanıcıya gösterilecek cümle.
pub fn cancel_problem(invoice_date: Date, today: Date) -> Option<String> {
    let last = cancel_until(invoice_date);
    (today > last).then(|| {
        format!(
            "e-Fatura en geç {} günü iptal edilebilirdi. İade için müşavirinize danışın.",
            format::date(last)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_and_line_ends_become_spaces() {
        assert_eq!(clean(" A\u{0}B\r\n C "), Some("A B C".to_owned()));
        assert_eq!(clean("\n\t"), None);
    }

    #[test]
    fn a_long_address_is_split_between_words() {
        let long = "sokak ".repeat(60);
        let (first, second) = address_lines(Some(&long));
        let first = first.unwrap();
        assert!(first.chars().count() <= 255 && first.ends_with("sokak"));
        assert!(second.unwrap().starts_with("sokak"));
        assert_eq!(
            address_lines(Some("1. Sokak\nLefkoşa")),
            (Some("1. Sokak Lefkoşa".to_owned()), None)
        );
        assert_eq!(address_lines(None), (None, None));
    }
}
