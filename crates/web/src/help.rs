//! Sayfa içi yardım: üst çubuktaki "Yardım" düğmesi ve sağdan kayarak açılan yardım paneli.
//!
//! Her sayfanın ne işe yaradığı ve nasıl kullanıldığı o sayfadan okunabilmelidir. Metinler
//! `help_text.rs`'te, adrese göre seçilir (`topic_for`); yeni bir sayfa eklenince oraya da
//! bir konu eklenir (testler menüdeki her adresin kendi konusu olduğunu dener).
//!
//! Panel pencere (modal) değildir: geniş ekranda sayfanın yanında durur, dar ekranda sayfanın
//! üstüne gelir; arkası kararmaz. Başka bir sayfaya geçince kapanır. Yazdırırken görünmez.

use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_location;

use crate::help_text;

/// Bir sayfanın yardım metni.
#[derive(Debug, PartialEq)]
pub struct Topic {
    /// Kutunun başlığı: sayfanın adı.
    pub title: &'static str,
    /// Sayfa ne işe yarar (bir iki cümle).
    pub about: &'static str,
    /// Nasıl kullanılır: sırayla adımlar.
    pub steps: &'static [&'static str],
    /// Ekrandaki düğmeler, sekmeler ve durumlar: (ad, anlamı).
    pub terms: &'static [(&'static str, &'static str)],
    /// Bilmeniz gerekenler: kurallar ve dikkat edilecekler.
    pub notes: &'static [&'static str],
    /// İlgili sayfalar: (ad, adres).
    pub related: &'static [(&'static str, &'static str)],
}

/// Adresin yardım konusu. Tanınmayan adreste genel konu (`help_text::GENERAL`) döner.
pub fn topic_for(path: &str) -> &'static Topic {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    help_text::lookup(&segments).unwrap_or(&help_text::GENERAL)
}

const HEADING: &str = "text-sm font-semibold text-slate-900";

/// "Yardım" düğmesinin kimliği: panel kapanınca odak ona döner.
const BUTTON_ID: &str = "yardim-dugmesi";

/// Madde imli liste.
fn bullets(items: &'static [&'static str]) -> impl IntoView {
    view! {
        <ul class="mt-1.5 list-disc space-y-1.5 pl-5 text-slate-700 marker:text-slate-400">
            {items.iter().map(|item| view! { <li>{*item}</li> }).collect_view()}
        </ul>
    }
}

/// Üst çubuktaki "Yardım" düğmesi: paneli açar ve kapatır.
#[component]
pub fn HelpButton(open: RwSignal<bool>) -> impl IntoView {
    view! {
        <button
            type="button"
            id=BUTTON_ID
            aria-expanded=move || open.get().to_string()
            aria-controls="yardim"
            title="Bu sayfa nasıl kullanılır?"
            class="flex shrink-0 items-center gap-1.5 rounded-lg border px-3 py-1.5 text-sm font-medium"
            class=("border-sky-300", move || open.get())
            class=("bg-sky-50", move || open.get())
            class=("text-sky-800", move || open.get())
            class=("border-slate-300", move || !open.get())
            class=("hover:bg-slate-50", move || !open.get())
            on:click=move |_| open.update(|open| *open = !*open)
        >
            <svg
                viewBox="0 0 20 20"
                class="h-5 w-5 shrink-0"
                fill="none"
                stroke="currentColor"
                stroke-width="1.5"
                stroke-linecap="round"
                stroke-linejoin="round"
                aria-hidden="true"
            >
                <circle cx="10" cy="10" r="7.5" />
                <path d="M7.8 7.8a2.3 2.3 0 1 1 3.4 2c-.8.5-1.2 1-1.2 1.9" />
                <path d="M10 14.2v.1" />
            </svg>
            "Yardım"
        </button>
    }
}

/// Yardımı kapatır ve odağı "Yardım" düğmesine geri verir (klavyeyle gezen yerini kaybetmesin).
fn close(open: RwSignal<bool>) {
    open.set(false);
    if let Some(button) = document()
        .get_element_by_id(BUTTON_ID)
        .and_then(|e| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlElement>(e).ok())
    {
        let _ = button.focus();
    }
}

/// Sağdan kayarak açılan yardım paneli. Açıkken adresin konusunu gösterir.
///
/// Geniş ekranda (`xl`) sayfa sola daralır, panel yanında durur: yardım okunurken sayfa
/// kullanılır, hiçbir yeri örtülmez (daralmayı `shell.rs` yapar). Daha dar ekranda panel
/// sayfanın üstüne gelir; telefonda ekranın tamamını kaplar. Pencere (modal) değildir:
/// arkası kararmaz, odak içine kilitlenmez; "Yardımı kapat", Esc ya da yeniden "Yardım" kapatır.
#[component]
pub fn HelpPanel(open: RwSignal<bool>) -> impl IntoView {
    let location = use_location();
    let topic = Memo::new(move |_| location.pathname.with(|path| topic_for(path)));
    // Başka bir sayfaya (konuya) geçince panel kapanır; aynı konunun içinde (taslak
    // kaydedilince `/satis/yeni` → `/satis/{id}`) açık kalır.
    Effect::new(move |previous: Option<&'static Topic>| {
        let current = topic.get();
        if previous.is_some_and(|previous| !std::ptr::eq(previous, current)) {
            open.set(false);
        }
        current
    });
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        if event.key() == "Escape" && open.get_untracked() {
            close(open);
        }
    });
    on_cleanup(move || escape.remove());
    // Açılınca odak panele geçer: klavyeyle gezen ve ekran okuyucu yardımın başından başlar.
    let close_ref = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        if let Some(button) = close_ref.get() {
            let _ = button.focus();
        }
    });

    view! {
        <Show when=move || open.get()>
            {move || {
                let topic = topic.get();
                view! {
                    <aside
                        id="yardim"
                        aria-labelledby="yardim-baslik"
                        class="fixed inset-y-0 right-0 z-50 flex w-full flex-col border-l border-slate-200 bg-white shadow-2xl motion-safe:animate-yardim-gir sm:w-96 xl:shadow-none print:hidden"
                    >
                        <div class="flex items-start justify-between gap-3 border-b border-slate-200 px-4 py-3">
                            <h2 id="yardim-baslik" class="min-w-0 text-base font-semibold leading-snug">
                                <span class="mr-2 rounded bg-sky-50 px-1.5 py-0.5 align-middle text-xs font-medium text-sky-800">
                                    "Yardım"
                                </span>
                                {topic.title}
                            </h2>
                            <button
                                type="button"
                                node_ref=close_ref
                                aria-label="Yardımı kapat"
                                title="Yardımı kapat (Esc)"
                                class="-mr-2 -mt-1 shrink-0 rounded-lg p-2 text-slate-500 hover:bg-slate-100 hover:text-slate-800"
                                on:click=move |_| close(open)
                            >
                                <svg
                                    viewBox="0 0 20 20"
                                    class="h-5 w-5"
                                    fill="none"
                                    stroke="currentColor"
                                    stroke-width="2"
                                    stroke-linecap="round"
                                    aria-hidden="true"
                                >
                                    <path d="M5 5l10 10M15 5L5 15" />
                                </svg>
                            </button>
                        </div>
                        // Uzun yardım panelin içinde kayar; başlık ve kapatma düğmesi yerinde kalır.
                        <div class="flex-1 space-y-4 overflow-y-auto overscroll-contain px-4 py-4 text-sm">
                            <p class="text-slate-700">{topic.about}</p>
                            <div>
                                <h3 class=HEADING>"Nasıl kullanılır"</h3>
                                <ol class="mt-1.5 list-decimal space-y-1.5 pl-5 text-slate-700 marker:text-slate-400">
                                    {topic.steps.iter().map(|step| view! { <li>{*step}</li> }).collect_view()}
                                </ol>
                            </div>
                            {(!topic.terms.is_empty())
                                .then(|| {
                                    view! {
                                        <div>
                                            <h3 class=HEADING>"Ekranda gördükleriniz"</h3>
                                            <dl class="mt-1.5 space-y-1.5 text-slate-700">
                                                {topic
                                                    .terms
                                                    .iter()
                                                    .map(|(name, meaning)| {
                                                        view! {
                                                            <div>
                                                                <dt class="inline font-medium text-slate-900">{*name}</dt>
                                                                <dd class="inline">": " {*meaning}</dd>
                                                            </div>
                                                        }
                                                    })
                                                    .collect_view()}
                                            </dl>
                                        </div>
                                    }
                                })}
                            {(!topic.notes.is_empty())
                                .then(|| {
                                    view! {
                                        <div>
                                            <h3 class=HEADING>"Bilmeniz gerekenler"</h3>
                                            {bullets(topic.notes)}
                                        </div>
                                    }
                                })}
                            // Genel konunun kendi sayfasında (bulunamayan adres) ikinci kez gösterilmez.
                            {(!std::ptr::eq(topic, &help_text::GENERAL))
                                .then(|| {
                                    view! {
                                        <details class="border-t border-slate-100 pt-3">
                                            <summary class="cursor-pointer font-medium text-slate-700 hover:text-sky-800">
                                                "Her sayfada geçerli olanlar"
                                            </summary>
                                            {bullets(help_text::GENERAL.notes)}
                                        </details>
                                    }
                                })}
                            <div class="border-t border-slate-100 pt-3">
                                <h3 class=HEADING>"İlgili sayfalar"</h3>
                                <p class="mt-1.5 flex flex-wrap gap-x-4 gap-y-1">
                                    {topic
                                        .related
                                        .iter()
                                        .map(|(label, href)| {
                                            view! {
                                                <A href=*href attr:class="font-medium text-sky-800 hover:underline">
                                                    {*label}
                                                </A>
                                            }
                                        })
                                        .collect_view()}
                                </p>
                            </div>
                        </div>
                    </aside>
                }
            }}
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uygulamadaki her sayfa türünden bir örnek adres (`app.rs`'teki rotalar).
    const SAMPLE_PATHS: &[&str] = &[
        "/",
        "/teklifler",
        "/teklifler/yeni",
        "/teklifler/0190",
        "/satis",
        "/satis/yeni",
        "/satis/0190",
        "/hazirlik/0190",
        "/teslimat",
        "/raporlar",
        "/raporlar/turnover",
        "/eski-faturalar",
        "/eski-faturalar/0190",
        "/alis",
        "/alis/yeni",
        "/alis/0190",
        "/ithalat",
        "/ithalat/yeni",
        "/ithalat/0190",
        "/tahsilat",
        "/tahsilat/yeni",
        "/tahsilat/0190",
        "/odemeler",
        "/odemeler/yeni",
        "/odemeler/0190",
        "/odeme/0190",
        "/cekler",
        "/vade",
        "/hatirlatmalar",
        "/hesap-hareketleri/0190",
        "/giderler",
        "/giderler/yeni",
        "/giderler/0190",
        "/demirbaslar",
        "/demirbaslar/yeni",
        "/demirbaslar/0190",
        "/krediler",
        "/krediler/yeni",
        "/krediler/0190",
        "/uretim",
        "/uretim/yeni",
        "/uretim/0190",
        "/haftalik-ozet",
        "/personel",
        "/personel/yeni",
        "/personel/0190",
        "/urunler",
        "/urunler/yeni",
        "/urunler/0190",
        "/urunler/0190/duzenle",
        "/cariler",
        "/cariler/yeni",
        "/cariler/0190",
        "/cariler/0190/duzenle",
        "/kasa-banka",
        "/kasa-banka/yeni",
        "/kasa-banka/0190",
        "/kasa-banka/0190/duzenle",
        "/stok",
        "/stok/giris",
        "/sayim",
        "/sayim/0190",
        "/stok-cikis",
        "/stok-cikis/yeni",
        "/bekleyen",
        "/kurlar",
        "/ayarlar",
        "/e-fatura",
        "/gelen-faturalar",
        "/gelen-faturalar/0190",
        "/kurulum",
        "/gecmis",
        "/kullanicilar",
        "/kullanicilar/yeni",
        "/kullanicilar/0190",
        "/roller",
        "/kdv",
        "/matbu",
        "/musavir-paketi",
        "/donem-sonu",
        "/aktarim",
        "/eski-program",
        "/acilis",
        "/acilis-kalemi/0190",
        "/guncelleme",
        "/yedek",
        "/hata-kayitlari",
        "/baski-denemesi",
    ];

    fn is_general(topic: &Topic) -> bool {
        std::ptr::eq(topic, &help_text::GENERAL)
    }

    #[test]
    fn every_page_has_its_own_topic() {
        for path in SAMPLE_PATHS
            .iter()
            .copied()
            .chain(crate::shell::menu_hrefs())
        {
            assert!(
                !is_general(topic_for(path)),
                "{path} için yardım konusu yok"
            );
        }
    }

    #[test]
    fn unknown_address_gets_the_general_topic() {
        assert!(is_general(topic_for("/boyle-bir-sayfa-yok")));
        assert!(is_general(topic_for("/satis/0190/fazladan")));
    }

    #[test]
    fn topics_are_complete() {
        let mut seen: Vec<&'static Topic> = Vec::new();
        for path in SAMPLE_PATHS {
            let topic = topic_for(path);
            if seen.iter().any(|t| std::ptr::eq(*t, topic)) {
                continue;
            }
            seen.push(topic);
            assert!(!topic.title.is_empty(), "{path}: başlık boş");
            assert!(topic.about.ends_with('.'), "{path}: açıklama cümle değil");
            assert!(topic.steps.len() >= 2, "{path}: en az iki adım olmalı");
            assert!(!topic.related.is_empty(), "{path}: ilgili sayfa yok");
            for text in topic.steps.iter().chain(topic.notes) {
                assert!(
                    text.ends_with('.'),
                    "{path}: cümle nokta ile bitmeli: {text}"
                );
            }
            for (name, meaning) in topic.terms {
                assert!(!name.is_empty() && meaning.ends_with('.'), "{path}: {name}");
            }
        }
        assert!(
            seen.len() >= 45,
            "konu sayısı beklenenden az: {}",
            seen.len()
        );
    }

    /// Bütün konular bir kez: örnek adresler, menü ve genel konu.
    fn all_topics() -> Vec<&'static Topic> {
        let mut seen: Vec<&'static Topic> = vec![&help_text::GENERAL];
        for path in SAMPLE_PATHS
            .iter()
            .copied()
            .chain(crate::shell::menu_hrefs())
        {
            let topic = topic_for(path);
            if !seen.iter().any(|t| std::ptr::eq(*t, topic)) {
                seen.push(topic);
            }
        }
        seen
    }

    /// Tırnak içindeki ekran adı ("Kaydet", "Faturayı kes…") tek kelime sayılır ve
    /// denetlenmez: ekranda nasıl yazıyorsa öyle geçer.
    fn outside_quotes(text: &str) -> String {
        let mut out = String::new();
        let mut quoted = false;
        for c in text.chars() {
            if c == '"' {
                if !quoted {
                    out.push('Q');
                }
                quoted = !quoted;
            } else if !quoted {
                out.push(c);
            }
        }
        out
    }

    fn sentences(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut current = String::new();
        let mut previous = ' ';
        for c in text.trim().chars() {
            if c.is_whitespace() && matches!(previous, '.' | '!' | '?') {
                out.push(std::mem::take(&mut current));
            } else {
                current.push(c);
            }
            previous = c;
        }
        if !current.trim().is_empty() {
            out.push(current);
        }
        out
    }

    fn words(sentence: &str) -> Vec<&str> {
        sentence
            .split_whitespace()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .collect()
    }

    /// Bir maddenin sorunları. `step`: talimat adımı (en çok 20 kelime, ilk cümle emirle biter).
    fn writing_problems(text: &str, step: bool) -> Vec<String> {
        let plain = outside_quotes(text);
        let mut problems = Vec::new();
        for (mark, rule) in [
            (";", "noktalı virgül"),
            ("(", "parantez"),
            (")", "parantez"),
            ("…", "üç nokta"),
            ("...", "üç nokta"),
            ("vb.", "kısaltma"),
            ("vs.", "kısaltma"),
        ] {
            if plain.contains(mark) && !problems.iter().any(|p| p == rule) {
                problems.push(rule.to_owned());
            }
        }
        let all = sentences(&plain);
        if all.len() > 6 {
            problems.push(format!("{} cümle (en çok 6)", all.len()));
        }
        let limit = if step { 20 } else { 25 };
        for sentence in &all {
            let count = words(sentence).len();
            if count > limit {
                problems.push(format!("{count} kelime (en çok {limit}): {sentence}"));
            }
        }
        if step {
            let last = all
                .first()
                .and_then(|s| words(s).last().copied())
                .unwrap_or_default()
                .trim_end_matches(['.', ',', ':', '!', '?'])
                .to_lowercase();
            if !["ın", "in", "un", "ün"]
                .iter()
                .any(|end| last.ends_with(end))
            {
                problems.push(format!("ilk cümle talimat değil (son kelime \"{last}\")"));
            }
        }
        problems
    }

    /// ASD-STE100'ün Türkçeye uyarlanan, ölçülebilen kuralları (ayrıntısı `help_text.rs`
    /// başında): talimat cümlesi en çok 20, açıklama cümlesi en çok 25 kelime; bir maddede en çok
    /// altı cümle; noktalı virgül, parantez, üç nokta ve kısaltma yok; her adım bir talimatla
    /// başlar.
    #[test]
    fn topics_follow_the_writing_rules() {
        let mut problems = Vec::new();
        for topic in all_topics() {
            let mut check = |part: &str, text: &str, step: bool| {
                for problem in writing_problems(text, step) {
                    problems.push(format!("{} / {part}: {problem}", topic.title));
                }
            };
            check("açıklama", topic.about, false);
            for text in topic.steps {
                check("adım", text, true);
            }
            for (name, meaning) in topic.terms {
                check(name, meaning, false);
            }
            for text in topic.notes {
                check("not", text, false);
            }
            // Uyarılar notların başındadır.
            let warnings = topic.notes.iter().take_while(|n| n.starts_with("Dikkat:"));
            let rest = &topic.notes[warnings.count()..];
            if rest.iter().any(|n| n.contains("Dikkat:")) {
                problems.push(format!("{}: \"Dikkat:\" notları başta olmalı", topic.title));
            }
        }
        assert!(
            problems.is_empty(),
            "{} yazım sorunu:\n{}",
            problems.len(),
            problems.join("\n")
        );
    }

    #[test]
    fn the_writing_rules_catch_what_they_should() {
        assert!(writing_problems("\"Kaydet\"e basın. Kart kaydedilir.", true).is_empty());
        assert!(writing_problems("\"Faturayı kes…\" düğmesine basın.", true).is_empty());
        assert!(!writing_problems("Kart kaydedilir.", true).is_empty());
        assert!(!writing_problems("Yazın; sonra basın.", true).is_empty());
        assert!(!writing_problems("Tutarı (KDV dahil) yazın.", true).is_empty());
        let long = format!("{} yazın.", "kelime ".repeat(20));
        assert!(!writing_problems(&long, true).is_empty());
        assert!(writing_problems(&long, false).is_empty());
    }

    /// "İlgili sayfalar" var olan sayfalara gider ve sayfanın kendisini göstermez.
    #[test]
    fn related_links_lead_to_real_pages() {
        for path in SAMPLE_PATHS {
            let topic = topic_for(path);
            for (label, href) in topic.related {
                let target = topic_for(href.split('?').next().unwrap_or(href));
                assert!(!is_general(target), "{path}: {label} → {href} bilinmiyor");
                assert!(
                    !std::ptr::eq(target, topic),
                    "{path}: {label} kendine bağlanıyor"
                );
            }
        }
    }
}
