//! Satış faturaları listesi: taslaklar üstte, arama ve süzgeçler. Faturalar kart olarak
//! dizilir (telefonda da bütün bilgiler görünür); kartın tamamı faturayı açar. Eski programın
//! faturaları ("eski program" rozetiyle) Dirhem'in faturalarının altındadır: hepsi geçişten
//! öncedir.

use dirhem_api_types::{DocumentStatus, EInvoiceStatus, SalesInvoiceSummary};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use rust_decimal::Decimal;

use crate::api;
use crate::legacy_invoices::{LegacyInvoiceCard, legacy_invoices};
use crate::ui::{
    Badge, CARD_LINK, CARD_LIST, EmptyState, FilterField, INPUT, LIST_CARD, LoadError, NOTE_BOX,
    PageHeader, SECONDARY_BUTTON, Tone, sized_input,
};

/// Faturanın durum rozeti.
pub fn status_badge(status: DocumentStatus) -> impl IntoView {
    let (text, tone) = match status {
        DocumentStatus::Draft => ("taslak", Tone::Warning),
        DocumentStatus::Posted => ("kesildi", Tone::Info),
        DocumentStatus::Cancelled => ("iptal", Tone::Neutral),
    };
    view! { <Badge text tone /> }
}

/// Kesinleşmiş faturanın ödeme rozeti: "ödendi", "kalan 722,00 EUR" (kısmen ödendi) ya da
/// "ödenmedi". `open` ödenmemiş kısımdır; taslakta ve iptalde yoktur, rozet de çıkmaz.
pub fn payment_badge(
    open: Option<Decimal>,
    gross: Decimal,
    currency: Currency,
) -> Option<impl IntoView> {
    let open = open?;
    let (text, colors) = if open <= Decimal::ZERO {
        ("ödendi".to_owned(), "bg-emerald-50 text-emerald-800")
    } else if open < gross {
        (
            format!("kalan {} {currency}", format::decimal(open, 2)),
            "bg-amber-100 text-amber-900",
        )
    } else {
        ("ödenmedi".to_owned(), "bg-slate-100 text-slate-600")
    };
    Some(view! {
        <span class=format!(
            "ml-2 inline-block whitespace-nowrap rounded px-1.5 py-0.5 text-xs font-normal {colors}"
        )>
            {text}
        </span>
    })
}

/// Sunucunun bir seferde verdiği en çok fatura.
const LIST_LIMIT: usize = 500;

#[component]
pub fn SalesList() -> impl IntoView {
    let search = RwSignal::new(String::new());
    // `?durum=taslak` (ana sayfadaki "Taslak fatura" bağlantısı) listeyi süzülmüş açar.
    let initial = use_query_map().with_untracked(|q| match q.get_str("durum") {
        Some("taslak") => "draft",
        Some("kesilen") => "posted",
        Some("iptal") => "cancelled",
        _ => "",
    });
    let status = RwSignal::new(initial.to_owned());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let invoices = LocalResource::new(move || {
        let (search, status, from, to) = (search.get(), status.get(), from.get(), to.get());
        async move { api::sales_invoices(search, status, from, to).await }
    });
    // Eski faturalar aynı süzgeçle; taslağı yoktur.
    let legacy = LocalResource::new(move || {
        let (search, status, from, to) = (search.get(), status.get(), from.get(), to.get());
        async move {
            let status = match status.as_str() {
                "draft" => return Ok(Vec::new()),
                "posted" => "active",
                "cancelled" => "cancelled",
                _ => "",
            };
            legacy_invoices(search, status.to_owned(), from, to, None).await
        }
    });
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/satis/yeni", Default::default()));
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
            title="Satış faturaları"
            lead="Fatura önce taslak olarak hazırlanır; kesilince numara alır, mal stoktan düşer ve matbu forma basılır. Kesilen fatura değiştirilmez, gerekirse iptal edilir."
            action="Yeni fatura"
            show_action=true
            on_action=open_new
        />

        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Numara, matbu no ya da müşteri"
                aria-label="Faturalarda ara"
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
                    <option value="draft">"Taslaklar"</option>
                    <option value="posted">"Kesilenler"</option>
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
            let (list, old) = match (invoices.get(), legacy.get()) {
                (None, _) | (_, None) => {
                    return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any();
                }
                (Some(Err(error)), _) | (_, Some(Err(error))) => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                (Some(Ok(list)), Some(Ok(old))) => (list, old),
            };
            if list.is_empty() && old.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu aramaya ve süzgece uyan fatura yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Henüz fatura yok."
                            hint="\"Yeni fatura\" ile ilkini hazırlayın."
                        />
                    }
                        .into_any()
                };
            }
            let mut count = if list.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} fatura gösteriliyor; aramayı ya da tarih aralığını daraltın.")
            } else if list.is_empty() {
                String::new()
            } else {
                format!("{} fatura", list.len())
            };
            if !old.is_empty() {
                if !count.is_empty() {
                    count.push_str(" · ");
                }
                count.push_str(&format!("eski programdan {} fatura", old.len()));
            }
            view! {
                <ul class=CARD_LIST aria-label="Satış faturaları">
                    {list.into_iter().map(|invoice| view! { <InvoiceCard invoice /> }).collect_view()}
                    {old
                        .into_iter()
                        .map(|invoice| view! { <LegacyInvoiceCard invoice marked=true /> })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Maliye'nin henüz kabul etmediği e-Fatura'nın rozeti; kabul edilende rozet yoktur.
pub fn e_invoice_badge(status: EInvoiceStatus) -> Option<AnyView> {
    let text = match status {
        EInvoiceStatus::Sending | EInvoiceStatus::Waiting => "Maliye onayı bekliyor",
        EInvoiceStatus::Refused => "Maliye reddetti",
        EInvoiceStatus::Accepted | EInvoiceStatus::Cancelled => return None,
    };
    Some(view! { <Badge text tone=Tone::Warning /> }.into_any())
}

/// Listedeki fatura: solda numara, durum, ödeme, müşteri ve tarihler; sağda tutar.
/// Taslağın numarası yoktur: bağlantı "Taslak fatura" der, durum rozeti tekrar edilmez.
#[component]
fn InvoiceCard(invoice: SalesInvoiceSummary) -> impl IntoView {
    let href = format!("/satis/{}", invoice.id);
    let draft = invoice.status == DocumentStatus::Draft;
    let number = invoice
        .invoice_no
        .clone()
        .unwrap_or_else(|| "Taslak fatura".to_owned());
    let cancelled = invoice.status == DocumentStatus::Cancelled;
    let paid = payment_badge(invoice.open_amount, invoice.gross_amount, invoice.currency);
    let details = [
        Some(format::date(invoice.invoice_date)),
        Some(format!("vade {}", format::date(invoice.due_date))),
        invoice.form_no.map(|n| format!("matbu no {n}")),
        invoice
            .e_invoice_no
            .as_ref()
            .map(|no| format!("e-Fatura {no}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{number}</A>
                {(!draft).then(|| status_badge(invoice.status))}
                {paid}
                {invoice.e_invoice_status.and_then(e_invoice_badge)}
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
