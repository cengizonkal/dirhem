//! Hatanın ekleri: sunucunun hataya eklediği düğmeler (`Problem::actions`), beklenmeyen hatanın
//! kodu (`Problem::reference`) ve yeniden denemenin işe yarayıp yaramayacağı.
//!
//! Sayfalar hatayı cümle olarak taşır (`ApiError::message`); iki yüzden çok yerde böyledir. Ekler
//! bu yüzden cümleyle eşlenir: API katmanı sunucudan gelen her hatayı buraya yazar
//! ([`remember`]); hata kutuları (`ui::ErrorAlert`, `ui::LoadError`) gösterdikleri cümlenin
//! eklerini buradan okur ([`extras_of`]). Sayfa cümlenin başına kendi sözünü ekleyebilir
//! ("Rapor yüklenemedi: …"); ek, cümlenin içinde aranır.
//!
//! Yalnız son [`KEPT`] hata tutulur: ek, hatanın hemen ardından çizilen kutu içindir.
//!
//! # Yeniden deneme
//!
//! Sayfalar veriyi `LocalResource` ile yükler. Leptos, kaynağın isteği sürerken okunan her
//! işareti (signal) kaynağa bağlar. Başarısız olan istek bu yüzden ortak bir işareti okur
//! ([`note_failed_load`]); "Yeniden dene" o işareti değiştirir ([`retry`]) ve yalnız başarısız
//! olan yüklemeler yeniden çalışır. Yüklenmiş veri ve formdaki bilgi yerinde kalır; sayfa
//! yenilenmez.

use std::cell::RefCell;
use std::collections::VecDeque;

use dirhem_api_types::{Problem, ProblemAction, ProblemCode};
use leptos::prelude::*;
use leptos::reactive::graph::Observer;

/// Tutulan hata sayısı.
const KEPT: usize = 12;

/// Bir hata cümlesinin ekleri.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Extras {
    /// Hata kutusundaki düğmeler.
    pub actions: Vec<ProblemAction>,
    /// Beklenmeyen hatanın kodu.
    pub reference: Option<String>,
    /// Yeniden denemek sonucu değiştirmez: kayıt yok ya da izin yok.
    pub no_retry: bool,
}

struct Entry {
    title: String,
    extras: Extras,
}

thread_local! {
    static RECENT: RefCell<VecDeque<Entry>> = const { RefCell::new(VecDeque::new()) };
    /// Başarısız yüklemelerin bağlandığı işaret (`install_retry`).
    static RETRY: std::cell::Cell<Option<RwSignal<u32>>> = const { std::cell::Cell::new(None) };
}

/// Yeniden deneme işaretini kurar; `App` bir kez çağırır (işaret uygulama boyunca yaşar).
pub fn install_retry() {
    let signal = RwSignal::new(0);
    RETRY.with(|slot| slot.set(Some(signal)));
}

/// Bir istek başarısız oldu. İstek bir yüklemenin (kaynağın) içindeyse yükleme yeniden deneme
/// işaretine bağlanır. Düğmeyle başlayan işte (kaydetme) izleyen yoktur; bir şey olmaz.
pub fn note_failed_load() {
    if Observer::get().is_some()
        && let Some(signal) = RETRY.with(std::cell::Cell::get)
    {
        signal.track();
    }
}

/// Başarısız olan yüklemeleri yeniden çalıştırır.
pub fn retry() {
    if let Some(signal) = RETRY.with(std::cell::Cell::get) {
        signal.update(|count| *count = count.wrapping_add(1));
    }
}

/// Sunucudan gelen hatanın eklerini saklar. Aynı cümlenin eski eki silinir: eki olmayan yeni
/// hata, eskisinin düğmelerini taşımaz.
pub fn remember(problem: &Problem) {
    let extras = Extras {
        actions: problem.actions.clone(),
        reference: problem.reference.clone(),
        no_retry: matches!(problem.code, ProblemCode::NotFound | ProblemCode::Forbidden),
    };
    RECENT.with(|recent| {
        let mut recent = recent.borrow_mut();
        recent.retain(|entry| entry.title != problem.title);
        if extras != Extras::default() {
            recent.push_back(Entry {
                title: problem.title.clone(),
                extras,
            });
            while recent.len() > KEPT {
                recent.pop_front();
            }
        }
    });
}

/// Ekranda gösterilen hata metninin ekleri; metin bilinen bir hata cümlesini içermiyorsa boş.
pub fn extras_of(text: &str) -> Extras {
    RECENT.with(|recent| {
        recent
            .borrow()
            .iter()
            .rev()
            .find(|entry| text.contains(&entry.title))
            .map(|entry| entry.extras.clone())
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(title: &str, code: ProblemCode) -> Problem {
        Problem {
            kind: "about:blank".to_owned(),
            title: title.to_owned(),
            status: 409,
            code,
            detail: None,
            errors: Vec::new(),
            actions: Vec::new(),
            reference: None,
        }
    }

    #[test]
    fn extras_follow_the_sentence_even_with_a_prefix() {
        let mut rate = problem(
            "11.12.2026 tarihi için EUR kuru yok.",
            ProblemCode::Conflict,
        );
        rate.actions = vec![ProblemAction::new("Kuru gir", "/kurlar?para=EUR")];
        remember(&rate);
        let found = extras_of("Fatura kesilemedi: 11.12.2026 tarihi için EUR kuru yok.");
        assert_eq!(found.actions[0].label, "Kuru gir");
        assert!(!found.no_retry);
        assert_eq!(extras_of("Unvanı yazın."), Extras::default());
    }

    #[test]
    fn a_plain_repeat_drops_the_old_buttons() {
        let mut first = problem("Stok yetmiyor.", ProblemCode::Conflict);
        first.actions = vec![ProblemAction::new("Alış gir", "/alis/yeni")];
        remember(&first);
        remember(&problem("Stok yetmiyor.", ProblemCode::Conflict));
        assert_eq!(extras_of("Stok yetmiyor."), Extras::default());
    }

    #[test]
    fn missing_and_forbidden_are_not_retried() {
        remember(&problem(
            "Fatura bulunamadı. Silinmiş olabilir.",
            ProblemCode::NotFound,
        ));
        assert!(extras_of("Fatura bulunamadı. Silinmiş olabilir.").no_retry);
        let mut failure = problem(
            "Sunucuda beklenmeyen bir hata oluştu.",
            ProblemCode::Internal,
        );
        failure.reference = Some("K7Q2M9".to_owned());
        remember(&failure);
        let found = extras_of("Sunucuda beklenmeyen bir hata oluştu.");
        assert_eq!(found.reference.as_deref(), Some("K7Q2M9"));
        assert!(!found.no_retry);
    }
}
