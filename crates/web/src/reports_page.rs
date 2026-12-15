//! Raporlar (Faz 4): `/raporlar` katalog, `/raporlar/{key}` rapor sayfası.
//!
//! Her rapor aynı biçimde bir tablo döndürür (`ReportTable`); bu sayfa seçenekleri (dönem,
//! para birimi, kırılım, süzgeçler) raporun katalog bilgisinden kurar, tabloyu ve grafiği
//! çizer. Excel aynı sorguyla sunucudan iner; yazdırma tarayıcının yazdırma düzeniyle.
//! `ReportView` başka sayfalarda da (pano, müşavir paketi) kullanılır.
//!
//! Seçenekler değişince adrese yazılır (geçmişe yeni kayıt eklemeden): tablodaki bir bağlantıdan
//! (belge, cari, gider dökümü) geri dönünce rapor aynı dönem ve seçeneklerle açılır.
//!
//! Geniş tablolar sığsın diye çok sütunlu raporda hücreler sıkışır ve başlıklar iki satıra
//! kırılır; ilk sütun yana kayarken yerinde durur. Telefonda tablo yana kayar ve bunu söyleyen
//! bir satır görünür; yaşlandırma raporları telefonda kart olarak dizilir (cari, toplam,
//! dilimler).

use dirhem_api_types::{
    BarChart, Cell, ColumnKind, PeriodKind, Product, ReportFilter, ReportGroup, ReportInfo,
    ReportTable, SegmentBars,
};
use dirhem_domain::format;
use leptos::html;
use leptos::prelude::*;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;

use crate::api::{self, PartyRole, get};
use crate::api_money;
use crate::charts;
use crate::money_ui::{PartyChoice, PartyPicker};
use crate::sales_invoice::{ProductPicker, iso, today};
use crate::ui::{
    BackLink, EmptyState, FilterField, LoadError, NOTE_BOX, PageHeader, SECONDARY_BUTTON,
    TABLE_BOX, TD, TH, THEAD, sized_input,
};

const LINK: &str = "font-medium text-sky-800 hover:underline";

/// Yazdırırken çerçeve (menü, üst çubuk, alt bilgi) ve seçenekler gizlenir; tablo yatay A4.
const PRINT_CSS: &str = "@media print {
  nav[aria-label='Ana menü'], header, footer, [role=status] { display: none !important; }
  main { padding: 0 !important; }
  body { background: #fff !important; }
  @page { size: A4 landscape; margin: 10mm; }
}";

async fn catalog() -> Result<Vec<ReportInfo>, api::ApiError> {
    get("/api/v1/reports").await
}

// ---------------------------------------------------------------------------
// Katalog
// ---------------------------------------------------------------------------

#[component]
pub fn ReportsIndex() -> impl IntoView {
    let reports = LocalResource::new(catalog);
    view! {
        <PageHeader
            title="Raporlar"
            lead="Tutarlar EUR ile gösterilir; istenirse TL'ye çevrilir. Her rapor Excel'e aktarılır ve yazdırılır."
        />
        {move || match reports.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                view! { <LoadError message=format!("Raporlar yüklenemedi: {}", error.message()) /> }.into_any()
            }
            Some(Ok(list)) if list.is_empty() => {
                view! {
                    <EmptyState
                        text="Açabileceğiniz rapor yok."
                        hint="Raporlar rolünüzün izinlerine göre listelenir; yöneticinize sorun."
                    />
                }
                    .into_any()
            }
            Some(Ok(list)) => view! {
                <div class="mt-4 grid max-w-5xl gap-4 md:grid-cols-2">
                    {ReportGroup::ALL
                        .into_iter()
                        .filter_map(|group| {
                            let items: Vec<ReportInfo> =
                                list.iter().filter(|r| r.group == group).cloned().collect();
                            (!items.is_empty()).then(|| {
                                view! {
                                    <section class="rounded-xl bg-white p-5 shadow-sm">
                                        <h2 class="font-semibold">{group.label()}</h2>
                                        <ul class="mt-2 space-y-2">
                                            {items
                                                .into_iter()
                                                .map(|report| {
                                                    view! {
                                                        <li>
                                                            <A href=format!("/raporlar/{}", report.key) attr:class=LINK>
                                                                {report.title}
                                                            </A>
                                                            <p class="text-sm text-slate-600">{report.description}</p>
                                                        </li>
                                                    }
                                                })
                                                .collect_view()}
                                        </ul>
                                    </section>
                                }
                            })
                        })
                        .collect_view()}
                </div>
            }
                .into_any(),
        }}
    }
}

// ---------------------------------------------------------------------------
// Rapor sayfası
// ---------------------------------------------------------------------------

fn month_start(date: Date) -> Date {
    date.replace_day(1).unwrap_or(date)
}

/// `/raporlar/{key}`.
#[component]
pub fn ReportPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/raporlar/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let reports = LocalResource::new(catalog);
    move || {
        let key = key.get()?;
        Some(match reports.get() {
            None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => view! {
                <BackLink href="/raporlar" label="Raporlar" />
                <LoadError message=format!("Rapor yüklenemedi: {}", error.message()) />
            }
            .into_any(),
            Some(Ok(list)) => match list.into_iter().find(|r| r.key == key) {
                Some(info) => view! { <ReportScreen info /> }.into_any(),
                None => view! {
                    <BackLink href="/raporlar" label="Raporlar" />
                    <p class="text-slate-600">"Bu rapor yok ya da açma izniniz yok."</p>
                }
                .into_any(),
            },
        })
    }
}

#[component]
fn ReportScreen(info: ReportInfo) -> impl IntoView {
    // Adresteki `?a=b` değerleri (yüzde kodlaması çözülmüş).
    let asked = use_query_map().get_untracked();
    let initial = |key: &str| asked.get_str(key).unwrap_or_default().to_owned();
    let now = today();
    let from = RwSignal::new(
        Some(initial("from"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| iso(month_start(now))),
    );
    let to = RwSignal::new(
        Some(initial("to"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| iso(now)),
    );
    let as_of = RwSignal::new(
        Some(initial("as_of"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| iso(now)),
    );
    let currency = RwSignal::new(
        Some(initial("currency"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "EUR".to_owned()),
    );
    let by = RwSignal::new(
        Some(initial("by"))
            .filter(|v| !v.is_empty())
            .or_else(|| info.breakdowns.first().map(|c| c.key.clone()))
            .unwrap_or_default(),
    );
    let customer = RwSignal::new(None::<PartyChoice>);
    let supplier = RwSignal::new(None::<PartyChoice>);
    let product = RwSignal::new(None::<Product>);
    let brand = RwSignal::new(initial("brand"));
    // Gider dökümünün süzgeçleri: gider dağılımındaki satırın bağlantısıyla dolu gelir.
    let category = RwSignal::new(initial("category"));
    let account = RwSignal::new(initial("account"));
    // Bağlantıyla gelen kategori listede yoksa da ("Yazılan maaşlar": kategorisiz gider)
    // kutuda seçenek olarak kalır.
    let linked_category = category.get_untracked();

    let period = info.period;
    let currency_choice = info.currency_choice;
    let encode = |params: Vec<(&str, String)>| {
        params
            .into_iter()
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|(k, v)| {
                format!(
                    "{k}={}",
                    String::from(js_sys::encode_uri_component(v.trim()))
                )
            })
            .collect::<Vec<_>>()
            .join("&")
    };
    // Adresten geri okunabilen seçenekler. Cari ve ürün süzgeci adrese yazılmaz: seçicileri
    // yalnızca kimlikten doldurulamaz.
    let restorable = Memo::new(move |_| {
        let mut params: Vec<(&str, String)> = Vec::new();
        match period {
            PeriodKind::Range => {
                params.push(("from", from.get()));
                params.push(("to", to.get()));
            }
            PeriodKind::AsOf => params.push(("as_of", as_of.get())),
            PeriodKind::None => {}
        }
        if currency_choice {
            params.push(("currency", currency.get()));
        }
        params.push(("by", by.get()));
        params.push(("brand", brand.get()));
        params.push(("category", category.get()));
        params.push(("account", account.get()));
        encode(params)
    });
    let query = Memo::new(move |_| {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(c) = customer.get() {
            params.push(("customer_id", c.id.to_string()));
        }
        if let Some(s) = supplier.get() {
            params.push(("supplier_id", s.id.to_string()));
        }
        if let Some(p) = product.get() {
            params.push(("product_id", p.id.to_string()));
        }
        [restorable.get(), encode(params)]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("&")
    });
    // Seçenek değişince adres de değişir (geçmişe kayıt eklemeden): bir bağlantıdan geri
    // dönünce rapor aynı seçeneklerle açılır. İlk açılışta adrese dokunulmaz.
    let navigate = use_navigate();
    let path = use_location().pathname.get_untracked();
    Effect::new(move |shown: Option<String>| {
        let current = restorable.get();
        if shown.is_some_and(|shown| shown != current) {
            navigate(
                &format!("{path}?{current}"),
                NavigateOptions {
                    replace: true,
                    scroll: false,
                    ..Default::default()
                },
            );
        }
        current
    });
    let key = info.key.clone();
    let table = LocalResource::new(move || {
        let url = format!("/api/v1/reports/{key}?{}", query.get());
        async move { get::<ReportTable>(&url).await }
    });
    let excel_key = info.key.clone();
    // Yaşlandırma telefonda kart olarak dizilir: dilimler yana kaymadan görünür.
    let phone_cards = matches!(info.key.as_str(), "aging" | "payables-aging");

    let presets = move |label: &'static str, range: fn(Date) -> (Date, Date)| {
        view! {
            <button
                type="button"
                class="rounded-md px-2 py-1 text-sm text-sky-800 hover:bg-sky-50"
                on:click=move |_| {
                    let (start, end) = range(today());
                    from.set(iso(start));
                    to.set(iso(end));
                }
            >
                {label}
            </button>
        }
    };
    let product_input = NodeRef::<html::Input>::new();

    view! {
        <style>{PRINT_CSS}</style>
        <BackLink href="/raporlar" label="Raporlar" />
        <div class="flex flex-wrap items-baseline justify-between gap-3 print:hidden">
            <h1 class="text-xl font-semibold">{info.title.clone()}</h1>
        </div>
        <p class="mt-1 max-w-3xl text-sm text-slate-600 print:hidden">{info.description.clone()}</p>

        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-3 rounded-xl bg-white p-4 shadow-sm print:hidden">
            {(period == PeriodKind::Range).then(|| view! {
                <FilterField label="Başlangıç">
                    <input type="date" aria-label="Başlangıç" bind:value=from class=sized_input("w-40") />
                </FilterField>
                <FilterField label="Bitiş">
                    <input type="date" aria-label="Bitiş" bind:value=to class=sized_input("w-40") />
                </FilterField>
                <div class="flex gap-1 pb-1" role="group" aria-label="Hazır dönemler">
                    {presets("Bu ay", |d| (month_start(d), d))}
                    {presets("Geçen ay", |d| {
                        let end = month_start(d).previous_day().unwrap_or(d);
                        (month_start(end), end)
                    })}
                    {presets("Bu yıl", |d| (d.replace_ordinal(1).unwrap_or(d), d))}
                </div>
            })}
            {(period == PeriodKind::AsOf).then(|| view! {
                <FilterField label="Gün">
                    <input type="date" aria-label="Gün" bind:value=as_of class=sized_input("w-40") />
                </FilterField>
            })}
            {currency_choice.then(|| view! {
                <FilterField label="Para birimi">
                    <select aria-label="Para birimi" class=sized_input("w-28")
                        prop:value=move || currency.get()
                        on:change=move |e| currency.set(event_target_value(&e))>
                        <option value="EUR">"EUR"</option>
                        <option value="TRY">"TL"</option>
                    </select>
                </FilterField>
            })}
            {(info.breakdowns.len() > 1).then(|| {
                let choices = info.breakdowns.clone();
                // Etiket katalogdan: gerçek kırılımda "Kırılım"; ilk N, sıralama ya da gün eşiği
                // seçtiren raporda seçeneğin kendi adı ("Sıralama", "Çıkışsız geçen süre").
                let label = info.breakdown_label.clone();
                view! {
                    <label class="text-sm text-slate-600">
                        <span class="block text-xs">{label.clone()}</span>
                        <select aria-label=label class=sized_input("w-44")
                            prop:value=move || by.get()
                            on:change=move |e| by.set(event_target_value(&e))>
                            {choices
                                .into_iter()
                                .map(|c| view! { <option value=c.key.clone()>{c.label}</option> })
                                .collect_view()}
                        </select>
                    </label>
                }
            })}
            {info.filters.iter().map(|filter| match filter {
                ReportFilter::Customer => view! {
                    <div class="w-64"><PartyPicker label="Müşteri" role=PartyRole::Customer selected=customer filter=true /></div>
                }.into_any(),
                ReportFilter::Supplier => view! {
                    <div class="w-64"><PartyPicker label="Tedarikçi" role=PartyRole::Supplier selected=supplier filter=true /></div>
                }.into_any(),
                ReportFilter::Product => view! {
                    <div class="w-72 text-sm text-slate-600">
                        <span class="block text-xs">"Ürün"</span>
                        {move || match product.get() {
                            Some(p) => view! {
                                <div class="flex items-center justify-between gap-2 rounded-lg border border-slate-300 bg-white px-3 py-2 text-slate-900">
                                    <span class="truncate">{format!("{} · {}", p.fields.name, p.fields.code)}</span>
                                    <button type="button" class="text-xs text-sky-800 hover:underline" on:click=move |_| product.set(None)>"Kaldır"</button>
                                </div>
                            }.into_any(),
                            None => view! {
                                <ProductPicker
                                    input_ref=product_input
                                    disabled=false
                                    on_add=Callback::new(move |chosen: Vec<Product>| product.set(chosen.into_iter().next()))
                                />
                            }.into_any(),
                        }}
                    </div>
                }.into_any(),
                ReportFilter::Brand => view! {
                    <FilterField label="Marka">
                        <input type="search" aria-label="Marka" placeholder="Tümü" bind:value=brand class=sized_input("w-44") />
                    </FilterField>
                }.into_any(),
                ReportFilter::ExpenseCategory => {
                    let categories = LocalResource::new(api_money::expense_categories);
                    let linked = linked_category.clone();
                    view! {
                        <FilterField label="Kategori">
                            <select aria-label="Kategori" class=sized_input("w-56")
                                on:change=move |e| category.set(event_target_value(&e))>
                                <option value="" selected=move || category.with(String::is_empty)>"Tümü"</option>
                                {move || {
                                    let mut names: Vec<String> = categories
                                        .get()
                                        .and_then(Result::ok)
                                        .unwrap_or_default()
                                        .into_iter()
                                        .map(|c| c.input.name)
                                        .collect();
                                    if !linked.is_empty() && !names.contains(&linked) {
                                        names.insert(0, linked.clone());
                                    }
                                    names
                                        .into_iter()
                                        .map(|name| {
                                            let value = name.clone();
                                            let chosen = name.clone();
                                            view! {
                                                <option value=value selected=move || category.with(|c| *c == chosen)>
                                                    {name}
                                                </option>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </select>
                        </FilterField>
                    }.into_any()
                }
                ReportFilter::ExpenseAccount => view! {
                    <FilterField label="Hesap">
                        <input type="search" aria-label="Hesap" placeholder="Tümü" inputmode="numeric" bind:value=account class=sized_input("w-28") />
                    </FilterField>
                }.into_any(),
            }).collect_view()}
            <div class="ml-auto flex gap-2">
                // `download` ve `rel="external"`: yönlendirici bağlantıyı sayfa sanmaz, tarayıcı
                // dosyayı kaydeder.
                <a
                    class=SECONDARY_BUTTON
                    href=move || format!("/api/v1/reports/{excel_key}/xlsx?{}", query.get())
                    download=""
                    rel="external"
                >
                    "Excel"
                </a>
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| { let _ = window().print(); }>
                    "Yazdır"
                </button>
            </div>
        </div>

        {move || match table.get() {
            None => view! { <p class=NOTE_BOX>"Hazırlanıyor…"</p> }.into_any(),
            Some(Err(error)) => {
                // Seçenek hatası (ör. bitiş başlangıçtan önce) alan mesajıyla gelir.
                let message = match error.field_errors().first() {
                    Some(field) => field.message.clone(),
                    None => error.message(),
                };
                view! { <LoadError message=format!("Rapor hazırlanamadı: {message}") /> }.into_any()
            }
            Some(Ok(table)) => view! { <ReportView table phone_cards /> }.into_any(),
        }}
    }
}

// ---------------------------------------------------------------------------
// Tablo ve grafik
// ---------------------------------------------------------------------------

/// Hücrenin ekrandaki metni.
pub fn cell_text(cell: &Cell, kind: ColumnKind) -> String {
    match cell {
        Cell::Empty => String::new(),
        Cell::Text(text) | Cell::Link { text, .. } => text.clone(),
        Cell::Date(date) => format::date(*date),
        Cell::Number(value) => match kind {
            ColumnKind::Integer => format::decimal(*value, 0),
            ColumnKind::Rate => format::unit_price(*value),
            ColumnKind::Percent => format!("%{}", format::decimal(*value, 1)),
            _ => format::decimal(*value, 2),
        },
    }
}

fn cell_view(cell: Cell, kind: ColumnKind) -> AnyView {
    match cell {
        Cell::Link { text, href } => view! { <A href=href attr:class=LINK>{text}</A> }.into_any(),
        other => {
            let negative = other
                .number()
                .is_some_and(|v| v.is_sign_negative() && !v.is_zero());
            let text = cell_text(&other, kind);
            view! { <span class=("text-red-700", negative)>{text}</span> }.into_any()
        }
    }
}

fn align(kind: ColumnKind) -> &'static str {
    match kind {
        ColumnKind::Text => "",
        ColumnKind::Date => "whitespace-nowrap",
        _ => "whitespace-nowrap text-right tabular-nums",
    }
}

/// Başlık hücresinin hizası: sayı sütununda sağa. Başlık kırılabilir ("İndirilecek KDV (TL)"
/// iki satır olur): sütun, başlığı yüzünden genişlemez.
fn head_align(kind: ColumnKind) -> &'static str {
    match kind {
        ColumnKind::Text | ColumnKind::Date => "",
        _ => "text-right",
    }
}

/// Çok sütunlu raporun hücresi: daha az boşluk (geniş tablo ekrana sığsın).
const TIGHT_CELL: &str = "px-2.5 py-2";
/// Yana kayarken yerinde duran ilk sütun.
const STICKY: &str = "sticky left-0 z-[1]";

/// Telefonda kart: ilk hücre başlık, son hücre (toplam) sağda, ötekiler "ad: değer" olarak.
/// Boş hücreler yazılmaz.
fn phone_card(
    columns: &[dirhem_api_types::Column],
    cells: Vec<Cell>,
    emphasis: bool,
) -> impl IntoView + use<> {
    let kinds: Vec<ColumnKind> = columns.iter().map(|c| c.kind).collect();
    let labels: Vec<String> = columns.iter().map(|c| c.label.clone()).collect();
    let last = cells.len().saturating_sub(1);
    let mut cells = cells.into_iter().enumerate();
    let first = kinds.first().copied().unwrap_or(ColumnKind::Text);
    let title = cells.next().map(|(_, cell)| cell_view(cell, first));
    let mut total = None;
    let mut details = Vec::new();
    for (i, cell) in cells {
        let kind = kinds.get(i).copied().unwrap_or(ColumnKind::Text);
        if i == last && kinds.len() > 2 {
            total = Some(view! {
                <span class="whitespace-nowrap font-semibold tabular-nums">{cell_view(cell, kind)}</span>
            });
        } else if !matches!(cell, Cell::Empty) && cell.number().is_none_or(|v| !v.is_zero()) {
            let label = labels.get(i).cloned().unwrap_or_default();
            details.push(view! {
                <span class="whitespace-nowrap">
                    <span class="text-slate-500">{format!("{label}: ")}</span>
                    <span class="tabular-nums">{cell_view(cell, kind)}</span>
                </span>
            });
        }
    }
    view! {
        <li class="rounded-xl bg-white px-4 py-3 shadow-sm" class=("bg-slate-50", emphasis) class=("font-semibold", emphasis)>
            <div class="flex items-baseline justify-between gap-3">
                <span class="min-w-0 break-words">{title}</span>
                {total}
            </div>
            <p class="mt-1 flex flex-wrap gap-x-3 gap-y-0.5 text-xs font-normal">{details}</p>
        </li>
    }
}

/// Raporun tablosu, grafiği ve açıklamaları. `phone_cards`: telefonda tablo yerine kartlar.
#[component]
pub fn ReportView(table: ReportTable, #[prop(optional)] phone_cards: bool) -> impl IntoView {
    let ReportTable {
        title,
        subtitle,
        columns,
        rows,
        totals,
        notes,
        chart,
        segments,
    } = table;
    let kinds: Vec<ColumnKind> = columns.iter().map(|c| c.kind).collect();
    let chart_view = chart.and_then(|spec| bar_chart(&spec, &rows, kinds.get(spec.value).copied()));
    let segments_view = segments.and_then(|spec| segment_bars(&spec, &columns, &rows));
    let span = u32::try_from(columns.len()).unwrap_or(1);
    // Çok sütunlu raporda hücreler sıkışır (geniş tablo 1280 piksele sığsın).
    let tight = columns.len() > 6;
    let (th, td) = if tight {
        (format!("{TIGHT_CELL} font-semibold"), TIGHT_CELL.to_owned())
    } else {
        (TH.to_owned(), TD.to_owned())
    };
    let cards = phone_cards.then(|| {
        let mut list: Vec<AnyView> = rows
            .iter()
            .map(|row| phone_card(&columns, row.cells.clone(), row.emphasis).into_any())
            .collect();
        if let Some(cells) = totals.clone() {
            list.push(phone_card(&columns, cells, true).into_any());
        }
        view! {
            <ul class="mt-4 space-y-2 text-sm sm:hidden print:hidden" aria-label="Rapor satırları">
                {if list.is_empty() {
                    view! {
                        <li class="rounded-xl bg-white px-4 py-6 text-center text-slate-500 shadow-sm">
                            "Bu seçimde kayıt yok. Dönemi genişletin ya da süzgeçleri kaldırın."
                        </li>
                    }
                        .into_any()
                } else {
                    list.into_iter().collect_view().into_any()
                }}
            </ul>
        }
    });
    // Telefonda tablo yana kayar: bunu söyleyen satır (kart düzeninde gerekmez).
    let scroll_hint = (!phone_cards && columns.len() > 3).then(|| {
        view! {
            <p class="mt-3 text-xs text-slate-500 sm:hidden print:hidden">
                "Tablo geniş: öteki sütunlar için tabloyu yana kaydırın. İlk sütun yerinde kalır."
            </p>
        }
    });
    let th_first = format!("{th} {STICKY} bg-white");
    view! {
        <div class="mt-4">
            <h2 class="text-lg font-semibold">{title}</h2>
            <p class="text-sm text-slate-600">{subtitle}</p>
        </div>
        {chart_view}
        {segments_view}
        {cards}
        {scroll_hint}
        <div
            class=format!("{TABLE_BOX} print:shadow-none")
            class=("hidden", phone_cards)
            class=("sm:block", phone_cards)
        >
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        {columns
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let base = if i == 0 { th_first.clone() } else { th.clone() };
                                view! { <th scope="col" class=format!("{base} {}", head_align(c.kind))>{c.label.clone()}</th> }
                            })
                            .collect_view()}
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {if rows.is_empty() {
                        crate::ui::message_row(
                            "Bu seçimde kayıt yok. Dönemi genişletin ya da süzgeçleri kaldırın."
                                .to_owned(),
                            span,
                        )
                    } else {
                        rows.into_iter()
                            .map(|row| {
                                let indent = row.level;
                                let kinds = kinds.clone();
                                let td = td.clone();
                                // Yerinde duran ilk hücrenin zemini satırınki gibi.
                                let first_bg = if row.emphasis { "bg-slate-50" } else { "bg-white" };
                                view! {
                                    <tr class=("bg-slate-50", row.emphasis) class=("font-semibold", row.emphasis)>
                                        {row
                                            .cells
                                            .into_iter()
                                            .enumerate()
                                            .map(|(i, cell)| {
                                                let kind = kinds.get(i).copied().unwrap_or(ColumnKind::Text);
                                                let pad = match (i, indent) {
                                                    (0, 1) => " pl-8",
                                                    (0, 2) => " pl-12",
                                                    (0, 3..) => " pl-16",
                                                    _ => "",
                                                };
                                                let sticky = if i == 0 { format!(" {STICKY} {first_bg}") } else { String::new() };
                                                view! { <td class=format!("{td} {}{pad}{sticky}", align(kind))>{cell_view(cell, kind)}</td> }
                                            })
                                            .collect_view()}
                                    </tr>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </tbody>
                {totals.map(|cells| {
                    let kinds = kinds.clone();
                    view! {
                        <tfoot class="border-t-2 border-slate-300 font-semibold">
                            <tr>
                                {cells
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, cell)| {
                                        let kind = kinds.get(i).copied().unwrap_or(ColumnKind::Text);
                                        let sticky = if i == 0 { format!(" {STICKY} bg-white") } else { String::new() };
                                        view! { <td class=format!("{td} {}{sticky}", align(kind))>{cell_view(cell, kind)}</td> }
                                    })
                                    .collect_view()}
                            </tr>
                        </tfoot>
                    }
                })}
            </table>
        </div>
        {(!notes.is_empty()).then(|| view! {
            <ul class="mt-2 space-y-1 text-xs text-slate-600">
                {notes.into_iter().map(|n| view! { <li>{n}</li> }).collect_view()}
            </ul>
        })}
    }
}

/// Bölmeli çubuklar: her vurgulu satır (ara toplam) bir çubuktur; bölmeler `parts`
/// sütunlarındaki tutarlardır, adları sütun başlıklarıdır. Sayılar alttaki tablodadır.
fn segment_bars(
    spec: &SegmentBars,
    columns: &[dirhem_api_types::Column],
    rows: &[dirhem_api_types::Row],
) -> Option<AnyView> {
    let names: Vec<String> = spec
        .parts
        .iter()
        .map(|&part| {
            columns
                .get(part)
                .map(|c| c.label.clone())
                .unwrap_or_default()
        })
        .collect();
    let bars: Vec<AnyView> = rows
        .iter()
        .filter(|row| row.emphasis)
        .filter_map(|row| {
            let label = row.cells.get(spec.label)?.label()?;
            let parts: Vec<(String, Decimal)> = spec
                .parts
                .iter()
                .zip(&names)
                .map(|(&part, name)| {
                    let value = row.cells.get(part).and_then(Cell::number);
                    (name.clone(), value.unwrap_or_default())
                })
                .collect();
            // Çubuğun adı para birimidir: tutarların birimi de odur.
            charts::segmented_bar(label, label, &parts)
        })
        .collect();
    if bars.is_empty() {
        return None;
    }
    Some(
        view! {
            <div class="mt-3 max-w-3xl rounded-xl bg-white p-4 shadow-sm print:shadow-none">
                <div class="space-y-3">{bars}</div>
                {charts::segment_legend(&names)}
            </div>
        }
        .into_any(),
    )
}

/// Yatay çubuk grafik: satırlar tablodaki sırayla, ilk `limit` tanesi. Genişlikler en büyük
/// değere göre yüzdedir (kayan nokta yok).
fn bar_chart(
    spec: &BarChart,
    rows: &[dirhem_api_types::Row],
    kind: Option<ColumnKind>,
) -> Option<AnyView> {
    let kind = kind.unwrap_or(ColumnKind::Money);
    // (ad hücresi, değer, değer hücresi). Ad bağlantıysa grafikte de bağlantıdır.
    let items: Vec<(Cell, Decimal, Cell)> = rows
        .iter()
        .filter(|r| r.level == 0 && !r.emphasis)
        .filter_map(|r| {
            let label = r.cells.get(spec.label)?.clone();
            let cell = r.cells.get(spec.value)?.clone();
            Some((label, cell.number()?, cell))
        })
        .take(spec.limit)
        .collect();
    let max = items.iter().map(|(_, v, _)| *v).max()?;
    if items.len() < 2 || max <= Decimal::ZERO {
        return None;
    }
    Some(
        view! {
            <div class="mt-3 max-w-3xl space-y-1.5 rounded-xl bg-white p-4 shadow-sm print:shadow-none">
                {items
                    .into_iter()
                    .map(|(label, value, cell)| {
                        let width = (value.max(Decimal::ZERO) * Decimal::ONE_HUNDRED / max)
                            .round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero);
                        let title = label.label().unwrap_or_default().to_owned();
                        let name = match label {
                            Cell::Link { text, href } => {
                                view! { <A href=href attr:class=LINK>{text}</A> }.into_any()
                            }
                            _ => title.clone().into_any(),
                        };
                        view! {
                            <div class="grid grid-cols-[minmax(0,12rem)_1fr_auto] items-center gap-3 text-sm">
                                <span class="truncate text-slate-700" title=title>{name}</span>
                                <div class="h-3 rounded bg-slate-100">
                                    <div class="h-3 rounded bg-sky-600" style=format!("width: {width}%")></div>
                                </div>
                                <span class="tabular-nums text-slate-700">{cell_text(&cell, kind)}</span>
                            </div>
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_any(),
    )
}
