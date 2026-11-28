//! Kart alanlarının biçim denetimleri (IBAN, SWIFT, e-posta). Sunucu kaydederken, arayüz
//! göndermeden önce aynı kuralla bakar: bir basışta bütün hatalar görünür.

/// Boşlukları atar, büyük harfle yazar: IBAN ve SWIFT böyle saklanır.
pub fn compact_upper(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase()
}

/// IBAN'ın biçimi ve denetim basamakları doğru mu (ISO 13616, mod 97).
/// Yazım hatalarını yakalar; hesabın gerçekten var olduğunu söylemez.
pub fn is_valid_iban(iban: &str) -> bool {
    let bytes = iban.as_bytes();
    if !(15..=34).contains(&bytes.len())
        || !bytes[..2].iter().all(u8::is_ascii_uppercase)
        || !bytes[2..4].iter().all(u8::is_ascii_digit)
        || !bytes.iter().all(u8::is_ascii_alphanumeric)
    {
        return false;
    }
    // İlk dört karakter sona alınır, harfler 10–35 sayılarına çevrilir, kalan 1 olmalı.
    let mut remainder: u32 = 0;
    for &byte in bytes[4..].iter().chain(&bytes[..4]) {
        let value = if byte.is_ascii_digit() {
            u32::from(byte - b'0')
        } else {
            u32::from(byte - b'A') + 10
        };
        let factor = if value >= 10 { 100 } else { 10 };
        remainder = (remainder * factor + value) % 97;
    }
    remainder == 1
}

/// SWIFT/BIC: 8 ya da 11 karakter; ilk altısı harf.
pub fn is_valid_swift(swift: &str) -> bool {
    let bytes = swift.as_bytes();
    matches!(bytes.len(), 8 | 11)
        && bytes[..6].iter().all(u8::is_ascii_uppercase)
        && bytes.iter().all(u8::is_ascii_alphanumeric)
}

/// E-posta adresinin kaba biçim denetimi: bir `@`, iki yanında metin, boşluk yok.
pub fn looks_like_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !domain.contains('@')
                && !email.chars().any(char::is_whitespace)
        }
        None => false,
    }
}
