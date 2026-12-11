//! PDF paylaşma: telefonun paylaşım menüsü (Web Share API, dosyayla); WhatsApp ya da e-posta
//! oradan seçilir. Paylaşmayı desteklemeyen tarayıcıda düğme görünmez; sayfadaki "PDF"
//! bağlantısı kalır.
//!
//! iPhone paylaşım menüsünü ancak dokunmanın hemen ardından açar; arada PDF indirilirse izin
//! düşer. Bu yüzden PDF düğme görünür görünmez arka planda indirilir, dokununca hazırdır.

use crate::api::Fetch as _;
use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FilePropertyBag};

use crate::ui::SECONDARY_BUTTON;

/// Dosya adına uygun metin: Türkçe harfler sadeleşir, boşluk ve işaretler tireye döner
/// ("Işık Tüp Bebek" → "Isik-Tup-Bebek").
pub fn file_safe(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let plain = match c {
            'ç' => 'c',
            'Ç' => 'C',
            'ğ' => 'g',
            'Ğ' => 'G',
            'ı' => 'i',
            'İ' => 'I',
            'ö' => 'o',
            'Ö' => 'O',
            'ş' => 's',
            'Ş' => 'S',
            'ü' => 'u',
            'Ü' => 'U',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if plain != '-' || !out.ends_with('-') {
            out.push(plain);
        }
    }
    out.trim_matches('-').chars().take(60).collect()
}

/// Tarayıcının dosya paylaşmayı bilip bilmediği (`navigator.canShare`).
pub fn can_share_files() -> bool {
    let navigator = window().navigator();
    Reflect::get(&navigator, &JsValue::from_str("canShare"))
        .ok()
        .is_some_and(|value| value.is_function())
}

fn navigator_call(name: &str, data: &JsValue) -> Result<JsValue, JsValue> {
    let navigator = window().navigator();
    let function: Function = Reflect::get(&navigator, &JsValue::from_str(name))?.dyn_into()?;
    function.call1(&navigator, data)
}

async fn download(url: &str, file_name: &str) -> Result<File, String> {
    let response = gloo_net::http::Request::get(url)
        .fetch()
        .await
        .map_err(|e| e.message())?;
    if !response.ok() {
        return Err(format!("PDF alınamadı ({}).", response.status()));
    }
    let bytes = response.binary().await.map_err(|e| e.to_string())?;
    let parts = Array::of1(&Uint8Array::from(bytes.as_slice()));
    let options = FilePropertyBag::new();
    options.set_type("application/pdf");
    File::new_with_u8_array_sequence_and_options(&parts, file_name, &options)
        .map_err(|_| "PDF hazırlanamadı.".to_owned())
}

/// Paylaşım menüsünü açar. Kullanıcı menüyü kapatırsa hata sayılmaz.
async fn share(file: &File, title: &str) -> Result<(), String> {
    let data = Object::new();
    let files = Array::of1(file);
    let set = |key: &str, value: &JsValue| Reflect::set(&data, &JsValue::from_str(key), value);
    set("files", &files).map_err(|_| "Paylaşılamadı.".to_owned())?;
    set("title", &JsValue::from_str(title)).map_err(|_| "Paylaşılamadı.".to_owned())?;
    let allowed = navigator_call("canShare", &data)
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    if !allowed {
        return Err("Bu tarayıcı PDF paylaşmayı desteklemiyor; PDF'i açıp indirin.".to_owned());
    }
    let promise = navigator_call("share", &data).map_err(|_| "Paylaşılamadı.".to_owned())?;
    match JsFuture::from(js_sys::Promise::from(promise)).await {
        Ok(_) => Ok(()),
        Err(error) => {
            let name = Reflect::get(&error, &JsValue::from_str("name"))
                .ok()
                .and_then(|n| n.as_string())
                .unwrap_or_default();
            if name == "AbortError" {
                Ok(())
            } else {
                Err("Paylaşılamadı.".to_owned())
            }
        }
    }
}

/// "Paylaş" düğmesi: PDF'i (`url`) `file_name` adıyla paylaşım menüsüne verir.
#[component]
pub fn SharePdf(
    url: String,
    file_name: String,
    /// Paylaşımın başlığı (ör. "Teklif TK-2026-0007").
    title: String,
    #[prop(optional)] class: Option<&'static str>,
) -> impl IntoView {
    if !can_share_files() {
        return ().into_any();
    }
    let file = RwSignal::new_local(None::<File>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(true);
    {
        let (url, file_name) = (url.clone(), file_name.clone());
        spawn_local(async move {
            match download(&url, &file_name).await {
                Ok(downloaded) => file.set(Some(downloaded)),
                Err(message) => error.set(Some(message)),
            }
            busy.set(false);
        });
    }
    let on_click = move |_| {
        let Some(ready) = file.get_untracked() else {
            return;
        };
        let title = title.clone();
        error.set(None);
        spawn_local(async move {
            if let Err(message) = share(&ready, &title).await {
                error.set(Some(message));
            }
        });
    };
    view! {
        <span class="inline-flex flex-col">
            <button
                type="button"
                class=class.unwrap_or(SECONDARY_BUTTON)
                disabled=move || busy.get() || file.with(Option::is_none)
                on:click=on_click
            >
                {move || if busy.get() { "PDF hazırlanıyor…" } else { "Paylaş" }}
            </button>
            {move || error.get().map(|message| view! { <span class="mt-1 text-xs text-red-700">{message}</span> })}
        </span>
    }
    .into_any()
}
