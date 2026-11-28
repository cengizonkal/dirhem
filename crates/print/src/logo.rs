//! Belge başlığındaki logo: firmanın logosu (firma ayarları), yoksa Dirhem'in logosu.
//!
//! Logo şablona JSON'la değil, ayrı girdi olarak gider: `logo` (baytlar), `logo_format`
//! (`png` ya da `svg`) ve `logo_wide`. Geniş logonun genişliği, ötekinin yüksekliği sınırlanır;
//! şablonlar ölçüleri `logo_wide`'a göre seçer.

use typst::foundations::{Bytes, Dict, IntoValue};

/// Arayüzün logosu; tek kaynak. Rengi `currentColor`dır, basılırken mürekkep rengine boyanır.
const DIRHEM: &str = include_str!("../../web/assets/logo.svg");
/// Şablonlardaki mürekkep rengi (`ink`).
const INK: &str = "#1b2a5e";

/// Firma logosu yoksa ne basılır.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback {
    /// Dirhem'in logosu (teklif, hesap bildirisi, fatura sureti).
    Dirhem,
    /// Logo yok (cari ekstre).
    Nothing,
}

/// Şablonun logo girdilerini ekler. `firm`, sunucunun küçültüp yazdığı PNG'dir.
pub(crate) fn insert(inputs: &mut Dict, firm: Option<&[u8]>, fallback: Fallback) {
    let (bytes, format, wide) = match (firm, fallback) {
        (Some(png), _) => (png.to_vec(), "png", is_wide(png)),
        (None, Fallback::Dirhem) => (
            DIRHEM.replace("currentColor", INK).into_bytes(),
            "svg",
            false,
        ),
        (None, Fallback::Nothing) => return,
    };
    inputs.insert("logo".into(), Bytes::new(bytes).into_value());
    inputs.insert("logo_format".into(), format.into_value());
    inputs.insert("logo_wide".into(), wide.into_value());
}

/// PNG'nin genişliği yüksekliğinin 40/18 katından büyük mü. Başlıkta logo en çok 40 mm geniş,
/// 18 mm yüksektir: daha geniş logonun genişliği sınırlanır.
fn is_wide(png: &[u8]) -> bool {
    // 8 bayt imza, 4 bayt uzunluk, "IHDR", sonra genişlik ve yükseklik (big endian).
    let (Some(width), Some(height)) = (png.get(16..20), png.get(20..24)) else {
        return false;
    };
    let side =
        |bytes: &[u8]| u64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    side(width) * 18 > side(height) * 40
}

/// Testlerdeki firma logoları: 160×40 (geniş) ve 48×48 PNG.
#[cfg(test)]
pub(crate) const TEST_LOGOS: [&[u8]; 2] = [
    include_bytes!("../tests/data/logo-genis.png"),
    include_bytes!("../tests/data/logo-kare.png"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png
    }

    #[test]
    fn the_test_logos_are_one_wide_and_one_square() {
        assert!(is_wide(TEST_LOGOS[0]));
        assert!(!is_wide(TEST_LOGOS[1]));
    }

    #[test]
    fn wide_logos_are_limited_by_width() {
        assert!(is_wide(&png_header(800, 200)));
        assert!(!is_wide(&png_header(400, 400)));
        assert!(!is_wide(&png_header(400, 180)));
        assert!(!is_wide(b"kisa"));
    }

    #[test]
    fn without_a_firm_logo_the_fallback_decides() {
        let mut inputs = Dict::new();
        insert(&mut inputs, None, Fallback::Nothing);
        assert!(!inputs.contains("logo"));
        insert(&mut inputs, None, Fallback::Dirhem);
        assert!(inputs.contains("logo"));
    }
}
