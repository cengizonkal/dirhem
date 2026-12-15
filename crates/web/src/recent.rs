//! "Son açılanlar": kullanıcının en son açtığı kayıtlar (fatura, cari, ürün…). Arama kutusu boşken
//! bu listeyi gösterir: az önce bakılan kayda aramadan dönülür.
//!
//! Liste tarayıcıda durur (`localStorage`), kullanıcı başına ayrı anahtarla: ortak bilgisayarda
//! herkes kendi listesini görür. Sunucuya yazılmaz; başka cihazda görünmez.
//!
//! Kayıt, sayfanın başlığı ekrana gelince alınır (`page::install_title` çağırır): başlığı olmayan
//! sayfa (yüklenemedi, bulunamadı) listeye girmez.

use std::cell::RefCell;

use serde::{Deserialize, Serialize};

/// Listede tutulan kayıt sayısı.
const KEPT: usize = 8;

/// Açılan bir kayıt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// Sayfanın adresi: `/satis/0190…`.
    pub href: String,
    /// Sayfanın başlığı: fatura numarası, carinin unvanı.
    pub title: String,
    /// Kaydın türü: "Satış faturası", "Cari".
    pub kind: String,
}

/// Kayıt sayfalarının adres başları ve türün adı. Adres `/<baş>/<kimlik>` biçimindeyse kayıt
/// sayfasıdır; düzenleme sayfaları (`…/duzenle`) ve "yeni" sayfaları sayılmaz.
const KINDS: &[(&str, &str)] = &[
    ("satis", "Satış faturası"),
    ("teklifler", "Teklif"),
    ("alis", "Alış faturası"),
    ("gelen-faturalar", "Gelen e-Fatura"),
    ("ithalat", "İthalat dosyası"),
    ("tahsilat", "Tahsilat"),
    ("odemeler", "Ödeme"),
    ("odeme", "Tahsilat ya da ödeme"),
    ("giderler", "Masraf fişi"),
    ("cariler", "Cari"),
    ("urunler", "Ürün"),
    ("hesap-hareketleri", "Kasa ya da banka hesabı"),
    ("krediler", "Kredi"),
    ("uretim", "Üretim girişi"),
    ("sayim", "Sayım"),
    ("stok-cikis", "Hediye ya da imha"),
    ("demirbaslar", "Demirbaş"),
    ("personel", "Personel"),
    ("eski-faturalar", "Eski fatura"),
    ("acilis-kalemi", "Açılış kalemi"),
    ("kasa-banka", "Kasa ya da banka hesabı"),
];

/// Adres bir kayıt sayfasıysa türünün adı.
pub fn kind_of(path: &str) -> Option<&'static str> {
    let mut parts = path.trim_matches('/').split('/');
    let (head, id, rest) = (parts.next()?, parts.next()?, parts.next());
    if rest.is_some() || !is_id(id) {
        return None;
    }
    KINDS
        .iter()
        .find(|(prefix, _)| *prefix == head)
        .map(|(_, kind)| *kind)
}

/// UUID biçimi: 8-4-4-4-12 onaltılık hane.
fn is_id(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| {
            group.len() == length && group.chars().all(|c| c.is_ascii_hexdigit())
        })
}

/// Yeni kaydı listenin başına koyar; aynı adresin eskisi çıkar, liste [`KEPT`] kayıtta kesilir.
pub fn with_added(mut list: Vec<Recent>, entry: Recent) -> Vec<Recent> {
    list.retain(|old| old.href != entry.href);
    list.insert(0, entry);
    list.truncate(KEPT);
    list
}

fn key(username: &str) -> String {
    format!("dirhem.son.{username}")
}

fn storage() -> Option<web_sys::Storage> {
    leptos::prelude::window().local_storage().ok().flatten()
}

/// Kullanıcının son açtığı kayıtlar, en yenisi başta.
pub fn list(username: &str) -> Vec<Recent> {
    storage()
        .and_then(|storage| storage.get_item(&key(username)).ok().flatten())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

thread_local! {
    /// Son yazılan kayıt: başlık her çizimde yeniden okunur, liste yalnız değişince yazılır.
    static LAST: RefCell<Option<(String, Recent)>> = const { RefCell::new(None) };
}

/// Açık sayfayı listeye yazar. Adres kayıt sayfası değilse ya da aynı kayıt az önce yazıldıysa
/// bir şey yapmaz.
pub fn note(username: &str, path: &str, title: &str) {
    let Some(kind) = kind_of(path) else {
        return;
    };
    let entry = Recent {
        href: path.to_owned(),
        title: title.to_owned(),
        kind: kind.to_owned(),
    };
    let same = LAST.with(|last| {
        last.borrow()
            .as_ref()
            .is_some_and(|(user, old)| user == username && *old == entry)
    });
    if same {
        return;
    }
    let updated = with_added(list(username), entry.clone());
    if let (Some(storage), Ok(text)) = (storage(), serde_json::to_string(&updated)) {
        // Depo doluysa ya da kapalıysa (gizli sekme) liste yazılmaz; sayfa çalışmaya devam eder.
        let _ = storage.set_item(&key(username), &text);
    }
    LAST.with(|last| *last.borrow_mut() = Some((username.to_owned(), entry)));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01900000-0000-7000-8000-0000000000c1";

    fn entry(href: &str, title: &str) -> Recent {
        Recent {
            href: href.to_owned(),
            title: title.to_owned(),
            kind: "Cari".to_owned(),
        }
    }

    #[test]
    fn only_record_pages_are_kept() {
        assert_eq!(kind_of(&format!("/cariler/{ID}")), Some("Cari"));
        assert_eq!(kind_of(&format!("/satis/{ID}/")), Some("Satış faturası"));
        // Liste, "yeni" ve düzenleme sayfaları kayıt sayfası değildir.
        assert_eq!(kind_of("/cariler"), None);
        assert_eq!(kind_of("/cariler/yeni"), None);
        assert_eq!(kind_of(&format!("/cariler/{ID}/duzenle")), None);
        assert_eq!(kind_of(&format!("/bilinmeyen/{ID}")), None);
    }

    #[test]
    fn the_newest_is_first_and_each_record_is_listed_once() {
        let mut list = Vec::new();
        for n in 0..10 {
            list = with_added(list, entry(&format!("/cariler/{n}"), "Cari"));
        }
        assert_eq!(list.len(), KEPT);
        assert_eq!(list[0].href, "/cariler/9");
        // Yeniden açılan kayıt başa gelir; başlığı yenilenir.
        let list = with_added(list, entry("/cariler/5", "Yeni unvan"));
        assert_eq!(list.len(), KEPT);
        assert_eq!(list[0], entry("/cariler/5", "Yeni unvan"));
        assert_eq!(list.iter().filter(|e| e.href == "/cariler/5").count(), 1);
    }
}
