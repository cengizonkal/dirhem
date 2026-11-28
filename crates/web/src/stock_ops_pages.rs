//! Stok işlemleri: sayım (Faz 2 3.10), hediye ve imha (3.9), stoğu bekleyen satışların
//! eşlenmesi (3.8).
//!
//! Pencere (modal) yok: "Yeni sayım", kesinleştirme onayı, iptal ve eşleme sayfanın içinde,
//! ilgili düğmenin ya da kartın altında açılır; stoktan çıkış formu kendi sayfasındadır
//! (`/stok-cikis/yeni`).

use std::collections::HashMap;

use dirhem_api_types::{
    DocumentStatus, IssueKind, IssueLine, LotStock, MatchPendingSale, PendingReason, PendingSale,
    Permission, Product, StockCount, StockCountInput, StockCountLineInput, StockCountSummary,
    StockIssue, StockIssueInput,
};
use dirhem_domain::format;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_buying;
use crate::buying_ui::{
    CANCEL_BUTTON, PartyChoice, PartyPicker, SECTION, SMALL_BUTTON, document_badge, failure_text,
    fix_summary, iso, lot_no_text, lot_text, mark_invalid, parse_iso, product_label, today,
};
use crate::history::CardHistory;
use crate::money_ui::ReasonPanel;
use crate::sales_invoice::ProductPicker;
use crate::ui::{
    ACTION_BAR, AccountantNote, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, EmptyState,
    ErrorAlert, Field, FormErrors, INPUT, LEAD, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON,
    PageHeader, Panel, SECONDARY_BUTTON, Toasts, Tone, Unsaved, UnsavedGuard, can, sized_input,
};

fn no_error() -> Signal<Option<String>> {
    Signal::derive(|| None::<String>)
}

/// Tam sayı (boşsa yok).
fn whole(text: &str) -> Option<u32> {
    let value = format::parse_decimal(text).ok()?;
    value
        .fract()
        .is_zero()
        .then(|| u32::try_from(value).ok())
        .flatten()
}

/// Aramada büyük-küçük harf ve Türkçe harf farkı gözetilmez: "İĞNE" "igne" ile bulunur.
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ı' => 'i',
            'ğ' => 'g',
            'ü' => 'u',
            'ş' => 's',
            'ö' => 'o',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn product_name(product: &Product) -> String {
    let f = &product.fields;
    match &f.brand {
        Some(brand) => format!("{} · {} · {}", f.name, brand, f.code),
        None => format!("{} · {}", f.name, f.code),
    }
}

// ---------------------------------------------------------------------------
// Sayım listesi
// ---------------------------------------------------------------------------

#[component]
pub fn StockCounts() -> impl IntoView {
    let navigate = use_navigate();
    let counts = LocalResource::new(api_buying::stock_counts);
    let starting = RwSignal::new(false);
    let counted_on = RwSignal::new(iso(today()));
    let products = RwSignal::new(Vec::<Product>::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let picker = NodeRef::<html::Input>::new();
    let start = Callback::new(move |()| {
        let Some(date) = parse_iso(&counted_on.get_untracked()) else {
            error.set(Some("Sayım tarihini girin.".to_owned()));
            return;
        };
        error.set(None);
        let ids: Vec<Uuid> = products.with_untracked(|p| p.iter().map(|p| p.id).collect());
        let id = Uuid::now_v7();
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api_buying::start_stock_count(id, date, ids).await {
                Ok(_) => navigate(&format!("/sayim/{id}"), Default::default()),
                Err(failure) => error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    });
    let add_products = Callback::new(move |added: Vec<Product>| {
        products.update(|list| {
            for p in added {
                if !list.iter().any(|x| x.id == p.id) {
                    list.push(p);
                }
            }
        })
    });
    view! {
        <PageHeader
            title="Sayım"
            lead="Depodaki mal sayılır ve kayıttaki stokla karşılaştırılır. Sayım eldeki partilerden başlar; kutular kayıttaki miktarla dolu gelir, farklı olanı düzeltin. Kesinleşince eksik ve fazlalar stoğa düzeltme olarak işlenir."
            action="Yeni sayım"
            show_action=true
            on_action=Callback::new(move |()| {
                error.set(None);
                starting.set(true);
            })
        />
        <AccountantNote text="Sayım noksanı 197 Sayım ve Tesellüm Noksanları, sayım fazlası 397 Sayım ve Tesellüm Fazlaları hesabına, partinin maliyetiyle yazılır (karşılığı 153 Ticari Mallar)." />
        // "Yeni sayım" bölümü başlığın altında, sayfanın içinde açılır.
        <Show when=move || starting.get()>
            <Panel title="Yeni sayım".to_owned() on_close=Callback::new(move |()| starting.set(false))>
                <div class="space-y-4 px-5 py-4 text-sm">
                    <Field label="Sayım tarihi" error=no_error()>
                        <input type="date" bind:value=counted_on class=sized_input("w-44") />
                    </Field>
                    <p class="text-slate-600">
                        "Yalnızca bazı ürünleri sayacaksanız seçin; boş bırakırsanız eldeki bütün partiler gelir."
                    </p>
                    <ul class="flex flex-wrap gap-2 empty:hidden" aria-label="Sayılacak ürünler">
                        {move || products.get().into_iter().map(|p| {
                            let id = p.id;
                            view! {
                                <li class="rounded bg-slate-100 px-2 py-1 text-xs">
                                    {product_name(&p)}
                                    <button
                                        type="button"
                                        class="ml-1 px-1 text-red-700"
                                        aria-label="Çıkar"
                                        on:click=move |_| products.update(|list| list.retain(|x| x.id != id))
                                    >
                                        "×"
                                    </button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    <ProductPicker input_ref=picker disabled=false on_add=add_products />
                    <ErrorAlert message=error />
                    <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                        <button type="button" class=SECONDARY_BUTTON on:click=move |_| starting.set(false)>
                            "Vazgeç"
                        </button>
                        <button
                            type="button"
                            class=PRIMARY_BUTTON
                            disabled=move || busy.get()
                            on:click=move |_| start.run(())
                        >
                            "Sayımı başlat"
                        </button>
                    </div>
                </div>
            </Panel>
        </Show>
        {move || {
            let list = match counts.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    return view! { <LoadError message=failure.message() /> }.into_any();
                }
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz sayım yok."
                        hint="\"Yeni sayım\" ile depodaki malı saymaya başlayın."
                    />
                }
                    .into_any();
            }
            // Sayımlar kart olarak dizilir; kartın tamamı sayımı açar.
            view! {
                <ul class=CARD_LIST aria-label="Sayımlar">
                    {list
                        .into_iter()
                        .map(|count: StockCountSummary| {
                            let differences = match count.difference_count {
                                0 => "fark yok".to_owned(),
                                n => format!("{n} satırda fark"),
                            };
                            view! {
                                <li class=LIST_CARD>
                                    <div class="min-w-0 flex-1 basis-48 break-words">
                                        <A href=format!("/sayim/{}", count.id) attr:class=CARD_LINK>
                                            {format!("Sayım · {}", format::date(count.counted_on))}
                                        </A>
                                        {document_badge(count.status)}
                                        <p class="mt-0.5 text-sm text-slate-700">
                                            {format!("{} satır", count.line_count)}
                                        </p>
                                    </div>
                                    <p
                                        class="ml-auto whitespace-nowrap text-right text-sm"
                                        class=("text-amber-800", count.difference_count > 0)
                                        class=("text-slate-500", count.difference_count == 0)
                                    >
                                        {differences}
                                    </p>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

// ---------------------------------------------------------------------------
// Sayım sayfası
// ---------------------------------------------------------------------------

#[component]
pub fn StockCountPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/sayim/")
                .and_then(|rest| rest.trim_end_matches('/').parse::<Uuid>().ok())
        })
    });
    move || match key.get() {
        None => view! { <p class="text-slate-600">"Sayım bulunamadı."</p> }.into_any(),
        Some(id) => view! { <CountLoader id /> }.into_any(),
    }
}

#[component]
fn CountLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<StockCount, String>>);
    spawn_local(async move {
        state.set(Some(
            api_buying::stock_count(id).await.map_err(|e| e.message()),
        ));
    });
    let replace = Callback::new(move |count: StockCount| state.set(Some(Ok(count))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <A href="/sayim" attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
                "← Sayımlar"
            </A>
        }
        .into_any(),
        Some(Ok(count)) => view! { <CountEditor count on_changed=replace /> }.into_any(),
    }
}

/// Bir sayım satırının düzenlenen alanları.
#[derive(Clone)]
struct CountRow {
    id: Uuid,
    product_id: Uuid,
    product: String,
    lot_id: Option<Uuid>,
    lot_no: Option<String>,
    expiry: RwSignal<String>,
    expected: u32,
    counted: RwSignal<String>,
    cost_try: RwSignal<String>,
    cost_eur: RwSignal<String>,
    /// Satırın alan hataları ("counted", "cost_try", "cost_eur") ve sunucunun satırın bütünü için
    /// verdiği hata ("line").
    errors: FormErrors,
}

impl CountRow {
    fn counted_value(&self) -> Option<u32> {
        whole(&self.counted.get())
    }

    /// Satırı okur; her sorun kendi kutusunun altına yazılır. Hata varsa sayısı döner.
    fn read(&self) -> Result<StockCountLineInput, usize> {
        let mut client = ClientErrors::default();
        let counted_text = self.counted.get_untracked();
        if counted_text.trim().is_empty() {
            client.add("counted", "Sayılan miktarı yazın. Yoksa 0 yazın.");
        }
        let counted = client.whole("counted", &counted_text);
        // Yeni partinin maliyeti: sayılan adet varsa TL ve EUR birim maliyeti zorunlu.
        let mut cost = |field: &str, text: String| -> Option<Decimal> {
            if self.lot_id.is_none() && counted.is_some_and(|n| n > 0) && text.trim().is_empty() {
                client.add(field, "Birim maliyeti yazın. Örnek: 12,50");
            }
            client.decimal(field, &text)
        };
        let unit_cost_try = cost("cost_try", self.cost_try.get_untracked());
        let unit_cost_eur = cost("cost_eur", self.cost_eur.get_untracked());
        let count = client.0.len();
        self.errors.set(client.0);
        match counted {
            Some(counted) if count == 0 => Ok(StockCountLineInput {
                id: self.id,
                product_id: self.product_id,
                lot_id: self.lot_id,
                expiry_date: parse_iso(&self.expiry.get_untracked()),
                counted_quantity: counted,
                unit_cost_try,
                unit_cost_eur,
            }),
            _ => Err(count.max(1)),
        }
    }

    /// Aramaya uyuyor mu: ürünün adı, markası, kodu ya da lot numarası.
    fn matches(&self, needle: &str) -> bool {
        needle.is_empty()
            || fold(&self.product).contains(needle)
            || self
                .lot_no
                .as_deref()
                .is_some_and(|n| fold(n).contains(needle))
    }
}

/// Sayım sayfasında hangi satırlar görünsün.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowFilter {
    All,
    /// Sayılan miktarı kayıttakinden farklı olanlar.
    Different,
    /// Sayımda bulunan, kayıtta olmayan partiler.
    NewLot,
}

#[component]
fn CountEditor(count: StockCount, on_changed: Callback<StockCount>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = count.id;
    let draft = count.status == DocumentStatus::Draft;
    let counted_on = count.counted_on;
    let owner = Owner::current();
    let rows = RwSignal::new(
        count
            .lines
            .iter()
            .map(|line| CountRow {
                id: line.input.id,
                product_id: line.input.product_id,
                product: line.product.clone(),
                lot_id: line.input.lot_id,
                lot_no: line.lot_no.clone(),
                expiry: RwSignal::new(line.input.expiry_date.map(iso).unwrap_or_default()),
                expected: line.expected_quantity,
                counted: RwSignal::new(line.input.counted_quantity.to_string()),
                cost_try: RwSignal::new(
                    line.input
                        .unit_cost_try
                        .map(format::unit_price)
                        .unwrap_or_default(),
                ),
                cost_eur: RwSignal::new(
                    line.input
                        .unit_cost_eur
                        .map(format::unit_price)
                        .unwrap_or_default(),
                ),
                errors: FormErrors::new(),
            })
            .collect::<Vec<_>>(),
    );
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let confirming = RwSignal::new(false);
    let picker = NodeRef::<html::Input>::new();
    // Uzun sayımda satır bulmak için: arama (ad, kod, lot no) ve süzgeç.
    let search = RwSignal::new(String::new());
    let filter = RwSignal::new(RowFilter::All);
    // Kaydedilmemiş değişiklik: sayılan miktar yazılınca `UnsavedGuard`, satır eklenip silinince
    // burası işaretler; kaydedince temizlenir.
    let unsaved = expect_context::<Unsaved>();

    let differences = move || {
        rows.with(|list| {
            let mut short = 0;
            let mut extra = 0;
            for row in list {
                match row.counted_value() {
                    Some(c) if c < row.expected => short += 1,
                    Some(c) if c > row.expected => extra += 1,
                    _ => {}
                }
            }
            (short, extra)
        })
    };
    // Bütün satırlar okunur; okunamayan her satırın hatası altında yazar. Hata varsa arama ve
    // süzgeç temizlenir: hatalı satır gizli kalmasın.
    let read = move || -> Option<StockCountInput> {
        let read: Vec<Result<StockCountLineInput, usize>> =
            rows.with_untracked(|list| list.iter().map(CountRow::read).collect());
        let problems: usize = read.iter().filter_map(|r| r.as_ref().err()).sum();
        if problems > 0 {
            search.set(String::new());
            filter.set(RowFilter::All);
            error.set(Some(fix_summary(problems)));
            return None;
        }
        error.set(None);
        Some(StockCountInput {
            counted_on,
            notes: None,
            lines: read.into_iter().flatten().collect(),
        })
    };
    // Sunucunun satır hataları ("lines[3]") satırın altına yazılır.
    let show_failure = move |failure: &api::ApiError| {
        let mut placed = 0;
        rows.with_untracked(|list| {
            for item in failure.field_errors() {
                let row = item
                    .field
                    .strip_prefix("lines[")
                    .and_then(|rest| rest.strip_suffix(']'))
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|index| list.get(index));
                if let Some(row) = row {
                    row.errors.set(vec![dirhem_api_types::FieldError {
                        field: "line".to_owned(),
                        message: item.message.clone(),
                    }]);
                    placed += 1;
                }
            }
        });
        if placed > 0 {
            search.set(String::new());
            filter.set(RowFilter::All);
            fix_summary(placed)
        } else {
            failure_text(failure)
        }
    };
    // Kaydeder; `post` ise ardından kesinleştirir.
    let save = move |post: bool| {
        if busy.get_untracked() {
            return;
        }
        let Some(input) = read() else {
            confirming.set(false);
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = match api_buying::save_stock_count(id, &input).await {
                Ok(saved) if !post => Ok(saved),
                Ok(_) => api_buying::post_stock_count(id).await,
                Err(e) => Err(e),
            };
            match result {
                Ok(saved) => {
                    toasts.show(if post {
                        "Sayım kesinleşti; farklar stoğa işlendi."
                    } else {
                        "Sayım kaydedildi."
                    });
                    confirming.set(false);
                    unsaved.dirty.set(false);
                    on_changed.run(saved);
                }
                Err(failure) => error.set(Some(show_failure(&failure))),
            }
            busy.set(false);
        });
    };
    let navigate = use_navigate();
    let remove = Callback::new(move |()| {
        unsaved.dirty.set(false);
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api_buying::delete_stock_count(id).await {
                Ok(()) => {
                    toasts.show("Sayım taslağı silindi.");
                    navigate("/sayim", Default::default());
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    let add_found = Callback::new(move |products: Vec<Product>| {
        let build = || -> Vec<CountRow> {
            products
                .iter()
                .map(|p| CountRow {
                    id: Uuid::now_v7(),
                    product_id: p.id,
                    product: product_name(p),
                    lot_id: None,
                    lot_no: None,
                    expiry: RwSignal::new(String::new()),
                    expected: 0,
                    counted: RwSignal::new(String::new()),
                    cost_try: RwSignal::new(String::new()),
                    cost_eur: RwSignal::new(String::new()),
                    errors: FormErrors::new(),
                })
                .collect()
        };
        let added = match &owner {
            Some(owner) => owner.with(build),
            None => build(),
        };
        // Eklenen satır görünsün.
        search.set(String::new());
        filter.set(RowFilter::All);
        rows.update(|list| list.extend(added));
        unsaved.dirty.set(true);
    });
    let lead = if draft {
        "Kutular kayıttaki miktarla dolu gelir; farklı olanı düzeltin. Kayıtta olmayan bir parti bulduysanız, sayfanın altından ekleyin. Kesinleşince farklar stoğa işlenir."
    } else {
        "Bu sayım kesinleşti: farklar stoğa işlendi. Kesinleşen sayım değiştirilemez; hata yeni bir sayımla düzeltilir."
    };
    let filter_button = move |value: RowFilter, label: &'static str| {
        view! {
            <button
                type="button"
                aria-pressed=move || if filter.get() == value { "true" } else { "false" }
                class="rounded-lg border px-3 py-1.5 text-sm font-medium"
                class=("border-sky-700", move || filter.get() == value)
                class=("bg-sky-50", move || filter.get() == value)
                class=("text-sky-900", move || filter.get() == value)
                class=("border-slate-300", move || filter.get() != value)
                class=("bg-white", move || filter.get() != value)
                on:click=move |_| filter.set(value)
            >
                {label}
            </button>
        }
    };
    let shown = move || {
        let needle = fold(search.get().trim());
        let wanted = filter.get();
        rows.with(|list| {
            list.iter()
                .filter(|row| row.matches(&needle))
                .filter(|row| match wanted {
                    RowFilter::All => true,
                    RowFilter::Different => row.counted_value() != Some(row.expected),
                    RowFilter::NewLot => row.lot_id.is_none(),
                })
                .count()
        })
    };

    view! {
        <UnsavedGuard>
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {format!("Sayım · {}", format::date(counted_on))}
                {document_badge(count.status)}
            </h1>
            <A href="/sayim" attr:class="text-sm text-sky-800 hover:underline">"← Sayımlar"</A>
        </div>
        <p class=LEAD>{lead}</p>
        <p class="mt-2 text-sm text-slate-600">
            {move || {
                let (short, extra) = differences();
                format!("{} satır · {short} eksik · {extra} fazla", rows.with(Vec::len))
            }}
        </p>
        // Arama ve süzgeç kayarken ekranın üstünde kalır (sayfa başlığının altında).
        <div data-no-dirty class="sticky top-[3.75rem] z-20 -mx-4 mt-2 flex flex-wrap items-center gap-2 bg-slate-100/95 px-4 py-2 backdrop-blur sm:-mx-6 sm:px-6">
            <input
                type="search"
                placeholder="Ad, kod ya da lot no"
                aria-label="Sayımda ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} min-w-0 max-w-xs flex-1 basis-48")
            />
            <div role="group" aria-label="Göster" class="flex flex-wrap gap-1">
                {filter_button(RowFilter::All, "Tümü")}
                {filter_button(RowFilter::Different, "Farklı")}
                {filter_button(RowFilter::NewLot, "Yeni parti")}
            </div>
        </div>
        <div class="mt-2 space-y-2">
            {move || rows.get().into_iter().map(|row| {
                let expected = row.expected;
                let new_lot = row.lot_id.is_none();
                let counted = row.counted;
                let diff = move || {
                    whole(&counted.get()).map(|c| c as i64 - expected as i64).filter(|d| *d != 0)
                };
                let row_id = row.id;
                let errors = row.errors;
                let counted_error = errors.get("counted");
                let cost_try_error = errors.get("cost_try");
                let cost_eur_error = errors.get("cost_eur");
                let line_error = errors.get("line");
                let error_text = |error: Signal<Option<String>>| {
                    move || error.get().map(|message| view! { <span class="block text-sm text-red-700">{message}</span> })
                };
                // Arama ve süzgeç satırı gizler, kaldırmaz: yazılan miktar kaybolmasın.
                let visible = {
                    let row = row.clone();
                    move || {
                        let needle = fold(search.get().trim());
                        row.matches(&needle)
                            && match filter.get() {
                                RowFilter::All => true,
                                RowFilter::Different => diff().is_some(),
                                RowFilter::NewLot => new_lot,
                            }
                    }
                };
                let details = if new_lot {
                    "Sayımda bulunan yeni parti".to_owned()
                } else {
                    let lot = row.lot_no.as_deref().map(|n| format!("{} · ", lot_no_text(n))).unwrap_or_default();
                    let expiry = parse_iso(&row.expiry.get_untracked()).map(format::date).unwrap_or_else(|| "yok".to_owned());
                    format!("{lot}SKT {expiry} · kayıtta {expected}")
                };
                view! {
                    <div
                        class="rounded-lg bg-white p-3 shadow-sm"
                        class=("hidden", move || !visible())
                        class=("ring-2", move || diff().is_some())
                        class=("ring-amber-300", move || diff().is_some())
                    >
                        <div class="flex flex-wrap items-start justify-between gap-2">
                            <div class="min-w-0 break-words">
                                <div class="font-medium">{row.product.clone()}</div>
                                <div class="text-xs text-slate-500">{details}</div>
                            </div>
                            <div class="ml-auto text-right">
                                <div class="flex items-center justify-end gap-2">
                                    {move || diff().map(|d| {
                                        let (text, tone) = if d < 0 { (format!("{d}"), Tone::Warning) } else { (format!("+{d}"), Tone::Info) };
                                        view! { <span class=move || format!("rounded px-1.5 py-0.5 text-xs {}", match tone { Tone::Warning => "bg-amber-100 text-amber-900", _ => "bg-sky-50 text-sky-800" })>{text}</span> }
                                    })}
                                    <label class="flex items-center gap-2 text-sm">
                                        "Sayılan"
                                        <input
                                            type="text"
                                            inputmode="numeric"
                                            aria-label=format!("Sayılan: {}", row.product)
                                            disabled=!draft
                                            bind:value=counted
                                            aria-invalid=errors.invalid("counted")
                                            class=sized_input("w-24 text-right text-lg tabular-nums")
                                        />
                                    </label>
                                    <Show when=move || draft && new_lot>
                                        <button
                                            type="button"
                                            class="text-sm text-red-700 hover:underline"
                                            on:click=move |_| {
                                                rows.update(|l| l.retain(|r| r.id != row_id));
                                                unsaved.dirty.set(true);
                                            }
                                        >
                                            "Sil"
                                        </button>
                                    </Show>
                                </div>
                                {error_text(counted_error)}
                            </div>
                        </div>
                        <Show when=move || new_lot>
                            <div class="mt-2 grid gap-2 sm:grid-cols-3">
                                <label class="text-xs text-slate-600">"SKT"
                                    <input type="date" disabled=!draft bind:value=row.expiry class=INPUT />
                                </label>
                                <label class="text-xs text-slate-600">"Birim maliyet (TL)"
                                    <input
                                        type="text"
                                        inputmode="decimal"
                                        disabled=!draft
                                        bind:value=row.cost_try
                                        aria-invalid=errors.invalid("cost_try")
                                        class=format!("{INPUT} text-right")
                                    />
                                    {error_text(cost_try_error)}
                                </label>
                                <label class="text-xs text-slate-600">"Birim maliyet (EUR)"
                                    <input
                                        type="text"
                                        inputmode="decimal"
                                        disabled=!draft
                                        bind:value=row.cost_eur
                                        aria-invalid=errors.invalid("cost_eur")
                                        class=format!("{INPUT} text-right")
                                    />
                                    {error_text(cost_eur_error)}
                                </label>
                            </div>
                        </Show>
                        {move || line_error.get().map(|message| view! { <p class="mt-2 text-sm text-red-700">{message}</p> })}
                    </div>
                }
            }).collect_view()}
            <Show when=move || shown() == 0 && rows.with(|r| !r.is_empty())>
                <p class=NOTE_BOX>"Bu aramaya ve süzgece uyan satır yok."</p>
            </Show>
        </div>
        <Show when=move || draft>
            <div class="mt-3 rounded-xl bg-white p-3 shadow-sm">
                <p class="mb-2 text-sm text-slate-600">"Kayıtta olmayan bir parti mi buldunuz? Ürünü ekleyin, SKT'sini, adedini ve maliyetini girin."</p>
                <ProductPicker input_ref=picker disabled=false hide_price=true on_add=add_found />
            </div>
            // Kesinleştirme onayı sayfanın içinde, işlem düğmelerinin hemen üstünde açılır.
            // Sayılan miktarlar değiştikçe özet de değişir.
            <Show when=move || confirming.get()>
                <div data-no-dirty>
                    <Panel
                        title="Sayımı kesinleştir".to_owned()
                        on_close=Callback::new(move |()| confirming.set(false))
                    >
                        <div class="space-y-3 px-5 py-4 text-sm">
                            <p class="font-medium">
                                {move || {
                                    let (short, extra) = differences();
                                    format!("{short} satırda eksik, {extra} satırda fazla var.")
                                }}
                            </p>
                            <p class="text-slate-700">
                                "Kesinleşince farklar stoğa düzeltme olarak işlenir. Kesinleşen sayım \
                                 değiştirilemez ve iptal edilemez; hata yeni bir sayımla düzeltilir."
                            </p>
                            <p class="text-slate-500">
                                "Beklenen miktar kesinleşme anındaki stoktur: sayımdan sonra kesilen \
                                 faturalar da düşülür."
                            </p>
                            <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                                <button
                                    type="button"
                                    class=SECONDARY_BUTTON
                                    on:click=move |_| confirming.set(false)
                                >
                                    "Vazgeç"
                                </button>
                                <button
                                    type="button"
                                    class=PRIMARY_BUTTON
                                    disabled=move || busy.get()
                                    on:click=move |_| save(true)
                                >
                                    {move || if busy.get() { "Kesinleşiyor…" } else { "Kesinleştir" }}
                                </button>
                            </div>
                        </div>
                    </Panel>
                </div>
            </Show>
            <div class="mt-3 empty:hidden"><ErrorAlert message=error /></div>
            <div class=ACTION_BAR>
                <ConfirmButton
                    label="Taslağı sil"
                    question="Bu sayım taslağı silinecek; yazdığınız sayılan miktarlar kaybolur. Kesinleşmediği için stoğa etkisi yok."
                    confirm="Sil"
                    danger=true
                    disabled=busy
                    on_confirm=remove
                />
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=move |_| save(false)>
                    {move || if busy.get() { "Kaydediliyor…" } else { "Taslağı kaydet" }}
                </button>
                // Onay bölümü açıkken kesinleştirme düğmesi oradadır.
                <Show when=move || !confirming.get()>
                    <button
                        type="button"
                        class=PRIMARY_BUTTON
                        disabled=move || busy.get()
                        on:click=move |_| {
                            // Okunamayan satır varsa onay açılmadan söylenir.
                            if read().is_some() {
                                confirming.set(true);
                            }
                        }
                    >
                        "Kesinleştir…"
                    </button>
                </Show>
            </div>
        </Show>
        </UnsavedGuard>
        <div class="mt-4"><CardHistory entity_type="stock_count" entity_id=id /></div>
    }
}

// ---------------------------------------------------------------------------
// Hediye ve imha: liste
// ---------------------------------------------------------------------------

fn kind_label(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::Giveaway => "Hediye / numune",
        IssueKind::Disposal => "İmha",
    }
}

/// `/stok-cikis`: çıkışlar kart olarak dizilir. Yeni çıkış kendi sayfasında girilir; iptal,
/// kartın altında açılan bölümde nedenle yapılır (aynı anda yalnızca biri açıktır).
#[component]
pub fn StockIssues() -> impl IntoView {
    let can_cancel = can(Permission::InvoiceCancel);
    let issues = LocalResource::new(api_buying::stock_issues);
    // İptal bölümü açık olan çıkış.
    let cancelling = RwSignal::new(None::<Uuid>);
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/stok-cikis/yeni", Default::default()));
    let reload = Callback::new(move |()| issues.refetch());
    view! {
        <PageHeader
            title="Hediye ve imha"
            lead="Müşteriye stoktan bedelsiz verilen mal (hediye, numune) ve SKT'si geçen ya da bozulan malın imhası. Mal, partisinin maliyetiyle gidere yazılır."
            action="Yeni çıkış"
            show_action=true
            on_action=open_new
        />
        {move || {
            let list = match issues.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    return view! { <LoadError message=failure.message() /> }.into_any();
                }
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz hediye ya da imha çıkışı yok."
                        hint="\"Yeni çıkış\" ile stoktan çıkan malı girin."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Hediye ve imha çıkışları">
                    {list
                        .into_iter()
                        .map(|issue| view! { <IssueCard issue can_cancel cancelling on_changed=reload /> })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Listedeki çıkış: solda tür, durum, çıkan mal ve tarih; sağda yapılabilecek işlem.
#[component]
fn IssueCard(
    issue: StockIssue,
    can_cancel: Signal<bool>,
    cancelling: RwSignal<Option<Uuid>>,
    on_changed: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = issue.id;
    let posted = issue.status == DocumentStatus::Posted;
    let draft = issue.status == DocumentStatus::Draft;
    let cancelled = issue.status == DocumentStatus::Cancelled;
    let busy = RwSignal::new(false);
    let cancel_error = RwSignal::new(None::<String>);
    let post_error = RwSignal::new(None::<String>);
    let open = move || cancelling.get() == Some(id);
    let cancel = Callback::new(move |reason: String| {
        busy.set(true);
        spawn_local(async move {
            match api_buying::cancel_stock_issue(id, reason).await {
                Ok(_) => {
                    toasts.show("Çıkış iptal edildi; stok geri döndü.");
                    cancelling.set(None);
                    on_changed.run(());
                }
                Err(failure) => cancel_error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    });
    // Taslak kalan çıkış: kayıt alınmış ama stoktan düşülememiştir; yeniden denenir.
    let retry = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        post_error.set(None);
        spawn_local(async move {
            match api_buying::post_stock_issue(id).await {
                Ok(_) => {
                    toasts.show("Çıkış kesinleşti; mal stoktan düştü.");
                    on_changed.run(());
                }
                Err(failure) => post_error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    };
    let summary = issue
        .lines
        .iter()
        .map(|l| {
            let expiry = l
                .expiry_date
                .map(|d| format!(" (SKT {})", format::date(d)))
                .unwrap_or_default();
            format!("{} × {}{expiry}", l.line.quantity, l.product)
        })
        .collect::<Vec<_>>()
        .join("; ");
    let details = [
        Some(format::date(issue.issued_on)),
        issue.recipient_name.clone(),
        issue.notes.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let title = format!(
        "{} · {}",
        kind_label(issue.kind),
        format::date(issue.issued_on)
    );
    view! {
        <li class=LIST_CARD>
            <div class="min-w-0 flex-1 basis-64 break-words" class=("opacity-60", cancelled)>
                <span class="font-medium text-slate-900">{kind_label(issue.kind)}</span>
                {document_badge(issue.status)}
                <p class="mt-0.5 text-sm text-slate-700">{summary}</p>
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
                {issue.cancel_reason.clone().map(|reason| view! {
                    <p class="mt-0.5 text-xs text-slate-500">{format!("İptal nedeni: {reason}")}</p>
                })}
                {draft.then(|| view! {
                    <p class="mt-1 text-sm text-amber-900">
                        "Kaydedildi ama stoktan düşülemedi; taslak olarak duruyor ve stoğu etkilemiyor. \
                         \"Stoktan düş\" ile yeniden deneyin."
                    </p>
                })}
                {move || post_error.get().map(|message| view! {
                    <p role="alert" class="mt-1 text-sm text-red-700">{message}</p>
                })}
            </div>
            <div class="relative z-10 ml-auto flex shrink-0 items-center gap-2">
                {draft.then(|| view! {
                    <button type="button" class=SMALL_BUTTON disabled=move || busy.get() on:click=retry>
                        {move || if busy.get() { "Deneniyor…" } else { "Stoktan düş" }}
                    </button>
                })}
                <Show when=move || posted && can_cancel.get() && !open()>
                    <button
                        type="button"
                        class=CANCEL_BUTTON
                        on:click=move |_| {
                            cancel_error.set(None);
                            cancelling.set(Some(id));
                        }
                    >
                        "İptal et"
                    </button>
                </Show>
            </div>
            // İptal bölümü kartın içinde, düğmenin altında açılır.
            <Show when=open>
                <div class="w-full basis-full">
                    <ReasonPanel
                        title=format!("{title}: çıkış iptal edilsin mi?")
                        explanation="İptal geri alınamaz: çıkış iptal olarak kalır, mal aynı partilere geri döner ve gider kaydı ters kayıtla geri alınır."
                        action="Çıkışı iptal et"
                        busy
                        error=cancel_error
                        on_confirm=cancel
                        on_close=Callback::new(move |()| cancelling.set(None))
                    />
                </div>
            </Show>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Hediye ve imha: yeni çıkış sayfası
// ---------------------------------------------------------------------------

/// `/stok-cikis/yeni`: stoktan çıkış formu. Kaydedince çıkış hemen kesinleşir ve listeye
/// dönülür.
#[component]
pub fn StockIssueNew() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let unsaved = expect_context::<Unsaved>();
    let kind = RwSignal::new(IssueKind::Giveaway);
    let issued_on = RwSignal::new(iso(today()));
    let recipient = RwSignal::new(None::<PartyChoice>);
    let notes = RwSignal::new(String::new());
    // Ürünlerin partileri ve her partiden çıkacak adet.
    let lots = RwSignal::new(Vec::<LotStock>::new());
    let quantities = RwSignal::new(HashMap::<Uuid, String>::new());
    let error = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    // Partinin adet kutusunun hatası (partiye göre).
    let lot_errors = RwSignal::new(HashMap::<Uuid, String>::new());
    let busy = RwSignal::new(false);
    let picker = NodeRef::<html::Input>::new();
    mark_invalid(picker, errors.get("lines"));
    // Kimlik form açılırken bir kez üretilir: yeniden denemede aynı kayıt güncellenir.
    let id = Uuid::now_v7();
    let add = Callback::new(move |products: Vec<Product>| {
        for product in products {
            let name = product_name(&product);
            spawn_local(async move {
                match api::product_lots(product.id).await {
                    Ok(found) if found.is_empty() => {
                        error.set(Some(format!("{name}: stokta partisi yok.")));
                    }
                    Ok(found) => {
                        error.set(None);
                        lots.update(|list| {
                            for lot in found {
                                if !list.iter().any(|l| l.lot_id == lot.lot_id) {
                                    list.push(lot);
                                }
                            }
                        });
                    }
                    Err(failure) => {
                        error.set(Some(format!(
                            "{name}: partiler yüklenemedi. {}",
                            failure.message()
                        )));
                    }
                }
            });
        }
    });
    // Formu okur: her sorun kendi alanının altında, hepsi birden. Adet partideki miktarla
    // karşılaştırılır: fazlası sunucuya gitmeden söylenir.
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        let mut client = ClientErrors::default();
        let mut problems_by_lot = HashMap::new();
        let date = parse_iso(&issued_on.get_untracked());
        if date.is_none() {
            client.add("issued_on", "Tarihi yazın.");
        }
        let giveaway = kind.get_untracked() == IssueKind::Giveaway;
        let recipient_id = recipient.get_untracked().filter(|_| giveaway).map(|r| r.id);
        if giveaway && recipient_id.is_none() {
            client.add("recipient_id", "Hediyenin kime verildiğini seçin.");
        }
        let stock = lots.get_untracked();
        let mut lines = Vec::new();
        for (lot_id, text) in quantities.get_untracked() {
            if text.trim().is_empty() {
                continue;
            }
            let Some(lot) = stock.iter().find(|l| l.lot_id == lot_id) else {
                continue;
            };
            let expired = lot.days_left.is_some_and(|d| d < 0);
            match whole(&text).filter(|q| *q > 0) {
                None => {
                    problems_by_lot.insert(lot_id, "Artı bir tam sayı yazın.".to_owned());
                }
                Some(quantity) if quantity > lot.quantity => {
                    problems_by_lot.insert(
                        lot_id,
                        format!("En çok {0}: partide {0} adet var.", lot.quantity),
                    );
                }
                Some(_) if giveaway && expired => {
                    problems_by_lot.insert(
                        lot_id,
                        "SKT geçmiş mal hediye edilmez; imha olarak çıkarın.".to_owned(),
                    );
                }
                Some(quantity) => lines.push(IssueLine { lot_id, quantity }),
            }
        }
        if lines.is_empty() && problems_by_lot.is_empty() {
            client.add(
                "lines",
                "Ürünü arayıp ekleyin; partisinden çıkan adedi yazın.",
            );
        }
        let problems = client.0.len() + problems_by_lot.len();
        errors.set(client.0);
        lot_errors.set(problems_by_lot);
        let (Some(date), 0) = (date, problems) else {
            error.set(Some(fix_summary(problems.max(1))));
            return;
        };
        let text = notes.get_untracked();
        let input = StockIssueInput {
            kind: kind.get_untracked(),
            issued_on: date,
            recipient_id,
            notes: (!text.trim().is_empty()).then(|| text.trim().to_owned()),
            lines,
        };
        // Sunucunun alan hataları alanlarının altına; ötekiler (stok yetmedi) kutuya.
        let show_failure = move |failure: &api::ApiError| {
            let fields = failure.field_errors().to_vec();
            let placed = fields.len();
            errors.set(fields);
            if placed > 0 {
                fix_summary(placed)
            } else {
                failure_text(failure)
            }
        };
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            if let Err(failure) = api_buying::save_stock_issue(id, &input).await {
                error.set(Some(show_failure(&failure)));
                busy.set(false);
                return;
            }
            match api_buying::post_stock_issue(id).await {
                Ok(_) => {
                    unsaved.dirty.set(false);
                    toasts.show("Stoktan çıkış kaydedildi.");
                    navigate("/stok-cikis", Default::default());
                }
                // Kayıt alındı ama kesinleşmedi: ne olduğu söylenir, aynı form yeniden denenir.
                Err(failure) => error.set(Some(format!(
                    "Çıkış taslak olarak kaydedildi ama stoktan düşülemedi: {} Düzeltip yeniden \"Kaydet ve stoktan düş\"e basın; taslak, listede de durur.",
                    failure_text(&failure)
                ))),
            }
            busy.set(false);
        });
    };
    view! {
        <UnsavedGuard>
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Yeni çıkış"</h1>
            <A href="/stok-cikis" attr:class="text-sm text-sky-800 hover:underline">"← Hediye ve imha"</A>
        </div>
        <p class=LEAD>
            "Hediye, numune ya da imha için stoktan çıkan malı partisiyle girin. Kaydedince mal hemen stoktan düşer."
        </p>
        <section class=format!("{SECTION} space-y-4 text-sm")>
            <fieldset class="flex flex-wrap gap-x-6 gap-y-2">
                <legend class="mb-1 text-sm font-medium text-slate-700">"Tür"</legend>
                <label class="flex items-center gap-2">
                    <input type="radio" name="kind" prop:checked=move || kind.get() == IssueKind::Giveaway on:change=move |_| kind.set(IssueKind::Giveaway) />
                    "Hediye / numune"
                </label>
                <label class="flex items-center gap-2">
                    <input type="radio" name="kind" prop:checked=move || kind.get() == IssueKind::Disposal on:change=move |_| kind.set(IssueKind::Disposal) />
                    "İmha"
                </label>
            </fieldset>
            <div class="grid gap-4 sm:grid-cols-2">
                <Field label="Tarih" error=errors.get("issued_on")>
                    <input
                        type="date"
                        bind:value=issued_on
                        aria-invalid=errors.invalid("issued_on")
                        class=INPUT
                    />
                </Field>
                <Show when=move || kind.get() == IssueKind::Giveaway>
                    <PartyPicker
                        label="Kime verildi"
                        role=PartyRole::Customer
                        selected=recipient
                        error=errors.get("recipient_id")
                        on_pick=Callback::new(move |_| unsaved.dirty.set(true))
                    />
                </Show>
            </div>
            <Field label="Not" error=errors.get("notes")>
                <input type="text" bind:value=notes aria-invalid=errors.invalid("notes") class=INPUT />
            </Field>
        </section>
        <section class=format!("{SECTION} text-sm") aria-label="Çıkan mal">
            <h2 class="text-base font-semibold">"Çıkan mal"</h2>
            <p class="mt-1 text-slate-600">
                "Ürünü arayıp ekleyin; partileri listelenir. Hangi partiden kaç adet çıktığını yazın."
            </p>
            <div class="mt-3">
                <ProductPicker input_ref=picker disabled=false hide_price=true on_add=add />
                {move || errors.get("lines").get().map(|message| view! {
                    <span class="block text-sm text-red-700">{message}</span>
                })}
            </div>
            <ul class="mt-2 divide-y divide-slate-100">
                {move || lots.get().into_iter().map(|lot| {
                    let lot_id = lot.lot_id;
                    let expired = lot.days_left.is_some_and(|d| d < 0);
                    let lot_error = move || lot_errors.with(|e| e.get(&lot_id).cloned());
                    let available = lot.quantity;
                    view! {
                        <li class="flex flex-wrap items-center justify-between gap-2 py-2">
                            <span class="min-w-0 break-words">
                                <span class="font-medium">{product_label(&lot)}</span>
                                <span class="block text-xs text-slate-500">{lot_text(&lot)}</span>
                                <Show when=move || expired && kind.get() == IssueKind::Giveaway>
                                    <span class="block text-xs text-amber-900">"SKT geçmiş mal hediye edilmez; imha olarak çıkarın."</span>
                                </Show>
                            </span>
                            <span class="ml-auto text-right">
                                <input
                                    type="text"
                                    inputmode="numeric"
                                    aria-label=format!("Adet: {}", lot_text(&lot))
                                    placeholder=format!("en çok {available}")
                                    prop:value=move || quantities.with(|q| q.get(&lot_id).cloned().unwrap_or_default())
                                    on:input=move |event| {
                                        let value = event_target_value(&event);
                                        quantities.update(|q| { q.insert(lot_id, value); });
                                    }
                                    aria-invalid=move || if lot_error().is_some() { "true" } else { "false" }
                                    class=sized_input("w-28 text-right tabular-nums")
                                />
                                {move || lot_error().map(|message| view! {
                                    <span class="block max-w-56 text-sm text-red-700">{message}</span>
                                })}
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
        <div class="mt-4 empty:hidden"><ErrorAlert message=error /></div>
        <div class=ACTION_BAR>
            <A href="/stok-cikis" attr:class=SECONDARY_BUTTON>"Vazgeç"</A>
            <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet ve stoktan düş" }}
            </button>
        </div>
        </UnsavedGuard>
    }
}

// ---------------------------------------------------------------------------
// Stoğu bekleyen satışlar
// ---------------------------------------------------------------------------

fn reason_text(reason: PendingReason) -> &'static str {
    match reason {
        PendingReason::LoanExpected => "ödünç gelecek",
        PendingReason::ToBeProduced => "üretilecek",
        PendingReason::PurchaseNotEntered => "alış girilmedi",
        PendingReason::Other => "diğer",
    }
}

/// `/bekleyen`: bekleyen satırlar kart olarak dizilir; "Eşle" kartın altında bir bölüm açar
/// (aynı anda yalnızca biri açıktır).
#[component]
pub fn PendingSales() -> impl IntoView {
    let pending = RwSignal::new(None::<Result<Vec<PendingSale>, String>>);
    spawn_local(async move {
        pending.set(Some(
            api_buying::pending_sales().await.map_err(|e| e.message()),
        ));
    });
    // Eşleme bölümü açık olan satır.
    let matching = RwSignal::new(None::<Uuid>);
    let matched = Callback::new(move |list: Vec<PendingSale>| {
        matching.set(None);
        pending.set(Some(Ok(list)));
    });
    view! {
        <PageHeader
            title="Stoğu bekleyen satışlar"
            lead="Mal gelmeden kesilen faturaların stoksuz kısmı. Mal gelince (alış, ödünç ya da üretim) gelen partiye eşleyin: stok o partiden düşer, satışın maliyeti yazılır."
        />
        {move || {
            let list = match pending.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(message)) => return view! { <LoadError message /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                // Bekleyen yoksa yapılacak iş yoktur: hata gibi değil, bilgi olarak yazılır.
                return view! {
                    <EmptyState
                        text="Stoğu bekleyen satış yok."
                        hint="Bekleyen bir şey yok. Stokta olmayan mal faturaya yazılıp kesilirse eksik kalan kısmı burada görünür."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Stoğu bekleyen satışlar">
                    {list
                        .into_iter()
                        .map(|item| view! { <PendingCard item matching on_matched=matched /> })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Bekleyen satır: solda ürün, fatura ve neden; sağda bekleyen adet ve "Eşle".
#[component]
fn PendingCard(
    item: PendingSale,
    matching: RwSignal<Option<Uuid>>,
    on_matched: Callback<Vec<PendingSale>>,
) -> impl IntoView {
    let line_id = item.line_id;
    let open = move || matching.get() == Some(line_id);
    let for_panel = item.clone();
    view! {
        <li class=LIST_CARD>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <span class="font-medium text-slate-900">{item.product.clone()}</span>
                <p class="mt-0.5 text-sm text-slate-700">
                    <A
                        href=format!("/satis/{}", item.invoice_id)
                        attr:class="font-medium text-sky-800 hover:underline"
                    >
                        {item.invoice_no.clone()}
                    </A>
                    {format!(" · {} · {}", format::date(item.invoice_date), item.customer_name)}
                </p>
                <p class="mt-0.5 text-xs text-slate-500">
                    {format!("Neden: {} · onaylayan: {}", reason_text(item.reason), item.approved_by)}
                </p>
            </div>
            <div class="ml-auto flex items-center gap-3">
                <div class="text-right">
                    <p class="whitespace-nowrap font-semibold tabular-nums">
                        {format!("{} adet bekliyor", item.open_quantity)}
                    </p>
                    <p class="text-xs text-slate-500">
                        {format!("faturadaki miktar {}", item.line_quantity)}
                    </p>
                </div>
                <Show when=move || !open()>
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| matching.set(Some(line_id))>
                        "Eşle"
                    </button>
                </Show>
            </div>
            // Eşleme bölümü kartın içinde, düğmenin altında açılır.
            <Show when=open>
                <div class="w-full basis-full">
                    <MatchPanel
                        item=for_panel.clone()
                        on_close=Callback::new(move |()| matching.set(None))
                        on_done=on_matched
                    />
                </div>
            </Show>
        </li>
    }
}

#[component]
fn MatchPanel(
    item: PendingSale,
    on_close: Callback<()>,
    on_done: Callback<Vec<PendingSale>>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let product_id = item.product_id;
    let lots = LocalResource::new(move || api::product_lots(product_id));
    // Eşlenebilir parti var mı (SKT'si geçmemiş): yoksa adet ve "eşle" gösterilmez.
    let usable = move || {
        lots.get()
            .and_then(Result::ok)
            .is_some_and(|list| list.iter().any(|lot| lot.days_left.is_none_or(|d| d >= 0)))
    };
    let loaded_empty = move || {
        lots.get()
            .and_then(Result::ok)
            .is_some_and(|list| !list.iter().any(|lot| lot.days_left.is_none_or(|d| d >= 0)))
    };
    let chosen = RwSignal::new(None::<Uuid>);
    let quantity = RwSignal::new(item.open_quantity.to_string());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let line_id = item.line_id;
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        let Some(lot_id) = chosen.get_untracked() else {
            error.set(Some("Bir parti seçin.".to_owned()));
            return;
        };
        let Some(qty) = whole(&quantity.get_untracked()).filter(|q| *q > 0) else {
            error.set(Some("Adet artı tam sayı olmalı.".to_owned()));
            return;
        };
        error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api_buying::match_pending_sale(
                line_id,
                &MatchPendingSale {
                    lot_id,
                    quantity: qty,
                },
            )
            .await
            {
                Ok(list) => {
                    toasts.show(format!("{qty} adet eşlendi."));
                    on_done.run(list);
                }
                Err(failure) => error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    };
    view! {
        <Panel title=format!("Eşle: {}", item.product) on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p>
                    {format!(
                        "{} · {} adet bekliyor. Malın verileceği partiyi seçin.",
                        item.invoice_no,
                        item.open_quantity,
                    )}
                </p>
                <ul class="divide-y divide-slate-100 rounded-lg border border-slate-200" aria-label="Partiler">
                    {move || match lots.get() {
                        None => view! { <li class="px-3 py-2 text-slate-500">"Partiler yükleniyor…"</li> }.into_any(),
                        // Yüklenemeyen liste "parti yok" gibi görünmesin.
                        Some(Err(failure)) => view! {
                            <li role="alert" class="px-3 py-2 text-red-700">
                                {format!("Partiler yüklenemedi: {}", failure.message())}
                            </li>
                        }
                            .into_any(),
                        Some(Ok(list)) if list.is_empty() => view! {
                            <li class="px-3 py-2 text-slate-600">
                                "Bu ürünün stokta partisi yok. Önce malı stoğa alın: alış faturası, üretim ya da sayım."
                            </li>
                        }
                            .into_any(),
                        Some(Ok(list)) => list
                            .into_iter()
                            .map(|lot| {
                                let lot_id = lot.lot_id;
                                let expired = lot.days_left.is_some_and(|d| d < 0);
                                view! {
                                    <li class="px-3 py-2">
                                        <label class="flex items-center gap-2" class=("text-slate-400", expired)>
                                            <input
                                                type="radio"
                                                name="lot"
                                                disabled=expired
                                                prop:checked=move || chosen.get() == Some(lot_id)
                                                on:change=move |_| chosen.set(Some(lot_id))
                                            />
                                            {lot_text(&lot)}
                                        </label>
                                    </li>
                                }
                            })
                            .collect_view()
                            .into_any(),
                    }}
                </ul>
                // Eşlenecek parti yoksa yapılacak iş malı stoğa almaktır.
                <Show when=loaded_empty>
                    <p class="flex flex-wrap items-center gap-x-3 gap-y-1">
                        <span class="text-slate-700">"Mal geldiyse alış faturasını girin; ürün faturaya kalem olarak hazır gelir."</span>
                        <A href=format!("/alis/yeni?urun={product_id}") attr:class=SECONDARY_BUTTON>
                            "Alış faturası gir"
                        </A>
                    </p>
                </Show>
                <Show when=usable>
                    <Field label="Adet" error=no_error()>
                        <input type="text" inputmode="numeric" bind:value=quantity class=sized_input("w-28 text-right tabular-nums") />
                    </Field>
                    <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-950">
                        "Eşleme bugünün tarihiyle işlenir ve buradan geri alınamaz: stok seçtiğiniz \
                         partiden düşer, satışın maliyeti bu partiden yazılır. Partiyi ve adedi \
                         kontrol edin."
                    </p>
                </Show>
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <Show when=usable>
                        <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                            {move || if busy.get() { "Eşleniyor…" } else { "Bugünün tarihiyle eşle" }}
                        </button>
                    </Show>
                </div>
            </div>
        </Panel>
    }
}
