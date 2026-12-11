//! Sayfa çerçevesinin erişilebilirlik işleri (kurallar: `docs/arayuz-standardi.md`):
//!
//! - Sekme başlığı sayfanın başlığını taşır: "Cariler – Örnek Medikal · Dirhem". Açık sekmeler
//!   ve tarayıcı geçmişi hangi sayfa olduğunu söyler (WCAG 2.4.2).
//! - "Ana içeriğe geç" bağlantısı klavyeyle gezene menüyü atlatır (WCAG 2.4.1).
//! - Sayfa değişince odak içeriğe geçer: ekran okuyucu yeni sayfayı okur, Tab içerikten sürer.

use std::cell::Cell;
use std::time::Duration;

use leptos::ev;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::app::Session;
use crate::recent;

/// Sayfa içeriğinin (`<main>`) kimliği.
pub const MAIN_ID: &str = "icerik";

/// Kaydetme hatası kutusunun işareti (`ui::ErrorAlert`): sekme başlığı "Hata: " ile başlar.
pub const FORM_ERROR_ATTR: &str = "data-form-error";

/// Sekme başlığı: sayfa başlığı, firma adı, "Dirhem". Formda kaydetme hatası varsa "Hata: " ile
/// başlar. Sayfa başlığı yoksa (giriş ekranı, yüklenen sayfa) yalnız firma adı ve "Dirhem".
fn title_text(heading: Option<&str>, problem: bool, firm: Option<&str>) -> String {
    let base = match firm {
        Some(firm) => format!("{firm} · Dirhem"),
        None => "Dirhem".to_owned(),
    };
    match heading {
        Some(heading) if problem => format!("Hata: {heading} – {base}"),
        Some(heading) => format!("{heading} – {base}"),
        None => base,
    }
}

/// Boşlukları teke indirir; metin boşsa `None`.
fn tidy(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Açık sayfanın başlığı: içerikteki `<h1>`'in kendi metni. Başlığın içindeki rozetler (taslak,
/// iptal, ödendi) ayrı öğelerdir ve sayılmaz; başlıkta düz metin yoksa bütün metni alınır.
fn heading_text() -> Option<String> {
    let heading = document()
        .query_selector(&format!("#{MAIN_ID} h1"))
        .ok()
        .flatten()?;
    let mut own = String::new();
    let mut node = heading.first_child();
    while let Some(current) = node {
        if current.node_type() == web_sys::Node::TEXT_NODE
            && let Some(part) = current.text_content()
        {
            own.push_str(&part);
        }
        node = current.next_sibling();
    }
    tidy(&own).or_else(|| heading.text_content().as_deref().and_then(tidy))
}

/// Sekme başlığını açık sayfaya göre yeniler.
fn sync_title(session: Session) {
    let document = document();
    let problem = document
        .query_selector(&format!("#{MAIN_ID} [{FORM_ERROR_ATTR}]"))
        .ok()
        .flatten()
        .is_some();
    let firm = session
        .branding
        .try_with_untracked(|branding| branding.name.clone())
        .flatten();
    let title = title_text(heading_text().as_deref(), problem, firm.as_deref());
    if document.title() != title {
        document.set_title(&title);
    }
    note_recent(session);
}

thread_local! {
    /// Açık kayıt sayfasının yazılması bekleniyor (`note_recent`).
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

/// Kayıt sayfasının `<h1>`'i kaydı adıyla söylemiyorsa ("Masraf fişi", "Taslak fatura") "Son
/// açılanlar"da görünecek ad bu özelliktedir.
pub const RECORD_NAME_ATTR: &str = "data-kayit-adi";

/// Açık sayfa bir kayıt sayfasıysa adresi ve listede görünecek adı: `<h1>`'in
/// [`RECORD_NAME_ATTR`] özelliği, yoksa başlığın metni.
fn open_record() -> Option<(String, String)> {
    let path = window().location().pathname().ok()?;
    recent::kind_of(&path)?;
    let named = document()
        .query_selector(&format!("#{MAIN_ID} h1[{RECORD_NAME_ATTR}]"))
        .ok()
        .flatten()
        .and_then(|heading| heading.get_attribute(RECORD_NAME_ATTR))
        .as_deref()
        .and_then(tidy);
    Some((path, named.or_else(heading_text)?))
}

/// Açık kayıt sayfasını "Son açılanlar"a yazar (`recent.rs`). Sayfa değişirken adres yenidir,
/// başlık bir an eski sayfanındır; bu yüzden adres ve başlık kısa bir süre aynı kalınca yazılır.
/// Başlığı olmayan sayfa (yüklenemedi, bulunamadı) yazılmaz.
fn note_recent(session: Session) {
    if WATCHING.with(Cell::get) {
        return;
    }
    let Some(seen) = open_record() else {
        return;
    };
    WATCHING.with(|watching| watching.set(true));
    set_timeout(
        move || {
            WATCHING.with(|watching| watching.set(false));
            if open_record().as_ref() != Some(&seen) {
                return note_recent(session);
            }
            let username = session
                .user
                .try_with_untracked(|user| user.as_ref().map(|u| u.username.clone()))
                .flatten();
            if let Some(username) = username {
                recent::note(&username, &seen.0, &seen.1);
            }
        },
        Duration::from_millis(300),
    );
}

/// Ctrl+S (Mac'te ⌘S) açık formu kaydeder; çerçeve (`Shell`) bir kez kurar. Kaydedilecek form
/// yoksa tuş tarayıcıya kalır.
pub fn install_save_shortcut() {
    let handle = window_event_listener(ev::keydown, move |event| {
        let chord =
            (event.ctrl_key() || event.meta_key()) && !event.alt_key() && !event.shift_key();
        if chord && event.key().eq_ignore_ascii_case("s") && save_open_form() {
            event.prevent_default();
        }
    });
    on_cleanup(move || handle.remove());
}

/// Açık formu kaydeder; kaydedilecek bir şey bulduysa `true`. Sıra:
///
/// 1. İmlecin içinde durduğu form (açık bölümdeki küçük form da olabilir): Enter'ın yaptığı iş.
/// 2. Editörün "Taslağı kaydet" düğmesi (`data-kaydet`): belge editörlerinde kaydetme form
///    gönderimi değildir.
/// 3. İçerikteki tek form.
///
/// Onay penceresi açıkken çalışmaz: pencere bir soru soruyor.
fn save_open_form() -> bool {
    let document = document();
    let asking = document
        .query_selector("[role=alertdialog]")
        .ok()
        .flatten()
        .is_some();
    let Some(main) = document.get_element_by_id(MAIN_ID).filter(|_| !asking) else {
        return false;
    };
    let submit = |form: web_sys::Element| {
        form.dyn_into::<web_sys::HtmlFormElement>()
            .is_ok_and(|form| form.request_submit().is_ok())
    };
    let focused = document
        .active_element()
        .and_then(|active| active.closest("form").ok().flatten())
        .filter(|form| main.contains(Some(form)));
    if let Some(form) = focused {
        return submit(form);
    }
    let button = main
        .query_selector("[data-kaydet]:not(:disabled)")
        .ok()
        .flatten()
        .and_then(|button| button.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(button) = button {
        button.click();
        return true;
    }
    match main.query_selector_all("form") {
        Ok(forms) if forms.length() == 1 => forms
            .item(0)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
            .is_some_and(submit),
        _ => false,
    }
}

/// Sekme başlığını sayfayla eş tutar; `App` bir kez kurar. Sayfalar başlığı kendileri yazmaz:
/// başlık ekrandaki `<h1>`'den okunur. Kayıt sayfalarında `<h1>` veri gelince çıkar ya da değişir
/// (taslak kesinleşir); bu yüzden belge izlenir (`MutationObserver`).
pub fn install_title(session: Session) {
    Effect::new(move |_| {
        session.branding.track();
        sync_title(session);
    });
    let on_change = Closure::<dyn Fn()>::new(move || sync_title(session));
    if let Ok(observer) = web_sys::MutationObserver::new(on_change.as_ref().unchecked_ref())
        && let Some(body) = document().body()
    {
        let options = web_sys::MutationObserverInit::new();
        options.set_child_list(true);
        options.set_subtree(true);
        options.set_character_data(true);
        let _ = observer.observe_with_options(&body, &options);
    }
    // Uygulama boyunca yaşar.
    on_change.forget();
}

/// Odağı sayfa içeriğine (`<main>`) alır; ekran kaymaz.
pub fn focus_main() {
    let Some(main) = document()
        .get_element_by_id(MAIN_ID)
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    // `tabindex` yalnız odak süresince durur (`release_main` kaldırır): kalıcı olsaydı içerikte
    // boş bir yere her basış odağı `<main>`'e alırdı.
    let _ = main.set_attribute("tabindex", "-1");
    let options = web_sys::FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = main.focus_with_options(&options);
}

/// `<main>` odağı bırakınca çağrılır (`on:blur`): `focus_main`'in koyduğu `tabindex` kalkar.
pub fn release_main() {
    if let Some(main) = document().get_element_by_id(MAIN_ID) {
        let _ = main.remove_attribute("tabindex");
    }
}

/// Sayfa değişince odağı içeriğe alır; çerçeve (`Shell`) bir kez kurar. Odak zaten içerikteyse
/// (sayfa ilk alanını kendi odaklamış ya da adres sayfanın içinden değişmiş) dokunmaz. Sorgu
/// (`?sekme=`) değişince sayfa aynıdır; odak yerinde kalır.
pub fn focus_main_on_navigation() {
    let location = leptos_router::hooks::use_location();
    Effect::new(move |previous: Option<String>| {
        let path = location.pathname.get();
        if previous.is_some_and(|old| old != path) {
            // Çizim bittikten sonra: eski sayfa kalkmış, yenisi yerini almış olsun.
            request_animation_frame(move || {
                let inside = document().active_element().is_some_and(|active| {
                    active
                        .closest(&format!("#{MAIN_ID}"))
                        .ok()
                        .flatten()
                        .is_some()
                });
                if !inside {
                    focus_main();
                }
            });
        }
        path
    });
}

/// "Ana içeriğe geç": çerçevenin ilk bağlantısı. Yalnız klavye odağı gelince görünür; basınca
/// odak menüyü ve üst çubuğu atlayıp içeriğe geçer.
#[component]
pub fn SkipLink() -> impl IntoView {
    view! {
        // `rel="external"`: yönlendirici bu bağlantıyı sayfa değişimi saymaz.
        <a
            href=format!("#{MAIN_ID}")
            rel="external"
            class="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:z-[70] focus:rounded-lg focus:bg-white focus:px-4 focus:py-2 focus:text-sm focus:font-medium focus:text-sky-800 focus:shadow-lg print:hidden"
            on:click=move |event| {
                event.prevent_default();
                focus_main();
            }
        >
            "Ana içeriğe geç"
        </a>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_names_the_page_first() {
        assert_eq!(
            title_text(Some("Cariler"), false, Some("Örnek Medikal")),
            "Cariler – Örnek Medikal · Dirhem"
        );
        assert_eq!(title_text(Some("Cariler"), false, None), "Cariler – Dirhem");
    }

    #[test]
    fn title_without_a_heading_is_the_firm() {
        assert_eq!(
            title_text(None, false, Some("Örnek Medikal")),
            "Örnek Medikal · Dirhem"
        );
        assert_eq!(title_text(None, true, None), "Dirhem");
    }

    #[test]
    fn title_says_when_the_form_has_a_problem() {
        assert_eq!(
            title_text(Some("Yeni cari"), true, Some("Örnek Medikal")),
            "Hata: Yeni cari – Örnek Medikal · Dirhem"
        );
    }

    #[test]
    fn tidy_collapses_white_space() {
        assert_eq!(
            tidy("  Taslak \n fatura "),
            Some("Taslak fatura".to_owned())
        );
        assert_eq!(tidy(" \n "), None);
    }
}
