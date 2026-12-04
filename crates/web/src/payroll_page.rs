//! Personel (PLAN.md 6.6; Faz 2 3.9): kartlar, ayın maaşlarının yazılması (muhasebede maaş
//! tahakkuku), maaş ödemesi, ekstre. `/personel` kart listesi, yazılan maaşlar ve maaş
//! ödemeleri; `/personel/yeni` yeni kart; `/personel/{id}` personelin sayfası (ödenecek tutar,
//! ekstre, kart bilgileri, geçmiş). Ekranda "tahakkuk" yazmaz: "Ayın maaşlarını yaz",
//! "Yazılan maaşlar" denir. Pencere yok: "Ayın maaşlarını yaz" ve "Maaş öde" başlıktaki
//! düğmelerin, "Öde" personelin kartının, iptal ise iptal edilen satırın altında açılır.
//! Yalnızca `payroll.manage` yetkisi olanlar görür.

use dirhem_api_types::{
    DocumentStatus, Employee, EmployeeInput, Expense, MoneyAccount, MoneyAccountKind,
    PayrollAccrual, PayrollAccrualInput, Permission, SalaryPayment, SalaryPaymentInput,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use time::Date;
use uuid::Uuid;

use crate::api;
use crate::api_money;
use crate::history::CardHistory;
use crate::money_ui::{
    AccountSelect, ReasonPanel, SMALL_BUTTON, amount_text, iso, money, month_start, no_error,
    parse_iso, today,
};
use crate::ui::{
    AccountantNote, ActionIcon, Badge, CARD_LINK, CARD_LIST, Checkbox, ClientErrors, EmptyState,
    ErrorAlert, Field, FormActions, FormErrors, Guard, INPUT, IconLink, LEAD, LIST_CARD, LoadError,
    NOTE_BOX, PRIMARY_BUTTON, PageAction, PageActions, Panel, SECONDARY_BUTTON, TABLE_BOX, TD, TH,
    THEAD, TextField, Toasts, can, show_save_error, status_badge,
};

/// Listenin adresi; personelin sayfasından dönüş buraya.
const LIST: &str = "/personel";

/// Yazılan maaş ve ödeme listelerinde gösterilen en çok satır (en yeniler).
const RECENT: usize = 40;

/// Tahakkuk ve ödeme listesinin satırı; iptal bölümü satırın içinde, altında açılır.
const ROW: &str = "rounded-xl bg-white px-4 py-3 shadow-sm";

/// Satırdaki "İptal et" düğmesi.
const CANCEL_LINK: &str = "text-sm font-medium text-red-700 hover:underline";

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// Açıklama satırındaki ve liste satırındaki bağlantı.
const TEXT_LINK: &str = "font-medium text-sky-800 hover:underline";

/// Prim düğmesinin adı: "Sosyal sigorta primleri" kategorisi için "Sosyal sigorta primi gir".
/// Adı "primleri" ile bitmeyen kategoride ad olduğu gibi kalır.
fn premium_button(category: &str) -> String {
    match category.strip_suffix(" primleri") {
        Some(stem) => format!("{stem} primi gir"),
        None => format!("{category} gir"),
    }
}

fn month_label(period: Date) -> String {
    format!(
        "{} {}",
        MONTHS[usize::from(u8::from(period.month())) - 1],
        period.year()
    )
}

/// Hata ve bütün alan hataları tek metinde.
fn error_text(error: &api::ApiError) -> String {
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

/// Sayfada açık bölüm: aynı anda yalnızca biri.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// Aylık tahakkuk (başlığın altında).
    Accrual,
    /// Maaş ödemesi, personel seçilerek (başlığın altında).
    Pay,
    /// Bu personele maaş ödemesi (kartının altında).
    PayFor(Uuid),
    /// Tahakkuk iptali (satırının altında).
    CancelAccrual(Uuid),
    /// Maaş ödemesi iptali (satırının altında).
    CancelPayment(Uuid),
}

#[component]
pub fn PayrollPage() -> impl IntoView {
    view! {
        <Guard permission=Permission::PayrollManage>
            <PayrollBody />
        </Guard>
    }
}

#[component]
fn PayrollBody() -> impl IntoView {
    let employees = LocalResource::new(api_money::employees);
    let accruals = LocalResource::new(api_money::accruals);
    let payments = LocalResource::new(api_money::salary_payments);
    // Primler masraf fişidir (Giderler). Kullanıcı onları bu sayfada arar: her prim kategorisinin
    // (personel maliyetine sayılan gider kategorisi) düğmesi ve girilen primlerin listesi burada.
    let categories = LocalResource::new(api_money::expense_categories);
    let premium_categories = Signal::derive(move || {
        categories
            .get()
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.input.is_active && c.input.personnel_cost)
            .collect::<Vec<_>>()
    });
    let premiums = LocalResource::new(|| {
        api_money::expenses(api_money::ExpenseFilter {
            premiums: true,
            ..Default::default()
        })
    });
    let open = RwSignal::new(None::<Open>);
    // Sağ üstteki işlemler ("İşlemler" menüsü): maaş, her prim kategorisinin fişi, yeni kart.
    let accrue = Callback::new(move |()| open.set(Some(Open::Accrual)));
    let pay = Callback::new(move |()| open.set(Some(Open::Pay)));
    let actions =
        Signal::derive(move || {
            let mut list = vec![
                PageAction::run("Ayın maaşlarını yaz", accrue),
                PageAction::run("Maaş öde", pay),
            ];
            list.extend(premium_categories.get().into_iter().map(|c| {
                PageAction::link(premium_button(&c.input.name), premium_href(c.id, None))
            }));
            list.push(PageAction::link("Yeni personel", "/personel/yeni"));
            list
        });
    let refresh = Callback::new(move |()| {
        open.set(None);
        employees.refetch();
        accruals.refetch();
        payments.refetch();
    });
    let close = Callback::new(move |()| open.set(None));
    let all = Signal::derive(move || employees.get().and_then(Result::ok).unwrap_or_default());
    let active_list = Signal::derive(move || {
        all.get()
            .into_iter()
            .filter(|e| e.input.is_active)
            .collect::<Vec<_>>()
    });
    // Maaş ödenebilecekler: çalışanlar ve ayrılmış olup alacağı kalanlar.
    let payable = Signal::derive(move || {
        all.get()
            .into_iter()
            .filter(|e| e.input.is_active || e.balance_try > Decimal::ZERO)
            .collect::<Vec<_>>()
    });
    // Başlığın altındaki bölüm; karttaki ya da satırdaki açılıp kapanma bunu yeniden kurmaz.
    let header_panel = Memo::new(move |_| {
        open.get()
            .filter(|open| matches!(open, Open::Accrual | Open::Pay))
    });

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Personel"</h1>
            <PageActions actions />
        </div>
        <p class=LEAD>
            "Her ay \"Ayın maaşlarını yaz\" ile o ayın maaşı personele borç yazılır; kasadan para çıkmaz. \
             Ödeme \"Maaş öde\" ile TL kasa ya da bankadan yapılır; ödenmemiş maaş personelin kartında \"Ödenecek\" olarak görünür."
        </p>
        <p class=LEAD>
            "Sigorta ve ihtiyat sandığı primleri \"İşlemler\" menüsündeki prim satırlarıyla masraf fişi olarak girilir. \
             Girilen primler aşağıdaki \"Girilen primler\" listesinde, maaşlarla toplamı "
            <A href="/raporlar/personnel-cost" attr:class=TEXT_LINK>"Personel maliyeti"</A>
            " raporundadır."
        </p>
        <AccountantNote text="Tahakkuk 770 Genel Yönetim Giderleri'ne borç, 335 Personele Borçlar'a alacak yazılır; maaş ödemesi 335'i kasa ya da banka hesabı karşılığında kapatır. Hesaplar kayıt kurallarından gelir (maaş gideri, personele borçlar)." />
        // Tahakkuk ve ödeme bölümü başlığın altında açılır.
        {move || match header_panel.get() {
            Some(Open::Accrual) => {
                view! { <AccrualForm employees=active_list on_done=refresh on_close=close /> }.into_any()
            }
            Some(Open::Pay) => {
                view! { <PayForm employees=payable on_done=refresh on_close=close /> }.into_any()
            }
            _ => ().into_any(),
        }}

        {move || {
            let list = match employees.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz personel kartı yok."
                        hint="\"Yeni personel\" ile ilk kartı açın; maaşı her ay \"Ayın maaşlarını yaz\" ile yazın."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Personel">
                    {list
                        .into_iter()
                        .map(|employee| view! { <EmployeeCard employee open on_done=refresh /> })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}

        <div class="mt-6 grid gap-6 lg:grid-cols-2">
            <AccrualList accruals open on_changed=refresh />
            <SalaryPaymentList payments open on_changed=refresh />
            <PremiumList premiums />
        </div>
    }
}

/// Prim kategorisinin düğmesi: masraf fişi o kategori (ve verildiyse personel) seçili açılır.
fn premium_href(category: Uuid, employee: Option<Uuid>) -> String {
    match employee {
        Some(employee) => format!("/giderler/yeni?prim={category}&personel={employee}"),
        None => format!("/giderler/yeni?prim={category}"),
    }
}

/// Girilen primler: prim fişleri (masraf fişi), en yeni üstte. Fiş Giderler'dedir; satırdaki ad
/// fişin sayfasını açar (düzeltme ve iptal orada). `own`: personelin sayfasındaki liste, yalnız o
/// personelin primleri.
#[component]
fn PremiumList(
    premiums: LocalResource<Result<Vec<Expense>, api::ApiError>>,
    #[prop(optional)] own: bool,
) -> impl IntoView {
    let title = if own { "Primler" } else { "Girilen primler" };
    view! {
        <section aria-label=title>
            <div class="flex flex-wrap items-baseline justify-between gap-x-4">
                <h2 class="font-semibold">{title}</h2>
                {(!own)
                    .then(|| {
                        view! {
                            <A href="/giderler?prim=1" attr:class=format!("text-sm {TEXT_LINK}")>
                                "Tümü Giderler'de"
                            </A>
                        }
                    })}
            </div>
            {move || {
                let list = match premiums.get() {
                    None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                    Some(Ok(list)) => list,
                };
                if list.is_empty() {
                    return view! {
                        <EmptyState
                            text=if own { "Bu personel için prim girilmedi." } else { "Henüz prim girilmedi." }
                            hint="Sigorta ya da ihtiyat sandığı primini \"İşlemler\" menüsünden girin."
                        />
                    }
                        .into_any();
                }
                let more = list.len() > RECENT;
                view! {
                    <ul class=CARD_LIST>
                        {list
                            .into_iter()
                            .take(RECENT)
                            .map(|e| {
                                let posted = e.status == DocumentStatus::Posted;
                                view! {
                                    <li class=ROW>
                                        <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                                            <div class="min-w-0 flex-1 basis-40 break-words" class=("opacity-60", !posted)>
                                                <A href=format!("/giderler/{}", e.id) attr:class=TEXT_LINK>
                                                    {e.category_name.clone()}
                                                </A>
                                                {status_badge(e.status)}
                                                <p class="text-sm text-slate-700">{e.input.description.clone()}</p>
                                                <p class="text-xs text-slate-500">
                                                    {format::date(e.input.expense_date)}
                                                    {e
                                                        .employee_name
                                                        .clone()
                                                        .filter(|_| !own)
                                                        .map(|name| format!(" · {name}"))}
                                                    {e.before_opening.then_some(" · geçiş öncesi (eski programdan)")}
                                                </p>
                                            </div>
                                            <span
                                                class="ml-auto whitespace-nowrap font-semibold tabular-nums"
                                                class=("line-through", !posted)
                                            >
                                                {money(e.gross_amount, e.input.currency)}
                                            </span>
                                        </div>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                    {more
                        .then(|| {
                            view! {
                                <p class="mt-2 text-xs text-slate-500">
                                    {format!("Son {RECENT} prim fişi gösteriliyor; hepsi \"Tümü Giderler'de\" bağlantısında.")}
                                </p>
                            }
                        })}
                }
                    .into_any()
            }}
        </section>
    }
}

/// Listedeki personel: solda ad, görev, net maaş ve ödenecek tutar; sağda "Ekstre" ve (alacağı
/// varsa) "Öde". Ödeme bölümü kartın altında açılır.
#[component]
fn EmployeeCard(
    employee: Employee,
    open: RwSignal<Option<Open>>,
    on_done: Callback<()>,
) -> impl IntoView {
    let id = employee.id;
    let active = employee.input.is_active;
    let balance = employee.balance_try;
    let href = format!("/personel/{id}");
    let details = [
        employee.input.job_title.clone(),
        Some(format!(
            "net maaş {}",
            money(employee.input.net_salary, Currency::Try)
        )),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let fixed = employee.clone();
    view! {
        <li>
            <div class=LIST_CARD>
                <div class="min-w-0 flex-1 basis-56 break-words" class=("opacity-60", !active)>
                    <A href=href.clone() attr:class=CARD_LINK>{employee.input.name.clone()}</A>
                    {(!active).then(|| view! { <Badge text="ayrıldı" /> })}
                    <p class="mt-0.5 text-xs text-slate-500">{details}</p>
                    <p class="mt-0.5 text-sm text-slate-600">
                        "Ödenecek: "
                        <span
                            class="whitespace-nowrap font-semibold tabular-nums"
                            class=("text-amber-800", balance > Decimal::ZERO)
                        >
                            {money(balance, Currency::Try)}
                        </span>
                    </p>
                </div>
                // Düğmeler adın kapladığı bağlantının üstünde.
                <div class="relative z-10 ml-auto flex flex-wrap items-center justify-end gap-2">
                    <IconLink icon=ActionIcon::Statement label="Ekstre" href=href />
                    // Alacağı olmayana ödeme yapılamaz (maaş avansı yok): düğme çıkmaz.
                    {(balance > Decimal::ZERO)
                        .then(|| {
                            view! {
                                <button
                                    type="button"
                                    class=SMALL_BUTTON
                                    on:click=move |_| open.set(Some(Open::PayFor(id)))
                                >
                                    "Öde"
                                </button>
                            }
                        })}
                </div>
            </div>
            <Show when=move || open.get() == Some(Open::PayFor(id))>
                <PayForm
                    fixed=fixed.clone()
                    on_done
                    on_close=Callback::new(move |()| open.set(None))
                />
            </Show>
        </li>
    }
}

#[component]
fn AccrualList(
    accruals: LocalResource<Result<Vec<PayrollAccrual>, api::ApiError>>,
    open: RwSignal<Option<Open>>,
    on_changed: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Sunucu iptal için "Fatura iptali" iznini ister.
    let can_cancel = can(Permission::InvoiceCancel);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = Callback::new(move |reason: String| {
        let Some(Open::CancelAccrual(id)) = open.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::cancel_accrual(id, reason).await {
                Ok(_) => {
                    toasts.show("Yazılan maaş iptal edildi.");
                    on_changed.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    });
    view! {
        <section aria-label="Yazılan maaşlar">
            <h2 class="font-semibold">"Yazılan maaşlar"</h2>
            {move || {
                let list = match accruals.get() {
                    None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                    Some(Ok(list)) => list,
                };
                if list.is_empty() {
                    return view! {
                        <EmptyState
                            text="Henüz maaş yazılmadı."
                            hint="Ayın maaşlarını \"Ayın maaşlarını yaz\" ile yazın."
                        />
                    }
                        .into_any();
                }
                let more = list.len() > RECENT;
                view! {
                    <ul class=CARD_LIST>
                        {list
                            .into_iter()
                            .take(RECENT)
                            .map(|a| {
                                let id = a.id;
                                let posted = a.status == DocumentStatus::Posted;
                                let label = format!("{} · {}", a.employee_name, month_label(a.period));
                                view! {
                                    <li class=ROW>
                                        <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                                            <div class="min-w-0 flex-1 basis-40 break-words" class=("opacity-60", !posted)>
                                                <span class="font-medium">{month_label(a.period)}</span>
                                                {status_badge(a.status)}
                                                <p class="text-sm text-slate-700">{a.employee_name.clone()}</p>
                                                {a
                                                    .before_opening
                                                    .then(|| {
                                                        view! {
                                                            <p class="text-xs text-slate-500">
                                                                "Geçiş öncesi · ödendi (eski programdan)"
                                                            </p>
                                                        }
                                                    })}
                                                {(!a.extras.is_zero())
                                                    .then(|| {
                                                        view! {
                                                            <p class="text-xs text-slate-500">
                                                                {format!(
                                                                    "maaş {} · ek {}",
                                                                    format::decimal(a.net_salary, 2),
                                                                    format::decimal(a.extras, 2),
                                                                )}
                                                            </p>
                                                        }
                                                    })}
                                                {a
                                                    .cancel_reason
                                                    .clone()
                                                    .map(|reason| {
                                                        view! {
                                                            <p class="text-xs text-red-800">
                                                                {format!("İptal nedeni: {reason}")}
                                                            </p>
                                                        }
                                                    })}
                                            </div>
                                            <div class="ml-auto flex flex-col items-end gap-1">
                                                <span
                                                    class="whitespace-nowrap font-semibold tabular-nums"
                                                    class=("line-through", a.status == DocumentStatus::Cancelled)
                                                >
                                                    {money(a.net_salary + a.extras, a.currency)}
                                                </span>
                                                <Show when=move || posted && can_cancel.get()>
                                                    <button
                                                        type="button"
                                                        class=CANCEL_LINK
                                                        on:click=move |_| {
                                                            error.set(None);
                                                            open.set(Some(Open::CancelAccrual(id)));
                                                        }
                                                    >
                                                        "İptal et"
                                                    </button>
                                                </Show>
                                            </div>
                                        </div>
                                        <Show when=move || open.get() == Some(Open::CancelAccrual(id))>
                                            <ReasonPanel
                                                title=format!("{label}: yazılan maaş iptal edilsin mi?")
                                                explanation="İptal geri alınamaz: yazılan maaş iptal olarak kalır, kaydı ters kayıtla geri alınır ve personelin ödenecek tutarı düşer. Aynı ayın maaşı yeniden yazılabilir."
                                                action="Maaşı iptal et"
                                                busy
                                                error
                                                on_confirm=confirm
                                                on_close=Callback::new(move |()| open.set(None))
                                            />
                                        </Show>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                    {more
                        .then(|| {
                            view! {
                                <p class="mt-2 text-xs text-slate-500">
                                    {format!("Son {RECENT} yazılan maaş gösteriliyor; eskileri personelin ekstresinde.")}
                                </p>
                            }
                        })}
                }
                    .into_any()
            }}
        </section>
    }
}

#[component]
fn SalaryPaymentList(
    payments: LocalResource<Result<Vec<SalaryPayment>, api::ApiError>>,
    open: RwSignal<Option<Open>>,
    on_changed: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Sunucu iptal için "Fatura iptali" iznini ister.
    let can_cancel = can(Permission::InvoiceCancel);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = Callback::new(move |reason: String| {
        let Some(Open::CancelPayment(id)) = open.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::cancel_salary_payment(id, reason).await {
                Ok(_) => {
                    toasts.show("Maaş ödemesi iptal edildi.");
                    on_changed.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    });
    view! {
        <section aria-label="Maaş ödemeleri">
            <h2 class="font-semibold">"Maaş ödemeleri"</h2>
            {move || {
                let list = match payments.get() {
                    None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                    Some(Ok(list)) => list,
                };
                if list.is_empty() {
                    return view! {
                        <EmptyState
                            text="Henüz maaş ödemesi yok."
                            hint="Yazılan maaşı \"Maaş öde\" ile ya da personelin kartındaki \"Öde\" ile ödeyin."
                        />
                    }
                        .into_any();
                }
                let more = list.len() > RECENT;
                view! {
                    <ul class=CARD_LIST>
                        {list
                            .into_iter()
                            .take(RECENT)
                            .map(|p| {
                                let id = p.id;
                                let posted = p.status == DocumentStatus::Posted;
                                let label = format!("{} · {}", p.employee_name, p.payment_no);
                                view! {
                                    <li class=ROW>
                                        <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                                            <div class="min-w-0 flex-1 basis-40 break-words" class=("opacity-60", !posted)>
                                                <span class="font-medium">{format::date(p.input.payment_date)}</span>
                                                {status_badge(p.status)}
                                                <p class="text-sm text-slate-700">{p.employee_name.clone()}</p>
                                                <p class="text-xs text-slate-500">
                                                    {format!("{} · {}", p.payment_no, p.money_account_name)}
                                                </p>
                                                {p
                                                    .cancel_reason
                                                    .clone()
                                                    .map(|reason| {
                                                        view! {
                                                            <p class="text-xs text-red-800">
                                                                {format!("İptal nedeni: {reason}")}
                                                            </p>
                                                        }
                                                    })}
                                            </div>
                                            <div class="ml-auto flex flex-col items-end gap-1">
                                                <span
                                                    class="whitespace-nowrap font-semibold tabular-nums"
                                                    class=("line-through", p.status == DocumentStatus::Cancelled)
                                                >
                                                    {money(p.input.amount, p.currency)}
                                                </span>
                                                <Show when=move || posted && can_cancel.get()>
                                                    <button
                                                        type="button"
                                                        class=CANCEL_LINK
                                                        on:click=move |_| {
                                                            error.set(None);
                                                            open.set(Some(Open::CancelPayment(id)));
                                                        }
                                                    >
                                                        "İptal et"
                                                    </button>
                                                </Show>
                                            </div>
                                        </div>
                                        <Show when=move || open.get() == Some(Open::CancelPayment(id))>
                                            <ReasonPanel
                                                title=format!("{label}: maaş ödemesi iptal edilsin mi?")
                                                explanation="İptal geri alınamaz: ödeme iptal olarak kalır, kaydı ters kayıtla geri alınır; para hesaba, tutar personelin ödenecek bakiyesine geri döner."
                                                action="Ödemeyi iptal et"
                                                busy
                                                error
                                                on_confirm=confirm
                                                on_close=Callback::new(move |()| open.set(None))
                                            />
                                        </Show>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                    {more
                        .then(|| {
                            view! {
                                <p class="mt-2 text-xs text-slate-500">
                                    {format!("Son {RECENT} ödeme gösteriliyor; eskileri personelin ekstresinde.")}
                                </p>
                            }
                        })}
                }
                    .into_any()
            }}
        </section>
    }
}

// ---------------------------------------------------------------------------
// Ayın maaşlarını yaz (muhasebede maaş tahakkuku)
// ---------------------------------------------------------------------------

/// Bir satır: dahil mi, net maaş, ekler; satırın sorunu.
#[derive(Clone, PartialEq)]
struct AccrualRow {
    employee: Employee,
    include: RwSignal<bool>,
    salary: RwSignal<String>,
    extras: RwSignal<String>,
    /// Satırın sorunu (satırın altında kırmızı) ve sorunlu alanlar: "salary", "extras".
    error: RwSignal<Option<String>>,
    bad: RwSignal<Vec<&'static str>>,
}

/// Ayın maaşlarını yazan bölüm (muhasebede aylık maaş tahakkuku): başlıktaki düğmenin altında
/// açılır.
#[component]
fn AccrualForm(
    employees: Signal<Vec<Employee>>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let now = today();
    // Varsayılan dönem: içinde bulunulan ay.
    let period = RwSignal::new(format!("{:04}-{:02}", now.year(), u8::from(now.month())));
    let rows = Memo::new(move |_| {
        employees
            .get()
            .into_iter()
            .map(|employee| AccrualRow {
                include: RwSignal::new(true),
                salary: RwSignal::new(amount_text(employee.input.net_salary)),
                extras: RwSignal::new(String::new()),
                error: RwSignal::new(None),
                bad: RwSignal::new(Vec::new()),
                employee,
            })
            .collect::<Vec<_>>()
    });
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        // Bütün sorunlar bir seferde: her personelin sorunu kendi satırının altında.
        let first = parse_iso(&format!("{}-01", period.get_untracked()));
        let mut inputs = Vec::new();
        let mut marked = 0;
        for row in rows.get_untracked() {
            row.error.set(None);
            row.bad.set(Vec::new());
            if !row.include.get_untracked() {
                continue;
            }
            let mut problems: Vec<(&'static str, String)> = Vec::new();
            let salary_text = row.salary.get_untracked();
            let salary = if salary_text.trim().is_empty() {
                problems.push(("salary", "Net maaşı yazın.".to_owned()));
                None
            } else {
                match format::parse_decimal(&salary_text) {
                    Ok(value) => Some(value),
                    Err(e) => {
                        problems.push(("salary", format!("Net maaş: {e}")));
                        None
                    }
                }
            };
            let extras_text = row.extras.get_untracked();
            let extras = if extras_text.trim().is_empty() {
                Some(Decimal::ZERO)
            } else {
                match format::parse_decimal(&extras_text) {
                    Ok(value) => Some(value),
                    Err(e) => {
                        problems.push(("extras", format!("Ek: {e}")));
                        None
                    }
                }
            };
            match (salary, extras, first) {
                (Some(salary), Some(extras), Some(first)) if problems.is_empty() => {
                    inputs.push(PayrollAccrualInput {
                        employee_id: row.employee.id,
                        period: month_start(first),
                        net_salary: Some(salary),
                        extras,
                        notes: None,
                    });
                }
                _ if problems.is_empty() => {}
                _ => {
                    marked += 1;
                    row.error.set(Some(
                        problems
                            .iter()
                            .map(|(_, message)| message.as_str())
                            .collect::<Vec<_>>()
                            .join(" "),
                    ));
                    row.bad
                        .set(problems.into_iter().map(|(field, _)| field).collect());
                }
            }
        }
        let mut others = Vec::new();
        if first.is_none() {
            others.push("Dönemi seçin.".to_owned());
        }
        if marked > 0 {
            others.push(format!(
                "{marked} kişide düzeltme gerekiyor. Satırların altındaki kırmızı yazıları okuyun."
            ));
        } else if inputs.is_empty() && first.is_some() {
            others.push("En az bir personel seçin.".to_owned());
        }
        let Some(first) = first.filter(|_| others.is_empty()) else {
            error.set(Some(others.join(" ")));
            return;
        };
        let period_date = month_start(first);
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let mut done = 0;
            let mut failures = Vec::new();
            for input in inputs {
                match api_money::save_accrual(Uuid::now_v7(), &input).await {
                    Ok(_) => done += 1,
                    Err(e) => failures.push(error_text(&e)),
                }
            }
            busy.set(false);
            if failures.is_empty() {
                toasts.show(format!(
                    "{} maaşı {done} kişi için yazıldı.",
                    month_label(period_date)
                ));
                on_done.run(());
            } else {
                error.set(Some(format!(
                    "{done} kişinin maaşı yazıldı. Yazılamayanlar: {}",
                    failures.join(" ")
                )));
            }
        });
    };
    let none = move || rows.with(Vec::is_empty);
    view! {
        <Panel title="Ayın maaşlarını yaz".to_owned() on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <p class="text-sm text-slate-600">
                    "Seçilen ayın maaşı işaretli personele borç yazılır; ödeme ayrıca \"Maaş öde\" ile yapılır. Bir kişinin bir ayın maaşı bir kez yazılır."
                </p>
                <div class="max-w-xs">
                    <Field label="Dönem" error=no_error()>
                        <input type="month" class=INPUT bind:value=period />
                    </Field>
                </div>
                <Show
                    when=move || !none()
                    fallback=|| {
                        view! {
                            <p class="text-sm text-slate-600">
                                "Çalışan personel yok. Önce \"Yeni personel\" ile kart açın."
                            </p>
                        }
                    }
                >
                    <ul class="divide-y divide-slate-100 rounded-lg border border-slate-200">
                        // Satırlar ve alanları birlikte yeniden kurulur: gönderilen değerler
                        // ekrandaki kutularınkidir.
                        {move || {
                            rows.get()
                                .into_iter()
                                .map(|row| view! { <AccrualLine row /> })
                                .collect_view()
                        }}
                    </ul>
                </Show>
                <ErrorAlert message=error />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get() || none()>
                        {move || if busy.get() { "Yazılıyor…" } else { "Maaşları yaz" }}
                    </button>
                </div>
            </form>
        </Panel>
    }
}

/// Maaş yazma bölümünde bir personel: işaret ve ad; yanında (telefonda altında) net maaş ve ek;
/// sorunu satırın altında.
#[component]
fn AccrualLine(row: AccrualRow) -> impl IntoView {
    let AccrualRow {
        employee,
        include,
        salary,
        extras,
        error,
        bad,
    } = row;
    let name = employee.input.name;
    let number = format!("{INPUT} text-right tabular-nums");
    let invalid = move |field: &'static str| {
        move || {
            if bad.with(|list| list.contains(&field)) {
                "true"
            } else {
                "false"
            }
        }
    };
    let clear = move || {
        error.set(None);
        bad.set(Vec::new());
    };
    view! {
        <li class="flex flex-wrap items-end gap-x-3 gap-y-2 px-3 py-2" on:input=move |_| clear()>
            <label class="flex min-w-0 flex-1 basis-48 items-center gap-2 self-center text-sm">
                <input
                    type="checkbox"
                    aria-label=format!("{name} dahil")
                    class="h-4 w-4 rounded border-slate-300"
                    prop:checked=move || include.get()
                    on:change=move |event| include.set(event_target_checked(&event))
                />
                <span class="break-words">{name.clone()}</span>
            </label>
            <div class="w-32">
                <span class="block text-xs text-slate-500">"Net maaş"</span>
                <input
                    type="text"
                    inputmode="decimal"
                    autocomplete="off"
                    class=number.clone()
                    aria-label=format!("{name} net maaş")
                    aria-invalid=invalid("salary")
                    bind:value=salary
                />
            </div>
            <div class="w-32">
                <span class="block text-xs text-slate-500">"Ek (prim, mesai)"</span>
                <input
                    type="text"
                    inputmode="decimal"
                    autocomplete="off"
                    class=number
                    aria-label=format!("{name} ek")
                    aria-invalid=invalid("extras")
                    bind:value=extras
                    placeholder="0,00"
                />
            </div>
            {move || error.get().map(|message| view! {
                <p class="w-full text-xs font-medium text-red-700">{message}</p>
            })}
        </li>
    }
}

// ---------------------------------------------------------------------------
// Maaş ödemesi
// ---------------------------------------------------------------------------

/// Maaş ödemesi: sayfanın içinde açılan bölüm. Karttan ya da personelin sayfasından açıldıysa
/// personel bellidir (`fixed`); başlıktan açıldıysa `employees` içinden seçilir.
#[component]
fn PayForm(
    /// Seçilebilecek personel: çalışanlar ve ayrılmış olup alacağı kalanlar.
    #[prop(optional, into)]
    employees: Signal<Vec<Employee>>,
    #[prop(optional)] fixed: Option<Employee>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let fixed_name = fixed.as_ref().map(|e| e.input.name.clone());
    let fixed_balance = fixed.as_ref().map(|e| e.balance_try);
    let employee = RwSignal::new(fixed.as_ref().map(|e| e.id));
    let value = RwSignal::new(
        fixed_balance
            .filter(|balance| *balance > Decimal::ZERO)
            .map(amount_text)
            .unwrap_or_default(),
    );
    let date = RwSignal::new(iso(today()));
    let account = RwSignal::new(None::<Uuid>);
    let notes = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    // Ödemenin kimliği bölüm açılırken bir kez üretilir: tekrar gönderim ikinci ödeme açmaz.
    let id = Uuid::now_v7();
    let owed = move || match fixed_balance {
        Some(balance) => Some(balance),
        None => {
            let chosen = employee.get()?;
            employees.with(|list| list.iter().find(|e| e.id == chosen).map(|e| e.balance_try))
        }
    };
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        let mut client = ClientErrors::default();
        let employee_id = employee.get_untracked();
        if employee_id.is_none() {
            client.add("employee_id", "Personeli seçin.");
        }
        let money_account_id = account.get_untracked();
        if money_account_id.is_none() {
            client.add("money_account_id", "TL kasa ya da banka hesabını seçin.");
        }
        let paid = client.decimal("amount", &value.get_untracked());
        if paid.is_none() {
            client.add("amount", "Tutarı yazın (örnek: 1.234,56).");
        }
        let payment_date = parse_iso(&date.get_untracked());
        if payment_date.is_none() {
            client.add("payment_date", "Tarihi seçin.");
        }
        let (Some(employee_id), Some(money_account_id), Some(paid), Some(payment_date), true) = (
            employee_id,
            money_account_id,
            paid,
            payment_date,
            client.is_empty(),
        ) else {
            errors.set(client.0);
            return;
        };
        let input = SalaryPaymentInput {
            employee_id,
            payment_date,
            money_account_id,
            amount: paid,
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api_money::save_salary_payment(id, &input).await {
                Ok(payment) => {
                    busy.set(false);
                    toasts.show(format!("Maaş ödendi: {}", payment.payment_no));
                    on_done.run(());
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };
    let title = match &fixed_name {
        Some(name) => format!("{name}: maaş öde"),
        None => "Maaş öde".to_owned(),
    };
    view! {
        <Panel title on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div class="grid gap-4 sm:grid-cols-2">
                    {match fixed_name {
                        // Personel bellidir: seçim kutusu yerine adı.
                        Some(name) => {
                            view! {
                                <p class="self-center text-sm">
                                    <span class="text-slate-500">"Personel: "</span>
                                    <span class="font-medium">{name}</span>
                                </p>
                            }
                                .into_any()
                        }
                        None => {
                            view! {
                                <Field label="Personel" error=errors.get("employee_id")>
                                    <select
                                        class=INPUT
                                        aria-invalid=errors.invalid("employee_id")
                                        on:change=move |event| {
                                            let chosen: Option<Uuid> = event_target_value(&event).parse().ok();
                                            employee.set(chosen);
                                            let balance = employees
                                                .with_untracked(|list| {
                                                    list.iter().find(|e| Some(e.id) == chosen).map(|e| e.balance_try)
                                                });
                                            value
                                                .set(
                                                    balance
                                                        .filter(|b| *b > Decimal::ZERO)
                                                        .map(amount_text)
                                                        .unwrap_or_default(),
                                                );
                                        }
                                    >
                                        <option value="" selected=move || employee.with(Option::is_none)>
                                            "Seçin"
                                        </option>
                                        {move || {
                                            employees
                                                .get()
                                                .into_iter()
                                                .map(|e| {
                                                    let id = e.id;
                                                    // Kimin alacağı olduğu seçerken görünsün.
                                                    let label = format!(
                                                        "{}{} · {}",
                                                        e.input.name,
                                                        if e.input.is_active { "" } else { " (ayrıldı)" },
                                                        money(e.balance_try, Currency::Try),
                                                    );
                                                    view! {
                                                        <option
                                                            value=id.to_string()
                                                            selected=move || employee.get() == Some(id)
                                                        >
                                                            {label}
                                                        </option>
                                                    }
                                                })
                                                .collect_view()
                                        }}
                                    </select>
                                </Field>
                            }
                                .into_any()
                        }
                    }}
                    <AccountSelect
                        label="Ödenen hesap"
                        accounts=account_list
                        selected=account
                        filter=Callback::new(|a: MoneyAccount| {
                            a.fields.currency == Currency::Try
                                && matches!(a.fields.kind, MoneyAccountKind::Cash | MoneyAccountKind::Bank)
                        })
                        error=errors.get("money_account_id")
                        empty_hint="Maaş TL hesaptan ödenir; TL kasa ya da banka hesabı yok."
                    />
                    <TextField
                        label="Tutar (TL)"
                        value
                        errors
                        field="amount"
                        input_mode="decimal"
                        numeric=true
                    />
                    <TextField label="Tarih" value=date errors field="payment_date" input_type="date" />
                    <TextField label="Not" value=notes errors field="notes" max_length=500 class="sm:col-span-2" />
                </div>
                <p
                    class="text-sm"
                    class=("text-slate-600", move || owed().is_none_or(|owed| owed > Decimal::ZERO))
                    class=("text-amber-800", move || owed().is_some_and(|owed| owed <= Decimal::ZERO))
                >
                    {move || {
                        owed()
                            .map(|owed| {
                                if owed > Decimal::ZERO {
                                    format!(
                                        "Ödenecek bakiye: {}. Fazlası ödenemez (maaş avansı yok).",
                                        money(owed, Currency::Try),
                                    )
                                } else {
                                    "Ödenecek maaş yok. Önce ayın maaşını yazın; yazılan maaş burada ödenir (maaş avansı yok)."
                                        .to_owned()
                                }
                            })
                    }}
                </p>
                <ErrorAlert message=general />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        {move || if busy.get() { "Ödeniyor…" } else { "Öde" }}
                    </button>
                </div>
            </form>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Personelin sayfası
// ---------------------------------------------------------------------------

/// `/personel/yeni` ya da `/personel/{id}`.
#[component]
pub fn EmployeePage() -> impl IntoView {
    view! {
        <Guard permission=Permission::PayrollManage>
            <EmployeeRoute />
        </Guard>
    }
}

/// Adres yalnızca `/personel/` ile başlıyorsa okunur: sayfa değişirken başka bir sayfanın
/// kimliğini personel sanmamak için.
#[component]
fn EmployeeRoute() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/personel/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! { <NewEmployee /> }.into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <EmployeeLoader id /> }.into_any(),
            Err(_) => view! {
                <p class="text-slate-600">"Personel bulunamadı."</p>
                <BackLink />
            }
            .into_any(),
        },
    }
}

/// Listeye dönüş bağlantısı (bulunamayan ya da yüklenemeyen kartın altında).
#[component]
fn BackLink() -> impl IntoView {
    view! {
        <A href=LIST attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
            "← Personel"
        </A>
    }
}

/// Sayfa başlığı; sağında listeye dönüş ve (verildiyse) sayfanın işlemleri.
#[component]
fn PageTitle(
    title: String,
    #[prop(optional)] departed: bool,
    #[prop(optional, into)] actions: Option<Signal<Vec<PageAction>>>,
) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {title}
                {departed.then(|| view! { <Badge text="ayrıldı" /> })}
            </h1>
            <div class="ml-auto flex flex-wrap items-center gap-x-4 gap-y-1">
                <A href=LIST attr:class="text-sm text-sky-800 hover:underline">"← Personel"</A>
                {actions.map(|actions| view! { <PageActions actions /> })}
            </div>
        </div>
    }
}

#[component]
fn NewEmployee() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let back = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate(LIST, Default::default()))
    };
    let saved = Callback::new(move |employee: Employee| {
        toasts.show(format!("Personel eklendi: {}", employee.input.name));
        // Geri tuşu boş forma değil listeye dönsün.
        let options = NavigateOptions {
            replace: true,
            ..Default::default()
        };
        navigate(&format!("/personel/{}", employee.id), options);
    });
    view! {
        <PageTitle title="Yeni personel".to_owned() />
        <p class=LEAD>
            "Kart açıldıktan sonra maaş her ay Personel sayfasındaki \"Ayın maaşlarını yaz\" ile yazılır. Net maaş orada önerilir; o ay için ayrıca düzeltilebilir."
        </p>
        <section class="mt-4 max-w-3xl rounded-xl bg-white shadow-sm">
            <EmployeeForm employee=None on_saved=saved on_cancel=back />
        </section>
    }
}

#[component]
fn EmployeeLoader(id: Uuid) -> impl IntoView {
    // Personel tek tek değil listeyle gelir; aranan kart listeden bulunur.
    let state = RwSignal::new(None::<Result<Option<Employee>, String>>);
    let load = move || {
        spawn_local(async move {
            let found = api_money::employees()
                .await
                .map(|list| list.into_iter().find(|e| e.id == id))
                .map_err(|e| e.message());
            state.set(Some(found));
        });
    };
    load();
    let reload = Callback::new(move |()| load());
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <BackLink />
        }
        .into_any(),
        Some(Ok(None)) => view! {
            <p class="text-slate-600">"Personel bulunamadı."</p>
            <BackLink />
        }
        .into_any(),
        Some(Ok(Some(employee))) => view! { <EmployeeView employee on_reload=reload /> }.into_any(),
    }
}

/// Personelin sayfası: ödenecek tutar ve "Maaş öde", ekstre, kart bilgileri (form), geçmiş.
/// Personelin sayfasında düğmelerin altında açılan bölüm.
#[derive(Clone, Copy, PartialEq)]
enum PersonPanel {
    Accrue,
    Pay,
}

#[component]
fn EmployeeView(employee: Employee, on_reload: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let id = employee.id;
    let balance = employee.balance_try;
    let active = employee.input.is_active;
    let panel = RwSignal::new(None::<PersonPanel>);
    let saved = Callback::new(move |employee: Employee| {
        toasts.show(format!("Personel kaydedildi: {}", employee.input.name));
        on_reload.run(());
    });
    let done = Callback::new(move |()| {
        panel.set(None);
        on_reload.run(());
    });
    let close = Callback::new(move |()| panel.set(None));
    let categories = LocalResource::new(api_money::expense_categories);
    // Sağ üstteki işlemler ("İşlemler" menüsü). Ayrılan personele maaş yazılmaz; kalan alacağı
    // ödenir. "Maaş öde" hep vardır: ödenecek maaş yoksa bölüm nedenini ve yapılacak işi yazar.
    // Her prim kategorisinin satırı masraf fişini kategori ve bu personel seçili açar.
    let accrue = Callback::new(move |()| panel.set(Some(PersonPanel::Accrue)));
    let pay = Callback::new(move |()| panel.set(Some(PersonPanel::Pay)));
    let actions = Signal::derive(move || {
        let mut list = Vec::new();
        if active {
            list.push(PageAction::run("Ayın maaşını yaz", accrue));
        }
        list.push(PageAction::run("Maaş öde", pay));
        list.extend(
            categories
                .get()
                .and_then(Result::ok)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| c.input.is_active && c.input.personnel_cost)
                .map(|c| {
                    PageAction::link(premium_button(&c.input.name), premium_href(c.id, Some(id)))
                }),
        );
        list
    });
    // "Ayın maaşını yaz" bölümü yalnız bu personelle açılır.
    let only = {
        let employee = employee.clone();
        Signal::derive(move || vec![employee.clone()])
    };
    let back = Callback::new(move |()| navigate(LIST, Default::default()));
    // Bu personelin primleri (masraf fişi).
    let premiums = LocalResource::new(move || {
        api_money::expenses(api_money::ExpenseFilter {
            employee_id: Some(id),
            ..Default::default()
        })
    });
    let fact = |label: &'static str, value: String, alert: bool| {
        view! {
            <div>
                <dt class="text-xs text-slate-500">{label}</dt>
                <dd class="font-semibold tabular-nums" class=("text-amber-800", alert)>{value}</dd>
            </div>
        }
    };
    let fixed = employee.clone();
    view! {
        <PageTitle title=employee.input.name.clone() departed=!employee.input.is_active actions />
        <div class="mt-3 flex flex-wrap items-center gap-x-8 gap-y-3 rounded-xl bg-white px-4 py-3 shadow-sm">
            <dl class="flex flex-wrap gap-x-8 gap-y-2 text-sm">
                {employee
                    .input
                    .job_title
                    .clone()
                    .map(|title| fact("Görev", title, false))}
                {fact("Net maaş", money(employee.input.net_salary, Currency::Try), false)}
                {fact("Ödenecek", money(balance, Currency::Try), balance > Decimal::ZERO)}
            </dl>
        </div>
        // Maaş yazma ve ödeme bölümü özetin altında açılır.
        {move || match panel.get() {
            Some(PersonPanel::Accrue) => {
                view! { <AccrualForm employees=only on_done=done on_close=close /> }.into_any()
            }
            Some(PersonPanel::Pay) => {
                view! { <PayForm fixed=fixed.clone() on_done=done on_close=close /> }.into_any()
            }
            None => ().into_any(),
        }}

        <section class="mt-6" aria-label="Ekstre">
            <h2 class="font-semibold">"Ekstre"</h2>
            <EmployeeStatementView id />
        </section>

        <div class="mt-6 max-w-3xl">
            <PremiumList premiums own=true />
        </div>

        <section class="mt-6" aria-label="Kart bilgileri">
            <h2 class="font-semibold">"Kart bilgileri"</h2>
            <div class="mt-2 max-w-3xl rounded-xl bg-white shadow-sm">
                <EmployeeForm employee=Some(employee) on_saved=saved on_cancel=back />
            </div>
        </section>

        <div class="mt-4 max-w-3xl">
            <CardHistory entity_type="employee" entity_id=id />
        </div>
    }
}

/// Ekstrenin bakiye hücresi. Eksi bakiye "fazla ödenen"dir: maaş tahakkuku ayın son günü
/// tarihiyle yazıldığından ay bitmeden yapılan ödemeden sonra o güne kadar böyle görünür.
fn statement_balance(value: Decimal) -> AnyView {
    if value < Decimal::ZERO {
        view! {
            <span class="text-amber-800">
                {format::decimal(-value, 2)}
                <span class="block text-xs font-normal">"fazla ödenen"</span>
            </span>
        }
        .into_any()
    } else {
        format::decimal(value, 2).into_any()
    }
}

/// Personelin ekstresi: tahakkuklar, ödemeler ve kalan (ödenecek) tutar.
#[component]
fn EmployeeStatementView(id: Uuid) -> impl IntoView {
    let statement = LocalResource::new(move || api_money::employee_statement(id));
    move || {
        let statement = match statement.get() {
            None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
            Some(Ok(statement)) => statement,
        };
        if statement.lines.is_empty() && statement.opening.is_zero() {
            return view! {
                <EmptyState
                    text="Henüz hareket yok."
                    hint="Maaş, Personel sayfasındaki \"Ayın maaşlarını yaz\" ile yazılınca burada görünür."
                />
            }
            .into_any();
        }
        let number = format!("{TD} whitespace-nowrap text-right tabular-nums");
        let wide = format!("hidden {number} sm:table-cell");
        let shown = |value: Decimal| (!value.is_zero()).then(|| format::decimal(value, 2));
        let overpaid_somewhere = statement.opening < Decimal::ZERO
            || statement
                .lines
                .iter()
                .any(|line| line.balance < Decimal::ZERO);
        let closing = statement.closing;
        view! {
            {overpaid_somewhere.then(|| view! {
                <p class="mt-2 text-sm text-slate-600">
                    "Ayın maaşı ayın son günü tarihiyle yazılır. Ay bitmeden ödenen maaştan sonra \
                     bakiye o güne kadar \"fazla ödenen\" görünür; ayın son günü yazılan maaşla kapanır."
                </p>
            })}
            <div class=TABLE_BOX>
                <table class="w-full text-left text-sm">
                    <thead class=THEAD>
                        <tr>
                            <th class=TH>"Tarih"</th>
                            <th class=TH>"Açıklama"</th>
                            <th class=format!("hidden {TH} text-right sm:table-cell")>"Maaş"</th>
                            <th class=format!("hidden {TH} text-right sm:table-cell")>"Ödenen"</th>
                            <th class=format!("{TH} text-right")>"Bakiye"</th>
                        </tr>
                    </thead>
                    <tbody class="divide-y divide-slate-100">
                        {(!statement.opening.is_zero())
                            .then(|| {
                                view! {
                                    <tr class="bg-slate-50">
                                        <td class=TD></td>
                                        <td class=TD>"Devir"</td>
                                        <td class=wide.clone()></td>
                                        <td class=wide.clone()></td>
                                        <td class=number.clone()>{statement_balance(statement.opening)}</td>
                                    </tr>
                                }
                            })}
                        {statement
                            .lines
                            .into_iter()
                            .map(|line| {
                                // Telefonda tahakkuk ve ödeme sütunu yoktur; tutar açıklamanın altında.
                                let narrow = if line.paid.is_zero() {
                                    format!("maaş {}", format::decimal(line.accrued, 2))
                                } else {
                                    format!("ödenen {}", format::decimal(line.paid, 2))
                                };
                                view! {
                                    <tr class="align-top">
                                        <td class=format!("{TD} whitespace-nowrap")>{format::date(line.date)}</td>
                                        <td class=format!("{TD} break-words")>
                                            {line.description}
                                            <span class="block text-xs tabular-nums text-slate-500 sm:hidden">
                                                {narrow}
                                            </span>
                                        </td>
                                        <td class=wide.clone()>{shown(line.accrued)}</td>
                                        <td class=wide.clone()>{shown(line.paid)}</td>
                                        <td class=number.clone()>{statement_balance(line.balance)}</td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                    <tfoot class="border-t border-slate-200 font-semibold">
                        <tr>
                            <td class=TD></td>
                            <td class=TD>{if closing < Decimal::ZERO { "Fazla ödenen" } else { "Ödenecek" }}</td>
                            <td class=wide.clone()></td>
                            <td class=wide.clone()></td>
                            <td class=number.clone()>{money(closing.abs(), Currency::Try)}</td>
                        </tr>
                    </tfoot>
                </table>
            </div>
        }
        .into_any()
    }
}

/// Personel kartı formu. `employee` yoksa yeni karttır.
#[component]
fn EmployeeForm(
    employee: Option<Employee>,
    on_saved: Callback<Employee>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let creating = employee.is_none();
    // Yeni kartın kimliği form açılırken bir kez üretilir: tekrar gönderim ikinci kayıt açmaz.
    let id = employee.as_ref().map_or_else(Uuid::now_v7, |e| e.id);
    let initial = employee.map(|e| e.input);
    let text = |pick: fn(&EmployeeInput) -> Option<String>| {
        RwSignal::new(initial.as_ref().and_then(pick).unwrap_or_default())
    };
    let name = text(|i| Some(i.name.clone()));
    let national_id = text(|i| i.national_id.clone());
    let phone = text(|i| i.phone.clone());
    let job_title = text(|i| i.job_title.clone());
    let iban = text(|i| i.iban.clone());
    let hired_on = text(|i| i.hired_on.map(iso));
    let salary = text(|i| Some(amount_text(i.net_salary)));
    let active = RwSignal::new(initial.as_ref().is_none_or(|i| i.is_active));
    let busy = RwSignal::new(false);
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let optional = |signal: RwSignal<String>| {
        Some(signal.get_untracked().trim().to_owned()).filter(|v| !v.is_empty())
    };
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        let mut client = ClientErrors::default();
        let net_salary = client.decimal("net_salary", &salary.get_untracked());
        if net_salary.is_none() {
            client.add("net_salary", "Net maaşı yazın (örnek: 30.000,00).");
        }
        let (Some(net_salary), true) = (net_salary, client.is_empty()) else {
            errors.set(client.0);
            return;
        };
        let input = EmployeeInput {
            name: name.get_untracked().trim().to_owned(),
            national_id: optional(national_id),
            phone: optional(phone),
            hired_on: parse_iso(&hired_on.get_untracked()),
            job_title: optional(job_title),
            net_salary,
            iban: optional(iban),
            is_active: active.get_untracked(),
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api_money::save_employee(id, &input).await {
                Ok(saved) => {
                    busy.set(false);
                    on_saved.run(saved);
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <form novalidate class="space-y-4 px-4 py-4 sm:px-5" on:submit=submit>
            <div class="grid gap-4 sm:grid-cols-2">
                <TextField
                    label="Ad soyad"
                    value=name
                    errors
                    field="name"
                    max_length=200
                    class="sm:col-span-2"
                />
                <TextField label="Görev" value=job_title errors field="job_title" max_length=100 />
                <TextField
                    label="Net maaş (TL)"
                    value=salary
                    errors
                    field="net_salary"
                    input_mode="decimal"
                    numeric=true
                    hint="Aylık; ayın maaşı yazılırken önerilir"
                />
                <TextField
                    label="T.C. kimlik no"
                    value=national_id
                    errors
                    field="national_id"
                    input_mode="numeric"
                    max_length=20
                />
                <TextField
                    label="Telefon"
                    value=phone
                    errors
                    field="phone"
                    input_type="tel"
                    autocomplete="tel"
                />
                <TextField label="İşe giriş" value=hired_on errors field="hired_on" input_type="date" />
                <TextField
                    label="IBAN"
                    value=iban
                    errors
                    field="iban"
                    hint="Boşluklu yazılabilir: TR33 0006 1005 …"
                />
            </div>
            <Show when=move || !creating>
                <Checkbox
                    label="Aktif"
                    checked=active
                    hint="(işareti kalkan personel ayrılmış sayılır)"
                />
            </Show>
            <ErrorAlert message=general />
            <FormActions busy on_cancel />
        </form>
    }
}
