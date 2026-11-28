//! Eski faturalar: mevcut programdan aktarılan geçmiş faturaların salt okunur arşivi.
//! `/eski-faturalar` liste (`?cari=<id>` o müşterinin faturaları), `/eski-faturalar/{id}`
//! ayrıntı. Liste kartlarla dizilir (telefonda da bütün bilgiler görünür); kartın tamamı
//! faturayı açar.

use std::collections::BTreeMap;

use dirhem_api_types::{LegacyInvoice, LegacyInvoiceSummary};
use dirhem_domain::{Currency, format};
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_location;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::{self, ApiError, get, read};
use crate::ui::{
    Badge, CARD_LINK, CARD_LIST, EmptyState, FilterField, INPUT, LIST_CARD, LoadError, NOTE_BOX,
    PageHeader, SECONDARY_BUTTON, TABLE_BOX, TD, TH, THEAD, Tone, message_row, sized_input,
};

const LINK: &str = "font-medium text-sky-800 hover:underline";

/// Sunucunun bir seferde verdiği en çok eski fatura.
const LIST_LIMIT: usize = 1000;

/// Eski faturalar. Boş süzgeçler süzmez. `status`: boş, `active` ya da `cancelled`.
pub async fn legacy_invoices(
    search: String,
    status: String,
    from: String,
    to: String,
    customer: Option<Uuid>,
) -> Result<Vec<LegacyInvoiceSummary>, ApiError> {
    let mut params = vec![("q", search)];
    for (key, value) in [
        ("status", status),
        ("from", from),
        ("to", to),
        (
            "customer_id",
            customer.map(|id| id.to_string()).unwrap_or_default(),
        ),
    ] {
        if !value.is_empty() {
            params.push((key, value));
        }
    }
    read(
        Request::get("/api/v1/legacy-invoices")
            .query(params)
            .send()
            .await?,
    )
    .await
}

/// Para birimi bazında toplam: "308.856,07 EUR + 92.224,76 TRY".
fn totals(list: &[LegacyInvoiceSummary]) -> String {
    let mut sums: BTreeMap<&'static str, (Currency, Decimal)> = BTreeMap::new();
    for invoice in list.iter().filter(|i| !i.cancelled) {
        sums.entry(invoice.currency.code())
            .or_insert((invoice.currency, Decimal::ZERO))
            .1 += invoice.gross_amount;
    }
    sums.values()
        .map(|(currency, sum)| format!("{} {currency}", format::decimal(*sum, 2)))
        .collect::<Vec<_>>()
        .join(" + ")
}

#[component]
pub fn LegacyInvoiceList() -> impl IntoView {
    let location = use_location();
    // Cari kartındaki bağlantı: `?cari=<id>`.
    let customer = Memo::new(move |_| {
        location.search.with(|search| {
            search
                .trim_start_matches('?')
                .split('&')
                .find_map(|pair| pair.strip_prefix("cari="))
                .and_then(|id| id.parse::<Uuid>().ok())
        })
    });
    let search = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let invoices = LocalResource::new(move || {
        let (search, status, from, to) = (search.get(), status.get(), from.get(), to.get());
        let customer = customer.get();
        async move { legacy_invoices(search, status, from, to, customer).await }
    });
    // Seçili carinin adı kartından okunur: eski faturası olmayan caride de başlıkta yazsın.
    let customer_name = LocalResource::new(move || {
        let customer = customer.get();
        async move {
            match customer {
                Some(id) => api::party(id).await.ok().map(|party| party.fields.name),
                None => None,
            }
        }
    });
    // Arama ya da süzgeç listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || {
        !search.with(|s| s.trim().is_empty())
            || !status.with(String::is_empty)
            || !from.with(String::is_empty)
            || !to.with(String::is_empty)
    };
    let clear = move |_| {
        search.set(String::new());
        status.set(String::new());
        from.set(String::new());
        to.set(String::new());
    };

    view! {
        <PageHeader
            title="Eski faturalar"
            lead="Mevcut programdan aktarılan faturalar; salt okunurdur, stoğu ve hesapları etkilemez. Kalemin fiyatı eski kayıtta yoksa fiyatın yerinde \"—\" yazar."
        />
        {move || {
            customer
                .get()
                .map(|id| {
                    let name = customer_name
                        .get()
                        .flatten()
                        .or_else(|| {
                            invoices
                                .get()
                                .and_then(Result::ok)
                                .and_then(|list| list.first().map(|i| i.customer_name.clone()))
                        })
                        .unwrap_or_else(|| "Cari sayfası".to_owned());
                    view! {
                        <p class="mt-3 text-sm">
                            "Yalnızca bu carinin faturaları: "
                            <A href=format!("/cariler/{id}") attr:class=LINK>{name}</A>
                            " · "
                            <A href="/eski-faturalar" attr:class=LINK>"Tüm müşteriler"</A>
                        </p>
                    }
                })
        }}

        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Eski numara, matbu no ya da müşteri"
                aria-label="Eski faturalarda ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-xs")
            />
            <FilterField label="Durum">
                <select
                    class=sized_input("w-40")
                    prop:value=move || status.get()
                    on:change=move |event| status.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    <option value="active">"Geçerli"</option>
                    <option value="cancelled">"İptaller"</option>
                </select>
            </FilterField>
            <FilterField label="Başlangıç">
                <input type="date" bind:value=from class=sized_input("w-40") />
            </FilterField>
            <FilterField label="Bitiş">
                <input type="date" bind:value=to class=sized_input("w-40") />
            </FilterField>
        </div>

        {move || {
            let list = match invoices.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu aramaya ve süzgece uyan eski fatura yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else if customer.get().is_some() {
                    view! {
                        <EmptyState text="Bu carinin eski faturası yok.">
                            <A href="/eski-faturalar" attr:class=SECONDARY_BUTTON>"Tüm müşteriler"</A>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Henüz eski fatura yok."
                            hint="Eski programdan aktarılan faturalar burada görünür."
                        />
                    }
                        .into_any()
                };
            }
            let cancelled = list.iter().filter(|i| i.cancelled).count();
            let summary = format!(
                "{} fatura{} · geçerlilerin toplamı: {}",
                list.len(),
                if cancelled > 0 { format!(" ({cancelled} iptal)") } else { String::new() },
                totals(&list)
            );
            // Sunucu listeyi keser: toplam da yalnızca görünenlerindir.
            let limit_note = (list.len() >= LIST_LIMIT).then(|| {
                format!(
                    "Yalnızca ilk {LIST_LIMIT} fatura gösteriliyor; aramayı ya da tarih aralığını daraltın."
                )
            });
            view! {
                <ul class=CARD_LIST aria-label="Eski faturalar">
                    {list
                        .into_iter()
                        .map(|invoice| view! { <LegacyInvoiceCard invoice marked=false /> })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{summary}</p>
                {limit_note.map(|note| view! { <p class="mt-1 text-xs text-amber-800">{note}</p> })}
            }
                .into_any()
        }}
    }
}

/// Listedeki eski fatura: solda numara, müşteri, tarih ve matbu no; sağda tutar. `marked`:
/// "eski program" rozeti (satış faturaları listesinde, Dirhem'in faturalarıyla karışmasın).
#[component]
pub fn LegacyInvoiceCard(invoice: LegacyInvoiceSummary, marked: bool) -> impl IntoView {
    let href = format!("/eski-faturalar/{}", invoice.id);
    let cancelled = invoice.cancelled;
    let details = [
        Some(format::date(invoice.invoice_date)),
        invoice.form_no.map(|n| format!("matbu no {n}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{invoice.legacy_no}</A>
                {marked.then(|| view! { <Badge text="eski program" tone=Tone::Neutral /> })}
                {cancelled.then(|| view! { <Badge text="iptal" tone=Tone::Neutral /> })}
                <p class="mt-0.5 text-sm text-slate-700">{invoice.customer_name}</p>
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {format!("{} {}", format::decimal(invoice.gross_amount, 2), invoice.currency)}
                </p>
                <p class="text-xs text-slate-500">{format!("{} kalem", invoice.line_count)}</p>
            </div>
        </li>
    }
}

/// `/eski-faturalar/{id}`.
#[component]
pub fn LegacyInvoicePage() -> impl IntoView {
    let location = use_location();
    let id = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/eski-faturalar/")
                .and_then(|rest| rest.trim_end_matches('/').parse::<Uuid>().ok())
        })
    });
    let invoice = LocalResource::new(move || {
        let id = id.get();
        async move {
            match id {
                Some(id) => get::<LegacyInvoice>(&format!("/api/v1/legacy-invoices/{id}"))
                    .await
                    .map(Some),
                None => Ok(None),
            }
        }
    });
    move || match invoice.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(error)) => view! {
            <LoadError message=error.message() />
            <A href="/eski-faturalar" attr:class=format!("mt-2 inline-block text-sm {LINK}")>
                "← Eski faturalar"
            </A>
        }
        .into_any(),
        Some(Ok(None)) => view! { <p class="text-slate-600">"Fatura bulunamadı."</p> }.into_any(),
        Some(Ok(Some(invoice))) => view! { <InvoiceView invoice /> }.into_any(),
    }
}

#[component]
fn InvoiceView(invoice: LegacyInvoice) -> impl IntoView {
    let LegacyInvoice { invoice, lines } = invoice;
    let currency = invoice.currency;
    let amount = move |value: Decimal| format!("{} {currency}", format::decimal(value, 2));
    let customer = match invoice.customer_id {
        Some(id) => view! { <A href=format!("/cariler/{id}") attr:class=LINK>{invoice.customer_name.clone()}</A> }
            .into_any(),
        None => view! {
            <span>{invoice.customer_name.clone()}</span>
            <span class="block text-xs text-slate-500">"cari kartı eşlenemedi"</span>
        }
            .into_any(),
    };
    let customer_link = invoice
        .customer_id
        .map(|id| view! { <A href=format!("/eski-faturalar?cari={id}") attr:class=LINK>"Bu müşterinin eski faturaları"</A> });
    let item = |label: &'static str, value: AnyView| {
        view! {
            <div>
                <dt class="text-xs text-slate-500">{label}</dt>
                <dd>{value}</dd>
            </div>
        }
    };
    let line_count = lines.len();

    view! {
        <div class="flex flex-wrap items-baseline justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {format!("Eski fatura {}", invoice.legacy_no)}
                {invoice.cancelled.then(|| view! { <Badge text="iptal" tone=Tone::Neutral /> })}
            </h1>
            <A href="/eski-faturalar" attr:class=format!("text-sm {LINK}")>"← Eski faturalar"</A>
        </div>
        <p class="mt-1 text-sm text-slate-600">
            "Mevcut programdan aktarıldı; salt okunurdur, stoğu ve hesapları etkilemez."
        </p>
        {invoice.cancel_reason.clone().filter(|_| invoice.cancelled).map(|reason| {
            view! {
                <p class="mt-3 max-w-3xl rounded-lg bg-slate-100 px-3 py-2 text-sm text-slate-700">
                    {format!("İptal nedeni: {reason}")}
                </p>
            }
        })}

        <div class="mt-4 rounded-xl bg-white p-5 shadow-sm">
            <dl class="grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-4">
                {item("Müşteri", customer)}
                {item("Tarih", format::date(invoice.invoice_date).into_any())}
                {item(
                    "Matbu no",
                    invoice.form_no.map_or_else(|| "—".to_owned(), |n| n.to_string()).into_any(),
                )}
                {item("Para birimi", currency.to_string().into_any())}
            </dl>
            {customer_link.map(|link| view! { <p class="mt-4 text-sm">{link}</p> })}
        </div>

        <div class=TABLE_BOX>
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th class=TH>"Ürün"</th>
                        <th class=format!("{TH} text-right")>"Miktar"</th>
                        <th class=format!("{TH} text-right")>"KDV"</th>
                        <th class=format!("{TH} text-right")>"Birim fiyat"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {if lines.is_empty() {
                        message_row("Kalem bilgisi yok.".to_owned(), 4)
                    } else {
                        lines
                            .into_iter()
                            .map(|line| {
                                let label = match &line.product_code {
                                    Some(code) => format!("{} · {code}", line.product_name),
                                    None => line.product_name.clone(),
                                };
                                let product = match line.product_id {
                                    Some(id) => view! { <A href=format!("/urunler/{id}") attr:class=LINK>{label}</A> }
                                        .into_any(),
                                    None => view! {
                                        <span>{label}</span>
                                        <span class="block text-xs text-slate-500">"ürün kartı eşlenemedi"</span>
                                    }
                                        .into_any(),
                                };
                                view! {
                                    <tr>
                                        <td class=TD>{product}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{line.quantity}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>
                                            {line.vat_percent.map(|p| format!("%{}", format::decimal(p, 0))).unwrap_or_default()}
                                        </td>
                                        <td class=format!("{TD} text-right tabular-nums text-slate-500")>
                                            {line.unit_price.map_or_else(|| "—".to_owned(), format::unit_price)}
                                        </td>
                                    </tr>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </tbody>
            </table>
        </div>

        <div class="mt-4 flex justify-end">
            <dl class="w-full max-w-xs space-y-1 rounded-xl bg-white p-4 text-sm shadow-sm">
                {invoice.net_amount.map(|net| view! {
                    <div class="flex justify-between"><dt class="text-slate-600">"KDV hariç"</dt><dd class="tabular-nums">{amount(net)}</dd></div>
                })}
                {invoice.vat_amount.map(|vat| view! {
                    <div class="flex justify-between"><dt class="text-slate-600">"KDV"</dt><dd class="tabular-nums">{amount(vat)}</dd></div>
                })}
                <div class="flex justify-between border-t border-slate-200 pt-1 font-semibold">
                    <dt>"Genel toplam"</dt>
                    <dd class="tabular-nums">{amount(invoice.gross_amount)}</dd>
                </div>
                <p class="pt-1 text-xs text-slate-500">{format!("{line_count} kalem")}</p>
            </dl>
        </div>
    }
}
