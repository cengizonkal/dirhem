//! Ürün kartları. `/urunler` kartlarla liste (eldeki stokla); `/urunler/{id}` ürünün sayfası
//! (stok ve partiler, kart bilgileri, geçmiş); `/urunler/{id}/duzenle` ve `/urunler/yeni` kart
//! formu. Pencere (modal) yok: her şey kendi sayfasında açılır.

use std::cell::RefCell;
use std::collections::HashMap;

use dirhem_api_types::{
    FieldError, Lookups, LotSourceKind, LotStock, Permission, ProblemCode, Product, ProductInput,
    ProductKind,
};
use dirhem_domain::format::turkish_cmp;
use dirhem_domain::{Currency, format};
use leptos::ev::SubmitEvent;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api;
use crate::buying_ui::{expiry_thresholds, expiry_warning, fix_summary, lot_title};
use crate::history::CardHistory;
use crate::ui::{
    ActionIcon, Badge, CARD_LINK, EmptyState, ErrorAlert, Field, INPUT, IconLink, LEAD, LoadError,
    NOTE_BOX, PRIMARY_BUTTON, SECONDARY_BUTTON, Toasts, can,
};

/// Sunucunun tek seferde döndürdüğü en çok kayıt.
const LIST_LIMIT: usize = 500;

/// Listenin adresi.
const LIST: &str = "/urunler";

/// Kart listesinin sırası.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Order {
    #[default]
    Name,
    Code,
    Brand,
    Category,
    Price,
}

/// Listenin süzgeçleri; ürünün sayfasından dönünce arama yeniden yazılmasın.
#[derive(Clone, Default)]
struct ListFilter {
    search: String,
    show_inactive: bool,
    order: Order,
}

thread_local! {
    static FILTER: RefCell<ListFilter> = RefCell::default();
}

/// Beyaz kutu (bölüm).
const SECTION: &str = "mt-4 rounded-xl bg-white p-4 shadow-sm";

/// Metin bağlantısı.
const LINK: &str = "text-sky-800 hover:underline";

#[component]
pub fn Products() -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let navigate = use_navigate();

    let start = FILTER.with(|f| f.borrow().clone());
    let search = RwSignal::new(start.search);
    let show_inactive = RwSignal::new(start.show_inactive);
    let order = RwSignal::new(start.order);
    Effect::new(move || {
        let filter = ListFilter {
            search: search.get(),
            show_inactive: show_inactive.get(),
            order: order.get(),
        };
        FILTER.with(|f| *f.borrow_mut() = filter);
    });
    let lookups = LocalResource::new(api::lookups);
    let products = LocalResource::new(move || {
        let search = search.get();
        let include_inactive = show_inactive.get();
        async move { api::products(search, include_inactive).await }
    });
    // Eldeki stok: ürün başına adet (bütün partiler).
    let stock = LocalResource::new(|| async {
        api::stock(String::new(), false).await.map(|lots| {
            let mut totals: HashMap<Uuid, u32> = HashMap::new();
            for lot in lots {
                *totals.entry(lot.product_id).or_default() += lot.quantity;
            }
            totals
        })
    });

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Ürünler"</h1>
            <div class="flex flex-wrap gap-2">
                // Mal stoğa alış faturasıyla girer; kısa yol yeni alış faturasını açar.
                <A href="/alis/yeni" attr:class=SECONDARY_BUTTON>"Alış faturası gir"</A>
                <Show when=move || can_edit.get()>
                    <button
                        type="button"
                        class=PRIMARY_BUTTON
                        on:click={
                            let navigate = navigate.clone();
                            move |_| navigate("/urunler/yeni", Default::default())
                        }
                    >
                        "Yeni ürün"
                    </button>
                </Show>
            </div>
        </div>
        <p class=LEAD>
            "Mal ve hizmet kartları, eldeki stokla. Karta basınca ürünün sayfası açılır. Mal \
             stoğa alış faturasıyla girer."
        </p>

        <div class="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2">
            <input
                type="search"
                placeholder="Ad, marka ya da stok kodu"
                aria-label="Ürün ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-sm")
            />
            <label class="flex items-center gap-2 text-sm text-slate-700">
                <input
                    type="checkbox"
                    class="h-4 w-4 rounded border-slate-300"
                    prop:checked=move || show_inactive.get()
                    on:change=move |event| show_inactive.set(event_target_checked(&event))
                />
                "Pasifleri de göster"
            </label>
            <label class="flex items-center gap-2 text-sm text-slate-700">
                "Sıra"
                <select
                    class="rounded-lg border border-slate-300 bg-white px-2 py-1.5 text-sm"
                    on:change=move |event| {
                        order
                            .set(
                                match event_target_value(&event).as_str() {
                                    "kod" => Order::Code,
                                    "marka" => Order::Brand,
                                    "kategori" => Order::Category,
                                    "fiyat" => Order::Price,
                                    _ => Order::Name,
                                },
                            );
                    }
                >
                    <option value="ad" selected=move || order.get() == Order::Name>"Ürün adı"</option>
                    <option value="kod" selected=move || order.get() == Order::Code>"Stok kodu"</option>
                    <option value="marka" selected=move || order.get() == Order::Brand>"Marka"</option>
                    <option value="kategori" selected=move || order.get() == Order::Category>
                        "Kategori"
                    </option>
                    <option value="fiyat" selected=move || order.get() == Order::Price>
                        "Liste fiyatı"
                    </option>
                </select>
            </label>
        </div>

        {move || {
            let mut rows = match products.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                // Yüklenemeyen liste boş liste gibi görünmesin.
                Some(Err(error)) => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                Some(Ok(rows)) => rows,
            };
            let order = order.get();
            rows.sort_by(|a, b| {
                let (a, b) = (&a.fields, &b.fields);
                let text = |x: &Option<String>| x.clone().unwrap_or_default();
                let by_name = turkish_cmp(&a.name, &b.name).then_with(|| turkish_cmp(&a.code, &b.code));
                match order {
                    Order::Name => by_name,
                    Order::Code => turkish_cmp(&a.code, &b.code),
                    Order::Brand => turkish_cmp(&text(&a.brand), &text(&b.brand)).then(by_name),
                    Order::Category => {
                        turkish_cmp(&text(&a.category), &text(&b.category)).then(by_name)
                    }
                    Order::Price => a.list_price.cmp(&b.list_price).then(by_name),
                }
            });
            if rows.is_empty() {
                if !search.with(|s| s.trim().is_empty()) {
                    return view! {
                        <EmptyState text=format!("\"{}\" için ürün bulunamadı.", search.get().trim())>
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| search.set(String::new())
                            >
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any();
                }
                // Sıradaki adım yalnızca kart açma izni olana söylenir ("Yeni ürün" onda görünür).
                return if can_edit.get() {
                    view! {
                        <EmptyState text="Henüz ürün yok." hint="\"Yeni ürün\" ile ilk kartı açın." />
                    }
                        .into_any()
                } else {
                    view! { <EmptyState text="Henüz ürün yok." /> }.into_any()
                };
            }
            let count = if rows.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} ürün gösteriliyor; aramayı daraltın.")
            } else {
                format!("{} ürün", rows.len())
            };
            let lookups = lookups.get().and_then(Result::ok);
            // Stok yüklenemezse kartlarda stok satırı yok (liste yine açılır).
            let stock = stock.get().and_then(Result::ok);
            view! {
                <ul class="mt-4 grid gap-2 lg:grid-cols-2" aria-label="Ürünler">
                    {rows
                        .into_iter()
                        .map(|product| {
                            let on_hand = stock
                                .as_ref()
                                .map(|s| s.get(&product.id).copied().unwrap_or(0));
                            view! { <ProductCard product lookups=lookups.clone() on_hand can_edit /> }
                        })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Ürünün her yerdeki adı: "ad · marka · kod" (PLAN.md 3.3).
fn product_label(product: &ProductInput) -> String {
    match &product.brand {
        Some(brand) => format!("{} · {} · {}", product.name, brand, product.code),
        None => format!("{} · {}", product.name, product.code),
    }
}

/// KDV oranının yazımı: `%5`.
fn vat_text(lookups: Option<&Lookups>, product: &ProductInput) -> Option<String> {
    lookups?
        .tax_rates
        .iter()
        .find(|r| r.id == product.tax_rate_id)
        .map(|rate| format!("%{}", format::percent(rate.percent)))
}

/// Liste fiyatı simgesiyle: `42,50 €`.
fn price_text(lookups: Option<&Lookups>, product: &ProductInput) -> Option<String> {
    let symbol = lookups
        .and_then(|l| {
            l.currencies
                .iter()
                .find(|c| c.code == product.default_currency)
        })
        .map_or_else(
            || product.default_currency.to_string(),
            |c| c.symbol.clone(),
        );
    product
        .list_price
        .map(|price| format!("{} {symbol}", format::unit_price(price)))
}

/// Kritik stoğun altında mı (mal, sınır girilmiş, eldeki az).
fn below_reorder(product: &ProductInput, on_hand: u32) -> bool {
    product.kind == ProductKind::Goods && product.reorder_level.is_some_and(|level| on_hand < level)
}

/// Listedeki ürün: solda ad ve bilgiler, sağda yapılabilecek işlemler.
#[component]
fn ProductCard(
    product: Product,
    lookups: Option<Lookups>,
    /// Eldeki adet; stok yüklenemediyse yok.
    on_hand: Option<u32>,
    #[prop(into)] can_edit: Signal<bool>,
) -> impl IntoView {
    let id = product.id;
    let fields = product.fields;
    let inactive = !fields.is_active;
    let goods = fields.kind == ProductKind::Goods;
    let details = [
        Some(fields.code.clone()),
        fields.brand.clone(),
        fields.category.clone(),
        vat_text(lookups.as_ref(), &fields).map(|v| format!("KDV {v}")),
        price_text(lookups.as_ref(), &fields),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let stock_line = on_hand.filter(|_| goods).map(|on_hand| {
        let low = below_reorder(&fields, on_hand);
        let text = if low {
            format!("Stok: {on_hand} adet · kritik stok altında")
        } else {
            format!("Stok: {on_hand} adet")
        };
        view! {
            <p class="mt-0.5 text-sm" class=("text-red-700", low) class=("text-slate-600", !low)>
                {text}
            </p>
        }
    });

    view! {
        <li
            class="relative flex items-start gap-2 rounded-xl bg-white py-2 pl-4 pr-2 shadow-sm hover:ring-1 hover:ring-slate-200"
            class=("opacity-60", inactive)
        >
            <div class="min-w-0 flex-1 break-words py-1.5">
                <A href=format!("/urunler/{id}") attr:class=CARD_LINK>{fields.name.clone()}</A>
                {(!goods).then(|| view! { <Badge text="hizmet" /> })}
                {inactive.then(|| view! { <Badge text="pasif" /> })}
                <p class="mt-0.5 text-sm text-slate-600">{details}</p>
                {stock_line}
            </div>
            <div class="relative z-10 flex shrink-0 flex-wrap justify-end">
                {move || {
                    can_edit
                        .get()
                        .then(|| {
                            view! {
                                <IconLink
                                    icon=ActionIcon::Edit
                                    label="Düzenle"
                                    href=format!("/urunler/{id}/duzenle")
                                />
                            }
                        })
                }}
            </div>
        </li>
    }
}

/// Ürünün sayfalarından hangisi.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// `/urunler/{id}`: stok, partiler, kart bilgileri.
    Overview,
    /// `/urunler/{id}/duzenle`: kart formu.
    Edit,
}

/// `/urunler/yeni`, `/urunler/{id}` ya da `/urunler/{id}/duzenle`. Her adres kendi bileşeniyle
/// açılır: aramadan başka bir ürüne geçince sayfa yeniden yüklenir.
#[component]
pub fn ProductPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/urunler/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let lookups = LocalResource::new(api::lookups);
    move || {
        let lookups = match lookups.get() {
            None => return view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                return view! { <p class="text-red-700">{error.message()}</p> }.into_any();
            }
            Some(Ok(lookups)) => lookups,
        };
        let Some(key) = key.get() else {
            return ().into_any();
        };
        if key == "yeni" {
            return view! { <ProductEditor product=None lookups /> }.into_any();
        }
        let (id, view) = match key.split_once('/') {
            None => (key.as_str(), View::Overview),
            Some((id, "duzenle")) => (id, View::Edit),
            Some(_) => ("", View::Overview),
        };
        match id.parse::<Uuid>() {
            Ok(id) => view! { <ProductLoader id view lookups /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Ürün bulunamadı."</p> }.into_any(),
        }
    }
}

#[component]
fn ProductLoader(id: Uuid, view: View, lookups: Lookups) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Product, String>>);
    spawn_local(async move {
        state.set(Some(api::product(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <p class="text-red-700">{message}</p>
            <A href=LIST attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
                "← Ürünler"
            </A>
        }
        .into_any(),
        Some(Ok(product)) => match view {
            View::Overview => {
                view! { <ProductOverview product lookups=lookups.clone() /> }.into_any()
            }
            View::Edit => {
                view! { <ProductEditor product=Some(product) lookups=lookups.clone() /> }.into_any()
            }
        },
    }
}

/// Sayfa başlığı ve sağında geri bağlantısı.
#[component]
fn PageTitle(title: String, back_href: String, back_label: String) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">{title}</h1>
            <A href=back_href attr:class="text-sm text-sky-800 hover:underline">{back_label}</A>
        </div>
    }
}

/// Ürünün sayfası: stok ve partiler (mal), kart bilgileri, geçmiş. Düzenleme ayrı sayfada.
#[component]
fn ProductOverview(product: Product, lookups: Lookups) -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    // Parti maliyeti yalnızca maliyeti görme izni olana gelir.
    let show_cost = can(Permission::CostView);
    let id = product.id;
    let fields = product.fields;
    let goods = fields.kind == ProductKind::Goods;
    let lots = RwSignal::new(None::<Result<Vec<LotStock>, String>>);
    if goods {
        spawn_local(async move {
            lots.set(Some(api::product_lots(id).await.map_err(|e| e.message())));
        });
    }
    // SKT uyarısı stok listesiyle aynı eşiklerle (firma ayarı) verilir.
    let thresholds = expiry_thresholds();
    let subtitle = [Some(fields.code.clone()), fields.brand.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let reorder_fields = fields.clone();

    let lead = if goods {
        "Ürünün eldeki stoğu, partileri ve kart bilgileri. Stok alış faturasıyla artar, satışla azalır."
    } else {
        "Hizmet kartı: stoğu tutulmaz. Satış faturasına kalem olarak yazılır."
    };
    view! {
        <PageTitle title=fields.name.clone() back_href=LIST.to_owned() back_label="← Ürünler".to_owned() />
        <div class="mt-1 text-sm text-slate-600">
            {subtitle}
            {(!goods).then(|| view! { <Badge text="hizmet" /> })}
            {(!fields.is_active).then(|| view! { <Badge text="pasif" /> })}
        </div>
        <p class=LEAD>{lead}</p>
        <div class="mt-3 flex flex-wrap gap-2">
            <Show when=move || can_edit.get()>
                <IconLink
                    icon=ActionIcon::Edit
                    label="Düzenle"
                    href=format!("/urunler/{id}/duzenle")
                    text=Some("Düzenle".to_owned())
                />
            </Show>
            // Stoğa giriş alış faturasıyladır: ürün faturaya kalem olarak hazır gelir.
            {(goods && fields.is_active)
                .then(|| {
                    view! {
                        <A href=format!("/alis/yeni?urun={id}") attr:class=SECONDARY_BUTTON>
                            "Alış faturası gir"
                        </A>
                    }
                })}
        </div>

        {goods
            .then(|| {
                view! {
                    <section class=SECTION aria-label="Stok">
                        {move || match lots.get() {
                            None => view! { <p class="text-sm text-slate-500">"Stok yükleniyor…"</p> }.into_any(),
                            Some(Err(message)) => {
                                view! { <p role="alert" class="text-sm text-red-700">{message}</p> }
                                    .into_any()
                            }
                            Some(Ok(lots)) => {
                                view! {
                                    <StockView
                                        lots
                                        fields=reorder_fields.clone()
                                        thresholds=thresholds.get()
                                        show_cost=show_cost.get()
                                    />
                                }
                                    .into_any()
                            }
                        }}
                    </section>
                }
            })}

        <ProductDetails id fields lookups=lookups.clone() can_edit />

        <section class=SECTION>
            <CardHistory entity_type="product" entity_id=id lookups />
        </section>
    }
}

/// Partiyi açan kayıt: adı ve (varsa) sayfası. Açılış ve ödünç partisinin sayfası yok.
fn lot_source(lot: &LotStock) -> Option<(&'static str, Option<String>)> {
    let source = lot.source?;
    Some(match source.kind {
        LotSourceKind::Purchase => ("Alış faturası", Some(format!("/alis/{}", source.id))),
        LotSourceKind::Production => ("Üretim", Some(format!("/uretim/{}", source.id))),
        LotSourceKind::Count => ("Sayım", Some(format!("/sayim/{}", source.id))),
        LotSourceKind::Opening => ("Açılış", None),
        LotSourceKind::Loan => ("Ödünç", None),
    })
}

/// Eldeki stok: toplam adet, kritik stok uyarısı, partiler (SKT'si en yakın önce): giriş günü,
/// partiyi açan kayıt ve (izin varsa) birim maliyet.
/// `thresholds`: SKT uyarı eşikleri (firma ayarı, büyükten küçüğe).
#[component]
fn StockView(
    lots: Vec<LotStock>,
    fields: ProductInput,
    thresholds: Vec<u32>,
    show_cost: bool,
) -> impl IntoView {
    let stock_href = format!("/stok?ara={}", js_sys::encode_uri_component(&fields.code));
    let total: u32 = lots.iter().map(|l| l.quantity).sum();
    let low = below_reorder(&fields, total);
    let note = match fields.reorder_level {
        Some(level) if low => format!("Kritik stok ({level} adet) altında"),
        Some(level) => format!("Kritik stok: {level} adet"),
        None => String::new(),
    };
    let rows = lots
        .into_iter()
        .map(|lot| {
            // Stok listesiyle aynı eşikler ve sözler (`buying_ui::expiry_warning`).
            let warning = expiry_warning(lot.days_left, &thresholds);
            let urgent = warning.is_some_and(|w| w.urgent);
            let expiry = lot.expiry_date.map(|date| match lot.days_left {
                Some(left) if left >= 0 => format!("SKT {} · {left} gün", format::date(date)),
                _ => format!("SKT {}", format::date(date)),
            });
            let title = lot_title(lot.lot_no.as_deref());
            // Maliyet listede iki basamakla; tahmini maliyet (açılış, sayım) işaretli.
            let cost = lot.cost.as_ref().filter(|_| show_cost).map(|cost| {
                format!(
                    "maliyet {} {}{}",
                    format::decimal(cost.unit_cost, 2),
                    cost.currency,
                    if cost.estimated { " (tahmini)" } else { "" }
                )
            });
            let source = lot_source(&lot);
            view! {
                <li class="flex items-start justify-between gap-3 py-2">
                    <div class="min-w-0">
                        <span class="font-medium">{title}</span>
                        <span class="block text-xs text-slate-500">
                            {format!("Giriş {}", format::date(lot.received_on))}
                            {source.map(|(label, href)| match href {
                                Some(href) => view! {
                                    " · "
                                    <A href=href attr:class=LINK>{label}</A>
                                }.into_any(),
                                None => format!(" · {label}").into_any(),
                            })}
                            {cost.map(|text| format!(" · {text}"))}
                        </span>
                        {expiry
                            .map(|text| {
                                view! {
                                    <span
                                        class="block text-xs"
                                        class=("text-red-700", urgent)
                                        class=("text-slate-500", !urgent)
                                    >
                                        {text}
                                        {warning.map(|w| view! { <Badge text=w.text tone=w.tone /> })}
                                    </span>
                                }
                            })}
                    </div>
                    <span class="shrink-0 whitespace-nowrap tabular-nums">
                        {format!("{} adet", lot.quantity)}
                    </span>
                </li>
            }
        })
        .collect_view();
    view! {
        <div class="flex flex-wrap items-baseline justify-between gap-x-3">
            <h2 class="font-semibold">"Stok"</h2>
            <span class="text-sm" class=("text-red-700", low) class=("text-slate-500", !low)>
                {note}
            </span>
        </div>
        <p class="mt-1 text-2xl font-semibold tabular-nums" class=("text-red-700", low)>
            {format!("{total} adet")}
        </p>
        {if total == 0 {
            view! { <p class="mt-1 text-sm text-slate-500">"Elde stok yok."</p> }.into_any()
        } else {
            view! { <ul class="mt-2 divide-y divide-slate-100 text-sm" aria-label="Partiler">{rows}</ul> }
                .into_any()
        }}
        <A href=stock_href attr:class=format!("mt-2 inline-block text-sm {LINK}")>"Stok durumu →"</A>
    }
}

/// Kartın yazılı bilgileri.
#[component]
fn ProductDetails(
    id: Uuid,
    fields: ProductInput,
    lookups: Lookups,
    #[prop(into)] can_edit: Signal<bool>,
) -> impl IntoView {
    let goods = fields.kind == ProductKind::Goods;
    let mut rows: Vec<(&'static str, String)> = vec![("Stok kodu", fields.code.clone())];
    let mut add = |label: &'static str, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            rows.push((label, value));
        }
    };
    add("Marka", fields.brand.clone());
    add("Kategori", fields.category.clone());
    add(
        "Tür",
        Some(
            if goods {
                "Mal (stoklu)"
            } else {
                "Hizmet (stoksuz)"
            }
            .to_owned(),
        ),
    );
    add("KDV oranı", vat_text(Some(&lookups), &fields));
    add("Liste fiyatı", price_text(Some(&lookups), &fields));
    if goods {
        add("Kutu içi adet", fields.units_per_box.map(|n| n.to_string()));
        add(
            "Kritik stok",
            fields.reorder_level.map(|n| format!("{n} adet")),
        );
        add(
            "SKT takibi",
            Some(if fields.expiry_tracked { "Var" } else { "Yok" }.to_owned()),
        );
    }
    view! {
        <section class=SECTION aria-label="Kart bilgileri">
            <div class="flex items-center justify-between gap-3">
                <h2 class="font-semibold">"Kart bilgileri"</h2>
                <Show when=move || can_edit.get()>
                    <A href=format!("/urunler/{id}/duzenle") attr:class=format!("text-sm {LINK}")>
                        "Düzenle"
                    </A>
                </Show>
            </div>
            <dl class="mt-2 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[auto_1fr]">
                {rows
                    .into_iter()
                    .map(|(label, value)| {
                        view! {
                            <dt class="text-slate-500">{label}</dt>
                            <dd class="-mt-2 break-words sm:mt-0">{value}</dd>
                        }
                    })
                    .collect_view()}
            </dl>
        </section>
    }
}

/// Yeni ürün ya da kartı düzenleme sayfası. Kaydedince ürünün sayfasına döner.
#[component]
fn ProductEditor(product: Option<Product>, lookups: Lookups) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    // Vazgeç: var olan ürünün sayfasına, yeni üründe listeye.
    let back_href = product
        .as_ref()
        .map_or_else(|| LIST.to_owned(), |p| format!("/urunler/{}", p.id));
    let back = {
        let navigate = navigate.clone();
        let back_href = back_href.clone();
        Callback::new(move |()| navigate(&back_href, Default::default()))
    };
    let saved = Callback::new(move |(product, created): (Product, bool)| {
        let label = product_label(&product.fields);
        toasts.show(if created {
            format!("Ürün eklendi: {label}")
        } else {
            format!("Ürün kaydedildi: {label}")
        });
        navigate(&format!("/urunler/{}", product.id), Default::default());
    });
    let (title, back_label, lead) = match &product {
        None => (
            "Yeni ürün".to_owned(),
            "← Ürünler".to_owned(),
            "Ürünün kartını açın: stok kodu, ürün adı ve KDV oranı zorunludur. Kart stok eklemez; mal stoğa alış faturasıyla girer.",
        ),
        Some(p) => (
            "Ürünü düzenle".to_owned(),
            format!("← {}", p.fields.name),
            "Kartın bilgilerini değiştirin. Kaydedince ürünün sayfası açılır.",
        ),
    };

    view! {
        <PageTitle title back_href back_label />
        <p class=LEAD>{lead}</p>
        <section class="mt-4 rounded-xl bg-white shadow-sm">
            <ProductForm product lookups on_close=back on_saved=saved />
        </section>
    }
}

/// Ürün ekleme ve düzenleme formu. `product` yoksa yeni üründür.
#[component]
fn ProductForm(
    product: Option<Product>,
    lookups: Lookups,
    on_close: Callback<()>,
    on_saved: Callback<(Product, bool)>,
) -> impl IntoView {
    let creating = product.is_none();
    // Yeni ürünün kimliği form açılırken bir kez üretilir. Kaydet iki kez basılsa ya da
    // bağlantı koptuğu için tekrar gönderilse de aynı kimlik gider; ikinci ürün açılmaz.
    let id = product.as_ref().map_or_else(Uuid::now_v7, |p| p.id);
    let start = product.map(|p| p.fields);
    let text = |value: Option<String>| RwSignal::new(value.unwrap_or_default());
    let count =
        |value: Option<u32>| RwSignal::new(value.map(|n| n.to_string()).unwrap_or_default());

    let code = text(start.as_ref().map(|p| p.code.clone()));
    let name = text(start.as_ref().map(|p| p.name.clone()));
    let brand = text(start.as_ref().and_then(|p| p.brand.clone()));
    let category = text(start.as_ref().and_then(|p| p.category.clone()));
    let kind = RwSignal::new(start.as_ref().map_or(ProductKind::Goods, |p| p.kind));
    // Yeni üründe KDV oranı kartlarda en çok kullanılan oranla gelir (tek oran varsa o); kart
    // yoksa boş başlar ve seçilir.
    let tax_rate = RwSignal::new(
        start
            .as_ref()
            .map(|p| p.tax_rate_id.to_string())
            .unwrap_or_default(),
    );
    if creating {
        if let [only] = lookups.tax_rates.as_slice() {
            tax_rate.set(only.id.to_string());
        }
        spawn_local(async move {
            let Ok(products) = api::products(String::new(), true).await else {
                return;
            };
            let mut counts: HashMap<Uuid, usize> = HashMap::new();
            for product in &products {
                *counts.entry(product.fields.tax_rate_id).or_default() += 1;
            }
            let common = counts
                .into_iter()
                .max_by_key(|(_, count)| *count)
                .map(|(rate, _)| rate);
            if let Some(rate) = common
                && tax_rate.try_get_untracked().is_some_and(|t| t.is_empty())
            {
                tax_rate.try_set(rate.to_string());
            }
        });
    }
    let currency = RwSignal::new(start.as_ref().map_or(Currency::Eur, |p| p.default_currency));
    let list_price = text(
        start
            .as_ref()
            .and_then(|p| p.list_price)
            .map(format::unit_price),
    );
    let expiry_tracked = RwSignal::new(start.as_ref().is_none_or(|p| p.expiry_tracked));
    let units_per_box = count(start.as_ref().and_then(|p| p.units_per_box));
    let reorder_level = count(start.as_ref().and_then(|p| p.reorder_level));
    let is_active = RwSignal::new(start.as_ref().is_none_or(|p| p.is_active));

    let errors = RwSignal::new(Vec::<FieldError>::new());
    let general_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let error_for = move |field: &'static str| {
        Signal::derive(move || {
            errors.with(|list| {
                list.iter()
                    .find(|error| error.field == field)
                    .map(|error| error.message.clone())
            })
        })
    };
    // "true"/"false" metni: düz bool öznitelik boş yazılır ve aria-[invalid=true] tutmaz.
    let invalid = move |field: &'static str| {
        move || {
            if error_for(field).with(Option::is_some) {
                "true"
            } else {
                "false"
            }
        }
    };

    // Yalnızca yeni üründe stok koduna odaklanır: var olan kartı açmak telefonda klavyeyi açmasın.
    let first_input = NodeRef::<html::Input>::new();
    Effect::new(move || {
        if creating && let Some(input) = first_input.get() {
            let _ = input.focus();
        }
    });

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general_error.set(None);
        let input = match read_form(&FormValues {
            code: code.get_untracked(),
            name: name.get_untracked(),
            brand: brand.get_untracked(),
            category: category.get_untracked(),
            kind: kind.get_untracked(),
            tax_rate: tax_rate.get_untracked(),
            currency: currency.get_untracked(),
            list_price: list_price.get_untracked(),
            expiry_tracked: expiry_tracked.get_untracked(),
            units_per_box: units_per_box.get_untracked(),
            reorder_level: reorder_level.get_untracked(),
            is_active: is_active.get_untracked(),
        }) {
            Ok(input) => input,
            Err(list) => {
                general_error.set(Some(fix_summary(list.len())));
                return errors.set(list);
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::save_product(id, &input).await {
                Ok(product) => on_saved.run((product, creating)),
                Err(error) if error.is(ProblemCode::Conflict) => {
                    // Tek çakışma nedeni stok kodudur.
                    errors.set(vec![FieldError {
                        field: "code".to_owned(),
                        message: error.message(),
                    }]);
                    busy.set(false);
                }
                Err(error) => {
                    let fields = error.field_errors().to_vec();
                    general_error.set(Some(if fields.is_empty() {
                        error.message()
                    } else {
                        fix_summary(fields.len())
                    }));
                    errors.set(fields);
                    busy.set(false);
                }
            }
        });
    };

    let goods = move || kind.get() == ProductKind::Goods;

    view! {
        <form on:submit=submit novalidate class="space-y-4 px-4 py-4 sm:px-5">
            <div class="grid gap-4 sm:grid-cols-3">
                <Field label="Stok kodu" error=error_for("code")>
                    <input
                        type="text"
                        node_ref=first_input
                        autocomplete="off"
                        spellcheck="false"
                        maxlength="40"
                        bind:value=code
                        aria-invalid=invalid("code")
                        class=INPUT
                    />
                </Field>
                <Field label="Ürün adı" error=error_for("name") class="sm:col-span-2">
                    <input
                        type="text"
                        autocomplete="off"
                        maxlength="200"
                        bind:value=name
                        aria-invalid=invalid("name")
                        class=INPUT
                    />
                </Field>
            </div>

            <div class="grid gap-4 sm:grid-cols-3">
                <Field label="Marka" error=error_for("brand")>
                    <input type="text" autocomplete="off" bind:value=brand class=INPUT />
                </Field>
                <Field label="Kategori" error=error_for("category")>
                    <input type="text" autocomplete="off" bind:value=category class=INPUT />
                </Field>
                <Field label="Tür" error=error_for("kind")>
                    <select
                        class=INPUT
                        on:change=move |event| {
                            let service = event_target_value(&event) == "service";
                            kind.set(if service { ProductKind::Service } else { ProductKind::Goods });
                            if service {
                                expiry_tracked.set(false);
                            }
                        }
                    >
                        <option value="goods" selected=goods>
                            "Mal (stoklu)"
                        </option>
                        <option value="service" selected=move || !goods()>
                            "Hizmet (stoksuz)"
                        </option>
                    </select>
                </Field>
            </div>

            <div class="grid gap-4 sm:grid-cols-3">
                <Field label="KDV oranı" error=error_for("tax_rate_id")>
                    <select
                        class=INPUT
                        aria-invalid=invalid("tax_rate_id")
                        on:change=move |event| tax_rate.set(event_target_value(&event))
                    >
                        <option value="" disabled selected=move || tax_rate.with(String::is_empty)>
                            "Seçin"
                        </option>
                        {lookups
                            .tax_rates
                            .iter()
                            .map(|rate| {
                                let value = rate.id.to_string();
                                let selected = {
                                    let value = value.clone();
                                    move || tax_rate.with(|t| *t == value)
                                };
                                view! {
                                    <option value=value selected=selected>
                                        {format!("%{}", format::percent(rate.percent))}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </Field>
                <Field
                    label="Liste fiyatı"
                    error=error_for("list_price")
                    hint="İsteğe bağlı. Örnek: 1.234,56"
                    class="sm:col-span-2"
                >
                    // Izgara: iki kutunun genişliği INPUT'taki w-full'a rağmen sabit kalır.
                    <div class="grid grid-cols-[minmax(0,1fr)_7rem] gap-2">
                        <input
                            type="text"
                            inputmode="decimal"
                            autocomplete="off"
                            bind:value=list_price
                            aria-invalid=invalid("list_price")
                            class=format!("{INPUT} text-right tabular-nums")
                        />
                        <select
                            aria-label="Para birimi"
                            class=INPUT
                            on:change=move |event| {
                                if let Ok(code) = event_target_value(&event).parse() {
                                    currency.set(code);
                                }
                            }
                        >
                            {lookups
                                .currencies
                                .iter()
                                .map(|info| {
                                    let code = info.code;
                                    view! {
                                        <option
                                            value=code.to_string()
                                            selected=move || currency.get() == code
                                        >
                                            {format!("{} {}", code, info.symbol)}
                                        </option>
                                    }
                                })
                                .collect_view()}
                        </select>
                    </div>
                </Field>
            </div>

            <Show when=goods>
                <div class="grid gap-4 sm:grid-cols-3">
                    <Field
                        label="Kutu içi adet"
                        error=error_for("units_per_box")
                        hint="Alışta kutuyu adede çevirmek için"
                    >
                        <input
                            type="text"
                            inputmode="numeric"
                            autocomplete="off"
                            bind:value=units_per_box
                            aria-invalid=invalid("units_per_box")
                            class=format!("{INPUT} text-right tabular-nums")
                        />
                    </Field>
                    <Field
                        label="Kritik stok (adet)"
                        error=error_for("reorder_level")
                        hint="Bunun altına inince uyarı"
                    >
                        <input
                            type="text"
                            inputmode="numeric"
                            autocomplete="off"
                            bind:value=reorder_level
                            aria-invalid=invalid("reorder_level")
                            class=format!("{INPUT} text-right tabular-nums")
                        />
                    </Field>
                    <div class="space-y-1">
                        <span class="block text-sm font-medium text-slate-700">"Son kullanma tarihi"</span>
                        <label class="flex items-center gap-2 py-2 text-sm">
                            <input
                                type="checkbox"
                                class="h-4 w-4 rounded border-slate-300"
                                prop:checked=move || expiry_tracked.get()
                                on:change=move |event| expiry_tracked.set(event_target_checked(&event))
                            />
                            "Partilerde SKT takip edilsin"
                        </label>
                        {move || {
                            error_for("expiry_tracked")
                                .get()
                                .map(|message| {
                                    view! { <span class="block text-sm text-red-700">{message}</span> }
                                })
                        }}
                    </div>
                </div>
            </Show>

            <Show when=move || !creating>
                <label class="flex items-center gap-2 text-sm">
                    <input
                        type="checkbox"
                        class="h-4 w-4 rounded border-slate-300"
                        prop:checked=move || is_active.get()
                        on:change=move |event| is_active.set(event_target_checked(&event))
                    />
                    "Aktif"
                    <span class="text-slate-500">
                        "(pasif ürün listelerde ve yeni belgelerde görünmez)"
                    </span>
                </label>
            </Show>

            <ErrorAlert message=general_error />

            <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                    "Vazgeç"
                </button>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet" }}
                </button>
            </div>
        </form>
    }
}

/// Formdaki ham değerler.
struct FormValues {
    code: String,
    name: String,
    brand: String,
    category: String,
    kind: ProductKind,
    tax_rate: String,
    currency: Currency,
    list_price: String,
    expiry_tracked: bool,
    units_per_box: String,
    reorder_level: String,
    is_active: bool,
}

/// Formu API gövdesine çevirir. Sayıların yazımı ve seçimler burada denetlenir;
/// geri kalan kurallar sunucudadır.
fn read_form(values: &FormValues) -> Result<ProductInput, Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut fail = |field: &str, message: String| {
        errors.push(FieldError {
            field: field.to_owned(),
            message,
        });
    };
    let optional = |text: &str| {
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let goods = values.kind == ProductKind::Goods;

    // Zorunlu alanlar sunucuya gitmeden söylenir: hepsi birden, kendi kutularının altında.
    if values.code.trim().is_empty() {
        fail("code", "Stok kodunu yazın.".to_owned());
    }
    if values.name.trim().is_empty() {
        fail("name", "Ürün adını yazın.".to_owned());
    }
    let tax_rate_id = values.tax_rate.parse::<Uuid>().ok();
    if tax_rate_id.is_none() {
        fail("tax_rate_id", "KDV oranını seçin.".to_owned());
    }
    let list_price = match values.list_price.trim() {
        "" => None,
        text => match format::parse_decimal(text) {
            Ok(price) => Some(price),
            Err(error) => {
                fail("list_price", error.to_string());
                None
            }
        },
    };
    let mut whole = |field: &str, text: &str| -> Option<u32> {
        if !goods || text.trim().is_empty() {
            return None;
        }
        match format::parse_decimal(text) {
            Ok(value) => match u32::try_from(value)
                .ok()
                .filter(|_| value.fract() == Decimal::ZERO)
            {
                Some(n) => Some(n),
                None => {
                    fail(field, "Sıfır ya da artı bir tam sayı yazın.".to_owned());
                    None
                }
            },
            Err(error) => {
                fail(field, error.to_string());
                None
            }
        }
    };
    let units_per_box = whole("units_per_box", &values.units_per_box);
    let reorder_level = whole("reorder_level", &values.reorder_level);

    match tax_rate_id {
        Some(tax_rate_id) if errors.is_empty() => Ok(ProductInput {
            code: values.code.trim().to_owned(),
            name: values.name.trim().to_owned(),
            brand: optional(&values.brand),
            kind: values.kind,
            category: optional(&values.category),
            tax_rate_id,
            default_currency: values.currency,
            list_price,
            expiry_tracked: goods && values.expiry_tracked,
            units_per_box,
            reorder_level,
            is_active: values.is_active,
        }),
        _ => Err(errors),
    }
}
