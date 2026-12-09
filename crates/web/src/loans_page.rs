//! Krediler (Faz 5 3.4): işletmenin bankadan aldığı krediler, ödeme planı, kullandırım, taksit
//! ödemesi, erken kapama ve kredi ekstresi. `/krediler` liste (kartlar), `/krediler/yeni` yeni
//! kredi, `/krediler/<id>` kredinin sayfası. Pencere yok: kart, ödeme planı, kullandırım ve erken
//! kapama başlıktaki düğmelerin, taksit ödemesi taksitin, iptal ise ekstre satırının altında
//! açılır; sayfada aynı anda bir bölüm açıktır.

use dirhem_api_types::{
    CancelDocument, DocumentStatus, DueInstallment, InstallmentState, Loan, LoanInput,
    LoanInstallment, LoanInstallmentInput, LoanMovement, LoanPayment, LoanPaymentInput,
    LoanPaymentKind, LoanPlanInput, LoanStatus, LoanSummary, MoneyAccount, Permission,
    PlanFrequency, PlanMethod,
};
use dirhem_domain::loan::{PlanRequest, plan};
use dirhem_domain::{Currency, format};
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use time::{Date, Duration};
use uuid::Uuid;

use crate::api::{self, ApiError, PartyRole, empty, get, post, put};
use crate::expenses_page::usual_currency;
use crate::history::CardHistory;
use crate::money_ui::{
    AccountSelect, Attachments, CurrencySelect, PartyChoice, PartyPicker, ReasonPanel,
    SMALL_BUTTON, amount, fix_summary, iso, money, no_error, parse_iso, today,
};
use crate::ui::{
    AccountantNote, Badge, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, EmptyState,
    ErrorAlert, Field, FormErrors, INPUT, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON,
    PageHeader, Panel, SECONDARY_BUTTON, THEAD, Toasts, Tone, can,
};

// ---------------------------------------------------------------------------
// İstemci
// ---------------------------------------------------------------------------

async fn fetch_loans() -> Result<Vec<LoanSummary>, ApiError> {
    get("/api/v1/loans").await
}

async fn fetch_loan(id: Uuid) -> Result<Loan, ApiError> {
    get(&format!("/api/v1/loans/{id}")).await
}

async fn save_loan(id: Uuid, input: &LoanInput) -> Result<Loan, ApiError> {
    put(&format!("/api/v1/loans/{id}"), input).await
}

async fn delete_loan(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/loans/{id}"))
            .send()
            .await?,
    )
    .await
}

async fn save_plan(id: Uuid, input: &LoanPlanInput) -> Result<Loan, ApiError> {
    put(&format!("/api/v1/loans/{id}/installments"), input).await
}

async fn disburse(id: Uuid) -> Result<Loan, ApiError> {
    post(
        &format!("/api/v1/loans/{id}/disburse"),
        &serde_json::json!({}),
    )
    .await
}

async fn cancel_disbursement(id: Uuid, reason: String) -> Result<Loan, ApiError> {
    post(
        &format!("/api/v1/loans/{id}/disbursement/cancel"),
        &CancelDocument { reason },
    )
    .await
}

async fn save_payment(id: Uuid, input: &LoanPaymentInput) -> Result<LoanPayment, ApiError> {
    put(&format!("/api/v1/loan-payments/{id}"), input).await
}

async fn cancel_payment(id: Uuid, reason: String) -> Result<LoanPayment, ApiError> {
    post(
        &format!("/api/v1/loan-payments/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

async fn due_installments(until: Date) -> Result<Vec<DueInstallment>, ApiError> {
    get(&format!(
        "/api/v1/loans/installments?due_before={}",
        iso(until)
    ))
    .await
}

/// Hata ve bütün alan hataları tek metinde (yalnız ilki değil: kullanıcı hepsini bir seferde
/// düzeltir).
fn error_text(error: &ApiError) -> String {
    let details = error
        .field_errors()
        .iter()
        .map(|f| f.message.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    if details.is_empty() {
        error.message()
    } else {
        format!("{} {details}", error.message())
    }
}

/// Boşsa sıfır; doluysa okunan sayı ya da okunamama nedeni.
fn optional_amount(text: &str) -> Result<Decimal, String> {
    if text.trim().is_empty() {
        return Ok(Decimal::ZERO);
    }
    format::parse_decimal(text).map_err(|e| e.to_string())
}

fn status_badge(status: LoanStatus) -> impl IntoView {
    let tone = match status {
        LoanStatus::Draft => Tone::Warning,
        LoanStatus::Active => Tone::Info,
        LoanStatus::Closed => Tone::Neutral,
    };
    view! { <Badge text=status.label() tone /> }
}

fn state_badge(state: InstallmentState) -> impl IntoView {
    let tone = match state {
        InstallmentState::Overdue => Tone::Warning,
        InstallmentState::Paid => Tone::Info,
        InstallmentState::Open | InstallmentState::Settled => Tone::Neutral,
    };
    view! { <Badge text=state.label() tone /> }
}

/// Tutar kutusunun ilk değeri: `1.234,56`; sıfırsa boş.
fn amount_field(value: Decimal) -> String {
    if value.is_zero() {
        String::new()
    } else {
        format::decimal(value, 2)
    }
}

/// Metin bağlantısı.
/// Telefonda ödeme planı kutusunun üstündeki küçük ad (geniş ekranda sütun başlığı var).
const PHONE_LABEL: &str = "mb-1 block text-xs text-slate-500 sm:hidden";

const LINK: &str = "text-sky-800 hover:underline";

/// Ödeme planının sütunları (çok geniş ekranda): #, vade, anapara, faiz, masraf, toplam, durum.
/// Daha dar ekranda satır iki satırlı karta döner (`PlanList`).
const PLAN_COLUMNS: &str = "xl:grid-cols-[2rem_6rem_repeat(4,minmax(0,1fr))_14rem] xl:items-center";

/// Ödeme planının satırı: telefonda solda taksit, sağda toplam; altında ayrıntı ve durum.
const PLAN_ROW: &str =
    "grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-4 gap-y-1 px-4 py-2.5";

/// Ödeme planında tutar: dar ekranda küçük ve gri (etiketiyle), çok geniş ekranda sütun.
const PLAN_AMOUNT: &str =
    "whitespace-nowrap tabular-nums xl:text-right xl:text-sm xl:text-slate-900";

/// Kur farkının sade yazımı: işaretsiz tutar ve yönü.
fn fx_text(difference: Decimal) -> (String, &'static str) {
    let direction = if difference.is_zero() {
        "kur farkı yok"
    } else if difference.is_sign_negative() {
        "kur farkı zararı"
    } else {
        "kur farkı kârı"
    };
    (money(difference.abs(), Currency::Try), direction)
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

#[component]
pub fn LoansPage() -> impl IntoView {
    let loans = LocalResource::new(fetch_loans);
    let horizon = today().checked_add(Duration::days(30)).unwrap_or(today());
    let upcoming = LocalResource::new(move || due_installments(horizon));
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/krediler/yeni", Default::default()));

    view! {
        <PageHeader
            title="Krediler"
            lead="İşletmenin bankadan aldığı krediler: ödeme planı, taksitler, kalan anapara. Karta tıklayınca kredinin sayfası açılır."
            action="Yeni kredi"
            show_action=true
            on_action=open_new
        />
        {move || {
            let list = loans.get().and_then(Result::ok).unwrap_or_default();
            let mut totals: Vec<(Currency, Decimal)> = Vec::new();
            for loan in list.iter().filter(|l| l.status == LoanStatus::Active) {
                match totals.iter_mut().find(|(c, _)| *c == loan.currency) {
                    Some((_, sum)) => *sum += loan.remaining_principal,
                    None => totals.push((loan.currency, loan.remaining_principal)),
                }
            }
            (!totals.is_empty())
                .then(|| {
                    view! {
                        <div class="mt-4 flex flex-wrap gap-3">
                            {totals
                                .into_iter()
                                .map(|(currency, sum)| {
                                    view! {
                                        <div class="rounded-xl bg-white px-4 py-3 shadow-sm">
                                            <div class="text-xs uppercase tracking-wide text-slate-500">
                                                {format!("Kalan kredi borcu ({currency})")}
                                            </div>
                                            <div class="text-lg font-semibold tabular-nums">{money(sum, currency)}</div>
                                        </div>
                                    }
                                })
                                .collect_view()}
                        </div>
                    }
                })
        }}
        {move || {
            let list = match loans.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz kredi yok."
                        hint="\"Yeni kredi\" ile kredinin kartını açın; sonra bankanın ödeme planını girip krediyi kullandırın."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Krediler">
                    {list.into_iter().map(|loan| view! { <LoanCard loan /> }).collect_view()}
                </ul>

                <h2 class="mt-8 text-lg font-semibold">"Yaklaşan ve gecikmiş taksitler"</h2>
                <p class="text-sm text-slate-600">
                    "Önümüzdeki 30 gün içinde vadesi gelen ve ödenmemiş taksitler. Taksit, kredinin sayfasındaki ödeme planından ödenir."
                </p>
                {move || {
                    let list = match upcoming.get() {
                        None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                        Some(Err(error)) => {
                            return view! { <LoadError message=error.message() /> }.into_any();
                        }
                        Some(Ok(list)) => list,
                    };
                    if list.is_empty() {
                        return view! {
                            <EmptyState text="Önümüzdeki 30 günde vadesi gelen ya da gecikmiş taksit yok." />
                        }
                            .into_any();
                    }
                    view! {
                        <ul class=CARD_LIST aria-label="Yaklaşan ve gecikmiş taksitler">
                            {list.into_iter().map(|due| view! { <DueCard due /> }).collect_view()}
                        </ul>
                    }
                        .into_any()
                }}
            }
                .into_any()
        }}
    }
}

/// Listedeki kredi: solda ad, durum, banka ve sıradaki taksit; sağda kalan anapara.
#[component]
fn LoanCard(loan: LoanSummary) -> impl IntoView {
    let currency = loan.currency;
    let details = format!(
        "{} · {} · {}",
        loan.lender_name,
        money(loan.principal, currency),
        format::date(loan.disbursed_on),
    );
    let next = loan
        .next_due_date
        .zip(loan.next_amount)
        .map(|(date, total)| {
            format!(
                "Sıradaki taksit: {} · {}",
                format::date(date),
                money(total, currency)
            )
        });
    let overdue = (loan.overdue_count > 0).then(|| {
        format!(
            "Gecikmiş: {} taksit · {}",
            loan.overdue_count,
            money(loan.overdue_amount, currency)
        )
    });
    view! {
        <li class=LIST_CARD class=("opacity-60", loan.status == LoanStatus::Closed)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=format!("/krediler/{}", loan.id) attr:class=CARD_LINK>{loan.name.clone()}</A>
                {status_badge(loan.status)}
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
                {next.map(|next| view! { <p class="mt-0.5 text-sm text-slate-700">{next}</p> })}
                {overdue
                    .map(|overdue| {
                        view! { <p class="mt-0.5 text-sm font-medium text-amber-800">{overdue}</p> }
                    })}
            </div>
            // Kullandırılmamış kredinin kalan anaparası yoktur.
            {(loan.status != LoanStatus::Draft)
                .then(|| {
                    view! {
                        <div class="ml-auto text-right">
                            <p class="text-xs text-slate-500">"Kalan anapara"</p>
                            <p class="whitespace-nowrap font-semibold tabular-nums">
                                {money(loan.remaining_principal, currency)}
                            </p>
                        </div>
                    }
                })}
        </li>
    }
}

/// Vadesi yaklaşan ya da geçmiş taksit: kredinin sayfasını açar.
#[component]
fn DueCard(due: DueInstallment) -> impl IntoView {
    view! {
        <li class=LIST_CARD class=("ring-1", due.overdue) class=("ring-amber-300", due.overdue)>
            <div class="min-w-0 flex-1 basis-56 break-words">
                <A href=format!("/krediler/{}", due.loan_id) attr:class=CARD_LINK>{due.loan_name.clone()}</A>
                {due.overdue.then(|| view! { <Badge text="gecikmiş" tone=Tone::Warning /> })}
                <p class="mt-0.5 text-xs text-slate-500">
                    {format!("{} · {}. taksit · vade {}", due.lender_name, due.seq, format::date(due.due_date))}
                </p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">{money(due.total, due.currency)}</p>
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Kredi sayfası
// ---------------------------------------------------------------------------

#[component]
pub fn LoanPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/krediler/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! { <NewLoan /> }.into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <LoanLoader id /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Kredi bulunamadı."</p> }.into_any(),
        },
    }
}

#[component]
fn NewLoan() -> impl IntoView {
    let navigate = use_navigate();
    let back = navigate.clone();
    let saved = Callback::new(move |loan: Loan| {
        navigate(&format!("/krediler/{}", loan.id), Default::default())
    });
    let cancel = Callback::new(move |()| back("/krediler", Default::default()));
    view! {
        <div class="flex items-center justify-between">
            <h1 class="text-xl font-semibold">"Yeni kredi"</h1>
            <A href="/krediler" attr:class="text-sm text-sky-800 hover:underline">"← Krediler"</A>
        </div>
        <p class="mt-1 text-sm text-slate-600">
            "Önce kredinin kartını, sonra bankanın ödeme planını girin; kullandırım plan girildikten sonra kaydedilir."
        </p>
        <section class="mt-4 rounded-xl bg-white shadow-sm">
            <CardForm initial=None on_saved=saved on_cancel=cancel />
        </section>
    }
}

#[component]
fn LoanLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Loan, String>>);
    let load = move || {
        spawn_local(async move {
            state.set(Some(fetch_loan(id).await.map_err(|e| e.message())));
        })
    };
    load();
    let reload = Callback::new(move |()| load());
    move || {
        match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <A href="/krediler" attr:class=format!("mt-2 inline-block text-sm {LINK}")>"← Krediler"</A>
        }
        .into_any(),
        Some(Ok(loan)) => view! { <LoanView loan on_reload=reload /> }.into_any(),
    }
    }
}

/// Sayfada açık bölüm: aynı anda yalnızca biri.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// Kredinin kartı (başlıktaki düğmelerin altında).
    Card,
    /// Ödeme planı (başlıktaki düğmelerin altında).
    Plan,
    /// Kullandırım onayı (başlıktaki düğmelerin altında).
    Disburse,
    /// Erken kapama (başlıktaki düğmelerin altında).
    Payoff,
    /// Taksit ödemesi (taksitin altında).
    Pay(Uuid),
    /// Kullandırımın iptali (ekstre satırının altında).
    CancelDisbursement,
    /// Ödemenin iptali (ekstre satırının altında).
    CancelPayment(Uuid),
}

/// Ödeme bölümü: taksit ya da erken kapama.
#[derive(Clone, PartialEq)]
enum PayTarget {
    Installment(LoanInstallment),
    Payoff,
}

#[component]
fn LoanView(loan: Loan, on_reload: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_cancel = can(Permission::InvoiceCancel);
    let id = loan.id;
    let currency = loan.input.currency;
    let status = loan.status;
    let paid_off = loan
        .installments
        .iter()
        .any(|i| i.state == InstallmentState::Settled);
    let plan_editable = status != LoanStatus::Closed && !paid_off;
    let stored = StoredValue::new(loan.clone());
    let open = RwSignal::new(None::<Open>);
    let problem = RwSignal::new(None::<String>);
    let close = Callback::new(move |()| open.set(None));
    let changed = Callback::new(move |_: Loan| {
        open.set(None);
        on_reload.run(());
    });
    let paid = Callback::new(move |_: LoanPayment| {
        open.set(None);
        on_reload.run(());
    });
    let cancelled = Callback::new(move |()| {
        open.set(None);
        on_reload.run(());
    });
    // Silme başarısız olursa nedeni sayfada, düğmelerin altında kalır.
    let remove = Callback::new(move |()| {
        problem.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match delete_loan(id).await {
                Ok(()) => {
                    toasts.show("Kredi silindi.");
                    navigate("/krediler", Default::default());
                }
                Err(e) => problem.set(Some(error_text(&e))),
            }
        });
    });
    // Başlığın altındaki bölüm; taksitteki ya da ekstredeki açılıp kapanma bunu yeniden kurmaz.
    let header_panel = Memo::new(move |_| {
        open.get().filter(|open| {
            matches!(
                open,
                Open::Card | Open::Plan | Open::Disburse | Open::Payoff
            )
        })
    });

    let input = loan.input.clone();
    let info = move |label: &'static str, value: String| {
        view! {
            <div>
                <span class="text-slate-500">{format!("{label}: ")}</span>
                {value}
            </div>
        }
    };
    let tile = move |label: &'static str, value: String, detail: Option<String>| {
        view! {
            <div class="rounded-xl bg-white px-4 py-3 shadow-sm">
                <div class="text-xs uppercase tracking-wide text-slate-500">{label}</div>
                <div class="text-lg font-semibold tabular-nums">{value}</div>
                {detail.map(|d| view! { <div class="text-xs text-slate-500 tabular-nums">{d}</div> })}
            </div>
        }
    };
    let foreign = currency != Currency::Try;
    let remaining_detail = (foreign && status != LoanStatus::Draft).then(|| {
        format!(
            "kullandırım günü kuruyla {}",
            money(loan.remaining_principal_try, Currency::Try)
        )
    });
    let paid_detail = Some(format!(
        "faiz {} · masraf {}",
        money(loan.paid_interest, currency),
        money(loan.paid_charges, currency)
    ));

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <div class="min-w-0">
                <A href="/krediler" attr:class=format!("text-sm {LINK}")>"← Krediler"</A>
                <h1 class="break-words text-xl font-semibold">{input.name.clone()}{status_badge(status)}</h1>
            </div>
            <div class="flex flex-wrap items-center justify-end gap-2">
                <button type="button" class=SMALL_BUTTON on:click=move |_| open.set(Some(Open::Card))>
                    "Kartı düzenle"
                </button>
                <Show when=move || plan_editable>
                    <button type="button" class=SMALL_BUTTON on:click=move |_| open.set(Some(Open::Plan))>
                        "Ödeme planı"
                    </button>
                </Show>
                <Show when=move || status == LoanStatus::Draft>
                    <button type="button" class=PRIMARY_BUTTON on:click=move |_| open.set(Some(Open::Disburse))>
                        "Kullandır"
                    </button>
                </Show>
                <Show when=move || status == LoanStatus::Active>
                    <button type="button" class=SMALL_BUTTON on:click=move |_| open.set(Some(Open::Payoff))>
                        "Erken kapat"
                    </button>
                </Show>
                <Show when=move || stored.with_value(|l| l.deletable)>
                    <ConfirmButton
                        label="Sil"
                        question="Kredinin kartı ve ödeme planı silinecek. Kredi kullandırılmadığı için hesaplara etkisi yok; silinen kredi geri getirilemez."
                        confirm="Krediyi sil"
                        class=SMALL_BUTTON
                        danger=true
                        on_confirm=remove
                    />
                </Show>
            </div>
        </div>
        <div class="mt-2 empty:hidden">
            <ErrorAlert message=problem />
        </div>
        // Kart, plan, kullandırım ve erken kapama düğmelerin altında açılır.
        {move || match header_panel.get() {
            Some(Open::Card) => view! {
                <Panel title="Kredinin kartı".to_owned() on_close=close>
                    <CardForm initial=Some(stored.get_value()) on_saved=changed on_cancel=close />
                </Panel>
            }
            .into_any(),
            Some(Open::Plan) => {
                view! { <PlanEditor loan=stored.get_value() on_saved=changed on_close=close /> }.into_any()
            }
            Some(Open::Disburse) => {
                view! { <DisbursePanel loan=stored.get_value() on_done=changed on_close=close /> }.into_any()
            }
            Some(Open::Payoff) => view! {
                <PaymentForm loan=stored.get_value() target=PayTarget::Payoff on_saved=paid on_close=close />
            }
            .into_any(),
            _ => ().into_any(),
        }}

        <section class="mt-4 grid gap-2 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-3">
            {info("Banka", input.lender_name.clone())}
            {info("Kredi no", input.reference.clone().unwrap_or_else(|| "—".to_owned()))}
            {info("Cari", loan.party_name.clone().unwrap_or_else(|| "—".to_owned()))}
            {info("Kredi tutarı", money(input.principal, currency))}
            {info("Yıllık faiz", input.interest_rate.map_or_else(|| "—".to_owned(), |r| format!("%{}", format::percent(r))))}
            {info("Kullandırım", format!("{} · {}", format::date(input.disbursed_on), loan.money_account_name))}
            {(!input.disbursement_fee.is_zero()).then(|| info("Kullandırım masrafı", money(input.disbursement_fee, currency)))}
            {loan.disbursement.clone().filter(|_| foreign).map(|d| {
                info("Kullandırım kuru", format!("{} · {}", format::decimal(d.rate_try, 4), money(d.principal_try, Currency::Try)))
            })}
            {input.notes.clone().map(|n| view! { <div class="text-slate-600 sm:col-span-2 lg:col-span-3">{n}</div> })}
        </section>

        <Show when=move || status != LoanStatus::Draft>
            <div class="mt-4 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                {tile("Kalan anapara", money(stored.with_value(|l| l.remaining_principal), currency), remaining_detail.clone())}
                {tile("Ödenen anapara", money(stored.with_value(|l| l.paid_principal), currency), paid_detail.clone())}
                {stored.with_value(|l| {
                    (l.overdue_count > 0).then(|| {
                        tile("Gecikmiş", format!("{} taksit", l.overdue_count), Some(money(l.overdue_amount, currency)))
                    })
                })}
                {foreign.then(|| {
                    let (value, direction) = fx_text(stored.with_value(|l| l.fx_difference_try));
                    tile("Kur farkı", value, Some(direction.to_owned()))
                })}
            </div>
            {foreign.then(|| view! {
                <AccountantNote text="Dövizli kredinin anaparası defterde kullandırım günü kuruyla durur (300 Banka Kredileri); \"kullandırım günü kuruyla\" yazan TL tutarı kalan anaparanın defter değeridir. Taksit ödenirken ödeme günü kuruyla oluşan fark kârsa 646 Kambiyo Kârları'na, zararsa 780 Finansman Giderleri'ne yazılır." />
            })}
        </Show>

        <h2 class="mt-6 text-lg font-semibold">"Ödeme planı"</h2>
        <PlanList loan=stored open on_paid=paid />

        <h2 class="mt-6 text-lg font-semibold">"Kredi ekstresi"</h2>
        <MovementList loan=stored can_cancel open on_cancelled=cancelled />

        <div class="mt-6 grid gap-4 lg:grid-cols-2">
            <Attachments entity_type="loan" entity_id=id />
            <CardHistory entity_type="loan" entity_id=id />
        </div>
    }
}

/// Ödeme planı: çok geniş ekranda tablo gibi hizalı sütunlar, daha dar ekranda iki satırlı
/// kartlar. "Öde" ödeme bölümünü taksitin altında açar.
#[component]
fn PlanList(
    loan: StoredValue<Loan>,
    open: RwSignal<Option<Open>>,
    on_paid: Callback<LoanPayment>,
) -> impl IntoView {
    let (currency, active, loan_principal, installments) = loan.with_value(|l| {
        (
            l.input.currency,
            l.status == LoanStatus::Active,
            l.input.principal,
            l.installments.clone(),
        )
    });
    if installments.is_empty() {
        return view! {
            <EmptyState
                text="Henüz ödeme planı yok."
                hint="\"Ödeme planı\" ile bankanın planını girin ya da eşit taksitle üretin; kredi plan girildikten sonra kullandırılır."
            />
        }
        .into_any();
    }
    let planned: Decimal = installments.iter().map(|i| i.input.principal).sum();
    let mismatch = (planned != loan_principal).then(|| {
        format!(
            "Planın anapara toplamı ({}) kredi tutarına ({}) eşit değil; planı düzeltin.",
            money(planned, currency),
            money(loan_principal, currency)
        )
    });
    let (principal, interest, charges, total) = installments.iter().fold(
        (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO),
        |(p, i, c, t), row| {
            (
                p + row.input.principal,
                i + row.input.interest,
                c + row.input.charges,
                t + row.total,
            )
        },
    );
    let row_class = format!("{PLAN_ROW} {PLAN_COLUMNS}");
    // Tutar: dar ekranda etiketiyle ("anapara 9.511,55"), çok geniş ekranda sütununda.
    let part = |label: &'static str, value: Decimal, class: &'static str| {
        view! {
            <span class=format!("{PLAN_AMOUNT} {class}")>
                <span class="xl:hidden">{label}</span>
                {format::decimal(value, 2)}
            </span>
        }
    };
    let rows = installments
        .into_iter()
        .map(|row| {
            let installment_id = row.input.id;
            let payable = active
                && matches!(row.state, InstallmentState::Open | InstallmentState::Overdue);
            let overdue = row.state == InstallmentState::Overdue;
            let detail = row.paid_on.map(|d| {
                let amount = row
                    .paid_amount
                    .map(|a| format!(" · {}", money(a, currency)))
                    .unwrap_or_default();
                format!("{}{amount}", format::date(d))
            });
            let target = row.clone();
            view! {
                <li class=("bg-amber-50", overdue)>
                    <div class=row_class.clone()>
                        <div class="order-1 flex items-baseline gap-2 xl:contents">
                            <span class="tabular-nums text-slate-500">{format!("{}.", row.seq)}</span>
                            <span class="whitespace-nowrap font-medium xl:font-normal">
                                {format::date(row.input.due_date)}
                            </span>
                        </div>
                        <div class="order-3 col-span-2 flex flex-wrap gap-x-3 text-xs text-slate-500 xl:contents">
                            {part("anapara ", row.input.principal, "")}
                            {part("faiz ", row.input.interest, "")}
                            {part("masraf ", row.input.charges, "")}
                        </div>
                        <span class="order-2 whitespace-nowrap text-right font-semibold tabular-nums xl:order-none">
                            {money(row.total, currency)}
                        </span>
                        <div class="order-4 col-span-2 flex flex-wrap items-center gap-x-2 gap-y-1 xl:order-none xl:col-span-1">
                            <span class="-ml-2">{state_badge(row.state)}</span>
                            {detail.map(|d| view! { <span class="text-xs text-slate-500">{d}</span> })}
                            {payable
                                .then(|| {
                                    view! {
                                        <button
                                            type="button"
                                            class=format!("{SMALL_BUTTON} ml-auto")
                                            on:click=move |_| open.set(Some(Open::Pay(installment_id)))
                                        >
                                            "Öde"
                                        </button>
                                    }
                                })}
                        </div>
                    </div>
                    // Ödeme bölümü taksitin altında açılır.
                    <Show when=move || open.get() == Some(Open::Pay(installment_id))>
                        <div class="bg-white px-3 sm:px-4">
                            <PaymentForm
                                loan=loan.get_value()
                                target=PayTarget::Installment(target.clone())
                                on_saved=on_paid
                                on_close=Callback::new(move |()| open.set(None))
                            />
                        </div>
                    </Show>
                </li>
            }
        })
        .collect_view();
    view! {
        {mismatch.map(|m| view! { <p class="mt-2 rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">{m}</p> })}
        <ul
            class="mt-2 divide-y divide-slate-100 overflow-hidden rounded-xl bg-white text-sm shadow-sm"
            aria-label="Ödeme planı"
        >
            <li
                aria-hidden="true"
                class=format!(
                    "hidden gap-x-4 px-4 py-2 text-xs font-semibold uppercase tracking-wide text-slate-500 xl:grid {PLAN_COLUMNS}",
                )
            >
                <span>"#"</span>
                <span>"Vade"</span>
                <span class="text-right">"Anapara"</span>
                <span class="text-right">"Faiz"</span>
                <span class="text-right">"Masraf"</span>
                <span class="text-right">"Toplam"</span>
                <span>"Durum"</span>
            </li>
            {rows}
            <li class="bg-slate-50 font-semibold">
                <div class=row_class.clone()>
                    <span class="order-1 xl:order-none xl:col-span-2">"Toplam"</span>
                    <div class="order-3 col-span-2 flex flex-wrap gap-x-3 text-xs font-normal text-slate-500 xl:contents">
                        {part("anapara ", principal, "xl:font-semibold")}
                        {part("faiz ", interest, "xl:font-semibold")}
                        {part("masraf ", charges, "xl:font-semibold")}
                    </div>
                    <span class="order-2 whitespace-nowrap text-right tabular-nums xl:order-none">
                        {money(total, currency)}
                    </span>
                    <span class="hidden xl:block"></span>
                </div>
            </li>
        </ul>
    }
    .into_any()
}

/// Kredi ekstresi: kullandırım ve ödemeler, her satırda kalan anapara. "İptal et" nedeni
/// satırın altında sorar.
#[component]
fn MovementList(
    loan: StoredValue<Loan>,
    can_cancel: Signal<bool>,
    open: RwSignal<Option<Open>>,
    on_cancelled: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let (id, currency, movements, has_payments) = loan.with_value(|l| {
        (
            l.id,
            l.input.currency,
            l.movements.clone(),
            l.payments
                .iter()
                .any(|p| p.status == DocumentStatus::Posted),
        )
    });
    let foreign = currency != Currency::Try;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = Callback::new(move |reason: String| {
        let payment = match open.get_untracked() {
            Some(Open::CancelDisbursement) => None,
            Some(Open::CancelPayment(payment)) => Some(payment),
            _ => return,
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let result = match payment {
                None => cancel_disbursement(id, reason).await.map(|_| ()),
                Some(payment) => cancel_payment(payment, reason).await.map(|_| ()),
            };
            busy.set(false);
            match result {
                Ok(()) => {
                    toasts.show("İptal edildi; kayıt ters kayıtla geri alındı.");
                    on_cancelled.run(());
                }
                Err(e) => error.set(Some(error_text(&e))),
            }
        });
    });
    if movements.is_empty() {
        return view! {
            <EmptyState
                text="Henüz kullandırım ve ödeme yok."
                hint="Ödeme planını girdikten sonra \"Kullandır\" ile kullandırımı kaydedin."
            />
        }
        .into_any();
    }
    let rows = movements
        .into_iter()
        .map(|m: LoanMovement| {
            let posted = m.status == DocumentStatus::Posted;
            let disbursement = m.principal_in > Decimal::ZERO;
            let target = if disbursement {
                Open::CancelDisbursement
            } else {
                Open::CancelPayment(m.document_id)
            };
            // Ödemesi olan kredinin kullandırımı iptal edilmez; önce ödemeler.
            let cancellable = posted && !(disbursement && has_payments);
            let mut parts = vec![if disbursement {
                format!("anapara +{}", format::decimal(m.principal_in, 2))
            } else {
                format!("anapara −{}", format::decimal(m.principal_out, 2))
            }];
            let costs = m.interest + m.charges;
            if !costs.is_zero() {
                parts.push(format!("faiz ve masraf {}", format::decimal(costs, 2)));
            }
            parts.push(if disbursement {
                format!("hesaba giren {}", money(m.money, currency))
            } else {
                format!("hesaptan çıkan {}", money(m.money, currency))
            });
            if foreign && !m.fx_difference_try.is_zero() {
                let (value, direction) = fx_text(m.fx_difference_try);
                parts.push(format!("{direction} {value}"));
            }
            let (title, explanation, action) = if disbursement {
                (
                    "Kullandırım iptal edilsin mi?",
                    "İptal geri alınamaz: kullandırımın kaydı ters kayıtla geri alınır, hesaba giren para düşülür; kredi yeniden \"kullandırılmadı\" olur ve kartı değiştirilebilir. Kredi sonra yeniden kullandırılabilir.",
                    "Kullandırımı iptal et",
                )
            } else {
                (
                    "Kredi ödemesi iptal edilsin mi?",
                    "İptal geri alınamaz: ödemenin kaydı ters kayıtla geri alınır, para hesaba döner ve taksit yeniden ödenmemiş görünür. Ödeme sonra yeniden girilebilir.",
                    "Ödemeyi iptal et",
                )
            };
            view! {
                <li class="px-4 py-2.5">
                    <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                        <div class="min-w-0 flex-1 basis-40 break-words" class=("opacity-60", !posted)>
                            <span class="font-medium" class=("line-through", !posted)>{m.description.clone()}</span>
                            {(!posted).then(|| view! { <Badge text="iptal" /> })}
                            <p class="text-xs text-slate-500">
                                {format!("{} · {}", format::date(m.date), m.money_account_name)}
                            </p>
                            <p class="mt-0.5 flex flex-wrap gap-x-3 text-xs tabular-nums text-slate-600">
                                {parts.into_iter().map(|part| view! { <span class="whitespace-nowrap">{part}</span> }).collect_view()}
                            </p>
                            {m
                                .cancel_reason
                                .clone()
                                .map(|r| {
                                    view! { <p class="text-xs text-red-800">{format!("İptal nedeni: {r}")}</p> }
                                })}
                        </div>
                        <div class="ml-auto flex flex-col items-end gap-1 text-right">
                            <span class="text-xs text-slate-500">"Kalan anapara"</span>
                            <span class="whitespace-nowrap font-semibold tabular-nums" class=("opacity-60", !posted)>
                                {money(m.balance, currency)}
                            </span>
                            <Show when=move || cancellable && can_cancel.get()>
                                <button
                                    type="button"
                                    class="text-sm font-medium text-red-700 hover:underline"
                                    on:click=move |_| {
                                        error.set(None);
                                        open.set(Some(target));
                                    }
                                >
                                    "İptal et"
                                </button>
                            </Show>
                        </div>
                    </div>
                    // İptal bölümü satırın altında açılır.
                    <Show when=move || open.get() == Some(target)>
                        <ReasonPanel
                            title
                            explanation
                            action
                            busy
                            error
                            on_confirm=confirm
                            on_close=Callback::new(move |()| open.set(None))
                        />
                    </Show>
                </li>
            }
        })
        .collect_view();
    view! {
        <ul
            class="mt-2 divide-y divide-slate-100 rounded-xl bg-white text-sm shadow-sm"
            aria-label="Kredi ekstresi"
        >
            {rows}
        </ul>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Kredi kartı formu
// ---------------------------------------------------------------------------

#[component]
fn CardForm(
    initial: Option<Loan>,
    on_saved: Callback<Loan>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = initial.as_ref().map_or_else(Uuid::now_v7, |l| l.id);
    let locked = initial.as_ref().is_some_and(|l| l.disbursement.is_some());
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let start = initial.as_ref().map(|l| l.input.clone());
    let name = RwSignal::new(start.as_ref().map(|i| i.name.clone()).unwrap_or_default());
    let lender = RwSignal::new(
        start
            .as_ref()
            .map(|i| i.lender_name.clone())
            .unwrap_or_default(),
    );
    let reference = RwSignal::new(
        start
            .as_ref()
            .and_then(|i| i.reference.clone())
            .unwrap_or_default(),
    );
    let party = RwSignal::new(initial.as_ref().and_then(|l| {
        Some(PartyChoice {
            id: l.input.party_id?,
            name: l.party_name.clone()?,
            currency: None,
        })
    }));
    let currency = RwSignal::new(start.as_ref().map_or(Currency::Try, |i| i.currency));
    // Yeni kredide para birimi etkin hesapların para birimiyle başlar: yalnız EUR hesabı olan
    // ofiste form "TRY hesabı yok" uyarısıyla açılmasın. Kullanıcı seçtiyse dokunulmaz.
    let currency_chosen = RwSignal::new(initial.is_some());
    Effect::new(move |_| {
        let list = account_list.get();
        if !currency_chosen.get_untracked()
            && let Some(usual) = usual_currency(&list)
        {
            currency.set(usual);
        }
    });
    let principal = RwSignal::new(
        start
            .as_ref()
            .map(|i| amount_field(i.principal))
            .unwrap_or_default(),
    );
    let fee = RwSignal::new(
        start
            .as_ref()
            .map(|i| amount_field(i.disbursement_fee))
            .unwrap_or_default(),
    );
    let rate = RwSignal::new(
        start
            .as_ref()
            .and_then(|i| i.interest_rate)
            .map(format::percent)
            .unwrap_or_default(),
    );
    let disbursed_on = RwSignal::new(iso(start.as_ref().map_or_else(today, |i| i.disbursed_on)));
    let account = RwSignal::new(start.as_ref().map(|i| i.money_account_id));
    let notes = RwSignal::new(
        start
            .as_ref()
            .and_then(|i| i.notes.clone())
            .unwrap_or_default(),
    );
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let errors = FormErrors::new();

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        // Bütün hatalar bir seferde: her biri kendi alanının altında.
        let mut client = ClientErrors::default();
        let name_text = name.get_untracked().trim().to_owned();
        if name_text.is_empty() {
            client.add("name", "Kredinin adını yazın.");
        }
        let lender_text = lender.get_untracked().trim().to_owned();
        if lender_text.is_empty() {
            client.add("lender_name", "Bankanın adını yazın.");
        }
        let principal_value = client.decimal("principal", &principal.get_untracked());
        if principal_value.is_none() {
            client.add("principal", "Kredi tutarını yazın. Örnek: 120.000,00");
        }
        let fee_value = client
            .decimal("disbursement_fee", &fee.get_untracked())
            .unwrap_or_default();
        let interest_rate = client.decimal("interest_rate", &rate.get_untracked());
        let date = parse_iso(&disbursed_on.get_untracked());
        if date.is_none() {
            client.add("disbursed_on", "Kullandırım tarihini seçin.");
        }
        let money_account_id = account.get_untracked();
        if money_account_id.is_none() {
            client.add("money_account_id", "Kullandırımın yattığı hesabı seçin.");
        }
        let (Some(principal_value), Some(date), Some(money_account_id), true) =
            (principal_value, date, money_account_id, client.is_empty())
        else {
            error.set(Some(fix_summary(client.0.len())));
            errors.set(client.0);
            return;
        };
        let optional = |text: String| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        let input = LoanInput {
            name: name_text,
            reference: optional(reference.get_untracked()),
            lender_name: lender_text,
            party_id: party.get_untracked().map(|p| p.id),
            money_account_id,
            currency: currency.get_untracked(),
            principal: principal_value,
            disbursement_fee: fee_value,
            interest_rate,
            disbursed_on: date,
            notes: optional(notes.get_untracked()),
        };
        busy.set(true);
        error.set(None);
        errors.clear();
        spawn_local(async move {
            match save_loan(id, &input).await {
                Ok(loan) => {
                    busy.set(false);
                    toasts.show("Kredi kaydedildi.");
                    on_saved.run(loan);
                }
                Err(e) => {
                    busy.set(false);
                    // Alan hataları alanların altında; kutuda genel cümle ve sayısı.
                    let fields = e.field_errors().to_vec();
                    if fields.is_empty() {
                        error.set(Some(e.message()));
                    } else {
                        error.set(Some(fix_summary(fields.len())));
                        errors.set(fields);
                    }
                }
            }
        });
    };

    view! {
        <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
            <div class="grid gap-4 sm:grid-cols-2">
                <Field label="Kredinin adı" error=errors.get("name")>
                    <input type="text" class=INPUT bind:value=name aria-invalid=errors.invalid("name")
                        placeholder="Ör. İş Bankası işletme kredisi" />
                </Field>
                <Field label="Banka" error=errors.get("lender_name")>
                    <input type="text" class=INPUT bind:value=lender aria-invalid=errors.invalid("lender_name")
                        placeholder="Ör. İş Bankası" />
                </Field>
                <Field label="Kredi no" error=errors.get("reference")>
                    <input type="text" class=INPUT bind:value=reference />
                </Field>
                <PartyPicker label="Cari (isteğe bağlı)" role=PartyRole::All selected=party error=errors.get("party_id") />
                <div on:change=move |_| currency_chosen.set(true)>
                    <CurrencySelect label="Para birimi" selected=currency disabled=locked />
                </div>
                <Field label="Kredi tutarı" error=errors.get("principal")>
                    <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums")
                        bind:value=principal aria-invalid=errors.invalid("principal") placeholder="0,00" disabled=locked />
                </Field>
                <Field label="Kullandırım tarihi" error=errors.get("disbursed_on")>
                    <input type="date" class=INPUT bind:value=disbursed_on aria-invalid=errors.invalid("disbursed_on") disabled=locked />
                </Field>
                <AccountSelect
                    label="Kullandırımın yattığı hesap"
                    accounts=account_list
                    selected=account
                    filter=Callback::new(move |a: MoneyAccount| a.fields.currency == currency.get())
                    error=errors.get("money_account_id")
                    disabled=locked
                />
                <Field label="Kullandırım masrafı" error=errors.get("disbursement_fee") hint="Bankanın kullandırımda kestiği (tahsis ücreti, dosya masrafı)">
                    <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums")
                        bind:value=fee aria-invalid=errors.invalid("disbursement_fee") placeholder="0,00" disabled=locked />
                </Field>
                <Field label="Yıllık faiz %" error=errors.get("interest_rate") hint="Bilgi için; planı üretirken öneri">
                    <input type="text" inputmode="decimal" class=format!("{INPUT} text-right") bind:value=rate
                        aria-invalid=errors.invalid("interest_rate") />
                </Field>
                <Field label="Not" error=errors.get("notes") class="sm:col-span-2">
                    <input type="text" class=INPUT bind:value=notes />
                </Field>
            </div>
            {locked.then(|| view! {
                <p class="text-sm text-slate-600">
                    "Kredi kullandırıldı: tutar, para birimi, tarih, hesap ve masraf değişmez. Değiştirmek için ekstreden kullandırımı iptal edin."
                </p>
            })}
            <ErrorAlert message=error />
            <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_cancel.run(())>"Vazgeç"</button>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet" }}
                </button>
            </div>
        </form>
    }
}

// ---------------------------------------------------------------------------
// Ödeme planı
// ---------------------------------------------------------------------------

/// Planın düzenlenen satırı. Ödenmiş taksit kilitlidir.
#[derive(Clone, Copy)]
struct PlanRow {
    id: Uuid,
    locked: bool,
    due: RwSignal<String>,
    principal: RwSignal<String>,
    interest: RwSignal<String>,
    charges: RwSignal<String>,
}

impl PlanRow {
    fn new(
        id: Uuid,
        locked: bool,
        due: Date,
        principal: Decimal,
        interest: Decimal,
        charges: Decimal,
    ) -> Self {
        Self {
            id,
            locked,
            due: RwSignal::new(iso(due)),
            principal: RwSignal::new(format::decimal(principal, 2)),
            interest: RwSignal::new(format::decimal(interest, 2)),
            charges: RwSignal::new(amount_field(charges)),
        }
    }

    fn value(text: RwSignal<String>) -> Decimal {
        amount(&text.get()).unwrap_or_default()
    }
}

/// Ödeme planını düzenleyen bölüm: başlıktaki düğmelerin altında açılır.
#[component]
fn PlanEditor(loan: Loan, on_saved: Callback<Loan>, on_close: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = loan.id;
    let currency = loan.input.currency;
    let loan_principal = loan.input.principal;
    let rows = RwSignal::new(
        loan.installments
            .iter()
            .map(|i| {
                PlanRow::new(
                    i.input.id,
                    i.state == InstallmentState::Paid,
                    i.input.due_date,
                    i.input.principal,
                    i.input.interest,
                    i.input.charges,
                )
            })
            .collect::<Vec<_>>(),
    );
    // Üretici: ödenmemiş kısım için yeni plan.
    let method = RwSignal::new(PlanMethod::EqualInstallment);
    let frequency = RwSignal::new(PlanFrequency::Monthly);
    let count = RwSignal::new("12".to_owned());
    let first_due = RwSignal::new(iso(dirhem_domain::loan::add_months(
        loan.input.disbursed_on,
        1,
    )
    .unwrap_or(loan.input.disbursed_on)));
    let rate = RwSignal::new(
        loan.input
            .interest_rate
            .map(format::percent)
            .unwrap_or_default(),
    );
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let generate = move |_| {
        // Bütün sorunlar bir seferde.
        let mut problems = Vec::new();
        let count = count
            .get_untracked()
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0);
        if count.is_none() {
            problems.push("Taksit sayısını yazın. Örnek: 12".to_owned());
        }
        let first_due = parse_iso(&first_due.get_untracked());
        if first_due.is_none() {
            problems.push("İlk taksit gününü seçin.".to_owned());
        }
        let annual_rate = match optional_amount(&rate.get_untracked()) {
            Ok(rate) => Some(rate),
            Err(reason) => {
                problems.push(format!("Faiz oranı: {reason}"));
                None
            }
        };
        let (Some(count), Some(first_due), Some(annual_rate), true) =
            (count, first_due, annual_rate, problems.is_empty())
        else {
            error.set(Some(problems.join(" ")));
            return;
        };
        let kept: Vec<PlanRow> = rows
            .get_untracked()
            .into_iter()
            .filter(|r| r.locked)
            .collect();
        let paid: Decimal = kept
            .iter()
            .map(|r| amount(&r.principal.get_untracked()).unwrap_or_default())
            .sum();
        let request = PlanRequest {
            principal: loan_principal - paid,
            annual_rate,
            count,
            first_due,
            frequency: frequency.get_untracked(),
            method: method.get_untracked(),
        };
        match plan(&request) {
            Ok(planned) => {
                error.set(None);
                let mut next = kept;
                next.extend(planned.into_iter().map(|p| {
                    PlanRow::new(
                        Uuid::now_v7(),
                        false,
                        p.due_date,
                        p.principal,
                        p.interest,
                        Decimal::ZERO,
                    )
                }));
                rows.set(next);
            }
            Err(e) => error.set(Some(format!("Plan üretilemedi: {e}."))),
        }
    };
    let add_row = move |_| {
        let last =
            rows.with_untracked(|list| list.last().and_then(|r| parse_iso(&r.due.get_untracked())));
        let due = last
            .and_then(|d| dirhem_domain::loan::add_months(d, 1))
            .unwrap_or_else(today);
        rows.update(|list| {
            list.push(PlanRow::new(
                Uuid::now_v7(),
                false,
                due,
                Decimal::ZERO,
                Decimal::ZERO,
                Decimal::ZERO,
            ))
        });
    };
    let totals = move || {
        rows.with(|list| {
            list.iter().fold(
                (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO),
                |(p, i, c), r| {
                    (
                        p + PlanRow::value(r.principal),
                        i + PlanRow::value(r.interest),
                        c + PlanRow::value(r.charges),
                    )
                },
            )
        })
    };
    let save = move |_| {
        // Bütün satırların bütün sorunları bir seferde: "3. satır: vadeyi seçin; faiz okunamadı."
        let mut installments = Vec::new();
        let mut problems = Vec::new();
        for (index, row) in rows.get_untracked().iter().enumerate() {
            let n = index + 1;
            let mut row_problems = Vec::new();
            let due_date = parse_iso(&row.due.get_untracked());
            if due_date.is_none() {
                row_problems.push("vadeyi seçin".to_owned());
            }
            let mut read = |text: RwSignal<String>, label: &str| -> Decimal {
                match optional_amount(&text.get_untracked()) {
                    Ok(value) => value,
                    Err(reason) => {
                        row_problems.push(format!("{label} okunamadı ({reason})"));
                        Decimal::ZERO
                    }
                }
            };
            let principal = read(row.principal, "anapara");
            let interest = read(row.interest, "faiz");
            let charges = read(row.charges, "masraf");
            match due_date {
                Some(due_date) if row_problems.is_empty() => {
                    installments.push(LoanInstallmentInput {
                        id: row.id,
                        due_date,
                        principal,
                        interest,
                        charges,
                    });
                }
                _ => problems.push(format!("{n}. satır: {}.", row_problems.join("; "))),
            }
        }
        if !problems.is_empty() {
            error.set(Some(problems.join(" ")));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match save_plan(id, &LoanPlanInput { installments }).await {
                Ok(saved) => {
                    busy.set(false);
                    toasts.show("Ödeme planı kaydedildi.");
                    on_close.run(());
                    on_saved.run(saved);
                }
                Err(e) => {
                    busy.set(false);
                    error.set(Some(error_text(&e)));
                }
            }
        });
    };

    let cell = format!("{INPUT} text-right tabular-nums");
    // Satırın sonu: ödenmiş taksitte "ödendi", ötekilerde "Sil".
    let remove = move |index: usize, row_id: Uuid, locked: bool| {
        if locked {
            view! { <span class="text-xs text-slate-500">"ödendi"</span> }.into_any()
        } else {
            view! {
                <button type="button" class="text-sm text-red-700 hover:underline"
                    aria-label=format!("{}. taksiti sil", index + 1)
                    on:click=move |_| rows.update(|list| list.retain(|r| r.id != row_id))>
                    "Sil"
                </button>
            }
            .into_any()
        }
    };
    view! {
        <Panel title="Ödeme planını düzenle".to_owned() on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p class="text-slate-600">
                    "Bankanın planı esastır: tutarları bankanın planındaki gibi düzeltin. Ödenmiş taksitler değişmez."
                </p>
                <fieldset class="grid gap-3 rounded-lg border border-slate-200 p-3 sm:grid-cols-3">
                    <legend class="px-1 text-sm font-medium text-slate-700">"Planı üret"</legend>
                    <Field label="Yöntem" error=no_error()>
                        <select class=INPUT on:change=move |event| {
                            let value = event_target_value(&event);
                            method.set(if value == "equal_principal" { PlanMethod::EqualPrincipal } else { PlanMethod::EqualInstallment });
                        }>
                            {PlanMethod::ALL.into_iter().map(|m| {
                                let value = if m == PlanMethod::EqualPrincipal { "equal_principal" } else { "equal_installment" };
                                view! { <option value=value selected=move || method.get() == m>{m.label()}</option> }
                            }).collect_view()}
                        </select>
                    </Field>
                    <Field label="Taksit sayısı" error=no_error()>
                        <input type="text" inputmode="numeric" class=format!("{INPUT} text-right") bind:value=count />
                    </Field>
                    <Field label="Sıklık" error=no_error()>
                        <select class=INPUT on:change=move |event| {
                            let value = event_target_value(&event);
                            if let Some(f) = PlanFrequency::ALL.into_iter().find(|f| f.label() == value) {
                                frequency.set(f);
                            }
                        }>
                            {PlanFrequency::ALL.into_iter().map(|f| {
                                view! { <option value=f.label() selected=move || frequency.get() == f>{f.label()}</option> }
                            }).collect_view()}
                        </select>
                    </Field>
                    <Field label="İlk taksit günü" error=no_error()>
                        <input type="date" class=INPUT bind:value=first_due />
                    </Field>
                    <Field label="Yıllık faiz %" error=no_error()>
                        <input type="text" inputmode="decimal" class=format!("{INPUT} text-right") bind:value=rate />
                    </Field>
                    <div class="flex items-end">
                        <button type="button" class=SECONDARY_BUTTON on:click=generate>"Planı üret"</button>
                    </div>
                </fieldset>

                // Satırlar sayfayla birlikte kayar. Telefonda her taksit bir blok: sıra ve vade
                // üstte, anapara/faiz/masraf altta yan yana, her kutunun üstünde adı; tablo yana
                // kaymaz. Geniş ekranda düz tablo.
                <div class="rounded-lg border border-slate-200">
                    <table class="block w-full text-left text-sm sm:table">
                        <thead class=format!("hidden {THEAD} sm:table-header-group")>
                            <tr>
                                <th class="px-2 py-2">"#"</th>
                                <th class="px-2 py-2">"Vade"</th>
                                <th class="px-2 py-2 text-right">"Anapara"</th>
                                <th class="px-2 py-2 text-right">"Faiz"</th>
                                <th class="px-2 py-2 text-right">"Masraf"</th>
                                <th class="px-2 py-2"><span class="sr-only">"İşlem"</span></th>
                            </tr>
                        </thead>
                        <tbody class="block divide-y divide-slate-100 sm:table-row-group sm:divide-y-0">
                            {move || {
                                let cell = cell.clone();
                                rows.get()
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, row)| {
                                        let row_id = row.id;
                                        view! {
                                            <tr class="grid grid-cols-3 items-end gap-2 p-2 sm:table-row sm:p-0">
                                                <td class="col-span-3 flex items-center justify-between text-slate-500 sm:table-cell sm:px-2 sm:py-1">
                                                    <span>
                                                        {index + 1}
                                                        <span class="sm:hidden">". taksit"</span>
                                                    </span>
                                                    // Telefonda "Sil" sıranın yanında; geniş ekranda son sütunda.
                                                    <span class="sm:hidden">{remove(index, row_id, row.locked)}</span>
                                                </td>
                                                <td class="col-span-3 sm:table-cell sm:px-2 sm:py-1">
                                                    <span class=PHONE_LABEL aria-hidden="true">"Vade"</span>
                                                    <input type="date" class=INPUT bind:value=row.due disabled=row.locked
                                                        aria-label=format!("{}. taksit vadesi", index + 1) />
                                                </td>
                                                <td class="sm:table-cell sm:px-2 sm:py-1">
                                                    <span class=PHONE_LABEL aria-hidden="true">"Anapara"</span>
                                                    <input type="text" inputmode="decimal" class=cell.clone() bind:value=row.principal
                                                        disabled=row.locked aria-label=format!("{}. taksit anaparası", index + 1) />
                                                </td>
                                                <td class="sm:table-cell sm:px-2 sm:py-1">
                                                    <span class=PHONE_LABEL aria-hidden="true">"Faiz"</span>
                                                    <input type="text" inputmode="decimal" class=cell.clone() bind:value=row.interest
                                                        disabled=row.locked aria-label=format!("{}. taksit faizi", index + 1) />
                                                </td>
                                                <td class="sm:table-cell sm:px-2 sm:py-1">
                                                    <span class=PHONE_LABEL aria-hidden="true">"Masraf"</span>
                                                    <input type="text" inputmode="decimal" class=cell.clone() bind:value=row.charges
                                                        disabled=row.locked aria-label=format!("{}. taksit masrafı", index + 1) />
                                                </td>
                                                <td class="hidden text-right sm:table-cell sm:px-2 sm:py-1">
                                                    {remove(index, row_id, row.locked)}
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </tbody>
                    </table>
                </div>
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <button type="button" class=SMALL_BUTTON on:click=add_row>"Satır ekle"</button>
                    <div class="text-right tabular-nums">
                        {move || {
                            let (principal, interest, charges) = totals();
                            let difference = loan_principal - principal;
                            view! {
                                <div>{format!("Anapara {} · faiz {} · masraf {}", money(principal, currency), format::decimal(interest, 2), format::decimal(charges, 2))}</div>
                                {(!difference.is_zero()).then(|| view! {
                                    <div class="font-medium text-amber-800">
                                        {format!("Kredi tutarından fark: {}", money(difference, currency))}
                                    </div>
                                })}
                            }
                        }}
                    </div>
                </div>
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=save>
                        {move || if busy.get() { "Kaydediliyor…" } else { "Planı kaydet" }}
                    </button>
                </div>
            </div>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Kullandırım ve ödeme
// ---------------------------------------------------------------------------

/// Kullandırım onayı: ne yazılacağını söyleyen bölüm, başlıktaki düğmelerin altında açılır.
#[component]
fn DisbursePanel(loan: Loan, on_done: Callback<Loan>, on_close: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = loan.id;
    let currency = loan.input.currency;
    let received = loan.input.principal - loan.input.disbursement_fee;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = move |_| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match disburse(id).await {
                Ok(saved) => {
                    busy.set(false);
                    toasts.show("Kullandırım kaydedildi.");
                    on_close.run(());
                    on_done.run(saved);
                }
                Err(e) => {
                    busy.set(false);
                    error.set(Some(error_text(&e)));
                }
            }
        });
    };
    view! {
        <Panel title="Kullandırım".to_owned() on_close>
            <div class="space-y-3 px-5 py-4 text-sm">
                <p>
                    {format!(
                        "{} tarihinde {} hesabına {} girer.",
                        format::date(loan.input.disbursed_on),
                        loan.money_account_name,
                        money(received, currency)
                    )}
                </p>
                {(!loan.input.disbursement_fee.is_zero()).then(|| view! {
                    <p>{format!("Bankanın kestiği masraf: {} (gider yazılır).", money(loan.input.disbursement_fee, currency))}</p>
                })}
                <p class="text-slate-600">
                    {format!(
                        "Kredi borcu {} olarak yazılır. Kaydedilince kesinleşir; tutar, tarih ve hesap ancak kullandırım iptal edilerek değişir.",
                        money(loan.input.principal, currency)
                    )}
                </p>
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=confirm>
                        {move || if busy.get() { "Kaydediliyor…" } else { "Kullandırımı kaydet" }}
                    </button>
                </div>
            </div>
        </Panel>
    }
}

/// Taksit ödemesi ya da erken kapama: taksitin ya da başlıktaki düğmelerin altında açılan
/// bölüm.
#[component]
fn PaymentForm(
    loan: Loan,
    target: PayTarget,
    on_saved: Callback<LoanPayment>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let currency = loan.input.currency;
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let (title, principal, plan_interest, plan_charges, default_date, installment_id) =
        match &target {
            PayTarget::Installment(row) => (
                format!("{}. taksitin ödemesi", row.seq),
                row.input.principal,
                row.input.interest,
                row.input.charges,
                row.input.due_date,
                Some(row.input.id),
            ),
            PayTarget::Payoff => (
                "Erken kapama".to_owned(),
                loan.remaining_principal,
                Decimal::ZERO,
                Decimal::ZERO,
                today(),
                None,
            ),
        };
    let payoff = installment_id.is_none();
    let date = RwSignal::new(iso(default_date));
    let account = RwSignal::new(Some(loan.input.money_account_id));
    let interest = RwSignal::new(format::decimal(plan_interest, 2));
    let charges = RwSignal::new(format::decimal(plan_charges, 2));
    let notes = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    let id = Uuid::now_v7();
    let loan_id = loan.id;
    let value = move |text: RwSignal<String>| {
        let text = text.get();
        if text.trim().is_empty() {
            Some(Decimal::ZERO)
        } else {
            amount(&text)
        }
    };
    let total = move || Some(principal + value(interest)? + value(charges)?);

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        // Bütün hatalar bir seferde: her biri kendi alanının altında.
        let mut client = ClientErrors::default();
        let paid_on = parse_iso(&date.get_untracked());
        if paid_on.is_none() {
            client.add("paid_on", "Ödeme tarihini seçin.");
        }
        let money_account_id = account.get_untracked();
        if money_account_id.is_none() {
            client.add("money_account_id", "Ödemenin çıktığı hesabı seçin.");
        }
        let interest = client
            .decimal("interest", &interest.get_untracked())
            .unwrap_or_default();
        let charges = client
            .decimal("charges", &charges.get_untracked())
            .unwrap_or_default();
        let (Some(paid_on), Some(money_account_id), true) =
            (paid_on, money_account_id, client.is_empty())
        else {
            error.set(Some(fix_summary(client.0.len())));
            errors.set(client.0);
            return;
        };
        let input = LoanPaymentInput {
            loan_id,
            kind: if payoff {
                LoanPaymentKind::Payoff
            } else {
                LoanPaymentKind::Installment
            },
            installment_id,
            paid_on,
            money_account_id,
            interest: Some(interest),
            charges: Some(charges),
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        busy.set(true);
        error.set(None);
        errors.clear();
        spawn_local(async move {
            match save_payment(id, &input).await {
                Ok(saved) => {
                    busy.set(false);
                    toasts.show("Ödeme kaydedildi.");
                    on_close.run(());
                    on_saved.run(saved);
                }
                Err(e) => {
                    busy.set(false);
                    errors.set(e.field_errors().to_vec());
                    error.set(Some(error_text(&e)));
                }
            }
        });
    };

    view! {
        <Panel title on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <p class="text-sm text-slate-600">
                    {if payoff {
                        "Kalan anaparanın tamamı tek ödemeyle kapanır. Bankanın hesapladığı faizi ve erken kapama komisyonunu yazın."
                    } else {
                        "Faiz ve masraf plandakinden farklıysa bankanın kestiği tutarı yazın."
                    }}
                </p>
                <div class="grid gap-4 sm:grid-cols-2">
                    <Field label="Ödeme tarihi" error=errors.get("paid_on")>
                        <input type="date" class=INPUT bind:value=date aria-invalid=errors.invalid("paid_on") />
                    </Field>
                    <AccountSelect
                        label="Ödenen hesap"
                        accounts=account_list
                        selected=account
                        filter=Callback::new(move |a: MoneyAccount| a.fields.currency == currency)
                        error=errors.get("money_account_id")
                    />
                    <Field label="Anapara" error=no_error()>
                        <input type="text" class=format!("{INPUT} text-right tabular-nums") disabled
                            prop:value=format::decimal(principal, 2) />
                    </Field>
                    <Field label=if payoff { "Faiz (birikmiş)" } else { "Faiz" } error=errors.get("interest")>
                        <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums") bind:value=interest
                            aria-invalid=errors.invalid("interest") />
                    </Field>
                    <Field label=if payoff { "Masraf / komisyon" } else { "BSİV / masraf" } error=errors.get("charges")>
                        <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums") bind:value=charges
                            aria-invalid=errors.invalid("charges") />
                    </Field>
                    <Field label="Not" error=no_error()>
                        <input type="text" class=INPUT bind:value=notes />
                    </Field>
                </div>
                <p class="text-right text-sm font-semibold">
                    {move || total().map(|t| format!("Ödenecek: {}", money(t, currency)))}
                </p>
                {(currency != Currency::Try).then(|| view! {
                    <p class="text-xs text-slate-500">
                        "Anapara kullandırım günü kuruyla kapanır; ödeme günü kuru farklıysa aradaki fark kur farkı kârı ya da zararı olarak ayrıca yazılır."
                    </p>
                    <AccountantNote text="Kur farkı kârı 646 Kambiyo Kârları'na, zararı 780 Finansman Giderleri'ne yazılır." />
                })}
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        {move || if busy.get() { "Kaydediliyor…" } else { "Ödemeyi kaydet" }}
                    </button>
                </div>
            </form>
        </Panel>
    }
}
