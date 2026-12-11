//! Para, gider ve personel ekranlarının ortak parçaları: tarih yardımcıları, cari seçici,
//! kasa/banka seçimi, iptal bölümü, belge eki.

use dirhem_api_types::{
    Attachment, MoneyAccount, MoneyAccountInput, MoneyAccountKind, Party, PaymentMethod,
};
use dirhem_domain::{Currency, format};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::JsCast;
use leptos_router::components::A;
use rust_decimal::Decimal;
use time::{Date, Month};
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_money;
use crate::ui::{
    DANGER_BUTTON, ErrorAlert, Field, INPUT, PRIMARY_BUTTON, Panel, SECONDARY_BUTTON, Toasts,
};

// ---------------------------------------------------------------------------
// Tarih ve sayı
// ---------------------------------------------------------------------------

/// Tarayıcının yerel saatine göre bugün.
pub fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8)
        .unwrap_or(Date::MIN)
}

/// `<input type="date">` değeri: `2026-11-24`.
pub fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

pub fn parse_iso(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Ayın ilk günü.
pub fn month_start(date: Date) -> Date {
    date.replace_day(1).unwrap_or(date)
}

/// Türkçe yazılmış tutar; boşsa `None`.
pub fn amount(text: &str) -> Option<Decimal> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    format::parse_decimal(text).ok()
}

/// Hatası olmayan alan için.
pub fn no_error() -> Signal<Option<String>> {
    Signal::stored(None)
}

/// Formun altındaki kutunun özeti: "3 yerde düzeltme gerekiyor." Her hata kendi alanının
/// altında yazar.
pub fn fix_summary(count: usize) -> String {
    format!("{} yerde düzeltme gerekiyor.", count.max(1))
}

/// `1.234,56 EUR`
pub fn money(value: Decimal, currency: Currency) -> String {
    format!("{} {currency}", format::decimal(value, 2))
}

/// Tutar kutusunda gösterilecek yazım: `1.234,56`.
pub fn amount_text(value: Decimal) -> String {
    format::decimal(value, 2)
}

pub fn method_label(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Transfer => "Havale/EFT",
        PaymentMethod::Cash => "Nakit",
        PaymentMethod::Cheque => "Çek",
    }
}

/// Belge türünün ekrandaki adı (ekstre ve kasa dökümünde).
pub fn source_label(source_type: &str) -> &'static str {
    match source_type {
        "sales_invoice" => "Satış faturası",
        "legacy_invoice" => "Eski fatura",
        "purchase_invoice" => "Alış faturası",
        "payment" => "Ödeme",
        "payment_allocation" => "Eşleştirme",
        "cheque" => "Çek",
        "money_transfer" => "Virman",
        "owner_movement" => "Sahip hareketi",
        "expense" => "Masraf fişi",
        "payroll" | "payroll_accrual" => "Yazılan maaş",
        "salary_payment" => "Maaş ödemesi",
        "opening" | "opening_item" => "Açılış",
        "import_cost" => "İthalat masrafı",
        "loan_disbursement" => "Kredi kullandırımı",
        "loan_payment" => "Kredi ödemesi",
        "fx_revaluation" => "Kur değerlemesi",
        _ => "Kayıt",
    }
}

/// Ekstre ve kasa dökümündeki ad: ödeme kaydı yönüne göre "Tahsilat" ya da "Ödeme"dir.
/// `incoming`: para bize geldi (carinin borcu azaldı, hesaba para girdi).
pub fn movement_label(source_type: &str, incoming: bool) -> &'static str {
    match source_type {
        "payment" if incoming => "Tahsilat",
        other => source_label(other),
    }
}

/// Kayıt türünün kendi sayfası.
pub fn source_link(source_type: &str, id: Uuid) -> Option<String> {
    Some(match source_type {
        "sales_invoice" => format!("/satis/{id}"),
        "legacy_invoice" => format!("/eski-faturalar/{id}"),
        "purchase_invoice" => format!("/alis/{id}"),
        "payment" => format!("/odeme/{id}"),
        // Geçişte devralınan açık kalem: kendi sayfasında kontrol edilir ve düzeltilir.
        "opening_item" => format!("/acilis-kalemi/{id}"),
        "expense" => format!("/giderler/{id}"),
        "cheque" => "/cekler".to_owned(),
        "money_transfer" | "owner_movement" => "/kasa-banka".to_owned(),
        "payroll_accrual" | "salary_payment" => "/personel".to_owned(),
        "loan_disbursement" | "loan_payment" => "/krediler".to_owned(),
        "fx_revaluation" => "/donem-sonu".to_owned(),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Cari seçici
// ---------------------------------------------------------------------------

/// Seçili cari.
#[derive(Clone, PartialEq)]
pub struct PartyChoice {
    pub id: Uuid,
    pub name: String,
    pub currency: Option<Currency>,
}

impl PartyChoice {
    pub fn from_party(party: &Party) -> Self {
        Self {
            id: party.id,
            name: party.fields.name.clone(),
            currency: party.fields.default_currency,
        }
    }
}

/// Aramalı cari seçimi. `role` müşteri ya da tedarikçi süzgecidir.
#[component]
pub fn PartyPicker(
    label: &'static str,
    role: PartyRole,
    selected: RwSignal<Option<PartyChoice>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    let results = LocalResource::new(move || {
        let text = query.get();
        async move {
            if !open.get_untracked() {
                return Vec::new();
            }
            api::parties(text, role, false).await.unwrap_or_default()
        }
    });
    let pick = move |party: Party| {
        open.set(false);
        query.set(String::new());
        selected.set(Some(PartyChoice::from_party(&party)));
    };
    view! {
        <div class="relative">
            <span class="text-sm font-medium text-slate-700">{label}</span>
            <input
                type="search"
                aria-label=label
                autocomplete="off"
                spellcheck="false"
                disabled=move || disabled.get()
                aria-invalid=move || if error.with(Option::is_some) { "true" } else { "false" }
                placeholder=move || {
                    selected.get().map_or_else(|| "Unvan ya da vergi no ile arayın".to_owned(), |c| c.name)
                }
                prop:value=move || query.get()
                on:input=move |event| {
                    open.set(true);
                    query.set(event_target_value(&event));
                }
                on:focus=move |_| {
                    open.set(true);
                    results.refetch();
                }
                on:blur=move |_| {
                    set_timeout(move || open.set(false), std::time::Duration::from_millis(150))
                }
                on:keydown=move |event: ev::KeyboardEvent| {
                    if event.key() == "Enter" {
                        event.prevent_default();
                        if let Some(first) = results.get_untracked().and_then(|r| r.into_iter().next()) {
                            pick(first);
                        }
                    }
                }
                class=move || {
                    format!(
                        "{INPUT} mt-1 {}",
                        if selected.with(Option::is_some) {
                            "placeholder:text-slate-900 placeholder:font-medium"
                        } else {
                            ""
                        },
                    )
                }
            />
            {move || error.get().map(|message| view! { <span class="block text-sm text-red-700">{message}</span> })}
            <Show when=move || open.get()>
                <ul class="absolute left-0 right-0 z-40 mt-1 max-h-64 overflow-y-auto rounded-lg border border-slate-200 bg-white py-1 text-sm shadow-lg">
                    {move || {
                        let list = results.get().unwrap_or_default();
                        if list.is_empty() {
                            return view! { <li class="px-3 py-2 text-slate-500">"Cari bulunamadı."</li> }
                                .into_any();
                        }
                        list.into_iter()
                            .map(|party| {
                                let name = party.fields.name.clone();
                                let detail = party
                                    .fields
                                    .default_currency
                                    .map(|c| c.to_string())
                                    .unwrap_or_default();
                                view! {
                                    <li
                                        role="option"
                                        class="cursor-pointer px-3 py-2 hover:bg-sky-50"
                                        on:mousedown=move |event| {
                                            event.prevent_default();
                                            pick(party.clone());
                                        }
                                    >
                                        <span class="font-medium">{name}</span>
                                        <span class="ml-2 text-xs text-slate-500">{detail}</span>
                                    </li>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </ul>
            </Show>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Kasa ve banka seçimi
// ---------------------------------------------------------------------------

/// Seçim kutusunda hesabın adı: ad para birimini zaten söylüyorsa ("Garanti Bankası EUR",
/// "Kasa TL") kod ikinci kez yazılmaz.
pub fn account_label(name: &str, currency: Currency) -> String {
    let code = currency.code();
    let says_currency = name
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_uppercase)
        .any(|word| word == code || (currency == Currency::Try && word == "TL"));
    if says_currency {
        name.to_owned()
    } else {
        format!("{name} ({code})")
    }
}

/// `filter`ın kabul ettiği para birimleri ve hesap türleri: boş listede ne tür hesap
/// açılacağını söylemek için her para birimi ve tür bir örnek hesapla denenir.
fn fitting_kinds(filter: Callback<MoneyAccount, bool>) -> (Vec<Currency>, Vec<MoneyAccountKind>) {
    let mut currencies = Vec::new();
    let mut kinds = Vec::new();
    for currency in Currency::ALL {
        for kind in [MoneyAccountKind::Cash, MoneyAccountKind::Bank] {
            let probe = MoneyAccount {
                id: Uuid::nil(),
                fields: MoneyAccountInput {
                    kind,
                    name: String::new(),
                    currency,
                    iban: None,
                    is_active: true,
                },
                account_code: String::new(),
            };
            if filter.run(probe) {
                if !currencies.contains(&currency) {
                    currencies.push(currency);
                }
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
        }
    }
    (currencies, kinds)
}

/// Etkin kasa/banka hesapları; `filter` ile süzülür (para birimi, tür).
/// Hiçbir hesap uymazsa altta hangi hesabın eksik olduğu ve nerede açılacağı yazar;
/// `empty_hint` bu cümlenin yerine geçer (ör. "Maaş TL hesaptan ödenir; …").
/// Seçili hesap süzgece artık uymuyorsa (para birimi değişti) seçim boşalır.
#[component]
pub fn AccountSelect(
    label: &'static str,
    accounts: Signal<Vec<MoneyAccount>>,
    selected: RwSignal<Option<Uuid>>,
    /// Gösterilecek hesaplar.
    #[prop(into)]
    filter: Callback<MoneyAccount, bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    /// Uygun hesap yokken gösterilecek cümle (bağlantıdan önce).
    #[prop(optional)]
    empty_hint: Option<&'static str>,
) -> impl IntoView {
    let visible = move || {
        accounts
            .get()
            .into_iter()
            .filter(|a| a.fields.is_active && filter.run(a.clone()))
            .collect::<Vec<_>>()
    };
    // Para birimi ya da yöntem değişince eski seçim görünmez kalır ama gönderilirdi:
    // TL masraf EUR hesabından ödenmiş görünürdü. Liste yüklendiyse seçim boşaltılır.
    Effect::new(move || {
        if disabled.get() || accounts.with(Vec::is_empty) {
            return;
        }
        if let Some(id) = selected.get()
            && !visible().iter().any(|a| a.id == id)
        {
            selected.set(None);
        }
    });
    // Hesaplar yüklendi ama hiçbiri uymuyor (ör. EUR kasası yok): liste boş kalır, kullanıcı
    // nedenini bilmez. Liste yüklenirken boş olduğundan uyarı yalnız yüklü listede çıkar.
    let none_fits = move || accounts.with(|list| !list.is_empty()) && visible().is_empty();
    let hint = move || {
        let (currencies, kinds) = fitting_kinds(filter);
        let kind_text = match kinds.as_slice() {
            [MoneyAccountKind::Cash] => "kasa",
            [MoneyAccountKind::Bank] => "banka",
            _ => "kasa ya da banka",
        };
        let mut href = "/kasa-banka/yeni".to_owned();
        let mut query = Vec::new();
        if let [currency] = currencies.as_slice() {
            query.push(format!("para={currency}"));
        }
        match kinds.as_slice() {
            [MoneyAccountKind::Cash] => query.push("tur=kasa".to_owned()),
            [MoneyAccountKind::Bank] => query.push("tur=banka".to_owned()),
            _ => {}
        }
        if !query.is_empty() {
            href = format!("{href}?{}", query.join("&"));
        }
        let (sentence, link) = match (empty_hint, currencies.as_slice()) {
            (Some(text), _) => (format!("{text} "), "Hesap açın".to_owned()),
            (None, [currency]) => (
                format!("{currency} {kind_text} hesabı yok. Para birimini değiştirin ya da "),
                format!("{currency} hesabı açın"),
            ),
            (None, _) => (
                format!("Kullanımda {kind_text} hesabı yok. "),
                "Hesap açın".to_owned(),
            ),
        };
        view! {
            <p class="mt-1 text-xs text-amber-800">
                {sentence}
                <A href=href attr:class="font-medium underline">
                    {link}
                </A>
                "."
            </p>
        }
    };
    // Seçili hesabın bakiyesi alanın altında yazar: kullanıcı "kasa eksiye düşer" hatasını
    // görmeden önce kasada ne olduğunu bilir. Bakiyeler okunamazsa satır çıkmaz.
    let balances = LocalResource::new(api_money::account_balances);
    let balance_note = move || {
        let id = selected.get()?;
        let found = balances
            .get()
            .and_then(Result::ok)?
            .into_iter()
            .find(|balance| balance.id == id)?;
        let empty_till = found.kind == MoneyAccountKind::Cash && found.balance <= Decimal::ZERO;
        Some(view! {
            <p
                class="mt-1 text-xs"
                class=("text-slate-600", !empty_till)
                class=("text-amber-800", empty_till)
                data-bakiye=""
            >
                {format!(
                    "Bakiye: {} {}",
                    format::decimal(found.balance, 2),
                    found.currency
                )}
                {empty_till.then_some(". Kasa eksiye düşemez: bu kasadan para çıkmaz.")}
            </p>
        })
    };
    view! {
        <div>
        <Field label error>
            <select
                class=INPUT
                disabled=move || disabled.get()
                aria-invalid=move || if error.with(Option::is_some) { "true" } else { "false" }
                on:change=move |event| selected.set(event_target_value(&event).parse().ok())
            >
                <option value="" selected=move || selected.with(Option::is_none)>"Seçin"</option>
                {move || {
                    visible()
                        .into_iter()
                        .map(|account| {
                            let id = account.id;
                            view! {
                                <option value=id.to_string() selected=move || selected.get() == Some(id)>
                                    {account_label(&account.fields.name, account.fields.currency)}
                                </option>
                            }
                        })
                        .collect_view()
                }}
            </select>
        </Field>
        <Show when=none_fits>{hint}</Show>
        {balance_note}
        </div>
    }
}

/// Para birimi seçimi.
#[component]
pub fn CurrencySelect(
    label: &'static str,
    selected: RwSignal<Currency>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <Field label error=no_error()>
            <select
                class=INPUT
                disabled=move || disabled.get()
                on:change=move |event| {
                    if let Ok(code) = event_target_value(&event).parse() {
                        selected.set(code);
                    }
                }
            >
                {Currency::ALL
                    .into_iter()
                    .map(|code| {
                        view! {
                            <option value=code.to_string() selected=move || selected.get() == code>
                                {code.to_string()}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        </Field>
    }
}

// ---------------------------------------------------------------------------
// İptal bölümü (sayfa içi)
// ---------------------------------------------------------------------------

/// Neden soran iptal bölümü: sayfanın içinde, iptal düğmesinin altında açılır.
/// `on_confirm` nedenle çağrılır; çağıran sunucuya gider ve sonucu `busy`/`error` ile bildirir.
#[component]
pub fn ReasonPanel(
    #[prop(into)] title: String,
    #[prop(into)] explanation: String,
    #[prop(default = "İptal et")] action: &'static str,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    on_confirm: Callback<String>,
    on_close: Callback<()>,
) -> impl IntoView {
    let reason = RwSignal::new(String::new());
    let field_error = RwSignal::new(None::<String>);
    view! {
        <Panel title=title on_close>
            <form
                novalidate
                class="space-y-4 px-5 py-4"
                on:submit=move |event| {
                    event.prevent_default();
                    let text = reason.get_untracked().trim().to_owned();
                    if text.is_empty() {
                        field_error.set(Some("Nedeni yazın.".to_owned()));
                        return;
                    }
                    field_error.set(None);
                    on_confirm.run(text);
                }
            >
                <p class="text-sm text-slate-600">{explanation}</p>
                <Field label="Neden" error=Signal::derive(move || field_error.get())>
                    <input type="text" class=INPUT bind:value=reason autocomplete="off" />
                </Field>
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button
                        type="submit"
                        class=DANGER_BUTTON
                        disabled=move || busy.get()
                    >
                        {action}
                    </button>
                </div>
            </form>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Belge eki
// ---------------------------------------------------------------------------

/// Sunucunun kabul ettiği dosya türleri (`server/src/attachments.rs` ile aynı).
const ATTACHMENT_TYPES: [&str; 5] = [
    "application/pdf",
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/heic",
];

/// En büyük ek: 15 MB (sunucudaki sınırla aynı).
const ATTACHMENT_MAX_BYTES: f64 = 15.0 * 1024.0 * 1024.0;

/// Dosyanın türü; tarayıcı bilmiyorsa (masaüstünde HEIC sık olur) uzantısından.
pub fn attachment_type(file: &web_sys::File) -> String {
    let given = file.type_().to_ascii_lowercase();
    if !given.is_empty() {
        return given;
    }
    let name = file.name().to_ascii_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    match extension {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "heic" => "image/heic",
        _ => "application/octet-stream",
    }
    .to_owned()
}

/// Yüklemeden önce tarayıcıda yapılan denetim. Sunucu sınırı aşan gövdeyi okumadan geri
/// çevirdiği için büyük dosyanın hatası ancak burada anlaşılır bir cümleyle söylenebilir.
fn attachment_problem(file: &web_sys::File) -> Option<String> {
    if file.size() == 0.0 {
        return Some(format!("“{}” boş bir dosya.", file.name()));
    }
    if file.size() > ATTACHMENT_MAX_BYTES {
        return Some(format!(
            "“{}” 15 MB'tan büyük. Daha küçük bir fotoğraf ya da PDF seçin.",
            file.name()
        ));
    }
    if !ATTACHMENT_TYPES.contains(&attachment_type(file).as_str()) {
        return Some(format!(
            "“{}” eklenemez: yalnızca PDF ya da fotoğraf (JPEG, PNG, WebP, HEIC) eklenir.",
            file.name()
        ));
    }
    None
}

/// Kaydın ekleri: liste, aç, yükle (fotoğraf ya da PDF, en çok 15 MB). Yükleme düğmesi
/// görünür bir düğmedir ("Fotoğraf ya da PDF ekle"); telefonda kamera da önerilir. Yükleme
/// hatası kutunun içinde kalır (kısa bildirim gibi kaybolmaz); liste okunamazsa "Ek yok"
/// denmez.
#[component]
pub fn Attachments(entity_type: &'static str, entity_id: Uuid) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let list = LocalResource::new(move || api_money::attachments(entity_type, entity_id));
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let input_ref = NodeRef::<leptos::html::Input>::new();
    let clear_input = move || {
        if let Some(input) = input_ref.get_untracked() {
            input.set_value("");
        }
    };
    let upload = move |_| {
        let Some(input) = input_ref.get_untracked() else {
            return;
        };
        let Some(files) = input.files() else { return };
        let Some(file) = files.get(0) else { return };
        let file: web_sys::File = file.unchecked_into();
        if let Some(problem) = attachment_problem(&file) {
            error.set(Some(problem));
            clear_input();
            return;
        }
        error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api_money::upload_attachment(Uuid::now_v7(), entity_type, entity_id, &file).await
            {
                Ok(saved) => {
                    toasts.show(format!("Belge eklendi: {}", saved.file_name));
                    list.refetch();
                }
                Err(failure) => {
                    // Doğrulama hatasında başlık genel bir cümle; asıl neden alanlarda.
                    let reasons = failure
                        .field_errors()
                        .iter()
                        .map(|e| e.message.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let message = if reasons.is_empty() {
                        failure.message()
                    } else {
                        reasons
                    };
                    error.set(Some(format!("“{}” eklenemedi: {message}", file.name())));
                }
            }
            clear_input();
            busy.set(false);
        });
    };
    view! {
        <div class="rounded-lg border border-slate-200 px-3 py-2">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <span class="text-sm font-medium text-slate-700">"Belge ekleri"</span>
                // Dosya kutusu gizli; görünen, onun düğmesidir. `image/*` telefonda kamerayı da
                // önerir; desteklenmeyen tür yüklenmeden önce söylenir.
                <label
                    class="inline-flex min-h-10 cursor-pointer items-center gap-1.5 rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 focus-within:ring-2 focus-within:ring-sky-600"
                    class=("opacity-60", move || busy.get())
                >
                    <svg viewBox="0 0 20 20" class="h-5 w-5 shrink-0" fill="none" stroke="currentColor" stroke-width="1.5"
                        stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="M3 6.5h3l1.5-2h5L14 6.5h3v9H3z" />
                        <circle cx="10" cy="10.5" r="2.75" />
                    </svg>
                    "Fotoğraf ya da PDF ekle"
                    <input
                        type="file"
                        aria-label="Belge ekle"
                        node_ref=input_ref
                        accept=format!("image/*,{},.heic", ATTACHMENT_TYPES.join(","))
                        disabled=move || busy.get()
                        on:change=upload
                        class="sr-only"
                    />
                </label>
            </div>
            <Show when=move || busy.get()>
                <p class="mt-1 text-sm text-slate-500">"Yükleniyor…"</p>
            </Show>
            <div class="mt-1">
                <ErrorAlert message=error />
            </div>
            <ul class="mt-1 text-sm">
                {move || {
                    let items: Vec<Attachment> = match list.get() {
                        None => {
                            return view! { <li class="text-slate-500">"Yükleniyor…"</li> }.into_any();
                        }
                        Some(Err(failure)) => {
                            return view! {
                                <li role="alert" class="text-red-700">
                                    {format!("Ekler okunamadı: {}", failure.message())}
                                </li>
                            }
                            .into_any();
                        }
                        Some(Ok(items)) => items,
                    };
                    if items.is_empty() {
                        return view! { <li class="text-slate-500">"Ek yok."</li> }.into_any();
                    }
                    items
                        .into_iter()
                        .map(|item| {
                            let href = format!("/api/v1/attachments/{}/file", item.id);
                            view! {
                                <li class="flex justify-between gap-2 py-0.5">
                                    <a href=href target="_blank" rel="noopener" class="text-sky-800 hover:underline">
                                        {item.file_name}
                                    </a>
                                    <span class="text-xs text-slate-500">
                                        {format!("{} · {}", item.uploaded_at, item.uploaded_by)}
                                    </span>
                                </li>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </ul>
        </div>
    }
}

/// İkincil düğmenin küçük hali.
pub const SMALL_BUTTON: &str = "rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium hover:bg-slate-50 disabled:opacity-60";

#[allow(dead_code)]
const _PRIMARY: &str = PRIMARY_BUTTON;
