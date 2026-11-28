//! İstek gövdelerinin ortak temizliği ve denetimi.

use dirhem_api_types::FieldError;
use rust_decimal::Decimal;

use crate::error::ApiError;

/// İsteğe bağlı metin: kırpılır, boş bırakıldıysa "yok" sayılır.
pub fn optional(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Aranan metni `LIKE` kalıbında düz metin olarak kullanılacak hale getirir:
/// `%`, `_` ve `\` özel anlamlarını yitirir.
pub fn like_needle(search: &str) -> String {
    search
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Alan bazında hata toplayıcı. Bütün alanlar denetlenir, hatalar birlikte döner.
#[derive(Default)]
pub struct Errors(Vec<FieldError>);

impl Errors {
    pub fn add(&mut self, field: &str, message: impl Into<String>) {
        // Aynı alana ikinci hata eklenmez; ilk hata en temel olandır.
        if !self.has(field) {
            self.0.push(FieldError {
                field: field.to_owned(),
                message: message.into(),
            });
        }
    }

    pub fn has(&self, field: &str) -> bool {
        self.0.iter().any(|error| error.field == field)
    }

    /// Zorunlu metin ve en çok uzunluğu.
    pub fn required(&mut self, field: &str, value: &str, label: &str, max: usize) {
        if value.is_empty() {
            self.add(field, format!("{label} zorunlu."));
        } else {
            self.max_len(field, value, label, max);
        }
    }

    /// En çok uzunluk; `None` her zaman geçer.
    pub fn max_len(&mut self, field: &str, value: &str, label: &str, max: usize) {
        if value.chars().count() > max {
            self.add(field, format!("{label} en çok {max} karakter olabilir."));
        }
    }

    pub fn max_len_opt(&mut self, field: &str, value: Option<&String>, label: &str, max: usize) {
        if let Some(value) = value {
            self.max_len(field, value, label, max);
        }
    }

    /// Eksi olmayan, en çok `scale` ondalıklı ve `limit`'ten küçük sayı.
    pub fn decimal(
        &mut self,
        field: &str,
        value: Decimal,
        label: &str,
        scale: u32,
        limit: Decimal,
    ) {
        if value.is_sign_negative() && !value.is_zero() {
            self.add(field, format!("{label} eksi olamaz."));
        } else if value.normalize().scale() > scale {
            self.add(
                field,
                format!("{label} en çok {scale} ondalık basamak taşıyabilir."),
            );
        } else if value >= limit {
            self.add(field, format!("{label} çok büyük."));
        }
    }

    pub fn finish(self) -> Result<(), ApiError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ApiError::Validation(self.0))
        }
    }
}

/// IBAN'ı boşluksuz ve büyük harfle yazar.
pub fn compact_upper(text: Option<String>) -> Option<String> {
    optional(text).map(|text| dirhem_domain::checks::compact_upper(&text))
}

// Biçim denetimleri arayüzle ortaktır: arayüz göndermeden önce aynı kuralla bakar.
pub use dirhem_domain::checks::{is_valid_iban, is_valid_swift, looks_like_email};

/// `YYYY-MM-DD` biçimindeki tarihi okur; geçersiz günü (31.02) reddeder.
pub fn parse_iso_date(text: &str) -> Option<time::Date> {
    let mut parts = text.splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let month = time::Month::try_from(month.parse::<u8>().ok()?).ok()?;
    time::Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// `numeric(18,2)` sütununa sığan en büyük tutarın bir fazlası.
pub fn amount_limit() -> Decimal {
    Decimal::from(10_000_000_000_000_000_u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_special_characters_are_plain_text() {
        assert_eq!(like_needle(" %50_a\\b "), "\\%50\\_a\\\\b");
    }

    #[test]
    fn blank_optional_text_is_none() {
        assert_eq!(optional(Some("  ".to_owned())), None);
        assert_eq!(optional(Some(" a ".to_owned())), Some("a".to_owned()));
        assert_eq!(optional(None), None);
    }

    #[test]
    fn iban_check_digits_catch_typos() {
        assert!(is_valid_iban("TR330006100519786457841326"));
        assert!(is_valid_iban("DE89370400440532013000"));
        assert!(!is_valid_iban("TR330006100519786457841327"));
        assert!(!is_valid_iban("TR33"));
        assert!(!is_valid_iban("tr330006100519786457841326"));
        assert_eq!(
            compact_upper(Some(" tr33 0006 1005 1978 6457 8413 26 ".to_owned())),
            Some("TR330006100519786457841326".to_owned())
        );
    }

    #[test]
    fn swift_and_email_shapes() {
        assert!(is_valid_swift("ISBKTRIS"));
        assert!(is_valid_swift("ISBKTRISXXX"));
        assert!(!is_valid_swift("ISBK12IS"));
        assert!(!is_valid_swift("ISBKTRI"));
        assert!(looks_like_email("info@ornek.com.tr"));
        assert!(!looks_like_email("info@ornek"));
        assert!(!looks_like_email("info ornek@x.com"));
        assert!(!looks_like_email("@ornek.com"));
    }

    #[test]
    fn iso_dates() {
        assert_eq!(
            parse_iso_date("2026-11-24"),
            time::Date::from_calendar_date(2026, time::Month::November, 24).ok()
        );
        assert_eq!(parse_iso_date("2026-02-31"), None);
        assert_eq!(parse_iso_date("24.11.2026"), None);
        assert_eq!(parse_iso_date("2026-1-5"), None);
    }

    #[test]
    fn only_the_first_error_of_a_field_is_kept() {
        let mut errors = Errors::default();
        errors.add("name", "birinci");
        errors.add("name", "ikinci");
        let Err(ApiError::Validation(list)) = errors.finish() else {
            panic!("hata beklenirdi");
        };
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].message, "birinci");
    }
}
