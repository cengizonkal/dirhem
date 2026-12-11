//! Ortak arayüz parçaları: bildirim (toast), sayfa içi bölüm ve onay, form alanı, liste kartı,
//! boş durum ve hata kutuları, kaydedilmemiş değişiklik koruması.
//!
//! Kayıtlar kendi sayfasında açılır (`/x/yeni`, `/x/{id}`), küçük formlar sayfanın içinde,
//! ilgili düğmenin yanında açılır (`Panel`). Pencere (modal) yalnızca evet/hayır onayı içindir
//! (`Confirm`, `ConfirmButton`).
//!
//! Kurallar `docs/arayuz-standardi.md` belgesindedir (WCAG 2.2 AA, GOV.UK ve MoJ tasarım
//! sistemleri); her kuralın buradaki karşılığı ve bilerek ayrılınan yerler orada yazar.

use std::time::Duration;

use dirhem_api_types::{FieldError, Permission, ProblemCode};
use dirhem_domain::{Currency, format};
use js_sys::{Function, Reflect};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use rust_decimal::Decimal;

use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::api::{self, ApiError};
use crate::app::Session;
use crate::problems::{self, Extras};

/// Metin kutularının ortak görünümü. Odakta çerçeve kalınlaşır ve koyulaşır (kenar + halka, 3 px):
/// öteki öğelerin odak çerçevesiyle (`input.css`, `:focus-visible`) aynı renk ve kalınlık.
pub const INPUT: &str = "block w-full rounded-lg border border-slate-300 bg-white px-3 py-2 text-base outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-600 aria-[invalid=true]:border-red-500 disabled:bg-slate-50 disabled:text-slate-400 sm:text-sm";

/// Sabit genişlikli alan (`sized_input("w-40")`): `INPUT`'taki `w-full`, derlenen CSS'te `w-40`
/// gibi sınıflardan sonra geldiği için onları ezer; burada çıkarılır.
pub fn sized_input(classes: &str) -> String {
    format!("{} {classes}", INPUT.replacen(" w-full", "", 1))
}

/// Birincil düğme.
pub const PRIMARY_BUTTON: &str = "rounded-lg bg-sky-700 px-4 py-2 text-sm font-medium text-white hover:bg-sky-800 disabled:opacity-60";

/// İkincil düğme.
pub const SECONDARY_BUTTON: &str = "rounded-lg border border-slate-300 bg-white px-4 py-2 text-sm font-medium hover:bg-slate-50 disabled:opacity-60";

/// Silen ya da geri alınamayan işlemin onay düğmesi.
pub const DANGER_BUTTON: &str = "rounded-lg bg-red-700 px-4 py-2 text-sm font-medium text-white hover:bg-red-800 disabled:opacity-60";

/// Editörün altındaki işlem düğmeleri ("Taslağı kaydet", "Kesinleştir…"): telefonda ekranın
/// altına yapışır, uzun formda düğmelere ulaşmak için sona kaydırmak gerekmez; geniş ekranda
/// formun sonunda durur. Telefonda tek satıra sığsın diye düğmeler burada biraz daralır; üçten
/// çok düğme varsa az kullanılanlar (ön izleme gibi) çubuğun üstüne, ayrı satıra konur.
pub const ACTION_BAR: &str = "sticky bottom-0 z-20 -mx-4 mt-6 flex flex-wrap items-center justify-end gap-2 border-t border-slate-200 bg-white/95 px-4 py-3 backdrop-blur sm:static sm:mx-0 sm:gap-3 sm:bg-transparent sm:px-0 sm:pb-0 sm:backdrop-blur-none [&>button]:px-3 sm:[&>button]:px-4";

/// Kart listesi (belgeler: fatura, tahsilat, çek…): alt alta kartlar. Kart `LIST_CARD`,
/// kartı açan bağlantı `CARD_LINK` (bağlantı kartın tamamına yayılır).
pub const CARD_LIST: &str = "mt-4 space-y-2";
/// Listedeki kart: solda ad ve ayrıntılar, sağda tutar ya da işlem düğmeleri.
pub const LIST_CARD: &str = "relative flex flex-wrap items-start gap-x-4 gap-y-1 rounded-xl bg-white px-4 py-3 shadow-sm hover:ring-1 hover:ring-slate-200";
/// Kartı açan bağlantı: kartın tamamı tıklanır. Kartın içindeki öteki bağlantı ve düğmeler
/// `relative z-10` ile bunun üstüne çıkarılır.
pub const CARD_LINK: &str = "font-medium text-slate-900 hover:text-sky-800 after:absolute after:inset-0 after:rounded-xl focus-visible:outline-none focus-visible:after:ring-2 focus-visible:after:ring-sky-600";
/// Listenin yerinde duran bilgi kutusu ("Yükleniyor…").
pub const NOTE_BOX: &str =
    "mt-4 rounded-xl bg-white px-4 py-6 text-center text-slate-500 shadow-sm";

/// Kısa süreli bildirim ("Ürün kaydedildi"). Bağlam olarak paylaşılır; çerçeve gösterir.
#[derive(Clone, Copy)]
pub struct Toasts {
    current: RwSignal<Option<(u32, String)>>,
    counter: StoredValue<u32>,
}

impl Toasts {
    pub fn new() -> Self {
        Self {
            current: RwSignal::new(None),
            counter: StoredValue::new(0),
        }
    }

    /// Bildirimi gösterir; birkaç saniye sonra kendiliğinden kaybolur. Uzun metin daha uzun
    /// durur (`toast_duration`). Bildirim yalnız biten işi söyler; hata bildirimle verilmez.
    pub fn show(self, text: impl Into<String>) {
        let id = self.counter.get_value().wrapping_add(1);
        self.counter.set_value(id);
        let text = text.into();
        let duration = toast_duration(&text);
        self.current.set(Some((id, text)));
        set_timeout(
            move || {
                // Arada yeni bildirim geldiyse onu silme.
                if self.current.with_untracked(|c| c.as_ref().map(|(i, _)| *i)) == Some(id) {
                    self.current.set(None);
                }
            },
            duration,
        );
    }
}

/// Bildirimin ekranda kalma süresi: en az 4 sn; 40 harften sonraki her harf 70 ms ekler, en çok
/// 9 sn. Ölçü okuma hızıdır: uzun cümle 4 saniyede okunmaz.
fn toast_duration(text: &str) -> Duration {
    let extra = text.chars().count().saturating_sub(40);
    let millis = 4000 + 70 * u64::try_from(extra).unwrap_or(u64::MAX).min(100);
    Duration::from_millis(millis.min(9000))
}

/// Bildirimin ekrandaki yeri: altta ortada.
#[component]
pub fn ToastView() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    view! {
        <div
            aria-live="polite"
            class="pointer-events-none fixed inset-x-0 bottom-4 z-[60] flex justify-center px-4"
        >
            {move || {
                toasts
                    .current
                    .get()
                    .map(|(_, text)| {
                        view! {
                            <div
                                role="status"
                                class="pointer-events-auto rounded-lg bg-slate-900 px-4 py-2.5 text-sm text-white shadow-lg"
                            >
                                {text}
                            </div>
                        }
                    })
            }}
        </div>
    }
}

/// Bölümü görünür yere kaydırır ve ilk alanını (yoksa kendisini) odaklar.
fn reveal(element: &web_sys::HtmlElement) {
    let options = web_sys::ScrollIntoViewOptions::new();
    options.set_block(web_sys::ScrollLogicalPosition::Nearest);
    element.scroll_into_view_with_scroll_into_view_options(&options);
    let first = element
        .query_selector(
            "input:not([type=hidden]):not([disabled]), select:not([disabled]), textarea:not([disabled])",
        )
        .ok()
        .flatten()
        .and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok());
    let focus = web_sys::FocusOptions::new();
    focus.set_prevent_scroll(true);
    let _ = first.as_ref().unwrap_or(element).focus_with_options(&focus);
}

/// Sayfanın içinde açılan bölüm: küçük form ya da ayrıntı. Pencere (modal) değildir: sayfanın
/// akışında, yazıldığı yerde durur (ilgili düğmenin ya da satırın hemen altına koyun) ve
/// sayfanın geri kalanı kullanılmaya devam eder. Açılınca görünür yere kaydırılır ve ilk alanı
/// odaklanır; içindeyken Esc ya da "Kapat" kapatır.
#[component]
pub fn Panel(
    #[prop(into)] title: Signal<String>,
    on_close: Callback<()>,
    children: Children,
) -> impl IntoView {
    let section = NodeRef::<html::Section>::new();
    Effect::new(move |_| {
        if let Some(element) = section.get() {
            // Çizim bittikten sonra: bölüm sayfadaki yerini almış olsun.
            request_animation_frame(move || reveal(&element));
        }
    });
    view! {
        <section
            node_ref=section
            role="region"
            aria-label=move || title.get()
            tabindex="-1"
            class="my-4 scroll-mb-24 scroll-mt-2 rounded-xl border border-sky-200 bg-white text-left shadow-sm outline-none"
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    event.stop_propagation();
                    on_close.run(());
                }
            }
        >
            <div class="flex items-center justify-between border-b border-slate-200 px-5 py-3">
                <h2 class="text-lg font-semibold">{move || title.get()}</h2>
                <button
                    type="button"
                    aria-label="Kapat"
                    title="Kapat (Esc)"
                    class="-mr-2 rounded-lg p-2 text-slate-500 hover:bg-slate-100 hover:text-slate-800"
                    on:click=move |_| on_close.run(())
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
            {children()}
        </section>
    }
}

/// Onay penceresi: silen ya da geri alınamayan bir işlemden önce sorar. Görünür olduğu sürece
/// açıktır; sayfanın geri kalanı o arada kullanılamaz. Soru ne olacağını ve geri alınıp
/// alınamayacağını söyler; onay düğmesi işin adını taşır ("Dosyayı kapat", "Sil"), "Evet" /
/// "Tamam" yazmaz. Çoğu yerde `ConfirmButton` yeter.
///
/// Pencere onayda da vazgeçişte de (Esc, "Vazgeç", pencerenin dışına tıklama) hemen kapanır:
/// iş yürürken çıkan hata sayfada görünsün. Bu yüzden `on_confirm` da `on_cancel` gibi soruyu
/// bitirmeli (bileşeni sayfadan kaldırmalı); yoksa düğmeye yeniden basınca pencere açılmaz.
#[component]
pub fn Confirm(
    #[prop(into)] question: Signal<String>,
    confirm: &'static str,
    /// Vazgeçme düğmesinin metni.
    #[prop(default = "Vazgeç")]
    cancel: &'static str,
    /// Pencerenin erişilebilir adı.
    #[prop(default = "Onay")]
    label: &'static str,
    #[prop(optional)] danger: bool,
    #[prop(optional, into)] busy: Signal<bool>,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let confirm_class = if danger {
        DANGER_BUTTON
    } else {
        PRIMARY_BUTTON
    };
    let dialog = NodeRef::<html::Dialog>::new();
    // Pencere hangi düğmeyle kapandı; Esc ve dışarı tıklama vazgeçmektir.
    let accepted = StoredValue::new(false);
    Effect::new(move |_| {
        if let Some(element) = dialog.get()
            && !element.open()
        {
            // Odak ilk düğmeye ("Vazgeç") gelir: yanlışlıkla Enter'a basmak bir şey silmez.
            let _ = element.show_modal();
        }
    });
    // Önce pencere kapanır (odak, pencereyi açan düğmeye döner), sonra `close` olayı karar verir.
    let close = move |accept: bool| {
        accepted.set_value(accept);
        if let Some(element) = dialog.get_untracked() {
            element.close();
        }
    };
    view! {
        <dialog
            node_ref=dialog
            role="alertdialog"
            aria-label=label
            class="m-auto w-[calc(100%-2rem)] max-w-md rounded-xl bg-white text-left text-slate-900 shadow-xl backdrop:bg-slate-900/40"
            on:close=move |_| match accepted.try_get_value() {
                Some(true) => on_confirm.run(()),
                Some(false) => on_cancel.run(()),
                // Bileşen sayfadan kalkmış: soran taraf zaten vazgeçmiş.
                None => {}
            }
            // Pencere belgede onu açan düğmenin içinde durur: tuşlar ve tıklamalar oradaki
            // bölümlere (Esc'yle kapanan `Panel`, tıklanınca açılan kart) geçmesin.
            on:keydown=move |event| event.stop_propagation()
            on:click=move |event| {
                event.stop_propagation();
                // İçerik kutusunun dışı yalnızca pencerenin arka planıdır.
                if event.target() == event.current_target() {
                    close(false);
                }
            }
        >
            <div class="p-5">
                // Satır sonu ("\n") korunur: uzun onay (ör. hesap hesap tutarlar) satır satır okunur.
                <p class="whitespace-pre-line text-base leading-relaxed sm:text-sm">{move || question.get()}</p>
                <div class="mt-5 flex flex-wrap justify-end gap-3">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| close(false)>
                        {cancel}
                    </button>
                    <button
                        type="button"
                        class=confirm_class
                        disabled=move || busy.get()
                        on:click=move |_| close(true)
                    >
                        {confirm}
                    </button>
                </div>
            </div>
        </dialog>
    }
}

/// Onay isteyen düğme: basınca soru ile "Vazgeç" ve onay düğmesi bir pencerede çıkar.
#[component]
pub fn ConfirmButton(
    /// Düğmenin metni.
    label: &'static str,
    /// Onay sorusu: ne olacağını ve geri alınıp alınamayacağını söyler.
    #[prop(into)]
    question: Signal<String>,
    /// Onay düğmesinin metni; verilmezse `label`.
    #[prop(optional)]
    confirm: Option<&'static str>,
    /// Düğmenin sınıfı; verilmezse ikincil düğme.
    #[prop(optional)]
    class: Option<&'static str>,
    #[prop(optional)] danger: bool,
    #[prop(optional, into)] disabled: Signal<bool>,
    on_confirm: Callback<()>,
) -> impl IntoView {
    let asking = RwSignal::new(false);
    view! {
        <button
            type="button"
            class=class.unwrap_or(SECONDARY_BUTTON)
            disabled=move || disabled.get()
            on:click=move |_| asking.set(true)
        >
            {label}
        </button>
        <Show when=move || asking.get()>
            <Confirm
                question
                confirm=confirm.unwrap_or(label)
                danger
                on_confirm=Callback::new(move |()| {
                    asking.set(false);
                    on_confirm.run(());
                })
                on_cancel=Callback::new(move |()| asking.set(false))
            />
        </Show>
    }
}

/// Etiketli form alanı. Altında önce hata (varsa), sonra ipucu yazar: hata çıkınca ipucu
/// kaybolmaz. Hata metni ekran okuyucuya "Hata: " ile başlar; kırmızı renk tek işaret değildir.
/// Hata ve ipucu etiketin içindedir: ekran okuyucu alanın adıyla birlikte okur.
#[component]
pub fn Field(
    label: &'static str,
    #[prop(into)] error: Signal<Option<String>>,
    #[prop(default = None, into)] hint: Option<&'static str>,
    #[prop(optional, into)] class: String,
    children: Children,
) -> impl IntoView {
    view! {
        <label class=format!("block space-y-1 {class}")>
            <span class="text-sm font-medium text-slate-700">{label}</span>
            {children()}
            {move || {
                error
                    .get()
                    .map(|message| {
                        view! {
                            <span class="block text-sm font-medium text-red-700">
                                <span class="sr-only">"Hata: "</span>
                                // Metin kendi öğesindedir: ön ek metnin kendisini değiştirmez.
                                <span>{message}</span>
                            </span>
                        }
                    })
            }}
            {hint.map(|hint| view! { <span class="block text-xs text-slate-500">{hint}</span> })}
        </label>
    }
}

/// Oturumu açık kullanıcının izni var mı (tepkisel).
pub fn can(permission: Permission) -> Signal<bool> {
    let session = expect_context::<Session>();
    Signal::derive(move || {
        session
            .user
            .with(|user| user.as_ref().is_some_and(|u| u.can(permission)))
    })
}

/// Formun alan bazında hataları. Sunucunun döndürdüğü `FieldError` listesini tutar.
#[derive(Clone, Copy)]
pub struct FormErrors(RwSignal<Vec<FieldError>>);

impl FormErrors {
    pub fn new() -> Self {
        Self(RwSignal::new(Vec::new()))
    }

    /// Alanın hatası; yoksa `None`.
    pub fn get(self, field: &'static str) -> Signal<Option<String>> {
        Signal::derive(move || {
            self.0.with(|list| {
                list.iter()
                    .find(|error| error.field == field)
                    .map(|error| error.message.clone())
            })
        })
    }

    /// `aria-invalid` değeri: "true" ya da "false". (Düz `bool` öznitelik değeri boş metin
    /// olarak yazıldığı için `aria-[invalid=true]` biçimi tutmaz.)
    pub fn invalid(self, field: &'static str) -> Signal<&'static str> {
        let error = self.get(field);
        Signal::derive(move || {
            if error.with(Option::is_some) {
                "true"
            } else {
                "false"
            }
        })
    }

    pub fn set(self, list: Vec<FieldError>) {
        self.0.set(list);
    }

    pub fn clear(self) {
        self.0.set(Vec::new());
    }
}

/// Kaydetme hatasını forma dağıtır: alan hataları alanların altına, geri kalanı genel hata
/// kutusuna. `conflict_field` verilirse çakışma (ör. aynı stok kodu) o alanın altında görünür.
pub fn show_save_error(
    error: &ApiError,
    errors: FormErrors,
    general: RwSignal<Option<String>>,
    conflict_field: Option<&'static str>,
) {
    match conflict_field {
        Some(field) if error.is(ProblemCode::Conflict) => {
            errors.set(vec![FieldError {
                field: field.to_owned(),
                message: error.message(),
            }]);
            general.set(None);
        }
        _ => {
            errors.set(error.field_errors().to_vec());
            general.set(Some(error.message()));
        }
    }
}

/// Hata toplayıcı: istemcide okunamayan alanlar (sayılar, seçimler) burada birikir.
#[derive(Default)]
pub struct ClientErrors(pub Vec<FieldError>);

impl ClientErrors {
    pub fn add(&mut self, field: &str, message: impl Into<String>) {
        if !self.0.iter().any(|e| e.field == field) {
            self.0.push(FieldError {
                field: field.to_owned(),
                message: message.into(),
            });
        }
    }

    /// İsteğe bağlı ondalık sayı (`1.234,56`); boşsa `None`.
    pub fn decimal(&mut self, field: &str, text: &str) -> Option<Decimal> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        match format::parse_decimal(text) {
            Ok(value) => Some(value),
            Err(error) => {
                self.add(field, error.to_string());
                None
            }
        }
    }

    /// İsteğe bağlı, sıfır ya da artı tam sayı; boşsa `None`.
    pub fn whole(&mut self, field: &str, text: &str) -> Option<u32> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        // Ondalık örneği ("1.234,56") gün ya da adet sorulan alanda yanıltır.
        let Ok(value) = format::parse_decimal(text) else {
            self.add(field, "Tam sayı yazın. Örnek: 30");
            return None;
        };
        match u32::try_from(value)
            .ok()
            .filter(|_| value.fract() == Decimal::ZERO)
        {
            Some(n) => Some(n),
            None => {
                self.add(field, "Sıfır ya da artı bir tam sayı yazın.");
                None
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// IBAN'ı dörderli gruplarla yazar: `TR33 0006 1005 …` (sunucu boşluksuz saklar).
pub fn grouped_iban(iban: &str) -> String {
    iban.as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// İsteğe bağlı metin: kırpılır, boşsa `None`.
pub fn optional_text(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Etiketli tek satırlık metin kutusu.
#[component]
pub fn TextField(
    label: &'static str,
    value: RwSignal<String>,
    errors: FormErrors,
    /// API'deki alan adı; hatası bu adla eşlenir.
    field: &'static str,
    #[prop(optional)] hint: Option<&'static str>,
    #[prop(optional, into)] class: String,
    #[prop(optional)] input_type: Option<&'static str>,
    #[prop(optional)] input_mode: Option<&'static str>,
    #[prop(optional)] autocomplete: Option<&'static str>,
    #[prop(optional)] max_length: Option<u32>,
    /// Sayı kutusu: sağa yaslı, eşit genişlikli rakamlar.
    #[prop(optional)]
    numeric: bool,
    #[prop(optional)] node_ref: NodeRef<html::Input>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    let input_class = if numeric {
        format!("{INPUT} text-right tabular-nums")
    } else {
        INPUT.to_owned()
    };
    view! {
        <Field label error=errors.get(field) hint=hint class>
            <input
                type=input_type.unwrap_or("text")
                inputmode=input_mode
                autocomplete=autocomplete.unwrap_or("off")
                maxlength=max_length
                spellcheck="false"
                node_ref=node_ref
                disabled=move || disabled.get()
                bind:value=value
                aria-invalid=errors.invalid(field)
                class=input_class
            />
        </Field>
    }
}

/// Etiketli çok satırlı metin kutusu.
#[component]
pub fn TextArea(
    label: &'static str,
    value: RwSignal<String>,
    errors: FormErrors,
    field: &'static str,
    #[prop(optional, into)] class: String,
    #[prop(default = 3)] rows: u32,
) -> impl IntoView {
    view! {
        <Field label error=errors.get(field) class>
            <textarea
                rows=rows
                bind:value=value
                aria-invalid=errors.invalid(field)
                class=INPUT
            ></textarea>
        </Field>
    }
}

/// Onay kutusu ve yanında etiketi.
#[component]
pub fn Checkbox(
    label: &'static str,
    checked: RwSignal<bool>,
    #[prop(optional)] hint: Option<&'static str>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <label class="flex min-h-6 items-center gap-2 text-sm">
            <input
                type="checkbox"
                class="h-4 w-4 rounded border-slate-300"
                disabled=move || disabled.get()
                prop:checked=move || checked.get()
                on:change=move |event| checked.set(event_target_checked(&event))
            />
            {label}
            {hint.map(|hint| view! { <span class="text-slate-500">{hint}</span> })}
        </label>
    }
}

/// Küçük gri etiket: "pasif", "hizmet", "müşteri".
#[component]
pub fn Badge(text: &'static str, #[prop(optional)] tone: Tone) -> impl IntoView {
    let colors = match tone {
        Tone::Neutral => "bg-slate-100 text-slate-600",
        Tone::Info => "bg-sky-50 text-sky-800",
        Tone::Warning => "bg-amber-100 text-amber-900",
    };
    view! {
        <span class=format!("ml-2 inline-block rounded px-1.5 py-0.5 text-xs font-normal {colors}")>
            {text}
        </span>
    }
}

/// Belgenin durum rozeti: taslak, kesinleşti, iptal. Satış faturası "kesildi" der
/// (`sales_list::status_badge`).
pub fn status_badge(status: dirhem_api_types::DocumentStatus) -> impl IntoView {
    use dirhem_api_types::DocumentStatus;
    let (text, tone) = match status {
        DocumentStatus::Draft => ("taslak", Tone::Warning),
        DocumentStatus::Posted => ("kesinleşti", Tone::Info),
        DocumentStatus::Cancelled => ("iptal", Tone::Neutral),
    };
    view! { <Badge text tone /> }
}

#[derive(Clone, Copy, Default)]
pub enum Tone {
    #[default]
    Neutral,
    Info,
    Warning,
}

/// Formun genel hata kutusu. Hata çıkınca ekran formun ilk hatalı alanına (yoksa kutunun
/// kendisine) kayar: uzun formda kutu ekranın dışında kalırsa "Kaydet"e basınca hiçbir şey
/// olmamış gibi görünür.
///
/// Sunucu hataya yapılabilecek işleri eklediyse kutuda düğme olarak durur ("Kuru gir", "Dönem
/// kilidini aç"); beklenmeyen hatada hata kodu ve "Kodu kopyala" çıkar (`ProblemExtras`).
#[component]
pub fn ErrorAlert(message: RwSignal<Option<String>>) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    Effect::new(move |_| {
        if message.with(Option::is_some)
            && let Some(alert) = node.get()
        {
            // Çizim bittikten sonra: alanların `aria-invalid`'i yeni hatalarla güncellenmiş olsun
            // (hata ilk kez çıkınca yoksa hiçbir alan işaretli görünmez).
            request_animation_frame(move || show_problem(&alert));
        }
    });
    view! {
        <Show when=move || message.with(Option::is_some)>
            // İşaret (`data-form-error`): sekme başlığı "Hata: " ile başlar (`page.rs`).
            <div
                node_ref=node
                role="alert"
                data-form-error=""
                class="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800"
            >
                <p>{move || message.get()}</p>
                {move || {
                    message
                        .get()
                        .map(|text| view! { <ProblemExtras extras=problems::extras_of(&text) /> })
                }}
            </div>
        </Show>
    }
}

/// Sayfanın içinde duran hata kutusu: sunucunun bir işi neden yapmadığını söyleyen cümle ve
/// varsa düğmeleri. Form kutusu (`ErrorAlert`) ve yükleme kutusu (`LoadError`) dışında kalan
/// yerler içindir (ör. "Faturayı kes" ön izlemesindeki kur sorunu). `actions` verilmezse
/// cümlenin ekleri aranır (`problems.rs`).
#[component]
pub fn ErrorNote(
    #[prop(into)] text: String,
    #[prop(optional)] actions: Option<Vec<dirhem_api_types::ProblemAction>>,
) -> impl IntoView {
    let extras = match actions {
        Some(actions) => Extras {
            actions,
            ..Extras::default()
        },
        None => problems::extras_of(&text),
    };
    view! {
        <div role="alert" class="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
            <p>{text}</p>
            <ProblemExtras extras />
        </div>
    }
}

/// Belge tarihinin ön uyarıları: kullanıcı tarihi ya da para birimini seçince dönem kilidi ve kur
/// denetlenir (`GET /api/v1/date-check`). Sorun, "Kaydet"e basmadan önce alanların altında
/// görünür; cümle ve düğmeler kayıttaki hatanınkilerle aynıdır ("Dönem kilidini aç", "Kuru gir").
///
/// Sorun yoksa hiçbir şey çizilmez. Denetim cevap vermezse de bir şey çizilmez: asıl denetim
/// kayıttadır. `class` sarıcının sınıfıdır (ızgarada `col-span-full`).
#[component]
pub fn DateWarnings(
    /// `<input type="date">` değeri: `2026-11-24`.
    #[prop(into)]
    date: Signal<String>,
    /// Belgenin para birimi; verilmezse TL (kilit ve rapor kuru denetlenir).
    #[prop(optional, into)]
    currency: Option<Signal<Currency>>,
    #[prop(optional)] class: &'static str,
) -> impl IntoView {
    let asked = move || (date.get(), currency.map_or(Currency::Try, |c| c.get()));
    let found = LocalResource::new(move || {
        let (text, currency) = asked();
        async move {
            // Kullanıcı yılı yazarken ara değerler gelir ("0002-01-01"); onlar sorulmaz.
            let whole = crate::money_ui::parse_iso(&text).is_some_and(|d| d.year() >= 2000);
            if !whole {
                return Vec::new();
            }
            // Yazma sürerken her tuş için sorulmaz.
            api::pause(250).await;
            if date.try_get_untracked().as_deref() != Some(text.as_str()) {
                return Vec::new();
            }
            api::date_check(text, currency)
                .await
                .map(|check| check.warnings)
                .unwrap_or_default()
        }
    });
    move || {
        let warnings = found.get().unwrap_or_default();
        (!warnings.is_empty()).then(|| {
            view! {
                <div class=format!("space-y-2 {class}") data-tarih-uyarisi="">
                    {warnings
                        .into_iter()
                        .map(|warning| {
                            if warning.blocks {
                                view! { <ErrorNote text=warning.text actions=warning.actions /> }
                                    .into_any()
                            } else {
                                view! {
                                    <div
                                        role="status"
                                        class="rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900"
                                    >
                                        <p>{warning.text}</p>
                                        <ProblemExtras extras=Extras {
                                            actions: warning.actions,
                                            ..Extras::default()
                                        } />
                                    </div>
                                }
                                    .into_any()
                            }
                        })
                        .collect_view()}
                </div>
            }
        })
    }
}

/// Hata kutusundaki düğme: kırmızı zeminde beyaz, kutunun yazısıyla aynı boyda.
// Rengi kutudan alır: kırmızı hata kutusunda kırmızı, sarı uyarı kutusunda kahverengi.
const ALERT_BUTTON: &str = "inline-flex min-h-8 items-center rounded-lg border border-current/30 bg-white px-3 py-1.5 text-sm font-medium hover:bg-white/60 disabled:opacity-60";

/// Hatanın ekleri (`problems.rs`): sunucunun önerdiği işlerin düğmeleri ve beklenmeyen hatanın
/// kodu. Düğme, iznini taşımayan kullanıcıya görünmez. Formda kaydedilmemiş değişiklik varsa
/// düğme yeni sekmede açılır: kullanıcı eksiği orada tamamlar, form bu sekmede bekler.
#[component]
fn ProblemExtras(extras: Extras) -> impl IntoView {
    let session = expect_context::<Session>();
    let toasts = expect_context::<Toasts>();
    let dirty = use_context::<Unsaved>().map(|unsaved| unsaved.dirty);
    let leaves_form = move || dirty.is_some_and(|dirty| dirty.get());
    let allowed = move |needs: Option<Permission>| {
        needs.is_none_or(|permission| {
            session
                .user
                .with(|user| user.as_ref().is_some_and(|u| u.can(permission)))
        })
    };
    let actions: Vec<_> = extras
        .actions
        .into_iter()
        .filter(|action| allowed(action.needs))
        .collect();
    let buttons = (!actions.is_empty()).then(|| {
        view! {
            <p class="mt-2 flex flex-wrap gap-2">
                {actions
                    .into_iter()
                    .map(|action| {
                        view! {
                            // Düz bağlantı: yönlendirici aynı sekmedekini sayfa değişimi olarak
                            // açar; `target` taşıyanı tarayıcıya bırakır.
                            <a
                                href=action.href
                                class=ALERT_BUTTON
                                target=move || leaves_form().then_some("_blank")
                            >
                                {action.label}
                                <Show when=leaves_form>" (yeni sekmede)"</Show>
                            </a>
                        }
                    })
                    .collect_view()}
            </p>
        }
    });
    let code = extras.reference.map(|reference| {
        let can_open = allowed(Some(Permission::SettingsEdit));
        let record = format!("/hata-kayitlari?kod={reference}");
        let copied = reference.clone();
        let copy = move |_| {
            // Kod tek başına yeter; sayfanın adresi hatanın nerede çıktığını söyler.
            let page = window().location().pathname().unwrap_or_default();
            if copy_text(&format!("Dirhem hata kodu: {copied} (sayfa: {page})")) {
                toasts.show("Hata kodu kopyalandı.");
            } else {
                toasts.show("Kopyalanamadı; kodu elle yazın.");
            }
        };
        view! {
            <p class="mt-2 flex flex-wrap items-center gap-2">
                <span>
                    "Hata kodu: "
                    <strong class="font-mono tracking-wider" data-hata-kodu="">{reference}</strong>
                </span>
                <button type="button" class=ALERT_BUTTON on:click=copy>
                    "Kodu kopyala"
                </button>
                {can_open
                    .then(|| {
                        view! {
                            <a
                                href=record
                                class=ALERT_BUTTON
                                target=move || leaves_form().then_some("_blank")
                            >
                                "Hata kaydını aç"
                                <Show when=leaves_form>" (yeni sekmede)"</Show>
                            </a>
                        }
                    })}
            </p>
        }
    });
    view! {
        {buttons}
        {code}
    }
}

/// Panoya kopyalar (`navigator.clipboard`); tarayıcı izin vermezse `false`.
pub fn copy_text(text: &str) -> bool {
    let navigator = window().navigator();
    let Ok(clipboard) = Reflect::get(&navigator, &JsValue::from_str("clipboard")) else {
        return false;
    };
    if clipboard.is_undefined() || clipboard.is_null() {
        return false;
    }
    let Ok(write) = Reflect::get(&clipboard, &JsValue::from_str("writeText"))
        .and_then(|f| f.dyn_into::<Function>())
    else {
        return false;
    };
    write.call1(&clipboard, &JsValue::from_str(text)).is_ok()
}

/// Hata kutusunun formundaki ilk hatalı alanı (`aria-invalid="true"`) ortaya kaydırıp odaklar;
/// hatalı alan yoksa kutuyu görünür yere kaydırır.
fn show_problem(alert: &web_sys::HtmlElement) {
    let field = alert
        .closest("form, section, main")
        .ok()
        .flatten()
        .and_then(|scope| {
            scope
                .query_selector("[aria-invalid=\"true\"]")
                .ok()
                .flatten()
        })
        .and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok());
    let options = web_sys::ScrollIntoViewOptions::new();
    match field {
        Some(field) => {
            options.set_block(web_sys::ScrollLogicalPosition::Center);
            field.scroll_into_view_with_scroll_into_view_options(&options);
            let focus = web_sys::FocusOptions::new();
            focus.set_prevent_scroll(true);
            let _ = field.focus_with_options(&focus);
        }
        None => {
            options.set_block(web_sys::ScrollLogicalPosition::Nearest);
            alert.scroll_into_view_with_scroll_into_view_options(&options);
        }
    }
}

/// Formun altındaki "Vazgeç" ve "Kaydet" düğmeleri.
#[component]
pub fn FormActions(busy: RwSignal<bool>, on_cancel: Callback<()>) -> impl IntoView {
    view! {
        <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
            <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_cancel.run(())>
                "Vazgeç"
            </button>
            <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet" }}
            </button>
        </div>
    }
}

/// Geri bağlantısı: üst sayfaya döner ("← Cariler"). Her sayfada aynı yerdedir: başlığın
/// üstünde, solda. `label` üst sayfanın adıdır; ok işaretini bileşen koyar.
#[component]
pub fn BackLink(#[prop(into)] href: String, #[prop(into)] label: String) -> impl IntoView {
    view! {
        <p class="mb-1 text-sm print:hidden">
            <A href attr:class="inline-flex min-h-6 items-center text-sky-800 hover:underline">
                {format!("← {label}")}
            </A>
        </p>
    }
}

/// Başlığın altındaki kısa açıklama: sayfanın ne işe yaradığı, bir iki cümleyle. Ayrıntısı
/// "Yardım" kutusundadır (`help.rs`).
pub const LEAD: &str = "mt-1 max-w-3xl text-sm text-slate-600";

/// Liste sayfasının başlığı ve sağında isteğe bağlı "Yeni …" düğmesi; `lead` verilirse altında
/// sayfanın kısa açıklaması.
#[component]
pub fn PageHeader(
    title: &'static str,
    #[prop(optional)] lead: Option<&'static str>,
    /// Düğme metni; `None` ise düğme yok.
    #[prop(optional)]
    action: Option<&'static str>,
    #[prop(optional, into)] show_action: Signal<bool>,
    #[prop(optional, into)] action_disabled: Signal<bool>,
    #[prop(optional)] on_action: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">{title}</h1>
            {action
                .map(|label| {
                    view! {
                        <Show when=move || show_action.get()>
                            <button
                                type="button"
                                class=PRIMARY_BUTTON
                                disabled=move || action_disabled.get()
                                on:click=move |_| {
                                    if let Some(callback) = on_action {
                                        callback.run(());
                                    }
                                }
                            >
                                {label}
                            </button>
                        </Show>
                    }
                })}
        </div>
        {lead.map(|lead| view! { <p class=LEAD>{lead}</p> })}
    }
}

/// Sayfanın sağ üstündeki bir işlem: bağlantı (başka sayfayı açar) ya da düğme (sayfada bir bölüm
/// açar ya da bir işi yapar).
#[derive(Clone)]
pub struct PageAction {
    label: String,
    target: ActionTarget,
    danger: bool,
    /// Onay sorusu ve onay düğmesinin metni: işlem onay penceresinden sonra yapılır.
    confirm: Option<(String, &'static str)>,
}

#[derive(Clone)]
enum ActionTarget {
    Link(String),
    /// Uygulamanın dışındaki adres (PDF gibi): yeni sekmede açılır.
    External(String),
    Run(Callback<()>),
}

impl PageAction {
    fn new(label: impl Into<String>, target: ActionTarget) -> Self {
        Self {
            label: label.into(),
            target,
            danger: false,
            confirm: None,
        }
    }

    pub fn link(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self::new(label, ActionTarget::Link(href.into()))
    }

    /// Yeni sekmede açılan bağlantı (sunucunun ürettiği PDF gibi).
    pub fn external(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self::new(label, ActionTarget::External(href.into()))
    }

    pub fn run(label: impl Into<String>, on_click: Callback<()>) -> Self {
        Self::new(label, ActionTarget::Run(on_click))
    }

    /// Geri alınamayan işlem (iptal, silme): kırmızı yazar.
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// İşlem onay penceresiyle sorulur (`Confirm`); `confirm` onay düğmesinin metnidir.
    #[must_use]
    pub fn confirm(mut self, question: impl Into<String>, confirm: &'static str) -> Self {
        self.confirm = Some((question.into(), confirm));
        self
    }
}

/// "İşlemler" menüsünün sağa hizalı açılması için düğmenin sağ kenarının solunda gereken yer
/// (px): menünün en dar hali (`min-w-56`, 224 px) ve sayfa kenarı.
const MENU_ROOM: f64 = 240.0;

/// Tek başına duran, geri alınamayan işlemin düğmesi ("İptal et"): kırmızı çerçeveli.
const CANCEL_ACTION: &str = "rounded-lg border border-red-300 bg-white px-4 py-2 text-sm font-medium text-red-700 hover:bg-red-50";

/// "İşlemler" menüsündeki satır.
const MENU_ITEM: &str = "block w-full px-4 py-2.5 text-left text-sm font-medium hover:bg-slate-50 focus-visible:bg-slate-100 focus-visible:outline-none";

/// Sayfanın sağ üstündeki işlemler. Tek işlem düğme olarak durur; birden çok işlem "İşlemler"
/// menüsünde toplanır (sayfa başlığı düğmeyle dolmasın, telefonda da tek satır kalsın). Menü
/// pencere değildir: düğmenin altında açılır; dışına basınca, Esc ile ya da bir işlem seçilince
/// kapanır. Bir sayfada tek `PageActions` olur (menünün kimliği sabittir).
#[component]
pub fn PageActions(#[prop(into)] actions: Signal<Vec<PageAction>>) -> impl IntoView {
    let open = RwSignal::new(false);
    // Menü düğmenin sağ kenarına hizalanır. Telefonda başlık alt satıra kayınca düğme solda
    // kalabilir: sağa hizalı menü ekranın solundan taşar. O zaman menü sol kenara hizalanır.
    let align_left = RwSignal::new(false);
    // Onayı beklenen işlem (`PageAction::confirm`).
    let asking = RwSignal::new(None::<PageAction>);
    let toggle = NodeRef::<html::Button>::new();
    let item = move |action: PageAction, class: String| match action.target.clone() {
        ActionTarget::Link(href) => {
            view! { <A href attr:class=class>{action.label}</A> }.into_any()
        }
        ActionTarget::External(href) => view! {
            <a href=href target="_blank" rel="noopener" class=class>
                {action.label}
            </a>
        }
        .into_any(),
        ActionTarget::Run(on_click) => {
            let label = action.label.clone();
            view! {
                <button
                    type="button"
                    class=class
                    on:click=move |_| {
                        if action.confirm.is_some() {
                            asking.set(Some(action.clone()));
                        } else {
                            on_click.run(());
                        }
                    }
                >
                    {label}
                </button>
            }
            .into_any()
        }
    };
    view! {
        {move || {
            let list = actions.get();
            match list.as_slice() {
                [] => ().into_any(),
                [only] => {
                    let class = if only.danger { CANCEL_ACTION } else { PRIMARY_BUTTON };
                    item(only.clone(), class.to_owned())
                }
                _ => {
                    view! {
                        <div
                            class="relative ml-auto"
                            on:keydown=move |event| {
                                if event.key() == "Escape" && open.get_untracked() {
                                    open.set(false);
                                    if let Some(button) = toggle.get_untracked() {
                                        let _ = button.focus();
                                    }
                                }
                            }
                        >
                            <button
                                type="button"
                                node_ref=toggle
                                class=PRIMARY_BUTTON
                                aria-expanded=move || open.get().to_string()
                                aria-controls="islemler-menusu"
                                on:click=move |_| {
                                    if !open.get_untracked()
                                        && let Some(button) = toggle.get_untracked()
                                    {
                                        let right = button.get_bounding_client_rect().right();
                                        align_left.set(right < MENU_ROOM);
                                    }
                                    open.update(|open| *open = !*open);
                                }
                            >
                                "İşlemler"
                                <span aria-hidden="true">" ▾"</span>
                            </button>
                            <Show when=move || open.get()>
                                // Menünün dışına basınca kapanır.
                                <div class="fixed inset-0 z-30" on:click=move |_| open.set(false)></div>
                                <ul
                                    id="islemler-menusu"
                                    class="absolute z-40 mt-1 min-w-56 max-w-[calc(100vw-2rem)] rounded-xl border border-slate-200 bg-white py-1 shadow-lg"
                                    class=("right-0", move || !align_left.get())
                                    class=("left-0", move || align_left.get())
                                >
                                    {list
                                        .clone()
                                        .into_iter()
                                        .map(|action| {
                                            let color = if action.danger {
                                                "text-red-700"
                                            } else {
                                                "text-slate-800"
                                            };
                                            // İşlem seçilince menü kapanır (basış satırdan yukarı çıkar).
                                            view! {
                                                <li on:click=move |_| open.set(false)>
                                                    {item(action, format!("{MENU_ITEM} {color}"))}
                                                </li>
                                            }
                                        })
                                        .collect_view()}
                                </ul>
                            </Show>
                        </div>
                    }
                        .into_any()
                }
            }
        }}
        // Onay penceresi menünün dışındadır: menü kapanınca pencere kalır.
        {move || {
            asking
                .get()
                .and_then(|action| {
                    let (question, confirm) = action.confirm.clone()?;
                    let ActionTarget::Run(on_click) = action.target else {
                        return None;
                    };
                    Some(
                        view! {
                            <Confirm
                                question=question
                                confirm=confirm
                                danger=action.danger
                                on_confirm=Callback::new(move |()| {
                                    asking.set(None);
                                    on_click.run(());
                                })
                                on_cancel=Callback::new(move |()| asking.set(None))
                            />
                        },
                    )
                })
        }}
    }
}

/// Tablonun tek hücrelik bilgi satırı ("Yükleniyor…", "Henüz kayıt yok.").
pub fn message_row(text: String, columns: u32) -> AnyView {
    view! {
        <tr>
            <td colspan=columns class="px-4 py-6 text-center text-slate-500">
                {text}
            </td>
        </tr>
    }
    .into_any()
}

/// Tablonun hata satırı: yüklenemeyen liste boş liste gibi görünmesin.
pub fn error_row(text: String, columns: u32) -> AnyView {
    view! {
        <tr>
            <td colspan=columns class="px-4 py-6 text-center">
                <span role="alert" class="text-red-700">{text}</span>
            </td>
        </tr>
    }
    .into_any()
}

/// Yüklenemeyen listenin ya da bölümün hata kutusu. Altında "Yeniden dene" durur; kayıt yoksa
/// ya da izin yoksa düğme çıkmaz (yeniden denemek sonucu değiştirmez), sunucunun önerdiği
/// düğmeler çıkar ("Satış faturalarını aç").
///
/// "Yeniden dene" sayfayı yenilemez: yalnız başarısız olan yüklemeler yeniden çalışır
/// (`problems::retry`); formdaki bilgi kaybolmaz. Hiçbir yükleme yeniden başlamazsa (veri
/// kaynakla yüklenmemiştir) sunucuya ulaşılıp ulaşılmadığına bakılır ve sayfa yenilenir. Sayfa,
/// sunucu cevap vermiyorken yenilenmez: tarayıcının boş hata sayfası açılırdı.
#[component]
pub fn LoadError(#[prop(into)] message: String) -> impl IntoView {
    let extras = problems::extras_of(&message);
    let can_retry = !extras.no_retry;
    let busy = RwSignal::new(false);
    // Yeniden denemenin sonucu, kutu yerinde kaldıysa.
    let still = RwSignal::new(None::<String>);
    let retry = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        still.set(None);
        let before = api::requests_started();
        problems::retry();
        spawn_local(async move {
            // Yeniden başlayan yükleme isteğini bu arada yollar.
            api::pause(60).await;
            if api::requests_started() != before {
                // Yükleme sürüyor: sonuç gelince sayfa bu kutuyu kaldırır ya da yeniden çizer.
                return;
            }
            match api::health().await {
                Ok(_) => {
                    let _ = window().location().reload();
                }
                Err(error) => {
                    // Kutu bu arada sayfadan kalkmış olabilir.
                    let _ = still.try_set(Some(error.message()));
                    let _ = busy.try_set(false);
                }
            }
        });
    };
    view! {
        <div role="alert" class="mt-4 rounded-xl bg-red-50 px-4 py-3 text-sm text-red-800">
            <p>{message}</p>
            <ProblemExtras extras />
            {can_retry
                .then(|| {
                    view! {
                        <p class="mt-2 flex flex-wrap items-center gap-2">
                            <button
                                type="button"
                                class=ALERT_BUTTON
                                disabled=move || busy.get()
                                on:click=retry
                            >
                                {move || if busy.get() { "Deneniyor…" } else { "Yeniden dene" }}
                            </button>
                            {move || still.get().map(|text| view! { <span>{text}</span> })}
                        </p>
                    }
                })}
        </div>
    }
}

/// Boş liste kutusu: neyin olmadığını ve sıradaki adımı söyler ("Henüz fatura yok." ve
/// 'Yeni fatura ile ilkini hazırlayın.'). Süzgeç ya da arama her şeyi gizlediyse metin
/// bunu söyler ("Bu süzgece uyan fatura yok.") ve çocuk olarak "Süzgeci temizle" düğmesi
/// verilir.
#[component]
pub fn EmptyState(
    #[prop(into)] text: String,
    #[prop(optional, into)] hint: Option<String>,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! {
        <div class=NOTE_BOX>
            <p>{text}</p>
            {hint.map(|hint| view! { <p class="mt-1 text-sm">{hint}</p> })}
            {children
                .map(|children| {
                    view! { <div class="mt-3 flex flex-wrap justify-center gap-3">{children()}</div> }
                })}
        </div>
    }
}

/// Süzgeç kutusu, üstünde küçük etiketiyle (durum, tür, tarih…). Etiketsiz seçici bırakılmaz:
/// "Tümü" yazan bir kutunun neyin tümü olduğu etiketinden anlaşılır.
#[component]
pub fn FilterField(label: &'static str, children: Children) -> impl IntoView {
    view! {
        <label class="text-sm text-slate-600">
            <span class="block text-xs">{label}</span>
            {children()}
        </label>
    }
}

/// Hesap kodları ve muhasebe ayrıntısı. Sayfanın açıklaması sade dille yazılır; kodlar
/// isteyenin açtığı bu satırda durur: ofis kullanıcısı okumak zorunda kalmaz, müşavir bulur.
#[component]
pub fn AccountantNote(#[prop(into)] text: String) -> impl IntoView {
    view! {
        <details class="mt-1 max-w-3xl text-xs text-slate-600">
            <summary class="cursor-pointer hover:text-slate-800">
                "Muhasebe ayrıntısı (müşavir için)"
            </summary>
            <p class="mt-1">{text}</p>
        </details>
    }
}

/// İzin gerektiren sayfanın koruması: izni olmayan, sayfanın yerine nedenini okur (menüde
/// görünmeyen sayfaya adresle gelindiğinde).
#[component]
pub fn Guard(permission: Permission, children: ChildrenFn) -> impl IntoView {
    let allowed = can(permission);
    view! {
        <Show
            when=move || allowed.get()
            fallback=move || {
                view! {
                    <p class=NOTE_BOX>
                        {format!(
                            "Bu sayfa için rolünüzde \"{}\" izni gerekir. Yöneticinize sorun.",
                            permission.label(),
                        )}
                    </p>
                }
            }
        >
            {children()}
        </Show>
    }
}

/// Kaydedilmemiş değişikliklerin durumu; `App` bir kez kurar (`Unsaved::install`), editörler
/// `UnsavedGuard` ile kullanır.
#[derive(Clone, Copy)]
pub struct Unsaved {
    /// Açık editörde kaydedilmemiş değişiklik var.
    pub dirty: RwSignal<bool>,
    /// Kullanıcının gitmek istediği, onay bekleyen adres.
    pending: RwSignal<Option<String>>,
}

impl Unsaved {
    /// Bağlamı kurar. `dirty` iken sekme kapatılır ya da yenilenirse tarayıcı sorar; uygulama
    /// içi bir bağlantıya tıklanırsa geçiş bekletilir ve `UnsavedBar` sorar.
    pub fn install() -> Self {
        let unsaved = Self {
            dirty: RwSignal::new(false),
            pending: RwSignal::new(None),
        };
        provide_context(unsaved);
        let _ = window_event_listener(ev::beforeunload, move |event| {
            if unsaved.dirty.get_untracked() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        // Bağlantı tıklaması yakalama aşamasında durdurulur: yönlendirici görmeden önce.
        let on_click =
            Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
                if !unsaved.dirty.get_untracked()
                    || event.button() != 0
                    || event.ctrl_key()
                    || event.meta_key()
                    || event.shift_key()
                {
                    return;
                }
                let anchor = event
                    .target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .and_then(|element| element.closest("a[href]").ok().flatten());
                let Some(anchor) = anchor else { return };
                let href = anchor.get_attribute("href").unwrap_or_default();
                // Yeni sekmede açılan (PDF) ve dış bağlantılar sayfadan çıkarmaz.
                if !href.starts_with('/')
                    || anchor.has_attribute("target")
                    || anchor.has_attribute("download")
                {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                unsaved.pending.set(Some(href));
            });
        let _ = document().add_event_listener_with_callback_and_bool(
            "click",
            on_click.as_ref().unchecked_ref(),
            true,
        );
        // Uygulama boyunca yaşar.
        on_click.forget();
        unsaved
    }
}

/// Editörün sarmalayıcısı: içindeki alanlara yazıldıkça "kaydedilmemiş değişiklik var" olur.
/// Editör kaydedince ya da kaydı yükleyince `Unsaved::dirty`'yi `false` yapar; alan olmayan
/// değişikliklerde (kalem ekleme, silme, cari seçme) `true` yapar. Arama kutuları
/// (`type="search"`) sayılmaz; belgeyi değiştirmeyen başka alanlar `data-no-dirty` taşıyan bir
/// öğenin içine konur. Editör kapanınca durum temizlenir.
#[component]
pub fn UnsavedGuard(children: Children) -> impl IntoView {
    let unsaved = expect_context::<Unsaved>();
    on_cleanup(move || {
        unsaved.dirty.set(false);
        unsaved.pending.set(None);
    });
    let mark = move |target: Option<web_sys::EventTarget>| {
        // Arama kutuları belge alanı değildir.
        let ignored = target
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|element| {
                element
                    .closest("[data-no-dirty], input[type=search]")
                    .ok()
                    .flatten()
                    .is_some()
            });
        if !ignored {
            unsaved.dirty.set(true);
        }
    };
    view! {
        <div on:input=move |event| mark(event.target()) on:change=move |event| mark(event.target())>
            {children()}
        </div>
    }
}

/// Kaydedilmemiş değişiklik varken başka sayfaya gidilmek istendiğinde çıkan onay penceresi.
/// Çerçevede bir kez durur.
#[component]
pub fn UnsavedBar() -> impl IntoView {
    let unsaved = expect_context::<Unsaved>();
    let leave = Callback::new({
        let navigate = use_navigate();
        move |()| {
            if let Some(href) = unsaved.pending.get_untracked() {
                unsaved.dirty.set(false);
                unsaved.pending.set(None);
                navigate(&href, Default::default());
            }
        }
    });
    view! {
        <Show when=move || unsaved.pending.with(Option::is_some)>
            <Confirm
                label="Kaydedilmemiş değişiklikler"
                question="Kaydedilmemiş değişiklikler var. Sayfadan çıkarsanız kaybolur."
                cancel="Sayfada kal"
                confirm="Kaydetmeden çık"
                danger=true
                on_confirm=leave
                on_cancel=Callback::new(move |()| unsaved.pending.set(None))
            />
        </Show>
    }
}

/// Tablo başlığı hücresinin sınıfı.
pub const TH: &str = "px-4 py-2.5 font-semibold";
/// Tablo hücresinin sınıfı.
pub const TD: &str = "px-4 py-2.5";
/// Tablonun dış kabı.
pub const TABLE_BOX: &str = "mt-4 overflow-x-auto rounded-xl bg-white shadow-sm";
/// Tablo başlık satırı.
pub const THEAD: &str = "border-b border-slate-200 text-xs uppercase tracking-wide text-slate-500";

/// Kartın sağındaki işlem ikonları.
#[derive(Clone, Copy)]
pub enum ActionIcon {
    /// Telefonla ara.
    Phone,
    /// Cari ekstresi.
    Statement,
    /// Tahsilat gir (para girişi).
    Collect,
    /// Ödeme gir (para çıkışı).
    Pay,
    /// Eski (geçmiş) faturalar.
    Archive,
    /// Kartı düzenle.
    Edit,
    /// Yeni satış faturası.
    Invoice,
    /// Yeni teklif.
    Quote,
}

impl ActionIcon {
    /// 20×20 çizgi ikonun yolları.
    fn paths(self) -> &'static [&'static str] {
        match self {
            Self::Phone => &[
                "M6 2.5H4A1.5 1.5 0 0 0 2.5 4c0 7.5 6 13.5 13.5 13.5a1.5 1.5 0 0 0 1.5-1.5v-2L14 12.5 12.5 14a9 9 0 0 1-6.5-6.5L7.5 6z",
            ],
            Self::Statement => &["M4.5 2.5h11v15h-11z", "M7.5 6h5M7.5 9h5M7.5 12h3"],
            Self::Collect => &["M10 2.5v9", "M6.5 8 10 11.5 13.5 8", "M3 13.5v3h14v-3"],
            Self::Pay => &["M10 11.5v-9", "M6.5 6 10 2.5 13.5 6", "M3 13.5v3h14v-3"],
            Self::Archive => &["M2.5 4h15v3.5h-15z", "M4 7.5v9h12v-9", "M8 10.5h4"],
            Self::Edit => &["M13.5 3.5l3 3L7 16H4v-3z", "M11.5 5.5l3 3"],
            Self::Invoice => &["M5 2.5h7l3 3v12H5z", "M12 2.5v3h3", "M10 8.5v6M7 11.5h6"],
            Self::Quote => &["M3 4h14v9.5H9l-4 3v-3H3z", "M6.5 7.5h7M6.5 10.5h4"],
        }
    }
}

/// Yalnızca ikonlu işlem bağlantısı: 40 px dokunma alanı.
const ICON_LINK: &str = "inline-flex h-10 w-10 items-center justify-center rounded-lg text-slate-500 hover:bg-slate-100 hover:text-sky-800";
/// İkonlu ve yazılı işlem bağlantısı (kartın kendi sayfasında).
const ICON_TEXT_LINK: &str = "inline-flex min-h-10 items-center gap-1.5 rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 hover:text-sky-800";

/// İşlem bağlantısı: ikon; adı ekran okuyucu ve `title` için. `text` verilirse yanında yazar.
/// Uygulama içi adres (`/…`) yönlendiriciyle, `tel:` gibi dış adres düz bağlantıyla açılır.
#[component]
pub fn IconLink(
    icon: ActionIcon,
    #[prop(into)] label: String,
    #[prop(into)] href: String,
    #[prop(default = None)] text: Option<String>,
) -> impl IntoView {
    let class = if text.is_some() {
        ICON_TEXT_LINK
    } else {
        ICON_LINK
    };
    let svg = view! {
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
            {icon.paths().iter().map(|d| view! { <path d=*d /> }).collect_view()}
        </svg>
    };
    if href.starts_with('/') {
        view! {
            <A href attr:class=class attr:title=label.clone() attr:aria-label=label>
                {svg}
                {text}
            </A>
        }
        .into_any()
    } else {
        view! {
            <a href=href class=class title=label.clone() aria-label=label>
                {svg}
                {text}
            </a>
        }
        .into_any()
    }
}

/// Yalnızca ikonlu işlem düğmesi (sayfa içinde bölüm açan "Düzenle" gibi): `IconLink`'in
/// düğme hâli. Adı ekran okuyucu ve `title` için.
#[component]
pub fn IconButton(
    icon: ActionIcon,
    #[prop(into)] label: String,
    on_click: Callback<()>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class=ICON_LINK
            title=label.clone()
            aria-label=label
            on:click=move |_| on_click.run(())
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
                {icon.paths().iter().map(|d| view! { <path d=*d /> }).collect_view()}
            </svg>
        </button>
    }
}
