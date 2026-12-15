//! Maliye'nin JSON tipleri. Alan adları onların sözleşmesidir (API v2.6.1); bu yüzden Türkçedir.
//!
//! Tutarlar metin olarak yazılır ("120.50"); cevapta metin de sayı da gelebilir.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Token {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: u64,
}

/// Hata cevabı ve fatura bazlı sonuç aynı yapıda okunur; hangisi olduğu alanlardan belli olur.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Problem {
    pub kod: Option<String>,
    pub mesaj: Option<String>,
    pub hatalar: Vec<Fault>,
    pub sonuclar: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(default)]
pub struct Fault {
    pub alan: Option<String>,
    pub kod: String,
    pub mesaj: String,
    pub parametreler: Option<serde_json::Value>,
}

impl Fault {
    /// Mesaj şablonundaki değer, metin olarak.
    pub fn parameter(&self, name: &str) -> Option<String> {
        match self.parametreler.as_ref()?.get(name)? {
            serde_json::Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Taxpayer {
    pub vkn: Option<String>,
    pub unvan: Option<String>,
    pub belge_no: Option<String>,
    pub belge_tipi: Option<String>,
    pub pul_bakiyesi: Option<Decimal>,
    pub pul_muafiyet_bitis_tarihi: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Branch {
    pub sube_kod: Option<String>,
    pub ulke_kodu: Option<String>,
    pub sehir: Option<String>,
    pub adres_satir1: Option<String>,
    pub adres_satir2: Option<String>,
    pub telefon: Option<String>,
    pub email: Option<String>,
    #[serde(skip_serializing)]
    pub pasif_edilme_tarihi: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct StampFee {
    pub muaf: bool,
    pub birim_ucret: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaxCode {
    pub ad: String,
    pub vergi_kodu: String,
}

/// Birim türü ve para birimi listelerinin satırı.
#[derive(Debug, Clone, Deserialize)]
pub struct CodeRow {
    pub kod: String,
    #[serde(default)]
    pub aciklama: Option<String>,
}

/// Faturanın tarafı: satıcı ya da alıcı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Party {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unvan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vkn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub belge_no: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub belge_tipi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ulke_kodu: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sehir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adres_satir1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adres_satir2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telefon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adjustment {
    /// `true` indirim, `false` ek ücret.
    pub indirim_mi: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neden: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oran: Option<Decimal>,
    pub tutar: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tax {
    pub vergi_kodu: String,
    pub vergi_orani: Decimal,
    pub vergi_tutari: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub adi: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub satici_urun_kodu: Option<String>,
    pub birim_miktari: Decimal,
    pub birim_tur_kod: String,
    pub fiyat: Decimal,
    pub iskonto_ve_ek_ucretler: Vec<Adjustment>,
    pub vergiler: Vec<Tax>,
}

/// Gönderilen fatura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub fatura_no: String,
    pub dogrulama_kodu: Uuid,
    pub sube_kod: String,
    /// `2026-12-15T14:30:00+03:00`
    pub fatura_tarihi: String,
    pub fatura_turu: String,
    pub para_birimi: String,
    pub kur: Decimal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aciklama: Option<String>,
    pub tedarikci: Party,
    pub musteri: Party,
    pub mal_hizmetler: Vec<Item>,
    pub fatura_toplami: Decimal,
    pub iskonto_toplami: Decimal,
    pub kdv_toplami: Decimal,
    pub vergi_dahil_toplam: Decimal,
    pub odenecek_toplam: Decimal,
}

#[derive(Serialize)]
pub struct PostRequest {
    pub faturalar: Vec<Invoice>,
}

#[derive(Deserialize)]
pub struct PostReply {
    #[serde(default)]
    pub sonuclar: Vec<PostResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PostResult {
    pub basarili: bool,
    #[serde(default)]
    pub hatalar: Vec<Fault>,
}

/// Kayıtlı faturanın ayrıntısı: kendi faturamız ya da gelen fatura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceDetail {
    pub fatura_no: String,
    pub dogrulama_kodu: Uuid,
    #[serde(default)]
    pub fatura_tarihi: Option<String>,
    pub para_birimi: String,
    #[serde(default)]
    pub kur: Option<Decimal>,
    #[serde(default)]
    pub aciklama: Option<String>,
    #[serde(default)]
    pub tedarikci: Option<Party>,
    #[serde(default)]
    pub musteri: Option<Party>,
    #[serde(default)]
    pub mal_hizmetler: Vec<DetailItem>,
    pub fatura_toplami: Decimal,
    pub iskonto_toplami: Decimal,
    pub kdv_toplami: Decimal,
    pub vergi_dahil_toplam: Decimal,
    #[serde(default)]
    pub pul_ucreti: Option<Decimal>,
    #[serde(default)]
    pub iptal_edildigi_tarih: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailItem {
    pub adi: String,
    #[serde(default)]
    pub aciklama: Option<String>,
    #[serde(default)]
    pub satici_urun_kodu: Option<String>,
    #[serde(default)]
    pub barkod: Option<String>,
    pub birim_miktari: Decimal,
    #[serde(default)]
    pub birim_tur: Option<String>,
    pub birim_fiyat: Decimal,
    /// Miktar × fiyat, indirimden önce.
    #[serde(default)]
    pub mal_hizmet_tutari: Option<Decimal>,
    #[serde(default)]
    pub iskonto_ve_ek_ucretler: Vec<Adjustment>,
    #[serde(default)]
    pub vergiler: Vec<Tax>,
}

/// Fatura listesinin sayfası.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    #[serde(default)]
    pub data: Vec<ListRow>,
    #[serde(default)]
    pub toplam_sayfa: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRow {
    pub fatura_no: String,
    pub dogrulama_kodu: Uuid,
    #[serde(default)]
    pub fatura_tarihi: Option<String>,
    #[serde(default)]
    pub tedarikci_unvan: Option<String>,
    pub para_birimi: String,
    pub kdv_toplami: Decimal,
    pub vergi_dahil_toplam: Decimal,
    #[serde(default)]
    pub olusturma_tarihi: Option<String>,
    #[serde(default)]
    pub iptal_edildigi_tarih: Option<String>,
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn amounts_are_read_from_text_and_numbers() {
        let tax = |text: &str| serde_json::from_str::<Tax>(text).unwrap();
        let expected = Tax {
            vergi_kodu: "0002".to_owned(),
            vergi_orani: dec!(16),
            vergi_tutari: dec!(160.05),
        };
        assert_eq!(
            tax(r#"{"vergiKodu":"0002","vergiOrani":16,"vergiTutari":160.05}"#),
            expected
        );
        assert_eq!(
            tax(r#"{"vergiKodu":"0002","vergiOrani":"16","vergiTutari":"160.05"}"#),
            expected
        );
        assert_eq!(
            serde_json::to_value(&expected).unwrap()["vergiTutari"],
            "160.05"
        );
    }

    #[test]
    fn names_follow_the_ministry_contract() {
        let item = Item {
            adi: "Eldiven".to_owned(),
            satici_urun_kodu: Some("E-1".to_owned()),
            birim_miktari: dec!(2),
            birim_tur_kod: "C62".to_owned(),
            fiyat: dec!(10),
            iskonto_ve_ek_ucretler: vec![Adjustment {
                indirim_mi: true,
                neden: None,
                oran: Some(dec!(10)),
                tutar: dec!(2),
            }],
            vergiler: Vec::new(),
        };
        let json = serde_json::to_value(&item).unwrap();
        for key in [
            "adi",
            "saticiUrunKodu",
            "birimMiktari",
            "birimTurKod",
            "fiyat",
            "iskontoVeEkUcretler",
            "vergiler",
        ] {
            assert!(json.get(key).is_some(), "{key}: {json}");
        }
        assert_eq!(json["iskontoVeEkUcretler"][0]["indirimMi"], true);
        let party = Party {
            adres_satir1: Some("A".to_owned()),
            ..Party::default()
        };
        assert_eq!(
            serde_json::to_string(&party).unwrap(),
            r#"{"adresSatir1":"A"}"#
        );
    }
}
