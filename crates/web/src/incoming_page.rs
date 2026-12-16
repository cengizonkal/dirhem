//! Gelen e-Faturalar (`/gelen-faturalar`, docs/e-fatura-plani.md Aşama 5): tedarikçilerin
//! Maliye'nin sistemine kestiği faturalar.
//!
//! Dirhem faturayı indirir, kullanıcı kaydeder: alış (mal stoğa girer), masraf ya da
//! "Kaydetme". Satırların tutarları faturadandır; kullanıcı yalnız ürünü, adedi ve SKT'yi girer.

use std::collections::HashMap;

use dirhem_api_types::{
    DismissIncoming, IncomingDocument, IncomingDocumentKind, IncomingInvoice, IncomingLine,
    IncomingList, IncomingPart, IncomingProduct, IncomingSeller, IncomingStatus, IncomingSummary,
    LinkIncoming, Party, PartyInput, Permission, Product, RecordIncoming, RecordIncomingLine,
    known_currency,
};
use dirhem_domain::{Currency, format};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::{self, ApiError, PartyRole, get, post};
use crate::api_money;
use crate::buying_ui::{PartyChoice, PartyPicker, iso, parse_iso};
use crate::history::CardHistory;
use crate::money_ui::{ReasonPanel, account_label};
use crate::sales_invoice::ProductPicker;
use crate::ui::{
    BackLink, Badge, CARD_LINK, CARD_LIST, Checkbox, DateWarnings, EmptyState, ErrorAlert,
    ErrorNote, Field, FilterField, INPUT, LEAD, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON,
    PageAction, PageActions, PageHeader, SECONDARY_BUTTON, Toasts, Tone, UnsavedGuard, can,
    optional_text, sized_input,
};

const URL: &str = "/api/v1/incoming-e-invoices";
const LINK: &str = "font-medium text-sky-800 hover:underline";
const CARD: &str = "space-y-4 rounded-xl bg-white p-4 text-sm shadow-sm";
const AMBER: &str = "rounded-lg bg-amber-50 px-3 py-2 text-amber-950";

fn money(amount: Decimal, currency: &str) -> String {
    format!("{} {currency}", format::decimal(amount, 2))
}

fn status_badges(invoice: &IncomingSummary) -> impl IntoView + use<> {
    let (text, tone) = match invoice.status {
        IncomingStatus::Waiting => ("kayıt bekliyor", Tone::Warning),
        IncomingStatus::Recorded => ("kaydedildi", Tone::Info),
        IncomingStatus::Dismissed => ("kaydedilmedi", Tone::Neutral),
        IncomingStatus::Cancelled => ("tedarikçi iptal etti", Tone::Neutral),
    };
    let late = invoice.cancelled && invoice.status == IncomingStatus::Recorded;
    view! {
        <Badge text tone />
        {late.then(|| view! { <Badge text="tedarikçi iptal etti" tone=Tone::Warning /> })}
    }
}

/// Kayıtlar faturanın tamamını karşılamıyor: ör. alışı iptal edilen ama nakliye masrafı kalan
/// karışık fatura. O zaman fatura "kaydedildi" görünür ama malı stokta değildir.
fn is_partial(invoice: &IncomingSummary) -> bool {
    !invoice.documents.is_empty()
        && invoice
            .documents
            .iter()
            .all(|document| document.currency == invoice.currency)
        && invoice
            .documents
            .iter()
            .map(|document| document.gross_amount)
            .sum::<Decimal>()
            != invoice.gross_amount
}

fn document_href(document: &IncomingDocument) -> String {
    match document.kind {
        IncomingDocumentKind::Purchase => format!("/alis/{}", document.id),
        IncomingDocumentKind::Expense => format!("/giderler/{}", document.id),
    }
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

#[component]
pub fn IncomingPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let list = RwSignal::new(None::<Result<IncomingList, String>>);
    let busy = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let search = RwSignal::new(String::new());
    let only_waiting = RwSignal::new(true);
    let refresh_badge = crate::shell::incoming_badge_refresh();
    spawn_local(async move {
        let found = get::<IncomingList>(URL).await.map_err(|e| e.message());
        // Bekleyen yoksa liste boş görünmesin.
        if let Ok(found) = &found
            && !found.invoices.iter().any(needs_work)
        {
            only_waiting.set(false);
        }
        list.set(Some(found));
    });
    let refresh = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match post::<_, IncomingList>(&format!("{URL}/refresh"), &()).await {
                Ok(found) => {
                    toasts.show("Gelen faturalar denetlendi.");
                    refresh_badge();
                    list.set(Some(Ok(found)));
                }
                Err(error) => {
                    problem.set(Some(error.message()));
                    // Son denetimin hatası sayfada da yazar.
                    if let Ok(found) = get::<IncomingList>(URL).await {
                        list.set(Some(Ok(found)));
                    }
                }
            }
            busy.set(false);
        });
    });
    let ready =
        Signal::derive(move || list.with(|list| matches!(list, Some(Ok(found)) if found.ready)));
    view! {
        <BackLink href="/alis" label="Alış faturaları" />
        <PageHeader
            title="Gelen e-Faturalar"
            lead="Tedarikçilerin size kestiği e-Faturalar. Dirhem faturaları 6 saatte bir Maliye'den alır. Siz faturayı açıp alış ya da masraf olarak kaydedersiniz."
            action="Şimdi denetle"
            show_action=ready
            on_action=refresh
        />
        <div class="mt-3 max-w-3xl empty:hidden"><ErrorAlert message=problem /></div>
        {move || match list.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(message)) => view! { <div class="mt-4 max-w-3xl"><LoadError message /></div> }.into_any(),
            Some(Ok(found)) if !found.ready && found.invoices.is_empty() => view! {
                <EmptyState
                    text="e-Fatura hesabı yazılmadı."
                    hint="Gelen faturalar Maliye hesabınızla okunur. Hesabı e-Fatura sayfasında yazın ve bağlantıyı deneyin."
                >
                    <A href="/e-fatura" attr:class=SECONDARY_BUTTON>"e-Fatura sayfasını aç"</A>
                </EmptyState>
            }.into_any(),
            Some(Ok(found)) => {
                let checked = match (&found.error, &found.checked_at) {
                    (Some(_), Some(at)) => format!("Son başarılı denetim: {at}"),
                    (None, Some(at)) => format!("Son denetim: {at}"),
                    (_, None) => "Henüz denetlenmedi.".to_owned(),
                };
                let invoices = StoredValue::new(found.invoices);
                let shown = move || {
                    let needle = search.get().to_lowercase();
                    let waiting = only_waiting.get();
                    invoices.with_value(|list| {
                        list.iter()
                            .filter(|invoice| !waiting || needs_work(invoice))
                            .filter(|invoice| {
                                format!("{} {}", invoice.seller_title, invoice.number)
                                    .to_lowercase()
                                    .contains(needle.trim())
                            })
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                };
                view! {
                    <p class="mt-3 text-sm text-slate-600" role="status">
                        {move || if busy.get() { "Maliye'den okunuyor…".to_owned() } else { checked.clone() }}
                    </p>
                    // Düğmeye basılınca hata düğmeleriyle `problem`de yazar; burada arka plandaki iş.
                    {found.error.map(|text| view! {
                        <div class="mt-2 max-w-3xl" class:hidden=move || problem.with(Option::is_some)>
                            <ErrorNote text=format!("Son denetim başarısız oldu. {text}") />
                        </div>
                    })}
                    <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
                        <input
                            type="search"
                            placeholder="Tedarikçi ya da fatura no"
                            aria-label="Gelen faturalarda ara"
                            autocomplete="off"
                            spellcheck="false"
                            bind:value=search
                            class=format!("{INPUT} max-w-xs")
                        />
                        <FilterField label="Durum">
                            <select
                                class=sized_input("w-44")
                                prop:value=move || if only_waiting.get() { "bekleyen" } else { "" }
                                on:change=move |event| only_waiting.set(event_target_value(&event) == "bekleyen")
                            >
                                <option value="bekleyen">"Kayıt bekleyenler"</option>
                                <option value="">"Tümü"</option>
                            </select>
                        </FilterField>
                    </div>
                    {move || {
                        let rows = shown();
                        if rows.is_empty() {
                            let text = if only_waiting.get() {
                                "Kayıt bekleyen fatura yok."
                            } else {
                                "Gelen fatura yok."
                            };
                            return view! { <EmptyState text /> }.into_any();
                        }
                        view! {
                            <ul class=CARD_LIST>
                                {rows.into_iter().map(|invoice| view! { <InvoiceCard invoice /> }).collect_view()}
                            </ul>
                        }
                            .into_any()
                    }}
                }
                    .into_any()
            }
        }}
    }
}

/// Kullanıcının iş yapması gereken fatura.
fn needs_work(invoice: &IncomingSummary) -> bool {
    invoice.status == IncomingStatus::Waiting
        || (invoice.cancelled && invoice.status == IncomingStatus::Recorded)
}

#[component]
fn InvoiceCard(invoice: IncomingSummary) -> impl IntoView {
    let recorded = invoice
        .documents
        .iter()
        .map(|document| document.label.clone())
        .collect::<Vec<_>>()
        .join(" · ");
    let title = invoice.seller_title.clone();
    view! {
        <li class=LIST_CARD>
            <div class="min-w-0 flex-1 basis-60">
                <A href=format!("/gelen-faturalar/{}", invoice.code) attr:class=CARD_LINK>
                    {title}
                </A>
                {status_badges(&invoice)}
                <p class="mt-0.5 break-words text-sm text-slate-600">
                    {format!("{} · {}", invoice.number, format::date(invoice.invoice_date))}
                </p>
                {(!recorded.is_empty()).then(|| view! {
                    <p class="mt-0.5 text-sm text-slate-600">{recorded}</p>
                })}
            </div>
            <span class="font-medium tabular-nums">{money(invoice.gross_amount, &invoice.currency)}</span>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Fatura
// ---------------------------------------------------------------------------

#[component]
pub fn IncomingInvoicePage() -> impl IntoView {
    let params = use_params_map();
    let code =
        Memo::new(move |_| params.with(|p| p.get("code").and_then(|id| id.parse::<Uuid>().ok())));
    move || match code.get() {
        Some(code) => view! { <Loader code /> }.into_any(),
        None => view! {
            <BackLink href="/gelen-faturalar" label="Gelen e-Faturalar" />
            <p class="text-slate-600">"Fatura bulunamadı."</p>
        }
        .into_any(),
    }
}

#[component]
fn Loader(code: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<IncomingInvoice, String>>);
    spawn_local(async move {
        let found = get(&format!("{URL}/{code}")).await.map_err(|e| e.message());
        state.set(Some(found));
    });
    // Faturanın durumu değişti: menüdeki bekleyen sayısı da değişir.
    let refresh_badge = crate::shell::incoming_badge_refresh();
    let replace = Callback::new(move |invoice: IncomingInvoice| {
        refresh_badge();
        state.set(Some(Ok(invoice)));
    });
    view! {
        <BackLink href="/gelen-faturalar" label="Gelen e-Faturalar" />
        {move || match state.get() {
            None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(message)) => view! { <LoadError message /> }.into_any(),
            Some(Ok(invoice)) => view! { <InvoiceView invoice on_changed=replace /> }.into_any(),
        }}
    }
}

#[component]
fn InvoiceView(invoice: IncomingInvoice, on_changed: Callback<IncomingInvoice>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let code = invoice.summary.code;
    let status = invoice.summary.status;
    let waiting = status == IncomingStatus::Waiting;
    let dismissing = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let send = move |path: &'static str, body: Option<DismissIncoming>, done: &'static str| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let url = format!("{URL}/{code}/{path}");
            let result: Result<IncomingInvoice, ApiError> = match body {
                Some(body) => post(&url, &body).await,
                None => post(&url, &()).await,
            };
            busy.set(false);
            match result {
                Ok(fresh) => {
                    toasts.show(done);
                    on_changed.run(fresh);
                }
                Err(failure) => error.set(Some(failure.message())),
            }
        });
    };
    let dismiss = Callback::new(move |reason: String| {
        send(
            "dismiss",
            Some(DismissIncoming { reason }),
            "Fatura \"kaydedilmedi\" olarak işaretlendi.",
        );
    });
    let restore = Callback::new(move |()| send("restore", None, "Fatura yeniden kayıt bekliyor."));
    let verify = invoice.verify_url.clone();
    let has_ubl = invoice.has_ubl;
    let actions = Signal::derive(move || {
        let mut list = vec![PageAction::external("Doğrulama sayfası", verify.clone())];
        if has_ubl {
            list.push(PageAction::external(
                "Resmî dosya (XML)",
                format!("{URL}/{code}/ubl"),
            ));
        }
        match status {
            IncomingStatus::Waiting => list.push(PageAction::run(
                "Kaydetme",
                Callback::new(move |()| {
                    error.set(None);
                    dismissing.set(true);
                }),
            )),
            IncomingStatus::Dismissed => {
                list.push(PageAction::run("Yeniden kayda al", restore));
            }
            _ => {}
        }
        list
    });
    let currency = invoice.summary.currency.clone();
    let seller = [
        Some(invoice.seller.title.clone()),
        invoice.seller.vkn.clone().map(|vkn| format!("VKN {vkn}")),
        invoice.seller.address.clone(),
        invoice.seller.phone.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let lead = match status {
        IncomingStatus::Waiting => {
            "Tutarlar faturadandır. Tedarikçiyi ve satırların yerini seçin, sonra kaydedin."
        }
        IncomingStatus::Recorded => "Bu fatura Dirhem'de kayıtlı.",
        IncomingStatus::Dismissed => "Bu fatura Dirhem'e kaydedilmedi.",
        IncomingStatus::Cancelled => {
            "Tedarikçi bu faturayı Maliye'de iptal etti. Yapılacak bir iş yok."
        }
    };
    let late = invoice.summary.cancelled && status == IncomingStatus::Recorded;
    let documents = invoice.summary.documents.clone();
    let partial = !late && is_partial(&invoice.summary);
    let form = waiting && invoice.problem.is_none();
    let lines_currency = currency.clone();

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {invoice.summary.seller_title.clone()}
                {status_badges(&invoice.summary)}
            </h1>
            <div class="flex flex-wrap items-center gap-3"><PageActions actions /></div>
        </div>
        <p class=LEAD>{lead}</p>
        <Show when=move || dismissing.get()>
            <ReasonPanel
                title="Fatura kaydedilmesin mi?"
                explanation="Fatura listede kalır ama stok, gider ve tedarikçi borcu değişmez. Kararı sonra değiştirebilirsiniz."
                action="Kaydetme"
                busy
                error
                on_confirm=dismiss
                on_close=Callback::new(move |()| dismissing.set(false))
            />
        </Show>
        <Show when=move || !dismissing.get()>
            <div class="mt-3 empty:hidden"><ErrorAlert message=error /></div>
        </Show>
        {late.then(|| view! {
            <p role="alert" class="mt-4 rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                "Tedarikçi bu faturayı Maliye'de iptal etti. Aşağıdaki kaydı açın ve iptal edin."
            </p>
        })}
        <section aria-label="Fatura bilgileri" class="mt-4 grid gap-3 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-4">
            <p class="break-words sm:col-span-2">
                <span class="block text-xs text-slate-500">"Fatura no"</span>
                {invoice.summary.number.clone()}
            </p>
            <p>
                <span class="block text-xs text-slate-500">"Fatura tarihi"</span>
                {format::date(invoice.summary.invoice_date)}
            </p>
            <p>
                <span class="block text-xs text-slate-500">"Toplam"</span>
                <span class="font-semibold tabular-nums">{money(invoice.summary.gross_amount, &currency)}</span>
                <span class="block text-xs text-slate-500 tabular-nums">
                    {format!(
                        "KDV hariç {} · KDV {}",
                        format::decimal(invoice.net_amount, 2),
                        format::decimal(invoice.vat_amount, 2)
                    )}
                </span>
            </p>
            <p class="break-words sm:col-span-2 lg:col-span-4">
                <span class="block text-xs text-slate-500">"Satıcı"</span>
                {seller}
            </p>
            {invoice.rate.map(|rate| view! {
                <p class="sm:col-span-2 lg:col-span-4 text-slate-600">
                    {format!(
                        "Tedarikçinin yazdığı kur {}. Dirhem faturayı kendi kuruyla kaydeder.",
                        format::decimal(rate, 4)
                    )}
                </p>
            })}
            {invoice.note.clone().map(|note| view! {
                <p class="break-words sm:col-span-2 lg:col-span-4">
                    <span class="block text-xs text-slate-500">"Açıklama"</span>
                    {note}
                </p>
            })}
            {invoice.summary.dismiss_reason.clone().map(|reason| view! {
                <p class="sm:col-span-2 lg:col-span-4 rounded bg-slate-100 px-2 py-1">
                    {format!("Kaydedilmeme nedeni: {reason}")}
                </p>
            })}
        </section>
        {(!documents.is_empty()).then(|| view! {
            <section class=format!("mt-4 {CARD}") aria-label="Dirhem'deki kayıtlar">
                <h2 class="font-semibold">"Dirhem'deki kayıtlar"</h2>
                <ul class="divide-y divide-slate-200">
                    {documents.into_iter().map(|document| view! {
                        <li class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-2">
                            <A href=document_href(&document) attr:class=LINK>{document.label}</A>
                            <span class="tabular-nums">{money(document.gross_amount, &document.currency)}</span>
                        </li>
                    }).collect_view()}
                </ul>
                {partial.then(|| view! {
                    <p class=AMBER>
                        "Kayıtların toplamı faturanın toplamından farklı. Bir kaydı iptal ettiyseniz, öteki kaydı da iptal edin. Fatura sonra yeniden kayıt bekler."
                    </p>
                })}
            </section>
        })}
        {invoice.problem.clone().filter(|_| waiting).map(|text| view! {
            <div class="mt-4"><ErrorNote text=format!("Dirhem bu faturayı kaydedemez. {text}") /></div>
        })}
        {if form {
            view! { <UnsavedGuard><RecordForm invoice=invoice.clone() on_changed /></UnsavedGuard> }.into_any()
        } else {
            view! {
                <section class=format!("mt-4 {CARD}") aria-label="Faturanın satırları">
                    <h2 class="font-semibold">"Satırlar"</h2>
                    <ul class="divide-y divide-slate-200">
                        {invoice.lines.iter().map(|line| view! {
                            <li class="py-2"><LineFacts line=line.clone() currency=lines_currency.clone() /></li>
                        }).collect_view()}
                    </ul>
                </section>
            }.into_any()
        }}
        <div class="mt-4"><CardHistory entity_type="incoming_e_invoice" entity_id=code /></div>
    }
}

/// Satırın faturadaki bilgileri.
#[component]
fn LineFacts(line: IncomingLine, currency: String) -> impl IntoView {
    let unit = line.unit.clone().unwrap_or_default();
    view! {
        <div class="flex flex-wrap justify-between gap-x-4 gap-y-1">
            <div class="min-w-0 flex-1 basis-60 break-words">
                <span class="font-medium">{line.name.clone()}</span>
                <span class="block text-slate-600">
                    {format!(
                        "{} {unit} × {}{}",
                        quantity_text(line.quantity),
                        format::unit_price(line.unit_price),
                        line.seller_code
                            .as_ref()
                            .map(|code| format!(" · kod {code}"))
                            .unwrap_or_default()
                    )}
                </span>
            </div>
            <div class="text-right tabular-nums">
                {money(line.net_amount, &currency)}
                <span class="block text-xs text-slate-500">
                    {format!(
                        "KDV %{}: {}",
                        format::percent(line.vat_percent),
                        format::decimal(line.vat_amount, 2)
                    )}
                </span>
            </div>
        </div>
    }
}

/// Miktar: ondalık kısmı varsa yazılır.
fn quantity_text(quantity: Decimal) -> String {
    format::decimal(quantity, quantity.normalize().scale())
}

// ---------------------------------------------------------------------------
// Kayıt formu
// ---------------------------------------------------------------------------

/// Malın bir partisi: adet, SKT, lot.
#[derive(Clone, Copy)]
struct PartState {
    id: Uuid,
    quantity: RwSignal<String>,
    expiry: RwSignal<String>,
    lot: RwSignal<String>,
}

impl PartState {
    fn new(quantity: Option<u32>) -> Self {
        Self {
            id: Uuid::now_v7(),
            quantity: RwSignal::new(quantity.map(|n| n.to_string()).unwrap_or_default()),
            expiry: RwSignal::new(String::new()),
            lot: RwSignal::new(String::new()),
        }
    }

    fn read(self) -> Result<IncomingPart, &'static str> {
        let quantity = format::parse_decimal(&self.quantity.get_untracked())
            .ok()
            .filter(|value| value.fract().is_zero())
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or("Stoğa girecek adedi yazın.")?;
        let expiry = self.expiry.get_untracked();
        let expiry_date = if expiry.trim().is_empty() {
            None
        } else {
            Some(parse_iso(&expiry).ok_or("SKT'yi gün, ay ve yıl olarak yazın.")?)
        };
        Ok(IncomingPart {
            quantity,
            expiry_date,
            lot_no: optional_text(&self.lot.get_untracked()),
        })
    }
}

/// Satırın formdaki durumu.
#[derive(Clone, Copy)]
struct LineState {
    product: RwSignal<Option<IncomingProduct>>,
    /// Alış faturasındaki masraf satırı (ör. nakliye).
    expense: RwSignal<bool>,
    category: RwSignal<Option<Uuid>>,
    parts: RwSignal<Vec<PartState>>,
    error: RwSignal<Option<String>>,
}

impl LineState {
    fn new(line: &IncomingLine) -> Self {
        Self {
            product: RwSignal::new(line.product.clone()),
            expense: RwSignal::new(line.category_id.is_some()),
            category: RwSignal::new(line.category_id),
            parts: RwSignal::new(vec![PartState::new(line.pieces)]),
            error: RwSignal::new(None),
        }
    }

    /// Tedarikçi seçilince önceki faturalardaki eşler gelir; kullanıcının seçimi korunur. Koda
    /// göre önerilen ürün kullanıcının seçimi değildir: hatırlanan eş onun yerine geçer.
    fn fill(self, line: &IncomingLine) {
        let own_product = self
            .product
            .with_untracked(|product| product.as_ref().is_some_and(|found| !found.same_code));
        if own_product || self.category.with_untracked(Option::is_some) {
            return;
        }
        let remembered = line
            .product
            .as_ref()
            .is_some_and(|product| !product.same_code);
        if remembered || line.category_id.is_some() {
            self.product.set(line.product.clone());
            self.category.set(line.category_id);
            self.expense.set(line.category_id.is_some());
            self.parts.set(vec![PartState::new(line.pieces)]);
        }
    }

    fn read(self) -> Result<RecordIncomingLine, &'static str> {
        if self.expense.get_untracked() {
            return self
                .category
                .get_untracked()
                .map(|category_id| RecordIncomingLine::Expense { category_id })
                .ok_or("Gider kategorisini seçin.");
        }
        let product = self
            .product
            .get_untracked()
            .ok_or("Ürünü seçin. Satır mal değilse \"Mal değil, masraf\" kutusunu işaretleyin.")?;
        let parts = self
            .parts
            .get_untracked()
            .into_iter()
            .map(PartState::read)
            .collect::<Result<Vec<_>, _>>()?;
        if product.expiry_tracked && parts.iter().any(|part| part.expiry_date.is_none()) {
            return Err("Bu üründe SKT takip ediliyor. SKT'yi yazın.");
        }
        Ok(RecordIncomingLine::Goods {
            product_id: product.id,
            parts,
        })
    }
}

/// Etkin gider kategorileri: kimlik ve ad.
type Categories = Signal<Vec<(Uuid, String)>>;

#[component]
fn RecordForm(invoice: IncomingInvoice, on_changed: Callback<IncomingInvoice>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let code = invoice.summary.code;
    let currency_code = invoice.summary.currency.clone();
    let currency = known_currency(&currency_code).unwrap_or(Currency::Try);
    let seller = invoice.seller.clone();
    let supplier = RwSignal::new(invoice.supplier.as_ref().map(|found| PartyChoice {
        id: found.id,
        name: found.name.clone(),
        term_days: None,
        currency: None,
    }));
    let possible = RwSignal::new(invoice.possible.clone());
    let separate = RwSignal::new(false);
    // Önceki faturada bütün satırlar masrafsa bu da masraftır.
    let only_expense = RwSignal::new(
        !invoice.lines.is_empty() && invoice.lines.iter().all(|line| line.category_id.is_some()),
    );
    let category = RwSignal::new(invoice.lines.iter().find_map(|line| line.category_id));
    let lines: Vec<LineState> = invoice.lines.iter().map(LineState::new).collect();
    let states = StoredValue::new(lines.clone());
    let received_on = RwSignal::new(iso(invoice.summary.invoice_date));
    let due_date = RwSignal::new(String::new());
    let money_account = RwSignal::new(None::<Uuid>);
    let not_deductible = RwSignal::new(false);
    let errors = RwSignal::new(HashMap::<String, String>::new());
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let field = move |name: &'static str| {
        Signal::derive(move || errors.with(|errors| errors.get(name).cloned()))
    };

    // Düzeltilen alanın eski hatası kalkar.
    Effect::new(move |_| {
        category.track();
        only_expense.track();
        errors.update(|errors| {
            errors.remove("category_id");
        });
    });
    Effect::new(move |_| {
        separate.track();
        errors.update(|errors| {
            errors.remove("separate");
        });
    });

    let all_categories = LocalResource::new(api_money::expense_categories);
    let categories: Categories = Signal::derive(move || {
        all_categories
            .get()
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter(|category| category.input.is_active)
            .map(|category| (category.id, category.input.name))
            .collect()
    });
    let accounts = LocalResource::new(|| api::money_accounts(false));

    let picked = Callback::new(move |party: Party| {
        errors.update(|errors| {
            errors.remove("supplier_id");
        });
        separate.set(false);
        spawn_local(async move {
            let url = format!("{URL}/{code}?supplier_id={}", party.id);
            match get::<IncomingInvoice>(&url).await {
                Ok(fresh) => {
                    possible.set(fresh.possible);
                    states.with_value(|states| {
                        for (state, line) in states.iter().zip(&fresh.lines) {
                            state.fill(line);
                        }
                    });
                }
                Err(error) => general.set(Some(error.message())),
            }
        });
    });
    let fail = move |error: ApiError| {
        let list = error.field_errors();
        errors.set(
            list.iter()
                .map(|e| (e.field.clone(), e.message.clone()))
                .collect(),
        );
        states.with_value(|states| {
            for (index, state) in states.iter().enumerate() {
                let field = format!("lines[{index}]");
                state.error.set(
                    list.iter()
                        .find(|e| e.field == field)
                        .map(|e| e.message.clone()),
                );
            }
        });
        general.set(Some(error.message()));
    };
    let link = Callback::new(move |document: IncomingDocument| {
        let Some(supplier) = supplier.get_untracked() else {
            return;
        };
        busy.set(true);
        general.set(None);
        spawn_local(async move {
            let body = LinkIncoming {
                supplier_id: supplier.id,
                kind: document.kind,
                id: document.id,
            };
            let result = post::<_, IncomingInvoice>(&format!("{URL}/{code}/link"), &body).await;
            busy.set(false);
            match result {
                Ok(fresh) => {
                    toasts.show("Fatura var olan kayda bağlandı.");
                    on_changed.run(fresh);
                }
                Err(error) => fail(error),
            }
        });
    });
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let expense = only_expense.get_untracked();
        let mut found = HashMap::new();
        if supplier.with_untracked(Option::is_none) {
            found.insert(
                "supplier_id".to_owned(),
                "Tedarikçiyi seçin ya da satıcıya kart açın.".to_owned(),
            );
        }
        if possible.with_untracked(|list| !list.is_empty()) && !separate.get_untracked() {
            found.insert(
                "separate".to_owned(),
                "Aynı faturaysa o kayda bağlayın. Değilse kutuyu işaretleyin.".to_owned(),
            );
        }
        let count = states.with_value(Vec::len);
        let mut lines = Vec::with_capacity(count);
        if expense {
            match category.get_untracked() {
                Some(category_id) => {
                    lines.resize(count, RecordIncomingLine::Expense { category_id });
                }
                None => {
                    found.insert(
                        "category_id".to_owned(),
                        "Gider kategorisini seçin.".to_owned(),
                    );
                }
            }
        } else {
            states.with_value(|states| {
                for (index, state) in states.iter().enumerate() {
                    match state.read() {
                        Ok(line) => {
                            state.error.set(None);
                            lines.push(line);
                        }
                        Err(message) => {
                            state.error.set(Some(message.to_owned()));
                            found.insert(format!("lines[{index}]"), message.to_owned());
                        }
                    }
                }
            });
        }
        let wrong = found.len();
        errors.set(found);
        let Some(supplier) = supplier.get_untracked().filter(|_| wrong == 0) else {
            general.set(Some(format!("{wrong} yerde düzeltme gerekiyor.")));
            return;
        };
        general.set(None);
        busy.set(true);
        let input = RecordIncoming {
            supplier_id: supplier.id,
            lines,
            received_on: parse_iso(&received_on.get_untracked()).filter(|_| !expense),
            due_date: parse_iso(&due_date.get_untracked()).filter(|_| !expense),
            money_account_id: money_account.get_untracked().filter(|_| expense),
            vat_deductible: !not_deductible.get_untracked(),
            separate: separate.get_untracked(),
        };
        spawn_local(async move {
            let result = post::<_, IncomingInvoice>(&format!("{URL}/{code}/record"), &input).await;
            busy.set(false);
            match result {
                Ok(fresh) => {
                    toasts.show(if expense {
                        "Masraf kaydedildi."
                    } else {
                        "Alış kaydedildi; mal stoğa girdi."
                    });
                    on_changed.run(fresh);
                }
                Err(error) => fail(error),
            }
        });
    };
    let invoice_date = iso(invoice.summary.invoice_date);
    let option = move |value: bool, text: &'static str| {
        view! {
            <label class="flex min-h-6 items-center gap-2">
                <input
                    type="radio"
                    name="kayit-turu"
                    class="h-4 w-4 border-slate-300"
                    prop:checked=move || only_expense.get() == value
                    on:change=move |_| only_expense.set(value)
                />
                <span>{text}</span>
            </label>
        }
    };
    let rows = StoredValue::new(invoice.lines.iter().cloned().zip(lines).collect::<Vec<_>>());
    let code_text = StoredValue::new(currency_code);

    view! {
        <form novalidate class="mt-4 space-y-4" on:submit=save>
            <section class=CARD aria-labelledby="gelen-tedarikci">
                <h2 id="gelen-tedarikci" class="font-semibold">"Tedarikçi"</h2>
                // Kutunun üstünde: açılan arama listesi düğmeyi örtmesin.
                <Show when=move || supplier.with(Option::is_none)>
                    <NewSupplier
                        seller=seller.clone()
                        currency
                        on_created=Callback::new(move |party: Party| {
                            supplier.set(Some(PartyChoice::from_party(&party)));
                            picked.run(party);
                        })
                    />
                </Show>
                <div class="max-w-xl">
                    <PartyPicker
                        label="Tedarikçi"
                        role=PartyRole::Supplier
                        selected=supplier
                        on_pick=picked
                        error=field("supplier_id")
                    />
                </div>
                <Show when=move || possible.with(|list| !list.is_empty())>
                    <div class=format!("space-y-2 {AMBER}")>
                        <p class="font-medium">"Bu fatura zaten kayıtlı olabilir"</p>
                        <ul class="space-y-2">
                            {move || possible.get().into_iter().map(|document| {
                                let chosen = document.clone();
                                view! {
                                    <li class="flex flex-wrap items-center gap-x-4 gap-y-1">
                                        <a href=document_href(&document) target="_blank" class=LINK>
                                            {document.label.clone()}
                                        </a>
                                        <span class="tabular-nums">
                                            {format!(
                                                "{} · {}",
                                                format::date(document.date),
                                                money(document.gross_amount, &document.currency)
                                            )}
                                        </span>
                                        <button
                                            type="button"
                                            class=SECONDARY_BUTTON
                                            disabled=move || busy.get()
                                            on:click=move |_| link.run(chosen.clone())
                                        >
                                            "Bu kayda bağla"
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                        <Checkbox label="Hayır, bu ayrı bir fatura" checked=separate />
                        {move || field("separate").get().map(|text| view! {
                            <p class="font-medium text-red-700">{text}</p>
                        })}
                    </div>
                </Show>
            </section>

            <section class=CARD aria-labelledby="gelen-kayit">
                <h2 id="gelen-kayit" class="font-semibold">"Kayıt"</h2>
                <fieldset class="space-y-2">
                    <legend class="font-medium text-slate-700">"Fatura nereye yazılacak?"</legend>
                    <div class="flex flex-wrap gap-x-6 gap-y-2">
                        {option(false, "Alış (mal stoğa girer)")} {option(true, "Masraf")}
                    </div>
                </fieldset>
                <DateWarnings date=Signal::derive(move || invoice_date.clone()) currency=Signal::derive(move || currency) />
                <Show
                    when=move || only_expense.get()
                    fallback=move || view! {
                        <div class="grid gap-4 sm:grid-cols-2">
                            <Field label="Malın geldiği gün" error=field("received_on")>
                                <input type="date" class=INPUT bind:value=received_on />
                            </Field>
                            <Field
                                label="Vade tarihi"
                                error=field("due_date")
                                hint="Boş bırakırsanız tedarikçinin kartındaki vade kullanılır."
                            >
                                <input type="date" class=INPUT bind:value=due_date />
                            </Field>
                        </div>
                        <ul class="space-y-3">
                            {rows.with_value(|rows| rows.iter().cloned().map(|(line, state)| view! {
                                <LineForm line state categories currency=code_text.get_value() />
                            }).collect_view())}
                        </ul>
                    }
                >
                    <div class="grid gap-4 sm:grid-cols-2">
                        <Field label="Gider kategorisi" error=field("category_id")>
                            <CategorySelect category categories />
                        </Field>
                        <Field
                            label="Ödeme"
                            error=field("money_account_id")
                            hint="Peşin ödediyseniz kasa ya da banka hesabını seçin."
                        >
                            <select
                                class=INPUT
                                on:change=move |event| money_account.set(event_target_value(&event).parse().ok())
                            >
                                <option value="">"Veresiye: tedarikçiye borç yazılır"</option>
                                {move || accounts.get().and_then(Result::ok).unwrap_or_default()
                                    .into_iter()
                                    .filter(|account| account.fields.currency == currency)
                                    .map(|account| view! {
                                        <option
                                            value=account.id.to_string()
                                            selected=move || money_account.get() == Some(account.id)
                                        >
                                            {account_label(&account.fields.name, account.fields.currency)}
                                        </option>
                                    })
                                    .collect_view()}
                            </select>
                        </Field>
                    </div>
                    <ul class="divide-y divide-slate-200">
                        {rows.with_value(|rows| rows.iter().map(|(line, _)| view! {
                            <li class="py-2"><LineFacts line=line.clone() currency=code_text.get_value() /></li>
                        }).collect_view())}
                    </ul>
                </Show>
                <Show when=move || only_expense.get()>
                    <Checkbox label="KDV indirilmez (gidere eklenir)" checked=not_deductible />
                </Show>
            </section>
            <ErrorAlert message=general />
            <div class="flex justify-end">
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || match (busy.get(), only_expense.get()) {
                        (true, _) => "Kaydediliyor…",
                        (false, true) => "Masrafı kaydet",
                        (false, false) => "Alışı kaydet",
                    }}
                </button>
            </div>
        </form>
    }
}

#[component]
fn CategorySelect(category: RwSignal<Option<Uuid>>, categories: Categories) -> impl IntoView {
    view! {
        <select
            class=INPUT
            on:change=move |event| category.set(event_target_value(&event).parse().ok())
        >
            <option value="" selected=move || category.with(Option::is_none)>"Seçin"</option>
            {move || categories.get().into_iter().map(|(id, name)| view! {
                <option value=id.to_string() selected=move || category.get() == Some(id)>{name}</option>
            }).collect_view()}
        </select>
    }
}

/// Faturadaki satıcıdan yeni tedarikçi kartı açar.
#[component]
fn NewSupplier(
    seller: IncomingSeller,
    currency: Currency,
    on_created: Callback<Party>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let allowed = can(Permission::CardWrite);
    let busy = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let title = seller.title.clone();
    let seller = StoredValue::new(seller);
    let create = move |_| {
        busy.set(true);
        problem.set(None);
        let seller = seller.get_value();
        let input = PartyInput {
            name: seller.title,
            is_customer: false,
            is_supplier: true,
            tax_office: None,
            tax_no: seller.vkn,
            address: seller.address,
            phone: seller.phone,
            email: seller.email,
            default_currency: Some(currency),
            payment_term_days: None,
            default_discount_percent: Decimal::ZERO,
            credit_limits: Vec::new(),
            supplier_origin: None,
            supplier_payment_terms: None,
            iban: None,
            swift: None,
            notes: None,
            is_active: true,
            is_e_invoice_user: false,
        };
        spawn_local(async move {
            match api::save_party(Uuid::now_v7(), &input).await {
                Ok(party) => {
                    toasts.show("Tedarikçi açıldı.");
                    on_created.run(party);
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="space-y-2">
            <p class="text-slate-600">
                {format!("{title} bir tedarikçi kartıyla eşleşmedi. Kartı varsa aşağıdaki kutudan seçin. Sonraki faturada tedarikçi kendisi gelir.")}
            </p>
            <Show when=move || allowed.get()>
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=create>
                    "Bu satıcıya tedarikçi kartı aç"
                </button>
            </Show>
            <ErrorAlert message=problem />
        </div>
    }
}

/// Alıştaki bir satır: ürün, adet ve SKT ya da masraf kategorisi.
#[component]
fn LineForm(
    line: IncomingLine,
    state: LineState,
    categories: Categories,
    currency: String,
) -> impl IntoView {
    let input_ref = NodeRef::<html::Input>::new();
    let name = line.name.clone();
    let units = line
        .pieces
        .is_none()
        .then_some("Faturadaki miktar tam sayı değil. Stoğa kaç adet gireceğini siz yazın.");
    let add = Callback::new(move |found: Vec<Product>| {
        if let Some(product) = found.into_iter().next() {
            state.product.set(Some(IncomingProduct {
                id: product.id,
                label: format!("{} · {}", product.fields.name, product.fields.code),
                expiry_tracked: product.fields.expiry_tracked,
                same_code: false,
            }));
        }
    });
    // Satır değişince eski hatası kalkar.
    Effect::new(move |_| {
        state.product.track();
        state.expense.track();
        state.category.track();
        state.error.set(None);
    });
    view! {
        <li class="space-y-3 rounded-lg border border-slate-200 p-3">
            <LineFacts line currency />
            <Checkbox label="Mal değil, masraf" checked=state.expense />
            <Show
                when=move || state.expense.get()
                fallback=move || view! {
                    <div>
                        <span class="block text-sm font-medium text-slate-700">"Ürün"</span>
                        {move || match state.product.get() {
                            Some(product) => view! {
                                <p class="flex flex-wrap items-center gap-x-4 gap-y-1">
                                    <span>
                                        {product.label}
                                        {product.same_code.then(|| view! {
                                            <Badge text="kod aynı, kontrol edin" tone=Tone::Warning />
                                        })}
                                    </span>
                                    <button type="button" class=LINK on:click=move |_| state.product.set(None)>
                                        "Ürünü değiştir"
                                    </button>
                                </p>
                            }.into_any(),
                            None => view! {
                                <div class="mt-1 max-w-xl">
                                    <ProductPicker
                                        input_ref
                                        disabled=false
                                        on_add=add
                                        single=true
                                        hide_price=true
                                    />
                                </div>
                            }.into_any(),
                        }}
                    </div>
                    <PartRows state />
                    {units.map(|text| view! { <p class="text-slate-600">{text}</p> })}
                }
            >
                <Field label="Gider kategorisi" error=Signal::derive(|| None::<String>) class="max-w-sm">
                    <CategorySelect category=state.category categories />
                </Field>
            </Show>
            {move || state.error.get().map(|message| view! {
                <p class="font-medium text-red-700" aria-label=format!("{name}: hata")>{message}</p>
            })}
        </li>
    }
}

#[component]
fn PartRows(state: LineState) -> impl IntoView {
    let parts = state.parts;
    view! {
        <div class="space-y-2">
            <For each=move || parts.get() key=|part| part.id let:part>
                <div class="flex flex-wrap items-end gap-3">
                    <Field label="Stoğa girecek adet" error=Signal::derive(|| None::<String>)>
                        <input
                            type="text"
                            inputmode="numeric"
                            autocomplete="off"
                            bind:value=part.quantity
                            class=sized_input("w-32 text-right tabular-nums")
                        />
                    </Field>
                    <Field label="SKT" error=Signal::derive(|| None::<String>)>
                        <input type="date" bind:value=part.expiry class=sized_input("w-40") />
                    </Field>
                    <Field label="Lot no" error=Signal::derive(|| None::<String>)>
                        <input
                            type="text"
                            autocomplete="off"
                            maxlength="50"
                            bind:value=part.lot
                            class=sized_input("w-36")
                        />
                    </Field>
                    <Show when=move || { parts.with(Vec::len) > 1 }>
                        <button
                            type="button"
                            class="py-2 text-sm font-medium text-red-700 hover:underline"
                            on:click=move |_| parts.update(|list| list.retain(|row| row.id != part.id))
                        >
                            "Bu SKT'yi sil"
                        </button>
                    </Show>
                </div>
            </For>
            <button
                type="button"
                class=LINK
                on:click=move |_| parts.update(|list| list.push(PartState::new(None)))
            >
                "Başka SKT ekle"
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn quantities_keep_their_decimals_only_when_needed() {
        assert_eq!(quantity_text(dec!(3.000)), "3");
        assert_eq!(quantity_text(dec!(1500)), "1.500");
        assert_eq!(quantity_text(dec!(2.50)), "2,5");
    }

    #[test]
    fn a_recorded_invoice_needs_work_only_when_the_seller_cancelled_it() {
        let mut invoice = IncomingSummary {
            code: Uuid::nil(),
            number: "F-1".to_owned(),
            seller_title: "Örnek".to_owned(),
            invoice_date: time::Date::MIN,
            currency: "TRY".to_owned(),
            gross_amount: dec!(1),
            status: IncomingStatus::Recorded,
            cancelled: false,
            documents: Vec::new(),
            dismiss_reason: None,
        };
        assert!(!needs_work(&invoice));
        invoice.cancelled = true;
        assert!(needs_work(&invoice));
        invoice.status = IncomingStatus::Dismissed;
        assert!(!needs_work(&invoice));
    }

    #[test]
    fn records_that_miss_a_part_of_the_invoice_are_noticed() {
        let document = |gross_amount| IncomingDocument {
            kind: IncomingDocumentKind::Expense,
            id: Uuid::nil(),
            label: "Masraf: Nakliye".to_owned(),
            date: time::Date::MIN,
            gross_amount,
            currency: "TRY".to_owned(),
        };
        let mut invoice = IncomingSummary {
            code: Uuid::nil(),
            number: "F-1".to_owned(),
            seller_title: "Örnek".to_owned(),
            invoice_date: time::Date::MIN,
            currency: "TRY".to_owned(),
            gross_amount: dec!(137.01),
            status: IncomingStatus::Recorded,
            cancelled: false,
            documents: vec![document(dec!(116.01)), document(dec!(21))],
            dismiss_reason: None,
        };
        assert!(!is_partial(&invoice));
        invoice.documents.remove(0);
        assert!(is_partial(&invoice));
        invoice.documents.clear();
        assert!(!is_partial(&invoice));
    }
}
