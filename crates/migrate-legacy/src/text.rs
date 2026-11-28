//! Ad karşılaştırma: veritabanındaki `search_fold` ile aynı kural.

/// Büyük/küçük harf ve Türkçe harf farkını kaldırır, boşlukları teke indirir:
/// "  ISIL  Kağıt " → "isil kagit". Müşteri ve ürün adlarını eşlerken kullanılır.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for c in word.chars() {
            let mapped = match c {
                'İ' | 'I' | 'ı' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ü' | 'ü' => 'u',
                'Ö' | 'ö' => 'o',
                'Ç' | 'ç' => 'c',
                other => {
                    out.extend(other.to_lowercase());
                    continue;
                }
            };
            out.push(mapped);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_turkish_letters_and_spaces() {
        assert_eq!(fold("  ISIL   Kağıt "), "isil kagit");
        assert_eq!(fold("ısıl kağıt"), "isil kagit");
        assert_eq!(fold("İÇŞÖÜĞ"), "icsoug");
        assert_eq!(fold(""), "");
    }
}
