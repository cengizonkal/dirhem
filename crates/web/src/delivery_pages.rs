//! Hazırlık ve teslimat (PLAN.md 6.5; Faz 3 3.2): faturanın teslim kutusu, hazırlık listesi
//! (`/hazirlik/{id}`, telefonda açılır ya da kâğıda basılır) ve teslimat listesi (`/teslimat`).
//!
//! Hazırlık listesi ayrı bir PDF değil, yazdırmaya uygun bir sayfadır: telefonda aynı sayfa
//! açılır, kalemler dokunarak işaretlenir; bilgisayarda "Yazdır" menüyü ve çerçeveyi gizleyip
//! düz kâğıda basar.

use dirhem_api_types::{
    Delivery, DeliverySummary, DocumentStatus, EInvoiceStatus, Permission, PickingLine,
    PickingList, SalesInvoice, UndoDelivery,
};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::Fetch as _;
use crate::api::{ApiError, get, post};
use crate::money_ui::{ReasonPanel, money};
use crate::share::{SharePdf, file_safe};
use crate::ui::{
    BackLink, ConfirmButton, EmptyState, ErrorAlert, INPUT, LEAD, LoadError, NOTE_BOX,
    PRIMARY_BUTTON, PageAction, PageActions, SECONDARY_BUTTON, Toasts, can,
};

// ---------------------------------------------------------------------------
// İstemci
// ---------------------------------------------------------------------------

/// Teslimat listesi: `preparing` ya da `delivered`.
pub async fn deliveries(delivered: bool, search: String) -> Result<Vec<DeliverySummary>, ApiError> {
    let status = if delivered { "delivered" } else { "preparing" };
    let request = gloo_net::http::Request::get("/api/v1/deliveries")
        .query([("status", status), ("q", search.as_str())]);
    crate::api::read(request.fetch().await?).await
}

pub async fn picking(id: Uuid) -> Result<PickingList, ApiError> {
    get(&format!("/api/v1/sales-invoices/{id}/picking")).await
}

pub async fn deliver(id: Uuid) -> Result<Delivery, ApiError> {
    post(
        &format!("/api/v1/sales-invoices/{id}/deliver"),
        &serde_json::json!({}),
    )
    .await
}

pub async fn undeliver(id: Uuid, reason: String) -> Result<Delivery, ApiError> {
    post(
        &format!("/api/v1/sales-invoices/{id}/undeliver"),
        &UndoDelivery { reason },
    )
    .await
}

/// Fatura suretinin (düz A4, logolu) adresi.
pub fn copy_url(id: Uuid) -> String {
    format!("/api/v1/sales-invoices/{id}/copy.pdf")
}

/// "Teslim edildi" düğmesinin onay penceresindeki düğme.
const DELIVER_CONFIRM: &str = "Teslim edildi olarak işaretle";

/// "Teslim edildi" düğmesinin onay sorusu. Çalışan işaretini geri alamaz: yanlış faturaya
/// basmak teslimat listesinden düşürür, bu yüzden hangi fatura olduğu açıkça yazılır. Stoğu
/// bekleyen adet varsa söylenir: işaret bütün faturayı teslim edildi yapar.
fn deliver_question(invoice_no: &str, customer: &str, pending: u32) -> String {
    let waiting = if pending > 0 {
        format!(
            " Dikkat: {pending} adet stoğu bekliyor. İşaret bütün faturayı teslim edildi yapar; \
             bekleyen mal da teslim edildiyse işaretleyin."
        )
    } else {
        String::new()
    };
    format!(
        "{invoice_no} numaralı fatura ({customer}) teslim edildi olarak işaretlenecek; zaman ve \
         adınız kaydedilir.{waiting} Yanlışsa ancak \"Fatura iptali\" izni olan biri geri \
         alabilir."
    )
}

/// "Teslim edildi · 24.11.2026 14:05 · Ayşe Kaya" ya da "Hazırlanıyor".
fn delivery_text(delivery: &Delivery) -> String {
    match (&delivery.delivered_at, &delivery.delivered_by) {
        (Some(at), Some(by)) => format!("Teslim edildi · {at} · {by}"),
        (Some(at), None) => format!("Teslim edildi · {at}"),
        _ => "Hazırlanıyor".to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Fatura görünümündeki kutu
// ---------------------------------------------------------------------------

/// Kesinleşmiş faturanın teslim durumu, "Teslim edildi" düğmesi, hazırlık listesi ve suretin
/// paylaşılması. Yönetici teslimi geri alabilir.
#[component]
pub fn InvoiceDelivery(invoice: SalesInvoice) -> impl IntoView {
    if invoice.status == DocumentStatus::Draft {
        return ().into_any();
    }
    let toasts = expect_context::<Toasts>();
    let id = invoice.id;
    let posted = invoice.status == DocumentStatus::Posted;
    let number = invoice.invoice_no.clone().unwrap_or_default();
    let pending: u32 = invoice.lines.iter().map(|l| l.pending_quantity).sum();
    // e-Fatura'nın sureti yoktur, aslı paylaşılır; Maliye kabul etmeden PDF verilmez.
    let e_invoice = invoice.e_invoice.as_ref().map(|info| info.status);
    let has_pdf = e_invoice.is_none_or(|status| status == EInvoiceStatus::Accepted);
    let pdf_label = if e_invoice.is_some() {
        "e-Fatura (PDF)"
    } else {
        "Suret (PDF)"
    };
    let state = RwSignal::new(invoice.delivery.clone());
    let busy = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let undoing = RwSignal::new(false);
    let can_undo = can(Permission::InvoiceCancel);

    let mark = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match deliver(id).await {
                Ok(delivery) => {
                    state.set(delivery);
                    toasts.show("Fatura teslim edildi olarak işaretlendi.");
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    let undo_error = RwSignal::new(None::<String>);
    let undo = Callback::new(move |reason: String| {
        busy.set(true);
        spawn_local(async move {
            match undeliver(id, reason).await {
                Ok(delivery) => {
                    state.set(delivery);
                    undoing.set(false);
                    toasts.show("Teslim geri alındı; fatura yeniden hazırlanıyor.");
                }
                Err(error) => undo_error.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    let customer = invoice.customer_name.clone();
    let question = deliver_question(&number, &customer, pending);
    let file_name = format!("{}-{}.pdf", file_safe(&number), file_safe(&customer));
    let share_title = format!("Fatura {number} · {customer}");

    view! {
        <section
            aria-label="Teslimat"
            class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl bg-white p-4 text-sm shadow-sm"
        >
            <div class="w-full sm:w-auto sm:min-w-0 sm:flex-1">
                <span class="font-medium">"Teslimat: "</span>
                <span class=move || {
                    if state.with(Delivery::is_delivered) {
                        "text-sky-800"
                    } else if posted {
                        "text-amber-800"
                    } else {
                        "text-slate-500"
                    }
                }>
                    {move || {
                        // İptal edilmiş, teslim edilmemiş fatura hazırlanmıyor.
                        if posted || state.with(Delivery::is_delivered) {
                            state.with(delivery_text)
                        } else {
                            "İptal · teslim edilmeyecek".to_owned()
                        }
                    }}
                </span>
                {(pending > 0 && posted).then(|| view! {
                    <span class="block text-xs text-amber-800">
                        {format!("{pending} adet için stok bekleniyor; hazırlık listesinde ayrıca görünür.")}
                    </span>
                })}
            </div>
            <Show when=move || posted>
                <A href=format!("/hazirlik/{id}") attr:class=SECONDARY_BUTTON>"Hazırlık listesi"</A>
                {has_pdf.then(|| view! {
                    <SharePdf url=copy_url(id) file_name=file_name.clone() title=share_title.clone() />
                    <a href=copy_url(id) target="_blank" rel="noopener" class="font-medium text-sky-800 hover:underline">
                        {pdf_label}
                    </a>
                })}
            </Show>
            <Show when=move || posted && !state.with(Delivery::is_delivered)>
                <ConfirmButton
                    label="Teslim edildi"
                    confirm=DELIVER_CONFIRM
                    question=question.clone()
                    class=PRIMARY_BUTTON
                    disabled=busy
                    on_confirm=mark
                />
            </Show>
            <Show when=move || posted && state.with(Delivery::is_delivered) && can_undo.get()>
                <button
                    type="button"
                    class="text-sm font-medium text-red-700 hover:underline"
                    on:click=move |_| {
                        undo_error.set(None);
                        undoing.set(true);
                    }
                >
                    "Teslimi geri al"
                </button>
            </Show>
            <div class="w-full empty:hidden">
                <ErrorAlert message=problem />
            </div>
        </section>
        <Show when=move || undoing.get()>
            <ReasonPanel
                title=format!("{number}: teslim geri alınsın mı?")
                explanation="Fatura yeniden \"hazırlanıyor\" olur; teslim zamanı ve kişisi silinir, değişiklik geçmişine yazılır."
                action="Teslimi geri al"
                busy
                error=undo_error
                on_confirm=undo
                on_close=Callback::new(move |()| undoing.set(false))
            />
        </Show>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Hazırlık listesi
// ---------------------------------------------------------------------------

/// Yazdırırken çerçeve (menü, üst çubuk, alt bilgi) ve düğmeler gizlenir.
const PRINT_CSS: &str = "@media print {
  nav[aria-label='Ana menü'], header, footer, [role=status] { display: none !important; }
  main { padding: 0 !important; }
  body { background: #fff !important; }
  @page { size: A4; margin: 12mm; }
}";

/// `/hazirlik/{id}`.
#[component]
pub fn PickingPage() -> impl IntoView {
    let params = use_params_map();
    let id =
        Memo::new(move |_| params.with(|p| p.get("id").and_then(|id| id.parse::<Uuid>().ok())));
    move || match id.get() {
        Some(id) => view! { <PickingLoader id /> }.into_any(),
        None => view! { <p class="text-slate-600">"Fatura bulunamadı."</p> }.into_any(),
    }
}

#[component]
fn PickingLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<PickingList, String>>);
    spawn_local(async move {
        state.set(Some(picking(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=format!("/satis/{id}") label="Fatura" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(list)) => view! { <PickingView list /> }.into_any(),
    }
}

#[component]
fn PickingView(list: PickingList) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = list.invoice_id;
    let delivery = RwSignal::new(list.delivery.clone());
    let busy = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let mark = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match deliver(id).await {
                Ok(done) => {
                    delivery.set(done);
                    toasts.show("Fatura teslim edildi olarak işaretlendi.");
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    let pending: u32 = list.lines.iter().map(|l| l.pending_quantity).sum();
    let question = deliver_question(&list.invoice_no, &list.customer_name, pending);
    let goods: Vec<&PickingLine> = list.lines.iter().filter(|l| !l.service).collect();
    let total: u32 = goods.iter().map(|l| l.quantity).sum();
    let summary = format!("{} kalem · {total} adet", goods.len());
    // Sağ üstteki işlemler: yazdırma ve (teslim edilmediyse) teslim işareti; işaret onay ister.
    let print = Callback::new(|()| {
        let _ = window().print();
    });
    let actions = Signal::derive(move || {
        let mut list = vec![PageAction::run("Yazdır", print)];
        if !delivery.with(Delivery::is_delivered) {
            list.push(
                PageAction::run("Teslim edildi", mark).confirm(question.clone(), DELIVER_CONFIRM),
            );
        }
        list
    });
    view! {
        <style>{PRINT_CSS}</style>
        <div class="max-w-3xl print:max-w-none">
            <div class="flex flex-wrap items-center justify-between gap-3 print:hidden">
                <BackLink href=format!("/satis/{id}") label="Fatura" />
                <PageActions actions />
            </div>
            <div class="mt-2 print:hidden"><ErrorAlert message=problem /></div>

            <section class="mt-3 rounded-xl bg-white p-4 shadow-sm print:mt-0 print:p-0 print:shadow-none">
                <div class="flex flex-wrap items-baseline justify-between gap-2">
                    <h1 class="text-xl font-semibold">"Hazırlık listesi"</h1>
                    <span class="font-mono text-sm">
                        {list.invoice_no.clone()}
                        {list.form_no.map(|n| format!(" · matbu no {n}"))}
                        {list.e_invoice_no.clone().map(|no| format!(" · e-Fatura {no}"))}
                    </span>
                </div>
                <p class="mt-1 text-sm text-slate-600">
                    {format!("Fatura tarihi {} · {summary}", format::date(list.invoice_date))}
                </p>
                <div class="mt-3 rounded-lg bg-slate-50 p-3 text-sm print:border print:border-slate-300 print:bg-white">
                    <p class="text-base font-semibold">{list.customer_name.clone()}</p>
                    {list.customer_address.clone().map(|a| view! { <p>{a}</p> })}
                    {list.customer_phone.clone().map(|phone| view! {
                        <p>
                            <a href=format!("tel:{}", phone.replace(' ', "")) class="text-sky-800 underline print:text-inherit print:no-underline">
                                {phone.clone()}
                            </a>
                        </p>
                    })}
                    {list.notes.clone().map(|n| view! { <p class="mt-1"><span class="text-slate-500">"Not: "</span>{n}</p> })}
                    <p class="mt-1">
                        <span class="text-slate-500">"Durum: "</span>
                        {move || delivery.with(delivery_text)}
                    </p>
                </div>

                // İşaretler yalnızca bu ekranda durur; kâğıda basılmaz.
                <p class="mt-3 text-sm text-slate-600 print:hidden">
                    "İşaretler kaydedilmez: yalnızca toplarken yardımcı olur, sayfa yenilenince silinir."
                </p>

                <ol class="mt-3 divide-y divide-slate-200 border-y border-slate-200 print:mt-4">
                    {list.lines.into_iter().map(|line| view! { <PickingRow line /> }).collect_view()}
                </ol>

                <div class="mt-8 hidden grid-cols-3 gap-6 text-sm print:grid">
                    <p class="border-t border-slate-400 pt-1">"Hazırlayan"</p>
                    <p class="border-t border-slate-400 pt-1">"Teslim eden"</p>
                    <p class="border-t border-slate-400 pt-1">"Teslim alan (ad, imza)"</p>
                </div>
            </section>
        </div>
    }
}

/// Bir kalem: dokununca "alındı" işaretlenir (yalnızca bu ekranda; kaydedilmez).
#[component]
fn PickingRow(line: PickingLine) -> impl IntoView {
    let taken = RwSignal::new(false);
    let label = match &line.brand {
        Some(brand) => format!("{} · {brand}", line.product_code),
        None => line.product_code.clone(),
    };
    let detail = if line.service {
        view! { <p class="text-sm text-slate-500">"Hizmet · depodan alınmaz"</p> }.into_any()
    } else {
        view! {
            <ul class="mt-1 space-y-0.5 text-sm">
                {line
                    .lots
                    .iter()
                    .map(|lot| {
                        let expiry = lot
                            .expiry_date
                            .map_or_else(|| "SKT yok".to_owned(), |d| format!("SKT {}", format::date(d)));
                        // Üreticinin numarası "lot 123" yazılır (sözlük: `help_text`).
                        let lot_no = lot.lot_no.clone().map(|n| format!(" · lot {n}")).unwrap_or_default();
                        view! {
                            <li class="flex justify-between gap-3">
                                <span>{format!("{expiry}{lot_no}")}</span>
                                <span class="whitespace-nowrap font-semibold tabular-nums">{format!("{} adet", lot.quantity)}</span>
                            </li>
                        }
                    })
                    .collect_view()}
                {(line.pending_quantity > 0).then(|| view! {
                    <li class="flex justify-between gap-3 text-amber-800">
                        <span>"Stoğu bekliyor (mal gelince)"</span>
                        <span class="whitespace-nowrap font-semibold tabular-nums">{format!("{} adet", line.pending_quantity)}</span>
                    </li>
                })}
            </ul>
        }
        .into_any()
    };
    view! {
        <li class="flex gap-3 py-3" class=("opacity-50", move || taken.get())>
            <label class="flex shrink-0 cursor-pointer items-start pt-0.5">
                <input
                    type="checkbox"
                    aria-label=format!("Alındı: {}", line.description)
                    class="h-6 w-6 rounded border-slate-400"
                    prop:checked=move || taken.get()
                    on:change=move |event| taken.set(event_target_checked(&event))
                />
            </label>
            <div class="min-w-0 flex-1">
                <div class="flex items-baseline justify-between gap-3">
                    <p class="font-medium">{line.description.clone()}</p>
                    <p class="whitespace-nowrap text-lg font-semibold tabular-nums">{line.quantity}</p>
                </div>
                <p class="font-mono text-xs text-slate-500">{label}</p>
                {detail}
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Teslimat listesi
// ---------------------------------------------------------------------------

/// `/teslimat`: teslim edilmemiş faturalar (en eskisi önce) ve son teslim edilenler.
#[component]
pub fn DeliveriesPage() -> impl IntoView {
    let delivered = RwSignal::new(false);
    let search = RwSignal::new(String::new());
    // Sonuç, ait olduğu sekme ve arama bilgisiyle birlikte tutulur: yenisi yüklenirken boş
    // listenin metni ekrandaki listeyle uyuşsun.
    let rows = LocalResource::new(move || {
        let (delivered, search) = (delivered.get(), search.get());
        async move {
            let searched = !search.trim().is_empty();
            (delivered, searched, deliveries(delivered, search).await)
        }
    });
    let tab = move |value: bool, label: &'static str| {
        view! {
            <button
                type="button"
                role="tab"
                aria-selected=move || if delivered.get() == value { "true" } else { "false" }
                class="flex-1 border-b-2 px-3 py-2.5 text-sm font-medium sm:flex-none"
                class=("border-sky-700", move || delivered.get() == value)
                class=("text-sky-800", move || delivered.get() == value)
                class=("border-transparent", move || delivered.get() != value)
                class=("text-slate-600", move || delivered.get() != value)
                on:click=move |_| delivered.set(value)
            >
                {label}
            </button>
        }
    };
    view! {
        <div class="max-w-3xl">
            <h1 class="text-xl font-semibold">"Teslimat"</h1>
            <p class=LEAD>
                "Kesilen faturaların malı teslim edilene kadar burada bekler. Hazırlık listesiyle mal toplanır; teslim edilince işaretlenir."
            </p>
            <div role="tablist" class="mt-3 flex gap-1 border-b border-slate-200">
                {tab(false, "Bekleyenler")}
                {tab(true, "Teslim edilenler")}
            </div>
            <input
                type="search"
                placeholder="Fatura no, matbu no ya da müşteri"
                aria-label="Teslimatta ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} mt-3")
            />
            {move || match rows.get() {
                None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some((_, _, Err(error))) => view! { <LoadError message=error.message() /> }.into_any(),
                // Arama her şeyi gizlediyse boş liste bunu söyler.
                Some((delivered, true, Ok(list))) if list.is_empty() => {
                    let text = if delivered {
                        "Bu aramaya uyan teslim edilen fatura yok."
                    } else {
                        "Bu aramaya uyan teslim bekleyen fatura yok."
                    };
                    view! {
                        <EmptyState text>
                            <button type="button" class=SECONDARY_BUTTON on:click=move |_| search.set(String::new())>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                    .into_any()
                }
                Some((delivered, false, Ok(list))) if list.is_empty() => {
                    let text = if delivered {
                        "Henüz teslim edilen fatura yok: \"Teslim edildi\" ile işaretlenen faturalar burada görünür."
                    } else {
                        "Teslim bekleyen fatura yok: kesilen faturalar burada görünür."
                    };
                    view! { <EmptyState text /> }.into_any()
                }
                Some((_, _, Ok(list))) => view! {
                    <p class="mt-3 text-sm text-slate-600">{format!("{} fatura", list.len())}</p>
                    <ul class="mt-2 space-y-3">
                        {list.into_iter().map(|row| view! { <DeliveryCard row /> }).collect_view()}
                    </ul>
                }
                .into_any(),
            }}
        </div>
    }
}

/// Teslimat kartındaki büyük "Teslim edildi" düğmesi (telefonda parmakla rahat basılsın).
const DELIVER_BUTTON: &str = "flex-1 rounded-lg bg-sky-700 px-4 py-3 text-base font-semibold text-white hover:bg-sky-800 disabled:opacity-60 sm:flex-none sm:py-2 sm:text-sm";

#[component]
fn DeliveryCard(row: DeliverySummary) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = row.invoice_id;
    let customer_id = row.customer_id;
    let state = RwSignal::new(row.delivery.clone());
    let busy = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let was_delivered = row.delivery.is_delivered();
    let mark = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match deliver(id).await {
                Ok(done) => {
                    state.set(done);
                    toasts.show("Teslim edildi.");
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    let question = deliver_question(&row.invoice_no, &row.customer_name, row.pending_quantity);
    // Teslimden sonra tahsilat önerilir; fatura bütünüyle ödendiyse önerilmez.
    let open = row.open_amount > Decimal::ZERO;
    let title = match (row.form_no, &row.e_invoice_no) {
        (Some(form), _) => format!("{} · matbu no {form}", row.invoice_no),
        (None, Some(no)) => format!("{} · e-Fatura {no}", row.invoice_no),
        (None, None) => row.invoice_no.clone(),
    };
    view! {
        <li class="rounded-xl bg-white p-4 shadow-sm">
            <div class="flex items-start justify-between gap-3">
                <div class="min-w-0">
                    <p class="text-base font-semibold">{row.customer_name.clone()}</p>
                    {row.customer_address.clone().map(|a| view! { <p class="text-sm text-slate-600">{a}</p> })}
                    <A href=format!("/satis/{id}") attr:class="font-mono text-sm text-sky-800 hover:underline">{title}</A>
                </div>
                <div class="shrink-0 text-right text-sm">
                    <p class="font-semibold tabular-nums">{money(row.gross_amount, row.currency)}</p>
                    <p class="text-slate-500">{format::date(row.invoice_date)}</p>
                </div>
            </div>
            <p class="mt-1 text-sm text-slate-600">
                {format!("{} kalem · {} adet", row.line_count, row.quantity)}
                {(row.pending_quantity > 0).then(|| view! {
                    <span class="text-amber-800">{format!(" · {} adet stoğu bekliyor", row.pending_quantity)}</span>
                })}
            </p>
            <Show when=move || state.with(Delivery::is_delivered)>
                <p class="mt-1 text-sm text-sky-800">{move || state.with(delivery_text)}</p>
            </Show>
            <div class="mt-2"><ErrorAlert message=problem /></div>
            <div class="mt-3 flex flex-wrap items-center gap-2">
                <A href=format!("/hazirlik/{id}") attr:class=SECONDARY_BUTTON>"Hazırlık listesi"</A>
                <Show
                    when=move || state.with(Delivery::is_delivered)
                    fallback=move || view! {
                        <ConfirmButton
                            label="Teslim edildi"
                            confirm=DELIVER_CONFIRM
                            question=question.clone()
                            class=DELIVER_BUTTON
                            disabled=busy
                            on_confirm=mark
                        />
                    }
                >
                    {(!was_delivered && open).then(|| view! {
                        <A
                            href=format!("/tahsilat/yeni?cari={customer_id}&fatura={id}")
                            attr:class="flex-1 rounded-lg border border-sky-700 px-4 py-3 text-center text-base font-semibold text-sky-800 sm:flex-none sm:py-2 sm:text-sm"
                        >
                            "Tahsilat gir"
                        </A>
                    })}
                </Show>
            </div>
        </li>
    }
}
