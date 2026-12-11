//! Teklif ve proforma sayfaları (Faz 3 3.1): liste, taslak editörü ve gönderilmiş teklifin
//! görünümü (durum düğmeleri, PDF, paylaşma, faturaya dönüştürme).
//!
//! Liste kartlarla dizilir (telefonda da bütün bilgiler görünür); kartın tamamı teklifi açar.
//! Editör satış faturasının satır editörünü, ürün seçimini ve fiyat önerisini kullanır
//! (`sales_invoice`); parti seçimi yoktur, teklif stok düşürmez. Görünüm telefonda da okunur:
//! dar ekranda kalemler tablo yerine alt alta kartlar olarak dizilir. Onaylar ve küçük formlar
//! (gönderme, ret, faturaya dönüştürme) sayfanın içinde, ilgili düğmelerin yanında açılır.

use dirhem_api_types::{
    Lookups, Party, Permission, Product, Quote, QuoteInput, QuoteKind, QuoteLine, QuoteLineInput,
    QuoteStatus, QuoteSummary, SalesLine, SalesLineInput,
};
use dirhem_domain::invoice::{self, Line, LineAmounts, Totals};
use dirhem_domain::{Currency, Money, VatRate, format};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use time::Duration;
use uuid::Uuid;

use crate::api;
use crate::api_quotes;
use crate::history::CardHistory;
use crate::sales_invoice::{
    CustomerChoice, CustomerPicker, LineRow, LineState, ProductPicker, TotalsBox, iso, parse_iso,
    preset_customer, today,
};
use crate::sales_list::status_badge;
use crate::share::{SharePdf, file_safe};
use crate::ui::{
    ACTION_BAR, BackLink, CARD_LINK, CARD_LIST, ConfirmButton, EmptyState, ErrorAlert, Field,
    FilterField, INPUT, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON, PageHeader, Panel,
    SECONDARY_BUTTON, TD, TH, THEAD, Toasts, Unsaved, UnsavedGuard, can, sized_input,
};

/// Yeni teklifin geçerlilik süresi (gün). Taslakta değiştirilir.
const DEFAULT_VALID_DAYS: i64 = 30;

/// Teklifin durum rozeti.
pub fn quote_badge(status: QuoteStatus) -> impl IntoView {
    let colors = match status {
        QuoteStatus::Draft => "bg-amber-100 text-amber-900",
        QuoteStatus::Sent => "bg-sky-50 text-sky-800",
        QuoteStatus::Accepted => "bg-emerald-50 text-emerald-800",
        QuoteStatus::Rejected => "bg-red-50 text-red-800",
        QuoteStatus::Invoiced => "bg-slate-100 text-slate-600",
    };
    view! {
        <span class=format!("ml-2 inline-block rounded px-1.5 py-0.5 text-xs font-normal {colors}")>
            {status.label()}
        </span>
    }
}

/// "Süresi geçti" rozeti.
fn expired_badge() -> impl IntoView {
    view! {
        <span class="ml-2 inline-block rounded bg-amber-100 px-1.5 py-0.5 text-xs font-normal text-amber-900">
            "süresi geçti"
        </span>
    }
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// Sunucunun bir seferde verdiği en çok teklif.
const LIST_LIMIT: usize = 500;

#[component]
pub fn QuotesList() -> impl IntoView {
    let search = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let kind = RwSignal::new(String::new());
    let quotes = LocalResource::new(move || {
        let (search, status, kind) = (search.get(), status.get(), kind.get());
        async move { api_quotes::quotes(search, status, kind).await }
    });
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/teklifler/yeni", Default::default()));
    // Arama ya da süzgeç listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || {
        !search.with(|s| s.trim().is_empty())
            || !status.with(String::is_empty)
            || !kind.with(String::is_empty)
    };
    let clear = move |_| {
        search.set(String::new());
        status.set(String::new());
        kind.set(String::new());
    };

    view! {
        <PageHeader
            title="Teklifler"
            lead="Müşterilere verilen teklif ve proformalar. Teklif stoğu ve hesapları etkilemez; kabul edilince faturaya dönüştürülür."
            action="Yeni teklif"
            show_action=true
            on_action=open_new
        />

        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Numara ya da müşteri"
                aria-label="Tekliflerde ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-xs")
            />
            <FilterField label="Durum">
                <select
                    class=sized_input("w-44")
                    prop:value=move || status.get()
                    on:change=move |event| status.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    {QuoteStatus::ALL
                        .into_iter()
                        .map(|s| view! { <option value=s.as_str()>{status_filter_label(s)}</option> })
                        .collect_view()}
                </select>
            </FilterField>
            <FilterField label="Tür">
                <select
                    class=sized_input("w-44")
                    prop:value=move || kind.get()
                    on:change=move |event| kind.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    <option value="quote">"Teklifler"</option>
                    <option value="proforma">"Proformalar"</option>
                </select>
            </FilterField>
        </div>

        {move || {
            let list = match quotes.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu aramaya ve süzgece uyan teklif yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Henüz teklif yok."
                            hint="\"Yeni teklif\" ile ilkini hazırlayın."
                        />
                    }
                        .into_any()
                };
            }
            let count = if list.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} teklif gösteriliyor; aramayı ya da süzgeci daraltın.")
            } else {
                format!("{} teklif", list.len())
            };
            view! {
                <ul class=CARD_LIST aria-label="Teklifler">
                    {list.into_iter().map(|quote| view! { <QuoteCard quote /> }).collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

fn status_filter_label(status: QuoteStatus) -> &'static str {
    match status {
        QuoteStatus::Draft => "Taslaklar",
        QuoteStatus::Sent => "Gönderilenler",
        QuoteStatus::Accepted => "Kabul edilenler",
        QuoteStatus::Rejected => "Reddedilenler",
        QuoteStatus::Invoiced => "Faturalananlar",
    }
}

/// Listedeki teklif: solda numara, durum, müşteri, tarihler ve tür; sağda tutar.
#[component]
fn QuoteCard(quote: QuoteSummary) -> impl IntoView {
    let href = format!("/teklifler/{}", quote.id);
    // Taslağın numarası yoktur: bağlantı "Taslak teklif" der, durum rozeti tekrar edilmez.
    let draft = quote.status == QuoteStatus::Draft;
    let number = quote
        .quote_no
        .clone()
        .unwrap_or_else(|| format!("Taslak {}", kind_text(quote.kind)));
    let rejected = quote.status == QuoteStatus::Rejected;
    let details = [
        Some(format::date(quote.quote_date)),
        quote
            .valid_until
            .map(|date| format!("geçerlilik {}", format::date(date))),
        Some(quote.kind.label().to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    view! {
        <li class=LIST_CARD class=("opacity-60", rejected)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{number}</A>
                {(!draft).then(|| quote_badge(quote.status))}
                {quote.expired.then(expired_badge)}
                <p class="mt-0.5 text-sm text-slate-700">{quote.customer_name}</p>
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {format!("{} {}", format::decimal(quote.gross_amount, 2), quote.currency)}
                </p>
                <p class="text-xs text-slate-500">{format!("{} kalem", quote.line_count)}</p>
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Sayfa
// ---------------------------------------------------------------------------

/// `/teklifler/yeni` ya da `/teklifler/{id}`.
#[component]
pub fn QuotePage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/teklifler/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! { <Editor initial=None /> }.into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <Loader id /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Teklif bulunamadı."</p> }.into_any(),
        },
    }
}

#[component]
fn Loader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Quote, String>>);
    spawn_local(async move {
        state.set(Some(api_quotes::quote(id).await.map_err(|e| e.message())));
    });
    let replace = Callback::new(move |quote: Quote| state.set(Some(Ok(quote))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! { <LoadError message /> }.into_any(),
        Some(Ok(quote)) if quote.status == QuoteStatus::Draft => {
            view! { <Editor initial=Some(quote) on_sent=replace /> }.into_any()
        }
        Some(Ok(quote)) => view! { <QuoteView quote on_changed=replace /> }.into_any(),
    }
}

/// Satır editörü satış satırıyla çalışır; teklif satırı ona çevrilir.
fn as_sales_line(line: &QuoteLine) -> SalesLine {
    let input = &line.input;
    SalesLine {
        input: SalesLineInput {
            id: input.id,
            product_id: input.product_id,
            description: input.description.clone(),
            quantity: input.quantity,
            unit_price: input.unit_price,
            discount_percent: input.discount_percent,
            vat_percent: input.vat_percent,
            lots: Vec::new(),
        },
        product_code: line.product_code.clone(),
        net_amount: line.net_amount,
        vat_amount: line.vat_amount,
        issued: Vec::new(),
        pending_quantity: 0,
    }
}

fn kind_text(kind: QuoteKind) -> &'static str {
    match kind {
        QuoteKind::Quote => "teklif",
        QuoteKind::Proforma => "proforma",
    }
}

// ---------------------------------------------------------------------------
// Editör (taslak)
// ---------------------------------------------------------------------------

#[component]
fn Editor(
    initial: Option<Quote>,
    #[prop(optional)] on_sent: Option<Callback<Quote>>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_cards = can(Permission::CardWrite);

    let id = initial.as_ref().map_or_else(Uuid::now_v7, |q| q.id);
    let revises_no = initial.as_ref().and_then(|q| q.revises_no.clone());
    let saved_once = RwSignal::new(initial.is_some());
    let kind = RwSignal::new(initial.as_ref().map_or(QuoteKind::Quote, |q| q.kind));
    let customer = RwSignal::new(initial.as_ref().map(|q| CustomerChoice {
        id: q.customer_id,
        name: q.customer_name.clone(),
        discount: Decimal::ZERO,
        term_days: None,
    }));
    let currency = RwSignal::new(initial.as_ref().map_or(Currency::Eur, |q| q.currency));
    let quote_date = RwSignal::new(iso(initial.as_ref().map_or_else(today, |q| q.quote_date)));
    let valid_until = RwSignal::new(match &initial {
        Some(quote) => quote.valid_until.map(iso).unwrap_or_default(),
        None => iso(today() + Duration::days(DEFAULT_VALID_DAYS)),
    });
    let notes = RwSignal::new(
        initial
            .as_ref()
            .and_then(|q| q.notes.clone())
            .unwrap_or_default(),
    );
    let lines = RwSignal::new(
        initial
            .as_ref()
            .map(|q| {
                q.lines
                    .iter()
                    .map(|line| LineState::from_saved(&as_sales_line(line)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let focus_line = RwSignal::new(None::<Uuid>);
    let confirm_send = RwSignal::new(false);
    let send_error = RwSignal::new(None::<String>);
    let search_ref = NodeRef::<html::Input>::new();
    // Kaydedilmemiş değişiklik: alanlara yazılınca `UnsavedGuard`, kalem eklenip silinince ve
    // müşteri seçilince burası işaretler; kaydedince temizlenir.
    let unsaved = expect_context::<Unsaved>();
    // Gönderme onayı kaydedilmiş taslağa göredir: taslak değişirse kapanır, yeniden istenir.
    Effect::new(move |_| {
        if unsaved.dirty.get() {
            confirm_send.set(false);
        }
    });

    // Kayıtlı taslağın müşterisinin varsayılanları (iskonto) karttan alınır.
    if let Some(choice) = customer.get_untracked() {
        spawn_local(async move {
            if let Ok(party) = api::party(choice.id).await {
                customer.set(Some(CustomerChoice::from_party(&party)));
            }
        });
    }

    let lookups = LocalResource::new(api::lookups);
    let settings = LocalResource::new(api::settings);
    let invoice_lines = move || {
        settings
            .get()
            .and_then(Result::ok)
            .map_or(15, |s| s.fields.invoice_max_lines as usize)
    };
    // Teklifin PDF'inde TL karşılığı yazmaz; ekranda da gösterilmez.
    let no_rate = LocalResource::new(|| async { None });

    let totals = Memo::new(move |_| -> Option<Totals> {
        let currency = currency.get();
        let amounts: Vec<LineAmounts> =
            lines.with(|list| list.iter().filter_map(|l| l.amounts(currency)).collect());
        invoice::totals(currency, &amounts).ok()
    });
    let line_count = move || lines.with(Vec::len);

    // Ürünler eklenir: KDV ürünün oranı, iskonto müşterinin, fiyat öneriden (satış ekranıyla
    // aynı). Satırların sinyalleri editörün sahipliğinde oluşturulur.
    let owner = Owner::current();
    let add_products = Callback::new(move |products: Vec<Product>| {
        let Some(choice) = customer.get_untracked() else {
            return;
        };
        let rates = lookups.get_untracked().and_then(Result::ok);
        let build = || -> Vec<LineState> {
            products
                .iter()
                .map(|product| {
                    let vat = rates
                        .as_ref()
                        .and_then(|l: &Lookups| {
                            l.tax_rates
                                .iter()
                                .find(|r| r.id == product.fields.tax_rate_id)
                        })
                        .map_or(Decimal::ZERO, |r| r.percent);
                    LineState::from_product(product, vat, choice.discount)
                })
                .collect()
        };
        let added: Vec<LineState> = match &owner {
            Some(owner) => owner.with(build),
            None => build(),
        };
        let quote_currency = currency.get_untracked();
        for line in &added {
            let line = line.clone();
            spawn_local(async move {
                if let Ok(Some(suggestion)) =
                    api::price_suggestion(choice.id, line.product_id, quote_currency).await
                {
                    if line.unit_price.get_untracked().trim().is_empty() {
                        line.unit_price
                            .set(format::unit_price(suggestion.unit_price));
                    }
                    line.suggestion.set(Some(suggestion));
                }
            });
        }
        if let Some(first) = added.first() {
            focus_line.set(Some(first.id));
        }
        lines.update(|list| list.extend(added));
        unsaved.dirty.set(true);
    });
    let remove_line = Callback::new(move |line_id: Uuid| {
        lines.update(|list| list.retain(|l| l.id != line_id));
        unsaved.dirty.set(true);
    });
    let focus_search = Callback::new(move |()| {
        if let Some(input) = search_ref.get_untracked() {
            let _ = input.focus();
        }
    });

    // Taslağı kaydeder; başarıda kaydedilen teklifi döndürür.
    let save = move || async move {
        general.set(None);
        let Some(choice) = customer.get_untracked() else {
            general.set(Some("Müşteri seçin.".to_owned()));
            return None;
        };
        let Some(date) = parse_iso(&quote_date.get_untracked()) else {
            general.set(Some("Teklif tarihini seçin.".to_owned()));
            return None;
        };
        let until = valid_until.get_untracked();
        let until = if until.trim().is_empty() {
            None
        } else {
            match parse_iso(&until) {
                Some(until) => Some(until),
                None => {
                    general.set(Some("Geçerlilik tarihi okunamadı.".to_owned()));
                    return None;
                }
            }
        };
        let list = lines.get_untracked();
        let read: Vec<Option<SalesLineInput>> = list.iter().map(LineState::read).collect();
        if read.iter().any(Option::is_none) {
            general.set(Some(
                "Bazı satırlarda düzeltilmesi gereken yerler var.".to_owned(),
            ));
            return None;
        }
        let input = QuoteInput {
            kind: kind.get_untracked(),
            customer_id: choice.id,
            quote_date: date,
            valid_until: until,
            currency: currency.get_untracked(),
            notes: Some(notes.get_untracked()).filter(|n| !n.trim().is_empty()),
            lines: read
                .into_iter()
                .flatten()
                .map(|line| QuoteLineInput {
                    id: line.id,
                    product_id: line.product_id,
                    description: line.description,
                    quantity: line.quantity,
                    unit_price: line.unit_price,
                    discount_percent: line.discount_percent,
                    vat_percent: line.vat_percent,
                })
                .collect(),
        };
        busy.set(true);
        let result = api_quotes::save_quote(id, &input).await;
        busy.set(false);
        match result {
            Ok(saved) => {
                if !saved_once.get_untracked() {
                    saved_once.set(true);
                    // Adres kalıcı olsun (yenileyince taslak açılsın) ama sayfa yeniden kurulmasın.
                    if let Ok(history) = window().history() {
                        let _ = history.replace_state_with_url(
                            &leptos::wasm_bindgen::JsValue::NULL,
                            "",
                            Some(&format!("/teklifler/{id}")),
                        );
                    }
                }
                unsaved.dirty.set(false);
                Some(saved)
            }
            Err(error) => {
                for field_error in error.field_errors() {
                    let index = field_error
                        .field
                        .strip_prefix("lines[")
                        .and_then(|rest| rest.strip_suffix(']'))
                        .and_then(|n| n.parse::<usize>().ok());
                    if let Some(line) = index.and_then(|i| list.get(i)) {
                        line.error.set(Some(field_error.message.clone()));
                    }
                }
                let detail = error
                    .field_errors()
                    .iter()
                    .filter(|e| !e.field.starts_with("lines["))
                    .map(|e| e.message.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                general.set(Some(if detail.is_empty() {
                    error.message()
                } else {
                    detail
                }));
                None
            }
        }
    };

    let on_save = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            if save().await.is_some() {
                toasts.show("Taslak kaydedildi.");
            }
        });
    };
    let on_send = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            if save().await.is_some() {
                send_error.set(None);
                confirm_send.set(true);
            }
        });
    };
    let sent = Callback::new(move |quote: Quote| {
        confirm_send.set(false);
        // Dirhem teklifi kendisi göndermez; yalnızca işaretler.
        toasts.show(format!(
            "Gönderildi olarak işaretlendi: {}",
            quote.quote_no.clone().unwrap_or_default()
        ));
        match on_sent {
            Some(callback) => callback.run(quote),
            None => navigate(&format!("/teklifler/{}", quote.id), Default::default()),
        }
    });
    let do_send = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        send_error.set(None);
        spawn_local(async move {
            let result = api_quotes::send_quote(id).await;
            busy.set(false);
            match result {
                Ok(quote) => sent.run(quote),
                // Hata onay bölümünde, düğmenin yanında görünür.
                Err(error) => send_error.set(Some(
                    error
                        .field_errors()
                        .first()
                        .map_or_else(|| error.message(), |e| e.message.clone()),
                )),
            }
        });
    };
    let go_list = Callback::new({
        let navigate = use_navigate();
        move |()| navigate("/teklifler", Default::default())
    });
    let delete = Callback::new(move |()| {
        unsaved.dirty.set(false);
        if !saved_once.get_untracked() {
            go_list.run(());
            return;
        }
        spawn_local(async move {
            match api_quotes::delete_quote(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    go_list.run(());
                }
                Err(error) => general.set(Some(error.message())),
            }
        });
    });

    let customer_picked = Callback::new(move |party: Party| {
        let choice = CustomerChoice::from_party(&party);
        // Para birimi karttan gelir; satır eklendiyse kullanıcının seçimi korunur.
        if lines.with_untracked(Vec::is_empty)
            && let Some(own) = party.fields.default_currency
        {
            currency.set(own);
        }
        customer.set(Some(choice));
        unsaved.dirty.set(true);
    });
    // Cari sayfasındaki bağlantı (`/teklifler/yeni?cari=<id>`) müşteriyi seçili açar.
    // Kullanıcı henüz bir şey yazmadığı için taslak değişmiş sayılmaz.
    if initial.is_none()
        && let Some(wanted) = preset_customer()
    {
        spawn_local(async move {
            if let Ok(party) = api::party(wanted).await
                && party.fields.is_customer
                && customer.with_untracked(Option::is_none)
            {
                if let Some(own) = party.fields.default_currency {
                    currency.set(own);
                }
                customer.set(Some(CustomerChoice::from_party(&party)));
            }
        });
    }
    let no_error = Signal::derive(|| None::<String>);
    let pdf_url = api_quotes::quote_pdf_url(id);

    view! {
        <UnsavedGuard>
        <BackLink href="/teklifler" label="Teklifler" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                // İlk kayıttan sonra yeni teklif de taslaktır (yenileyince de böyle görünür);
                // "Taslak teklif" başlığı durumu zaten söyler, rozet yalnız yenide.
                {move || {
                    let noun = kind_text(kind.get());
                    if saved_once.get() { format!("Taslak {noun}") } else { format!("Yeni {noun}") }
                }}
                {move || (!saved_once.get()).then(|| quote_badge(QuoteStatus::Draft))}
            </h1>
        </div>
        {revises_no.clone().map(|no| view! {
            <p class=format!("{NOTE_BOX} mt-3 max-w-3xl")>
                {format!(
                    "Bu taslak {no} teklifinin yeni sürümüdür. Kalemleri, fiyatları ve iskontoyu değiştirin. Gönderince yeni numara alır ve {no} kapanır."
                )}
            </p>
        })}

        <section class="mt-4 grid gap-4 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-2 lg:grid-cols-4">
            <div class="sm:col-span-2">
                <CustomerPicker selected=customer on_pick=customer_picked />
            </div>
            <Field label="Tür" error=no_error>
                <select
                    class=INPUT
                    on:change=move |event| {
                        if let Some(value) = QuoteKind::from_db(&event_target_value(&event)) {
                            kind.set(value);
                        }
                    }
                >
                    {QuoteKind::ALL
                        .into_iter()
                        .map(|value| {
                            view! {
                                <option value=value.as_str() selected=move || kind.get() == value>
                                    {value.label()}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Field>
            <Field label="Para birimi" error=no_error>
                <select
                    class=INPUT
                    on:change=move |event| {
                        if let Ok(code) = event_target_value(&event).parse() {
                            currency.set(code);
                        }
                    }
                >
                    {Currency::ALL
                        .into_iter()
                        .map(|code| {
                            view! {
                                <option value=code.code() selected=move || currency.get() == code>
                                    {code.code()}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Field>
            <Field label="Teklif tarihi" error=no_error>
                <input type="date" bind:value=quote_date class=INPUT />
            </Field>
            <Field label="Geçerlilik tarihi" error=no_error>
                <input type="date" bind:value=valid_until class=INPUT />
            </Field>
            <Field label="Not (teklife basılır)" error=no_error class="sm:col-span-2">
                <textarea rows="2" bind:value=notes maxlength="2000" class=INPUT></textarea>
            </Field>
        </section>

        <section class="mt-4 rounded-xl bg-white p-4 shadow-sm">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Kalemler"</h2>
                <span class="text-sm text-slate-500">{move || format!("{} kalem", line_count())}</span>
            </div>
            <Show when=move || { line_count() > invoice_lines() }>
                <p class="mt-2 text-sm text-amber-800">
                    {move || format!(
                        "Bir faturaya en çok {} kalem sığar. Teklif faturaya dönüştürülünce fazla kalemler ikinci faturaya alınmalı.",
                        invoice_lines()
                    )}
                </p>
            </Show>

            <div class="mt-3 space-y-3">
                <For each=move || lines.get() key=|line| line.id let:line>
                    <LineRow
                        line
                        lines
                        currency
                        customer
                        lookups
                        focus_line
                        can_cards
                        on_remove=remove_line
                        on_next=focus_search
                        for_quote=true
                    />
                </For>
                <Show when=move || lines.with(Vec::is_empty)>
                    <p class="text-sm text-slate-500">
                        {move || if customer.with(Option::is_none) {
                            "Önce müşteriyi seçin, sonra ürün ekleyin."
                        } else {
                            "Ürün arayın; birden fazlasını işaretleyip birlikte ekleyebilirsiniz."
                        }}
                    </p>
                </Show>
            </div>

            <div class="mt-4">
                <ProductPicker
                    input_ref=search_ref
                    disabled=Signal::derive(move || customer.with(Option::is_none))
                    on_add=add_products
                />
            </div>
        </section>

        <section class="mt-4 flex flex-wrap items-start justify-between gap-4">
            <div class="min-w-0 flex-1">
                <ErrorAlert message=general />
                <p class="mt-2 text-sm text-slate-600">
                    "Teklif stok düşürmez, muhasebe kaydı oluşturmaz. Gönderildi olarak işaretlenince numara alır ve değiştirilemez."
                </p>
            </div>
            <TotalsBox totals currency rate=no_rate />
        </section>

        // Az kullanılan işlemler çubuğun üstünde, ayrı satırda durur: telefonda çubuk tek satır
        // kalır (`ui::ACTION_BAR`).
        <div class="mt-4 flex flex-wrap items-center justify-end gap-3">
            <ConfirmButton
                label="Taslağı sil"
                question="Bu taslak silinecek; geri getirilemez. Numara almadığı için seride boşluk kalmaz."
                confirm="Sil"
                danger=true
                on_confirm=delete
            />
            <Show when=move || saved_once.get()>
                <a href=pdf_url.clone() target="_blank" rel="noopener" class=SECONDARY_BUTTON>
                    "PDF ön izleme"
                </a>
            </Show>
        </div>

        // Gönderme onayı sayfanın içinde, işlem düğmelerinin hemen üstünde açılır.
        <Show when=move || confirm_send.get()>
            // Buradaki düğmeler taslağı değiştirmez.
            <div data-no-dirty>
                <Panel
                    title=Signal::derive(move || format!("{} gönderildi olarak işaretlensin mi?", kind.get().label()))
                    on_close=Callback::new(move |()| confirm_send.set(false))
                >
                    <div class="space-y-4 px-5 py-4 text-sm">
                        <p>
                            {move || format!(
                                "{} numara alacak ve bundan sonra değiştirilemeyecek; bu geri alınamaz. Değişiklik gerekirse \"Düzenle\" ile yeni sürümünü açarsınız.",
                                kind.get().label()
                            )}
                        </p>
                        <p class="text-slate-600">
                            "Numaralı PDF için önce işaretleyin, sonra PDF'i müşteriye gönderin."
                        </p>
                        <ErrorAlert message=send_error />
                        <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                            <button type="button" class=SECONDARY_BUTTON on:click=move |_| confirm_send.set(false)>
                                "Vazgeç"
                            </button>
                            <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=do_send>
                                "Gönderildi olarak işaretle"
                            </button>
                        </div>
                    </div>
                </Panel>
            </div>
        </Show>

        <div class=ACTION_BAR>
            <button type="button" class=SECONDARY_BUTTON data-kaydet="" disabled=move || busy.get() on:click=on_save>
                {move || if busy.get() { "Kaydediliyor…" } else { "Taslağı kaydet" }}
            </button>
            // Onay bölümü açıkken işaretleme düğmesi oradadır.
            <Show when=move || !confirm_send.get()>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get() || lines.with(Vec::is_empty)
                    on:click=on_send
                >
                    "Gönderildi olarak işaretle…"
                </button>
            </Show>
        </div>
        </UnsavedGuard>
    }
}

// ---------------------------------------------------------------------------
// Görünüm (gönderilmiş, kabul, ret, faturalandı)
// ---------------------------------------------------------------------------

/// Teklifin satırlarından toplamlar: ara toplam, iskonto, oran bazında KDV.
fn quote_totals(quote: &Quote) -> Option<Totals> {
    let amounts: Option<Vec<LineAmounts>> = quote
        .lines
        .iter()
        .map(|line| {
            let input = &line.input;
            Line {
                quantity: input.quantity,
                unit_price: input.unit_price,
                discount_percent: input.discount_percent,
                vat_rate: VatRate::from_percent(input.vat_percent).ok()?,
            }
            .amounts(quote.currency)
            .ok()
        })
        .collect();
    invoice::totals(quote.currency, &amounts?).ok()
}

#[component]
fn QuoteView(quote: Quote, on_changed: Callback<Quote>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let id = quote.id;
    let status = quote.status;
    let currency = quote.currency;
    let number = quote.quote_no.clone().unwrap_or_default();
    let title = format!("{} {number}", quote.kind.label());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let rejecting = RwSignal::new(false);
    let converting = RwSignal::new(false);
    let can_invoice = quote.can_invoice();
    let can_accept = matches!(status, QuoteStatus::Sent | QuoteStatus::Rejected);
    let can_reject = matches!(status, QuoteStatus::Sent | QuoteStatus::Accepted);
    let orphan = status == QuoteStatus::Invoiced && !quote.has_live_invoice();
    let pdf_url = api_quotes::quote_pdf_url(id);
    let file_name = format!("{number}-{}.pdf", file_safe(&quote.customer_name));

    let accept = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match api_quotes::accept_quote(id).await {
                Ok(updated) => {
                    toasts.show("Kabul edildi olarak işaretlendi.");
                    on_changed.run(updated);
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    };
    let copy = {
        let navigate = navigate.clone();
        move |_| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            let new_id = Uuid::now_v7();
            let navigate = navigate.clone();
            spawn_local(async move {
                match api_quotes::copy_quote(id, new_id, false).await {
                    Ok(draft) => {
                        toasts.show("Kopya taslak olarak açıldı.");
                        navigate(&format!("/teklifler/{}", draft.id), Default::default());
                    }
                    Err(error) => problem.set(Some(error.message())),
                }
                busy.set(false);
            });
        }
    };
    // "Düzenle": gönderilmiş teklif değişmez; yeni sürümü taslak olarak açılır.
    let can_revise = quote.can_revise();
    let revise = {
        let navigate = navigate.clone();
        move |_| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            let new_id = Uuid::now_v7();
            let navigate = navigate.clone();
            spawn_local(async move {
                match api_quotes::copy_quote(id, new_id, true).await {
                    Ok(draft) => {
                        toasts.show("Yeni sürüm taslak olarak açıldı.");
                        navigate(&format!("/teklifler/{}", draft.id), Default::default());
                    }
                    Err(error) => problem.set(Some(error.message())),
                }
                busy.set(false);
            });
        }
    };

    let totals = quote_totals(&quote);
    let money = move |amount: Decimal| format!("{} {currency}", format::decimal(amount, 2));
    let line_count = quote.lines.len();
    let expired = quote.expired;
    let decision = match (status, &quote.decided_at) {
        (QuoteStatus::Rejected, Some(at)) => Some(format!("Reddedildi · {at}")),
        (QuoteStatus::Accepted | QuoteStatus::Invoiced, Some(at)) => {
            Some(format!("Kabul edildi · {at}"))
        }
        _ => None,
    }
    .map(|text| match &quote.decided_by {
        Some(by) => format!("{text} · {by}"),
        None => text,
    });

    view! {
        <BackLink href="/teklifler" label="Teklifler" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {title.clone()}
                {quote_badge(status)}
                {expired.then(expired_badge)}
            </h1>
        </div>

        <div class="mt-3 flex flex-wrap items-start gap-2">
            <Show when=move || can_invoice>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get()
                    on:click=move |_| {
                        rejecting.set(false);
                        converting.set(true);
                    }
                >
                    "Faturaya dönüştür"
                </button>
            </Show>
            <Show when=move || can_revise>
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=revise.clone()>
                    "Düzenle"
                </button>
            </Show>
            <Show when=move || can_accept>
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=accept>
                    "Kabul edildi"
                </button>
            </Show>
            <Show when=move || can_reject>
                <button
                    type="button"
                    class=SECONDARY_BUTTON
                    disabled=move || busy.get()
                    on:click=move |_| {
                        converting.set(false);
                        rejecting.set(true);
                    }
                >
                    "Reddedildi"
                </button>
            </Show>
            <a href=pdf_url.clone() target="_blank" rel="noopener" class=SECONDARY_BUTTON>"PDF"</a>
            <SharePdf url=pdf_url.clone() file_name title=title.clone() />
            <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=copy>
                "Kopyala"
            </button>
        </div>
        // Dönüştürme ve ret bölümleri sayfanın içinde, düğmelerin hemen altında açılır.
        <Show when=move || converting.get()>
            <ConvertPanel
                id
                line_count
                expired
                on_close=Callback::new(move |()| converting.set(false))
            />
        </Show>
        <Show when=move || rejecting.get()>
            <RejectPanel
                id
                on_close=Callback::new(move |()| rejecting.set(false))
                on_done=Callback::new(move |updated: Quote| {
                    rejecting.set(false);
                    toasts.show("Reddedildi olarak işaretlendi.");
                    on_changed.run(updated);
                })
            />
        </Show>
        <div class="mt-2">
            <ErrorAlert message=problem />
        </div>

        <section class="mt-4 grid gap-x-6 gap-y-2 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-3">
            <p>
                <span class="text-slate-500">"Müşteri: "</span>
                <A href=format!("/cariler/{}", quote.customer_id) attr:class="font-medium text-sky-800 hover:underline">
                    {quote.customer_name.clone()}
                </A>
            </p>
            <p><span class="text-slate-500">"Tarih: "</span>{format::date(quote.quote_date)}</p>
            <p>
                <span class="text-slate-500">"Geçerlilik: "</span>
                {quote.valid_until.map_or_else(|| "—".to_owned(), format::date)}
            </p>
            <p><span class="text-slate-500">"Para birimi: "</span>{currency.code()}</p>
            {quote.sent_at.clone().map(|at| view! {
                <p>
                    <span class="text-slate-500">"Gönderildi: "</span>
                    {match &quote.sent_by {
                        Some(by) => format!("{at} · {by}"),
                        None => at,
                    }}
                </p>
            })}
            {decision.map(|text| view! { <p><span class="text-slate-500">"Karar: "</span>{text}</p> })}
            {quote.reject_reason.clone().map(|reason| view! {
                <p class="text-red-800 sm:col-span-2 lg:col-span-3">
                    <span class="font-medium">"Ret nedeni: "</span>{reason}
                </p>
            })}
            {quote.notes.clone().map(|notes| view! {
                <p class="whitespace-pre-line sm:col-span-2 lg:col-span-3">
                    <span class="text-slate-500">"Not: "</span>{notes}
                </p>
            })}
            {(!quote.invoices.is_empty()).then(|| {
                let invoices = quote.invoices.clone();
                view! {
                    <div class="sm:col-span-2 lg:col-span-3">
                        <span class="text-slate-500">"Fatura: "</span>
                        {invoices
                            .into_iter()
                            .map(|invoice| {
                                let label = invoice
                                    .invoice_no
                                    .clone()
                                    .unwrap_or_else(|| "Taslak fatura".to_owned());
                                view! {
                                    <span class="mr-3 inline-block">
                                        <A href=format!("/satis/{}", invoice.id) attr:class="font-medium text-sky-800 hover:underline">
                                            {label}
                                        </A>
                                        {status_badge(invoice.status)}
                                    </span>
                                }
                            })
                            .collect_view()}
                    </div>
                }
            })}
            {orphan.then(|| view! {
                <p class="text-amber-800 sm:col-span-2 lg:col-span-3">
                    "Faturası silinmiş ya da iptal edilmiş; teklif yeniden faturaya dönüştürülebilir."
                </p>
            })}
        </section>

        // Dar ekranda kalemler kart olarak.
        <ul class="mt-4 divide-y divide-slate-100 rounded-xl bg-white px-4 text-sm shadow-sm sm:hidden">
            {quote
                .lines
                .iter()
                .map(|line| {
                    let input = &line.input;
                    let mut detail = format!(
                        "{} × {}",
                        input.quantity,
                        format::unit_price(input.unit_price)
                    );
                    if !input.discount_percent.is_zero() {
                        detail.push_str(&format!(" · isk. %{}", format::percent(input.discount_percent)));
                    }
                    detail.push_str(&format!(" · KDV %{}", format::percent(input.vat_percent)));
                    view! {
                        <li class="py-3">
                            <div class="flex items-start justify-between gap-3">
                                <span class="min-w-0 font-medium">{input.description.clone()}</span>
                                <span class="whitespace-nowrap tabular-nums">{format::decimal(line.net_amount, 2)}</span>
                            </div>
                            <div class="mt-0.5 flex justify-between gap-3 text-xs text-slate-500">
                                <span class="font-mono">{line.product_code.clone()}</span>
                                <span class="tabular-nums">{detail}</span>
                            </div>
                        </li>
                    }
                })
                .collect_view()}
        </ul>

        <div class="mt-4 hidden overflow-x-auto rounded-xl bg-white shadow-sm sm:block">
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th scope="col" class=TH>"Kalem"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Miktar"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Birim fiyat"</th>
                        <th scope="col" class=format!("{TH} text-right")>"İsk."</th>
                        <th scope="col" class=format!("{TH} text-right")>"KDV"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Tutar"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {quote
                        .lines
                        .iter()
                        .map(|line| {
                            let input = &line.input;
                            view! {
                                <tr class="align-top">
                                    <td class=TD>
                                        <span class="font-medium">{input.description.clone()}</span>
                                        <span class="ml-1 font-mono text-xs text-slate-500">{line.product_code.clone()}</span>
                                    </td>
                                    <td class=format!("{TD} text-right tabular-nums")>{input.quantity}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>{format::unit_price(input.unit_price)}</td>
                                    <td class=format!("{TD} text-right tabular-nums")>
                                        {if input.discount_percent.is_zero() { String::new() } else { format!("%{}", format::percent(input.discount_percent)) }}
                                    </td>
                                    <td class=format!("{TD} text-right tabular-nums")>
                                        {format!("%{}", format::percent(input.vat_percent))}
                                    </td>
                                    <td class=format!("{TD} text-right tabular-nums")>{format::decimal(line.net_amount, 2)}</td>
                                </tr>
                            }
                        })
                        .collect_view()}
                </tbody>
            </table>
        </div>

        <div class="mt-4 flex justify-end">
            <div class="w-full space-y-1 rounded-xl bg-white p-4 text-sm shadow-sm sm:w-80">
                {totals.map(|totals| {
                    let row = move |label: String, value: Money| view! {
                        <div class="flex justify-between">
                            <span class="text-slate-600">{label}</span>
                            <span class="tabular-nums">{money(value.amount())}</span>
                        </div>
                    };
                    view! {
                        {(!totals.discount.is_zero()).then(|| view! {
                            {row("Ara toplam".to_owned(), totals.list)}
                            {row("İskonto".to_owned(), totals.discount)}
                        })}
                        {row("KDV hariç".to_owned(), totals.net)}
                        {totals
                            .vat_by_rate
                            .iter()
                            .map(|(rate, vat)| row(format!("KDV %{}", format::percent(rate.percent())), *vat))
                            .collect_view()}
                    }
                })}
                <div class="flex justify-between border-t border-slate-200 pt-1 font-semibold">
                    <span>"Genel toplam"</span>
                    <span class="tabular-nums">{money(quote.gross_amount)}</span>
                </div>
                <p class="text-xs text-slate-500">{format!("{line_count} kalem")}</p>
            </div>
        </div>

        <div class="mt-4">
            <CardHistory entity_type="quote" entity_id=id />
        </div>
    }
}

/// "Reddedildi" düğmesinin altında açılan bölüm: isteğe bağlı neden.
#[component]
fn RejectPanel(id: Uuid, on_close: Callback<()>, on_done: Callback<Quote>) -> impl IntoView {
    let reason = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        let text = Some(reason.get_untracked().trim().to_owned()).filter(|t| !t.is_empty());
        busy.set(true);
        spawn_local(async move {
            match api_quotes::reject_quote(id, text).await {
                Ok(quote) => on_done.run(quote),
                Err(error) => {
                    problem.set(Some(error.message()));
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <Panel title="Reddedildi olarak işaretle".to_owned() on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p class="text-slate-700">
                    "Müşteri kabul etmedi. Fikrini değiştirirse sonradan \"Kabul edildi\" yapılabilir."
                </p>
                <label class="block space-y-1">
                    <span class="font-medium text-slate-700">"Neden (isteğe bağlı)"</span>
                    <textarea rows="2" maxlength="500" bind:value=reason class=INPUT></textarea>
                </label>
                <ErrorAlert message=problem />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                        "Reddedildi olarak işaretle"
                    </button>
                </div>
            </div>
        </Panel>
    }
}

/// "Faturaya dönüştür" düğmesinin altında açılan bölüm: fatura tarihi ve uyarılar.
#[component]
fn ConvertPanel(
    id: Uuid,
    line_count: usize,
    expired: bool,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    // Aynı bölümden gelen tekrar istek aynı faturayı döndürür (ikinci fatura açılmaz).
    let invoice_id = Uuid::now_v7();
    let date = RwSignal::new(iso(today()));
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let settings = LocalResource::new(api::settings);
    let max_lines = move || {
        settings
            .get()
            .and_then(Result::ok)
            .map_or(15, |s| s.fields.invoice_max_lines as usize)
    };
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        let Some(invoice_date) = parse_iso(&date.get_untracked()) else {
            problem.set(Some("Fatura tarihini seçin.".to_owned()));
            return;
        };
        busy.set(true);
        problem.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api_quotes::convert_quote(id, invoice_id, Some(invoice_date)).await {
                Ok(invoice) => {
                    toasts.show("Taslak fatura açıldı; kontrol edip kesin.");
                    navigate(&format!("/satis/{}", invoice.id), Default::default());
                }
                Err(error) => {
                    problem.set(Some(error.message()));
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <Panel title="Faturaya dönüştür".to_owned() on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p class="text-slate-700">
                    "Aynı müşteri, kalemler, fiyatlar, iskonto, KDV ve para birimiyle taslak satış faturası açılır. \
                     Stok fatura kesilince düşer; partiler SKT'si en yakından seçilir."
                </p>
                {expired.then(|| view! {
                    <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                        "Teklifin geçerlilik süresi geçmiş. Fiyatları faturada kontrol edin."
                    </p>
                })}
                <Show when=move || { line_count > max_lines() }>
                    <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                        {move || format!(
                            "Teklifte {line_count} kalem var; bir faturaya en çok {} kalem sığar. Taslakta fazla kalemleri silip ikinci faturayla kesin.",
                            max_lines()
                        )}
                    </p>
                </Show>
                <Field label="Fatura tarihi" error=Signal::derive(|| None::<String>)>
                    <input type="date" bind:value=date class=sized_input("w-48") />
                </Field>
                <ErrorAlert message=problem />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                        {move || if busy.get() { "Açılıyor…" } else { "Taslak faturayı aç" }}
                    </button>
                </div>
            </div>
        </Panel>
    }
}
