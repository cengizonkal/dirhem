//! Giderler (PLAN.md 6.5; Faz 2 3.8): masraf fişleri, belge eki, gider kategorileri.
//! `/giderler` fiş listesi (kartlar), `/giderler/yeni` yeni masraf fişi, `/giderler/{id}` fişin
//! sayfası (ayrıntı, belge ekleri, geçmiş, iptal). Sekme adreste durur ve adresi izler:
//! `/giderler?sekme=tekrarlayan` tekrarlayan gider şablonları (Faz 5 3.2;
//! `recurring_expenses_page.rs`), `/giderler?sekme=kategoriler` gider kategorileri.

use std::cell::RefCell;

use dirhem_api_types::{
    AccountOption, DocumentStatus, Expense, ExpenseCategory, ExpenseCategoryInput, ExpenseInput,
    MoneyAccount, Permission,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_money;
use crate::history::CardHistory;
use crate::money_ui::{
    AccountSelect, Attachments, CurrencySelect, PartyChoice, PartyPicker, ReasonPanel, amount,
    fix_summary, iso, money, month_start, no_error, parse_iso, today,
};
use crate::ui::{
    ACTION_BAR, AccountantNote, ActionIcon, BackLink, Badge, CARD_LINK, CARD_LIST, Checkbox,
    ClientErrors, DateWarnings, EmptyState, ErrorAlert, Field, FilterField, FormActions,
    FormErrors, INPUT, IconButton, LEAD, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON,
    PageAction, PageActions, PageHeader, Panel, SECONDARY_BUTTON, TextField, Toasts, Unsaved,
    UnsavedGuard, can, show_save_error, sized_input, status_badge,
};

/// Listenin adresi; fişin sayfasından dönüş buraya.
const LIST: &str = "/giderler";

/// Etkin kasa/banka hesaplarında en çok kullanılan para birimi (eşitlikte TRY); hesap yoksa
/// `None`. Yeni masraf fişi, gider şablonu ve kredi bununla açılır: yalnız EUR hesabı olan
/// ofiste form "TRY hesabı yok" uyarısıyla başlamasın.
pub fn usual_currency(accounts: &[MoneyAccount]) -> Option<Currency> {
    let count = |currency: Currency| {
        accounts
            .iter()
            .filter(|a| a.fields.is_active && a.fields.currency == currency)
            .count()
    };
    Currency::ALL
        .into_iter()
        .filter(|currency| count(*currency) > 0)
        .max_by_key(|currency| (count(*currency), *currency == Currency::Try))
}

/// Sunucunun bir seferde verdiği en çok fiş.
const LIST_LIMIT: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Expenses,
    Recurring,
    Categories,
}

impl Tab {
    fn href(self) -> &'static str {
        match self {
            Self::Expenses => LIST,
            Self::Recurring => "/giderler?sekme=tekrarlayan",
            Self::Categories => "/giderler?sekme=kategoriler",
        }
    }
}

#[component]
pub fn ExpensesPage() -> impl IntoView {
    let can_settings = can(Permission::SettingsEdit);
    // Sekme adresten okunur: bağlantıyla, menüyle ya da geri/ileri ile adres değişince ekran da
    // değişir.
    let query = use_query_map();
    let tab = Memo::new(move |_| {
        query.with(|q| match q.get_str("sekme") {
            Some("tekrarlayan") => Tab::Recurring,
            Some("kategoriler") if can_settings.get() => Tab::Categories,
            _ => Tab::Expenses,
        })
    });
    let navigate = use_navigate();
    let go = Callback::new(move |href: &'static str| navigate(href, Default::default()));
    let tab_button = move |value: Tab, label: &'static str| {
        view! {
            <button
                type="button"
                class="border-b-2 px-3 py-2 text-sm font-medium"
                class=("border-sky-700", move || tab.get() == value)
                class=("text-sky-800", move || tab.get() == value)
                class=("border-transparent", move || tab.get() != value)
                class=("text-slate-600", move || tab.get() != value)
                aria-current=move || (tab.get() == value).then_some("page")
                on:click=move |_| {
                    if tab.get_untracked() != value {
                        go.run(value.href());
                    }
                }
            >
                {label}
            </button>
        }
    };
    view! {
        <PageHeader
            title="Giderler"
            lead="Kira, elektrik, kırtasiye gibi işletme giderleri masraf fişi olarak girilir; kesilen fiş hemen kesinleşir. Her dönem tekrarlanan giderler şablonla tutulur."
            action="Yeni masraf fişi"
            show_action=Signal::derive(move || tab.get() == Tab::Expenses)
            on_action=Callback::new(move |()| go.run("/giderler/yeni"))
        />
        <div class="mt-3 flex flex-wrap gap-1 border-b border-slate-200">
            {tab_button(Tab::Expenses, "Masraf fişleri")}
            {tab_button(Tab::Recurring, "Tekrarlayan")}
            <Show when=move || can_settings.get()>
                {tab_button(Tab::Categories, "Gider kategorileri")}
            </Show>
        </div>
        {move || match tab.get() {
            Tab::Expenses => view! { <ExpenseList /> }.into_any(),
            Tab::Recurring => {
                view! { <crate::recurring_expenses_page::RecurringExpenses /> }.into_any()
            }
            Tab::Categories => view! { <Categories /> }.into_any(),
        }}
    }
}

// ---------------------------------------------------------------------------
// Fiş listesi
// ---------------------------------------------------------------------------

/// Listenin süzgeçleri. Sayfadan çıkınca da saklanır: fişin sayfasından listeye dönünce aralık
/// yeniden seçilmesin.
#[derive(Clone)]
struct ListFilter {
    from: String,
    to: String,
    category: CategoryPick,
}

/// Kategori süzgeci: hepsi, bütün prim kategorileri (personel maliyetine sayılanlar) ya da tek
/// kategori.
#[derive(Clone, Copy, PartialEq)]
enum CategoryPick {
    All,
    Premiums,
    One(Uuid),
}

/// Kategori kutusunda "bütün primler" seçeneğinin değeri.
const PREMIUMS: &str = "prim";

impl CategoryPick {
    /// Kutudaki değer: boş, `prim` ya da kategorinin kimliği.
    fn parse(value: &str) -> Self {
        match value {
            PREMIUMS => Self::Premiums,
            other => other.parse().map_or(Self::All, Self::One),
        }
    }

    fn id(self) -> Option<Uuid> {
        match self {
            Self::One(id) => Some(id),
            Self::All | Self::Premiums => None,
        }
    }
}

thread_local! {
    static FILTER: RefCell<Option<ListFilter>> = const { RefCell::new(None) };
}

#[component]
fn ExpenseList() -> impl IntoView {
    // `/giderler?prim=1` (Personel sayfasındaki "Girilen primler"): bütün primler, bütün
    // tarihler. Yoksa saklanan süzgeç; ilk açılışta bu ayın fişleri.
    let premiums_asked = use_query_map().with_untracked(|q| q.get_str("prim").is_some());
    let start = if premiums_asked {
        ListFilter {
            from: String::new(),
            to: String::new(),
            category: CategoryPick::Premiums,
        }
    } else {
        FILTER
            .with(|f| f.borrow().clone())
            .unwrap_or_else(|| ListFilter {
                from: iso(month_start(today())),
                to: String::new(),
                category: CategoryPick::All,
            })
    };
    let from = RwSignal::new(start.from);
    let to = RwSignal::new(start.to);
    let category = RwSignal::new(start.category);
    Effect::new(move || {
        let filter = ListFilter {
            from: from.get(),
            to: to.get(),
            category: category.get(),
        };
        FILTER.with(|f| *f.borrow_mut() = Some(filter));
    });
    let categories = LocalResource::new(api_money::expense_categories);
    let this_month = iso(month_start(today()));
    // Bu ayda fiş yoksa ama önceki fiş varsa liste bir kez bütün fişlere açılır: geçmiş
    // giderler (eski programdan gelenler de) boş bir sayfanın arkasında kalmaz.
    let widened = RwSignal::new(false);
    let tried = StoredValue::new(false);
    let month = this_month.clone();
    let rows = LocalResource::new(move || {
        let (from_value, to_value, category_value) = (from.get(), to.get(), category.get());
        let this_month = month.clone();
        async move {
            let default_month = from_value == this_month
                && to_value.is_empty()
                && category_value == CategoryPick::All;
            let list = api_money::expenses(api_money::ExpenseFilter {
                from: from_value,
                to: to_value,
                category_id: category_value.id(),
                premiums: category_value == CategoryPick::Premiums,
                employee_id: None,
            })
            .await?;
            if list.is_empty() && default_month && !tried.get_value() {
                tried.set_value(true);
                let all = api_money::expenses(api_money::ExpenseFilter::default()).await?;
                if !all.is_empty() {
                    widened.set(true);
                    from.set(String::new());
                    return Ok(all);
                }
            }
            Ok::<_, api::ApiError>(list)
        }
    });
    let showing_all = move || {
        widened.get()
            && from.with(String::is_empty)
            && to.with(String::is_empty)
            && category.get() == CategoryPick::All
    };
    // Süzgeç varsayılandan (bu ay) farklı mı: boş listenin metni buna göre değişir. İlk
    // açılıştaki ay süzgeç sayılmaz.
    let filtered = move || {
        from.with(|f| *f != this_month)
            || !to.with(String::is_empty)
            || category.get() != CategoryPick::All
    };
    let clear = move |_| {
        from.set(String::new());
        to.set(String::new());
        category.set(CategoryPick::All);
    };

    view! {
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <FilterField label="Başlangıç">
                <input type="date" bind:value=from class=sized_input("w-40") />
            </FilterField>
            <FilterField label="Bitiş">
                <input type="date" bind:value=to class=sized_input("w-40") />
            </FilterField>
            <FilterField label="Kategori">
                <select
                    class=sized_input("w-56")
                    on:change=move |event| category.set(CategoryPick::parse(&event_target_value(&event)))
                >
                    <option value="" selected=move || category.get() == CategoryPick::All>"Tümü"</option>
                    <option value=PREMIUMS selected=move || category.get() == CategoryPick::Premiums>
                        "Primler (personel maliyeti)"
                    </option>
                    {move || {
                        categories
                            .get()
                            .and_then(Result::ok)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|c| {
                                let id = c.id;
                                view! {
                                    <option
                                        value=id.to_string()
                                        selected=move || category.get() == CategoryPick::One(id)
                                    >
                                        {c.input.name}
                                    </option>
                                }
                            })
                            .collect_view()
                    }}
                </select>
            </FilterField>
        </div>

        {move || {
            let list = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu tarih aralığına ve kategoriye uyan masraf fişi yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Bu ay henüz masraf fişi yok."
                            hint="\"Yeni masraf fişi\" ile girin. Önceki ayların fişleri için \"Başlangıç\" tarihini değiştirin."
                        />
                    }
                        .into_any()
                };
            }
            let mut totals: Vec<(Currency, Decimal)> = Vec::new();
            for expense in list.iter().filter(|e| e.status == DocumentStatus::Posted) {
                match totals.iter_mut().find(|(c, _)| *c == expense.input.currency) {
                    Some((_, sum)) => *sum += expense.gross_amount,
                    None => totals.push((expense.input.currency, expense.gross_amount)),
                }
            }
            let total = totals
                .into_iter()
                .map(|(currency, sum)| money(sum, currency))
                .collect::<Vec<_>>()
                .join(" · ");
            let count = if list.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} masraf fişi gösteriliyor; tarih aralığını daraltın.")
            } else {
                format!("{} masraf fişi", list.len())
            };
            view! {
                {showing_all()
                    .then(|| {
                        view! {
                            <p class=NOTE_BOX>
                                "Bu ay masraf fişi yok. Bütün fişler gösteriliyor, en yeni üstte."
                            </p>
                        }
                    })}
                <ul class=CARD_LIST aria-label="Masraf fişleri">
                    {list.into_iter().map(|expense| view! { <ExpenseCard expense /> }).collect_view()}
                </ul>
                <div class="mt-2 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                    <p class="text-xs text-slate-500">{count}</p>
                    {(!total.is_empty())
                        .then(|| {
                            view! {
                                <p class="text-sm">
                                    <span class="text-slate-600">"Toplam (iptaller hariç): "</span>
                                    <span class="font-semibold tabular-nums">{total}</span>
                                </p>
                            }
                        })}
                </div>
            }
                .into_any()
        }}
    }
}

/// Fişin nasıl ödendiği: hesabın adı ya da "veresiye · tedarikçi"; eski programdan gelen
/// geçiş öncesi masrafında "geçiş öncesi" (ödemesi açılış bakiyelerinde).
fn payment_text(expense: &Expense) -> String {
    if expense.before_opening {
        return "geçiş öncesi".to_owned();
    }
    expense
        .money_account_name
        .clone()
        .or_else(|| {
            expense
                .payee_name
                .clone()
                .map(|p| format!("veresiye · {p}"))
        })
        .unwrap_or_default()
}

/// Listedeki fiş: solda açıklama, durum, tarih, kategori ve ödeme; sağda tutar.
#[component]
fn ExpenseCard(expense: Expense) -> impl IntoView {
    let cancelled = expense.status == DocumentStatus::Cancelled;
    let details = [
        Some(format::date(expense.input.expense_date)),
        Some(expense.category_name.clone()),
        Some(payment_text(&expense)).filter(|p| !p.is_empty()),
        expense
            .input
            .document_no
            .clone()
            .map(|no| format!("belge no {no}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=format!("/giderler/{}", expense.id) attr:class=CARD_LINK>
                    {expense.input.description.clone()}
                </A>
                {status_badge(expense.status)}
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
            </div>
            // Belge eki (fişin fotoğrafı ya da PDF'i) varsa ataş.
            {(expense.attachment_count > 0).then(|| view! {
                <span class="self-center text-slate-500" title="Belge eki var">
                    <svg viewBox="0 0 20 20" class="h-5 w-5" fill="none" stroke="currentColor" stroke-width="1.5"
                        stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="M13.5 6.5 7.8 12.2a1.5 1.5 0 0 0 2.1 2.1l6-6a3 3 0 0 0-4.2-4.2l-6 6a4.5 4.5 0 0 0 6.4 6.4l5.4-5.4" />
                    </svg>
                    <span class="sr-only">"belge eki var"</span>
                </span>
            })}
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums" class=("line-through", cancelled)>
                    {money(expense.gross_amount, expense.input.currency)}
                </p>
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Fişin sayfası
// ---------------------------------------------------------------------------

/// `/giderler/yeni` ya da `/giderler/{id}`. Adres yalnızca `/giderler/` ile başlıyorsa okunur:
/// sayfa değişirken başka bir sayfanın kimliğini fiş sanmamak için. `/giderler/yeni?duzelt={id}`
/// kesinleşmiş bir fişin düzeltme formudur.
#[component]
pub fn ExpensePage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/giderler/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let query = use_query_map();
    let corrects = Memo::new(move |_| {
        query.with(|q| q.get_str("duzelt").and_then(|id| id.parse::<Uuid>().ok()))
    });
    // "Aynısından yeni" (`?kopya=`): form o fişin değerleriyle açılır; eski fişe dokunulmaz.
    let copies = Memo::new(move |_| {
        query.with(|q| q.get_str("kopya").and_then(|id| id.parse::<Uuid>().ok()))
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => match (corrects.get(), copies.get()) {
            (Some(id), _) => view! { <CorrectionLoader id /> }.into_any(),
            (None, Some(id)) => view! { <CopyLoader id /> }.into_any(),
            (None, None) => view! { <ExpenseEditor /> }.into_any(),
        },
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <ExpenseLoader id /> }.into_any(),
            Err(_) => view! {
                <BackLink href=LIST label="Giderler" />
                <p class="text-slate-600">"Masraf fişi bulunamadı."</p>
            }
            .into_any(),
        },
    }
}

#[component]
fn ExpenseLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Expense, String>>);
    spawn_local(async move {
        state.set(Some(api_money::expense(id).await.map_err(|e| e.message())));
    });
    let replace = Callback::new(move |expense: Expense| state.set(Some(Ok(expense))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=LIST label="Giderler" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(expense)) => view! { <ExpenseView expense on_changed=replace /> }.into_any(),
    }
}

/// "Aynısından yeni": kaynak fişi okur ve yeni fiş formunu onun değerleriyle açar.
#[component]
fn CopyLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Expense, String>>);
    spawn_local(async move {
        state.set(Some(api_money::expense(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=LIST label="Giderler" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(expense)) => view! { <ExpenseEditor copy_of=expense /> }.into_any(),
    }
}

/// Düzeltilecek fişi yükler ve formu onun değerleriyle açar. Yalnız kesinleşmiş fiş düzeltilir.
#[component]
fn CorrectionLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Expense, String>>);
    spawn_local(async move {
        state.set(Some(api_money::expense(id).await.map_err(|e| e.message())));
    });
    move || {
        match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=LIST label="Giderler" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(expense)) if correctable(&expense) => {
            view! { <ExpenseEditor replaces=expense /> }.into_any()
        }
        Some(Ok(expense)) => view! {
            <BackLink href=format!("/giderler/{}", expense.id) label="Masraf fişi" />
            <p class="text-slate-600">"Bu masraf fişi düzeltilemez: kesinleşmiş değil ya da geçiş öncesinden."</p>
        }
        .into_any(),
    }
    }
}

/// Fiş düzeltilebilir: kesinleşmiş ve geçiş öncesinden değil (onun ödemesi açılış
/// bakiyelerindedir; ödendiği hesap ya da carisi yoktur).
fn correctable(expense: &Expense) -> bool {
    expense.status == DocumentStatus::Posted && !expense.before_opening
}

/// Kesinleşmiş ya da iptal edilmiş fiş: ayrıntı, belge ekleri, geçmiş; "Düzelt" fişi düzeltme
/// formunda açar, "İptal et" başlığın altında neden sorar.
#[component]
fn ExpenseView(expense: Expense, on_changed: Callback<Expense>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Fiş az önce kesildiyse (`?kesildi=1`) belge eki kutusu öne çıkar: fişin fotoğrafı şimdi
    // eklenir.
    let just_cut = use_query_map().with_untracked(|q| q.get_str("kesildi").is_some())
        && expense.attachment_count == 0;
    let attachments_box = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if just_cut && let Some(element) = attachments_box.get() {
            let options = web_sys::ScrollIntoViewOptions::new();
            options.set_block(web_sys::ScrollLogicalPosition::Center);
            element.scroll_into_view_with_scroll_into_view_options(&options);
        }
    });
    let can_cancel = can(Permission::InvoiceCancel);
    let id = expense.id;
    let status = expense.status;
    let posted = status == DocumentStatus::Posted;
    let can_correct = correctable(&expense);
    let record_name = expense.input.description.clone();
    let code = expense.input.currency;
    let vat = expense.gross_amount - expense.input.net_amount;
    let cancelling = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = Callback::new(move |reason: String| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::cancel_expense(id, reason).await {
                Ok(expense) => {
                    toasts.show("Masraf fişi iptal edildi.");
                    on_changed.run(expense);
                }
                Err(e) => {
                    error.set(Some(e.message()));
                    busy.set(false);
                }
            }
        });
    });
    let info = |label: &'static str, value: String| {
        view! {
            <p>
                <span class="text-slate-500">{format!("{label}: ")}</span>
                {value}
            </p>
        }
    };
    let paid = payment_text(&expense);
    let input = expense.input.clone();

    // Sağ üstteki işlemler. Düzeltme eski fişi iptal eder: ikisi de iptal izni ister.
    let start_cancel = Callback::new(move |()| {
        error.set(None);
        cancelling.set(true);
    });
    let actions = Signal::derive(move || {
        let mut list = Vec::new();
        if can_cancel.get() && can_correct {
            list.push(PageAction::link(
                "Düzelt",
                format!("/giderler/yeni?duzelt={id}"),
            ));
        }
        // Her ay gelen fatura gibi yinelenen masraf: form bu fişin değerleriyle açılır.
        list.push(PageAction::link(
            "Aynısından yeni",
            format!("/giderler/yeni?kopya={id}"),
        ));
        if can_cancel.get() && posted {
            list.push(PageAction::run("İptal et", start_cancel).danger());
        }
        list
    });

    view! {
        <BackLink href=LIST label="Giderler" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            // "Son açılanlar"da fiş açıklamasıyla görünür (`page::RECORD_NAME_ATTR`).
            <h1 class="text-xl font-semibold" data-kayit-adi=record_name>
                "Masraf fişi"
                {status_badge(status)}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                <PageActions actions />
            </div>
        </div>
        // İptal bölümü sayfanın içinde, başlığın altında açılır.
        <Show when=move || cancelling.get()>
            <ReasonPanel
                title="Masraf fişi iptal edilsin mi?"
                explanation="İptal geri alınamaz: fiş iptal olarak kalır, kaydı ters kayıtla geri alınır; veresiyeyse tedarikçiye yazılan borç düşer. Fişte yalnız bir alan yanlışsa iptal etmeyin; \"Düzelt\"e basın."
                action="Fişi iptal et"
                busy
                error
                on_confirm=confirm
                on_close=Callback::new(move |()| cancelling.set(false))
            />
        </Show>

        <section class="mt-4 grid gap-x-6 gap-y-2 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-3">
            <p class="break-words text-base font-semibold sm:col-span-2 lg:col-span-3">
                {input.description.clone()}
            </p>
            {info("Tarih", format::date(input.expense_date))}
            {info("Kategori", expense.category_name.clone())}
            {expense
                .employee_name
                .clone()
                .zip(input.employee_id)
                .map(|(name, employee)| {
                    view! {
                        <p>
                            <span class="text-slate-500">"Personel: "</span>
                            <A href=format!("/personel/{employee}") attr:class="text-sky-800 hover:underline">
                                {name}
                            </A>
                        </p>
                    }
                })}
            {info("Ödeme", paid)}
            {info("Belge no", input.document_no.clone().unwrap_or_else(|| "—".to_owned()))}
            {info("Tutar (KDV hariç)", money(input.net_amount, code))}
            <p>
                <span class="text-slate-500">
                    {format!("KDV %{}: ", format::percent(input.vat_percent))}
                </span>
                {money(vat, code)}
                {(!input.vat_deductible).then_some(" (indirilmez, gidere eklendi)")}
            </p>
            <p class="font-semibold">{format!("Toplam: {}", money(expense.gross_amount, code))}</p>
            {(code != Currency::Try)
                .then(|| {
                    view! {
                        <p class="text-slate-600">
                            {format!(
                                "Karşılığı: {} · {}",
                                money(expense.gross_try, Currency::Try),
                                money(expense.gross_eur, Currency::Eur),
                            )}
                        </p>
                    }
                })}
            {input
                .notes
                .clone()
                .map(|notes| {
                    view! {
                        <p class="sm:col-span-2 lg:col-span-3">
                            <span class="text-slate-500">"Not: "</span>
                            {notes}
                        </p>
                    }
                })}
            {expense
                .cancel_reason
                .clone()
                .map(|reason| {
                    view! {
                        <p class="text-red-800 sm:col-span-2 lg:col-span-3">
                            <span class="font-medium">"İptal nedeni: "</span>
                            {reason}
                        </p>
                    }
                })}
        </section>

        <div node_ref=attachments_box class="mt-4 space-y-3 rounded-xl bg-white p-4 shadow-sm">
            {just_cut.then(|| view! {
                <p role="status" class="rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-900">
                    "Masraf fişi kesildi. Şimdi fişin fotoğrafını ekleyin: \"Fotoğraf ya da PDF ekle\"ye basın."
                </p>
            })}
            <Attachments entity_type="expense" entity_id=id />
            <CardHistory entity_type="expense" entity_id=id />
        </div>
    }
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Kategoride oran yoksa fişin KDV oranı: KDV Oranları Tüzüğü Cetvel IV, genel oran.
const GENERAL_VAT_PERCENT: &str = "16";

/// Tutarın KDV'si, iki basamağa yuvarlanmış. `included`: tutar KDV dahil (genel toplam); KDV
/// toplamın içinden çıkar. Oran eksiyse (`-100`'de bölen sıfır) `None`.
fn vat_of(amount: Decimal, percent: Decimal, included: bool) -> Option<Decimal> {
    let base = if included {
        Decimal::ONE_HUNDRED.checked_add(percent)?
    } else {
        Decimal::ONE_HUNDRED
    };
    amount.checked_mul(percent)?.checked_div(base).map(round2)
}

/// Yeni masraf fişi (`/giderler/yeni`). "Fişi kes" fişi kaydeder ve kesinleştirir; ardından
/// fişin sayfası açılır (belge eki oradan eklenir).
///
/// `replaces`: düzeltme (`/giderler/yeni?duzelt={id}`). Form o fişin değerleriyle açılır;
/// "Düzeltilmiş fişi kes" eski fişi iptal eder ve yerine bu fişi keser.
///
/// `copy_of`: "Aynısından yeni" (`/giderler/yeni?kopya={id}`). Form o fişin kategorisi,
/// açıklaması, ödeme yeri ve tutarıyla açılır; tarih bugündür, belge numarası boştur. Eski fişe
/// dokunulmaz.
#[component]
fn ExpenseEditor(
    #[prop(optional)] replaces: Option<Expense>,
    #[prop(optional)] copy_of: Option<Expense>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let unsaved = expect_context::<Unsaved>();
    let navigate = use_navigate();
    let categories = LocalResource::new(api_money::expense_categories);
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let replaces_id = replaces.as_ref().map(|e| e.id);
    let correcting = replaces_id.is_some();
    let copying = !correcting && copy_of.is_some();
    // Alanların başlangıcı: düzeltilen ya da kopyalanan fiş.
    let old = replaces.as_ref().or(copy_of.as_ref());
    let old_input = old.map(|e| &e.input);
    // Kopyada tarih ve belge numarası yenidir.
    let kept = old_input.filter(|_| correcting);
    let copied_from = old
        .filter(|_| copying)
        .map(|e| (e.id, e.input.description.clone()));
    let text = |value: Option<&String>| value.cloned().unwrap_or_default();
    let date = RwSignal::new(iso(kept.map_or_else(today, |i| i.expense_date)));
    let category = RwSignal::new(old_input.map(|i| i.category_id));
    let description = RwSignal::new(text(old_input.map(|i| &i.description)));
    let document_no = RwSignal::new(text(kept.and_then(|i| i.document_no.as_ref())));
    let on_credit = RwSignal::new(old_input.is_some_and(|i| i.payee_id.is_some()));
    let account = RwSignal::new(old_input.and_then(|i| i.money_account_id));
    let supplier = RwSignal::new(old.and_then(|e| {
        Some(PartyChoice {
            id: e.input.payee_id?,
            name: e.payee_name.clone().unwrap_or_default(),
            currency: None,
        })
    }));
    // `/giderler/yeni?prim={kategori}` (Personel sayfasındaki prim düğmeleri): kategori seçili
    // gelir, kutu yalnız prim kategorilerini (personel maliyetine sayılanlar) gösterir. Böyle
    // kategori yoksa hepsi kalır.
    let asked =
        use_query_map().with_untracked(|q| q.get_str("prim").map(|id| id.parse::<Uuid>().ok()));
    let premium = !correcting && !copying && asked.is_some();
    let asked_category = asked.flatten();
    // Prim fişinin personeli: `&personel={kimlik}` (personelin sayfasındaki prim düğmeleri) ya da
    // düzeltilen fişteki personel. "Personel" alanı yalnız prim kategorisinde çıkar.
    let asked_employee = use_query_map()
        .with_untracked(|q| q.get_str("personel").and_then(|id| id.parse::<Uuid>().ok()))
        .filter(|_| premium);
    let employee = RwSignal::new(old_input.and_then(|i| i.employee_id).or(asked_employee));
    // Personel listesini yalnız "Personel ve maaş" izni olan alır; izni olmayana alan çıkmaz
    // (düzeltilen fişin personeli yerinde kalır).
    let can_payroll = can(Permission::PayrollManage);
    let employees = LocalResource::new(move || {
        let allowed = can_payroll.get();
        async move {
            if allowed {
                api_money::employees().await.unwrap_or_default()
            } else {
                Vec::new()
            }
        }
    });
    // Seçili kategori prim kategorisi mi (personel maliyetine sayılır).
    let premium_category = Signal::derive(move || {
        let chosen = category.get();
        categories
            .get()
            .and_then(Result::ok)
            .unwrap_or_default()
            .iter()
            .any(|c| Some(c.id) == chosen && c.input.personnel_cost)
    });
    let show_employee = Signal::derive(move || {
        premium_category.get() && !employees.get().unwrap_or_default().is_empty()
    });
    let currency = RwSignal::new(old_input.map_or(Currency::Try, |i| i.currency));
    // Para birimi etkin hesapların para birimiyle başlar; kullanıcı seçtiyse (ya da fişten
    // geldiyse) dokunulmaz. Prim fişi TL başlar: primler, maaşlar gibi, TL ödenir.
    let currency_chosen = RwSignal::new(correcting || copying || premium);
    Effect::new(move |_| {
        let list = account_list.get();
        if !currency_chosen.get_untracked()
            && let Some(usual) = usual_currency(&list)
        {
            currency.set(usual);
        }
    });
    // Yazılan tutar: KDV dahilse faturanın genel toplamı (yekün), değilse KDV hariç tutar.
    // Düzeltmede fişin genel toplamı gelir. KDV tutarı yalnız elle yazılmışsa (oranla hesaplanandan
    // farklıysa) kutuya gelir: boş kutu tutar değişince KDV'yi yeniden hesaplar.
    let old_vat = old.map(|e| e.gross_amount - e.input.net_amount);
    let typed_vat = old.zip(old_vat).and_then(|(e, vat)| {
        (vat_of(e.gross_amount, e.input.vat_percent, true) != Some(vat)).then_some(vat)
    });
    let amount_text = RwSignal::new(
        old.map(|e| format::decimal(e.gross_amount, 2))
            .unwrap_or_default(),
    );
    let vat_included = RwSignal::new(true);
    let vat_percent = RwSignal::new(old_input.map_or_else(
        || GENERAL_VAT_PERCENT.to_owned(),
        |i| format::percent(i.vat_percent),
    ));
    let vat_amount = RwSignal::new(
        typed_vat
            .map(|vat| format::decimal(vat, 2))
            .unwrap_or_default(),
    );
    let vat_deductible = RwSignal::new(old_input.is_none_or(|i| i.vat_deductible));
    let notes = RwSignal::new(text(old_input.and_then(|i| i.notes.as_ref())));
    let busy = RwSignal::new(false);
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    // Fişin kimliği sayfa açılırken bir kez üretilir: tekrar gönderim ikinci fiş açmaz.
    let id = Uuid::now_v7();

    // Para birimi değişince başka para birimindeki hesap seçili kalmasın. Hesaplar yüklenmeden
    // karar verilmez: düzeltmede hesap fişten seçili gelir.
    Effect::new(move || {
        let code = currency.get();
        let Some(chosen) = account.get_untracked() else {
            return;
        };
        let fits = account_list.with(|list| {
            list.is_empty()
                || list
                    .iter()
                    .any(|a| a.id == chosen && a.fields.currency == code)
        });
        if !fits {
            account.set(None);
        }
    });

    let computed_vat = move || {
        let typed = amount(&amount_text.get())?;
        let percent = amount(&vat_percent.get()).unwrap_or_default();
        vat_of(typed, percent, vat_included.get())
    };
    // KDV hariç tutar, KDV ve toplam.
    let split = move || {
        let typed = amount(&amount_text.get())?;
        let vat = amount(&vat_amount.get())
            .or_else(computed_vat)
            .unwrap_or_default();
        Some(if vat_included.get() {
            (typed - vat, vat, typed)
        } else {
            (typed, vat, typed + vat)
        })
    };
    // Kategori seçilince KDV oranı kategoriden gelir; kategoride oran yoksa genel oran.
    let choose_category = move |chosen: Option<Uuid>| {
        category.set(chosen);
        let rate = chosen.and_then(|id| {
            categories
                .get_untracked()
                .and_then(Result::ok)?
                .into_iter()
                .find(|c| c.id == id)?
                .input
                .vat_percent
        });
        vat_percent.set(rate.map_or_else(|| GENERAL_VAT_PERCENT.to_owned(), format::percent));
    };
    let choices = Signal::derive(move || {
        let active: Vec<ExpenseCategory> = categories
            .get()
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.input.is_active)
            .collect();
        if premium && active.iter().any(|c| c.input.personnel_cost) {
            active
                .into_iter()
                .filter(|c| c.input.personnel_cost)
                .collect()
        } else {
            active
        }
    });
    // İstenen kategori seçili gelir; istenmediyse ve tek prim kategorisi varsa o.
    Effect::new(move |_| {
        let list = choices.get();
        if !premium || category.get_untracked().is_some() {
            return;
        }
        let wanted = asked_category.filter(|id| list.iter().any(|c| c.id == *id));
        let only = match list.as_slice() {
            [only] if only.input.personnel_cost => Some(only.id),
            _ => None,
        };
        if let Some(id) = wanted.or(only) {
            choose_category(Some(id));
        }
    });

    let opened = {
        let navigate = navigate.clone();
        Callback::new(move |id: Uuid| {
            // Geri tuşu boş forma değil listeye dönsün.
            let options = NavigateOptions {
                replace: true,
                ..Default::default()
            };
            // `?kesildi=1`: fişin sayfası fotoğraf eklemeyi önerir.
            navigate(&format!("/giderler/{id}?kesildi=1"), options);
        })
    };
    // Vazgeçince düzeltmede fişin sayfasına, yeni fişte listeye dönülür.
    let cancel = move |_| {
        unsaved.dirty.set(false);
        match replaces_id {
            Some(old) => navigate(&format!("/giderler/{old}"), Default::default()),
            None => navigate(LIST, Default::default()),
        }
    };

    // Düzeltmede hiçbir alan değişmediyse fiş kesilmez: eski fiş boşuna iptal olmasın.
    let old_fields = kept.cloned();
    let unchanged = move |new: &ExpenseInput| {
        old_fields.as_ref().is_some_and(|old| {
            new.expense_date == old.expense_date
                && new.category_id == old.category_id
                && new.description == old.description
                && new.document_no == old.document_no
                && new.payee_id == old.payee_id
                && new.money_account_id == old.money_account_id
                && new.currency == old.currency
                && new.net_amount == old.net_amount
                && new.vat_percent == old.vat_percent
                && new.vat_amount.is_none_or(|vat| Some(vat) == old.vat_amount)
                && new.vat_deductible == old.vat_deductible
                && new.notes == old.notes
        })
    };

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let mut client = ClientErrors::default();
        let expense_date = parse_iso(&date.get_untracked());
        if expense_date.is_none() {
            client.add("expense_date", "Tarihi seçin.");
        }
        let category_id = category.get_untracked();
        if category_id.is_none() {
            client.add("category_id", "Kategoriyi seçin.");
        }
        let typed = client.decimal("net_amount", &amount_text.get_untracked());
        if typed.is_none() {
            client.add("net_amount", "Tutarı yazın (örnek: 1.234,56).");
        }
        let percent = client
            .decimal("vat_percent", &vat_percent.get_untracked())
            .unwrap_or_default();
        let mut vat = client.decimal("vat_amount", &vat_amount.get_untracked());
        // KDV dahil tutar: KDV toplamın içinden çıkar, KDV hariç tutar kalanıdır. KDV tutarı
        // gönderilir; sunucu KDV'yi hariç tutardan yeniden hesaplarsa kuruş farkı çıkabilir.
        let net_amount = match typed {
            Some(gross) if vat_included.get_untracked() => {
                let included = vat
                    .or_else(|| vat_of(gross, percent, true))
                    .unwrap_or_default();
                if included >= gross {
                    client.add("vat_amount", "KDV tutarı toplamdan küçük olmalı.");
                }
                vat = Some(included);
                Some(gross - included)
            }
            other => other,
        };
        let (payee_id, money_account_id) = if on_credit.get_untracked() {
            let payee = supplier.get_untracked().map(|s| s.id);
            if payee.is_none() {
                client.add("payee_id", "Veresiye için tedarikçiyi seçin.");
            }
            (payee, None)
        } else {
            let chosen = account.get_untracked();
            if chosen.is_none() {
                client.add(
                    "money_account_id",
                    "Ödenen kasa ya da banka hesabını seçin.",
                );
            }
            (None, chosen)
        };
        let (Some(expense_date), Some(category_id), Some(net_amount), true) =
            (expense_date, category_id, net_amount, client.is_empty())
        else {
            general.set(Some(fix_summary(client.0.len())));
            errors.set(client.0);
            return;
        };
        let input = ExpenseInput {
            expense_date,
            category_id,
            description: description.get_untracked().trim().to_owned(),
            document_no: Some(document_no.get_untracked().trim().to_owned())
                .filter(|d| !d.is_empty()),
            payee_id,
            money_account_id,
            currency: currency.get_untracked(),
            net_amount,
            vat_percent: percent,
            vat_amount: vat,
            vat_deductible: vat_deductible.get_untracked(),
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
            // Personel yalnız prim fişine bağlanır.
            employee_id: employee
                .get_untracked()
                .filter(|_| premium_category.get_untracked()),
        };
        if unchanged(&input) {
            errors.clear();
            general.set(Some(
                "Hiçbir alanı değiştirmediniz. Yanlış alanı düzeltin ya da \"Vazgeç\"e basın."
                    .to_owned(),
            ));
            return;
        }
        busy.set(true);
        errors.clear();
        general.set(None);
        spawn_local(async move {
            match api_money::save_expense(id, &input, replaces_id).await {
                Ok(expense) => {
                    unsaved.dirty.set(false);
                    toasts.show(if correcting {
                        "Masraf fişi düzeltildi: eski fiş iptal edildi, yenisi kesildi."
                    } else {
                        "Masraf fişi kesildi."
                    });
                    opened.run(expense.id);
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <UnsavedGuard>
            // Prim fişi "Personel" sayfasından açılır; oraya döner.
            {if premium {
                view! { <BackLink href="/personel" label="Personel" /> }
            } else {
                view! { <BackLink href=LIST label="Giderler" /> }
            }}
            <div class="flex flex-wrap items-center justify-between gap-3">
                <h1 class="text-xl font-semibold">
                    {if correcting {
                        "Masraf fişini düzelt"
                    } else if premium {
                        "Yeni prim fişi"
                    } else {
                        "Yeni masraf fişi"
                    }}
                </h1>
            </div>
            {copied_from.map(|(source_id, title)| view! {
                <p class=crate::sales_invoice::COPY_NOTE data-kopya="">
                    <A href=format!("/giderler/{source_id}") attr:class="font-medium text-sky-800 hover:underline">{title}</A>
                    " fişinin kopyası. Kategori, ödeme yeri ve tutar aynıdır; tarih bugündür. Tutarı ve belge numarasını denetleyin, sonra fişi kesin."
                </p>
            })}
            <p class=LEAD>
                {if correcting {
                    "Yanlış alanı düzeltin, sonra \"Düzeltilmiş fişi kes\"e basın. Eski fiş iptal edilir ve yerine bu fiş kesilir; belge ekleri yeni fişe geçer."
                } else if premium {
                    "Sigorta ya da ihtiyat sandığı primi masraf fişiyle girilir: kategoriyi kontrol edin, tutarı yazın. Fiş kesilince kesinleşir; \"Personel\" sayfasındaki \"Girilen primler\" listesinde ve \"Giderler\" sayfasında görünür. Yanlış yazdıysanız, fişin sayfasındaki \"Düzelt\" ile düzeltirsiniz."
                } else {
                    "Fiş kesilince kesinleşir. Yanlış yazdıysanız, fişin sayfasındaki \"Düzelt\" ile düzeltirsiniz. \"Fişi kes\"ten sonra fişin sayfası açılır; faturanın ya da fişin fotoğrafını orada ekleyin."
                }}
            </p>
            <form novalidate on:submit=submit>
                <section class="mt-4 grid max-w-3xl grid-cols-1 gap-4 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-2">
                    <Field label="Tarih" error=errors.get("expense_date")>
                        <input
                            type="date"
                            class=INPUT
                            bind:value=date
                            aria-invalid=errors.invalid("expense_date")
                        />
                    </Field>
                    <DateWarnings date=date currency=currency class="order-last col-span-full" />
                    <Field
                        label="Kategori"
                        error=errors.get("category_id")
                        hint=premium.then_some("Yalnız prim kategorileri")
                    >
                        <select
                            class=INPUT
                            aria-invalid=errors.invalid("category_id")
                            on:change=move |event| choose_category(event_target_value(&event).parse().ok())
                        >
                            <option value="" selected=move || category.with(Option::is_none)>"Seçin"</option>
                            {move || {
                                choices
                                    .get()
                                    .into_iter()
                                    .map(|c| {
                                        let id = c.id;
                                        view! {
                                            <option
                                                value=id.to_string()
                                                selected=move || category.get() == Some(id)
                                            >
                                                {c.input.name}
                                            </option>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </select>
                    </Field>
                    <Show when=move || show_employee.get()>
                        <Field
                            label="Personel"
                            error=errors.get("employee_id")
                            hint="Primin kimin için olduğu. Fiş bu personelin sayfasında da görünür. Birkaç kişinin primi tek fişteyse boş bırakın."
                            class="sm:col-span-2"
                        >
                            <select
                                class=INPUT
                                aria-invalid=errors.invalid("employee_id")
                                on:change=move |event| employee.set(event_target_value(&event).parse().ok())
                            >
                                <option value="" selected=move || employee.with(Option::is_none)>
                                    "Seçilmedi"
                                </option>
                                {move || {
                                    employees
                                        .get()
                                        .unwrap_or_default()
                                        .into_iter()
                                        .filter(|e| e.input.is_active || employee.get() == Some(e.id))
                                        .map(|e| {
                                            let id = e.id;
                                            view! {
                                                <option
                                                    value=id.to_string()
                                                    selected=move || employee.get() == Some(id)
                                                >
                                                    {e.input.name}
                                                </option>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </select>
                        </Field>
                    </Show>
                    <TextField
                        label="Açıklama"
                        value=description
                        errors
                        field="description"
                        max_length=200
                        hint=if premium { "Ör. Kasım 2026 primi" } else { "Ör. Kasım kirası" }
                        class="sm:col-span-2"
                    />
                    <Field label="Ödeme" error=no_error()>
                        <select
                            class=INPUT
                            on:change=move |event| on_credit.set(event_target_value(&event) == "credit")
                        >
                            <option value="cash" selected=move || !on_credit.get()>
                                "Peşin (kasa/banka)"
                            </option>
                            <option value="credit" selected=move || on_credit.get()>
                                "Veresiye (tedarikçiye borç)"
                            </option>
                        </select>
                    </Field>
                    <Show
                        when=move || on_credit.get()
                        fallback=move || {
                            view! {
                                <AccountSelect
                                    label="Ödenen hesap"
                                    accounts=account_list
                                    selected=account
                                    filter=Callback::new(move |a: MoneyAccount| {
                                        a.fields.currency == currency.get()
                                    })
                                    error=errors.get("money_account_id")
                                    money_in=true
                                />
                            }
                        }
                    >
                        <PartyPicker
                            label="Tedarikçi"
                            role=PartyRole::Supplier
                            selected=supplier
                            error=errors.get("payee_id")
                        />
                    </Show>
                    <div on:change=move |_| currency_chosen.set(true)>
                        <CurrencySelect label="Para birimi" selected=currency />
                    </div>
                    <TextField label="Belge no" value=document_no errors field="document_no" max_length=50 />
                    <Field label="Tutar" error=errors.get("net_amount") hint="Faturadaki tutar">
                        <div class="flex gap-2">
                            <input
                                type="text"
                                inputmode="decimal"
                                autocomplete="off"
                                aria-label="Tutar"
                                class=sized_input("min-w-0 flex-1 text-right tabular-nums")
                                bind:value=amount_text
                                aria-invalid=errors.invalid("net_amount")
                            />
                            <select
                                class=sized_input("w-32 shrink-0")
                                aria-label="Tutarın KDV'si"
                                on:change=move |event| vat_included.set(event_target_value(&event) == "included")
                            >
                                <option value="included" selected=move || vat_included.get()>"KDV dahil"</option>
                                <option value="excluded" selected=move || !vat_included.get()>"KDV hariç"</option>
                            </select>
                        </div>
                    </Field>
                    <div class="grid grid-cols-2 gap-2">
                        <TextField
                            label="KDV %"
                            value=vat_percent
                            errors
                            field="vat_percent"
                            input_mode="decimal"
                            numeric=true
                            hint="Kategoriden gelir"
                        />
                        <Field label="KDV tutarı" error=errors.get("vat_amount") hint="Boşsa hesaplanır">
                            <input
                                type="text"
                                inputmode="decimal"
                                autocomplete="off"
                                class=format!("{INPUT} text-right tabular-nums")
                                bind:value=vat_amount
                                aria-invalid=errors.invalid("vat_amount")
                                placeholder=move || {
                                    computed_vat().map(|v| format::decimal(v, 2)).unwrap_or_default()
                                }
                            />
                        </Field>
                    </div>
                    <label class="flex items-center gap-2 text-sm sm:col-span-2">
                        <input
                            type="checkbox"
                            class="h-4 w-4 rounded border-slate-300"
                            prop:checked=move || !vat_deductible.get()
                            on:change=move |event| vat_deductible.set(!event_target_checked(&event))
                        />
                        "KDV indirilmez (gidere eklenir)"
                    </label>
                    <TextField
                        label="Not"
                        value=notes
                        errors
                        field="notes"
                        max_length=1000
                        class="sm:col-span-2"
                    />
                </section>
                <section class="mt-4 max-w-3xl space-y-2">
                    {move || {
                        split()
                            .map(|(net, vat, gross)| {
                                let code = currency.get();
                                view! {
                                    <p class="text-right text-sm text-slate-600 tabular-nums">
                                        {format!("KDV hariç: {} · KDV: {}", money(net, code), money(vat, code))}
                                    </p>
                                    <p class="text-right text-sm font-semibold tabular-nums">
                                        {format!("Toplam: {}", money(gross, code))}
                                    </p>
                                }
                            })
                    }}
                    <ErrorAlert message=general />
                </section>
                <div class=ACTION_BAR>
                    <button type="button" class=SECONDARY_BUTTON on:click=cancel>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        {move || match (busy.get(), correcting) {
                            (true, _) => "Kesiliyor…",
                            (false, true) => "Düzeltilmiş fişi kes",
                            (false, false) => "Fişi kes",
                        }}
                    </button>
                </div>
            </form>
        </UnsavedGuard>
    }
}

// ---------------------------------------------------------------------------
// Kategoriler
// ---------------------------------------------------------------------------

/// Açık kategori formu: listede aynı anda yalnızca biri.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Editing {
    New,
    Existing(Uuid),
}

#[component]
fn Categories() -> impl IntoView {
    let rows = LocalResource::new(api_money::expense_categories);
    let accounts = LocalResource::new(api_money::expense_accounts);
    let options = Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let editing = RwSignal::new(None::<Editing>);
    let done = Callback::new(move |()| {
        editing.set(None);
        rows.refetch();
    });
    let close = Callback::new(move |()| editing.set(None));
    view! {
        <div class="mt-4 flex flex-wrap items-start justify-between gap-3">
            <div class="min-w-0 flex-1 basis-64">
                <p class="max-w-2xl text-sm text-slate-600">
                    "Masraf fişinde seçilen gider türleri. Her kategori, giderin muhasebede yazılacağı hesaba bağlıdır; kullanılmayan kategori pasife alınır."
                </p>
                // Kategorilerin hesapları müşavir içindir: kartlarda değil, bu satırda.
                {move || {
                    let mapping = rows
                        .get()
                        .and_then(Result::ok)
                        .map(|list| {
                            list.iter()
                                .map(|c| format!("{}: {} {}", c.input.name, c.account_code, c.account_name))
                                .collect::<Vec<_>>()
                                .join(" · ")
                        })
                        .filter(|text| !text.is_empty())
                        .map(|text| format!(" Kategorilerin hesapları: {text}."))
                        .unwrap_or_default();
                    view! {
                        <AccountantNote text=format!(
                            "Kategorinin fişi, bağlı olduğu hesaba borç yazılır: gider hesapları (770 Genel Yönetim Giderleri, 760 Pazarlama Satış ve Dağıtım Giderleri gibi) ya da demirbaş alımında 255 Demirbaşlar. Hesap değişirse yeni fişler yeni hesaba yazılır, eski fişler değişmez.{mapping}"
                        ) />
                    }
                }}
            </div>
            <button type="button" class=PRIMARY_BUTTON on:click=move |_| editing.set(Some(Editing::New))>
                "Yeni kategori"
            </button>
        </div>
        // Yeni kategori formu düğmenin altında açılır.
        <Show when=move || editing.get() == Some(Editing::New)>
            <CategoryForm current=None options on_done=done on_close=close />
        </Show>
        {move || {
            let list = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz gider kategorisi yok."
                        hint="\"Yeni kategori\" ile ilkini ekleyin; masraf fişi kategorisiz kesilemez."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Gider kategorileri">
                    {list
                        .into_iter()
                        .map(|category| view! { <CategoryRow category editing options on_done=done /> })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Listedeki kategori; "Düzenle" formu satırın altında açar.
#[component]
fn CategoryRow(
    category: ExpenseCategory,
    editing: RwSignal<Option<Editing>>,
    options: Signal<Vec<AccountOption>>,
    on_done: Callback<()>,
) -> impl IntoView {
    let id = category.id;
    let active = category.input.is_active;
    let current = category.clone();
    view! {
        <li class="rounded-xl bg-white px-4 py-3 shadow-sm">
            <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
                <div class="min-w-0 flex-1 basis-56 break-words" class=("opacity-60", !active)>
                    <span class="font-medium">{category.input.name.clone()}</span>
                    {(!active).then(|| view! { <Badge text="pasif" /> })}
                    {category
                        .input
                        .personnel_cost
                        .then(|| view! { <Badge text="personel maliyeti" /> })}
                    {category.input.vat_percent.map(|percent| {
                        view! {
                            <span class="ml-2 text-sm text-slate-500 tabular-nums">
                                {format!("KDV %{}", format::percent(percent))}
                            </span>
                        }
                    })}
                </div>
                <div class="ml-auto">
                    <IconButton
                        icon=ActionIcon::Edit
                        label="Düzenle"
                        on_click=Callback::new(move |()| editing.set(Some(Editing::Existing(id))))
                    />
                </div>
            </div>
            <Show when=move || editing.get() == Some(Editing::Existing(id))>
                <CategoryForm
                    current=Some(current.clone())
                    options
                    on_done
                    on_close=Callback::new(move |()| editing.set(None))
                />
            </Show>
        </li>
    }
}

/// Kategori ekleme ve düzenleme formu: düğmenin ya da satırın altında açılan bölüm.
#[component]
fn CategoryForm(
    current: Option<ExpenseCategory>,
    options: Signal<Vec<AccountOption>>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let creating = current.is_none();
    let id = current.as_ref().map_or_else(Uuid::now_v7, |c| c.id);
    let name = RwSignal::new(
        current
            .as_ref()
            .map(|c| c.input.name.clone())
            .unwrap_or_default(),
    );
    let account = RwSignal::new(current.as_ref().map(|c| c.input.account_id));
    let active = RwSignal::new(current.as_ref().is_none_or(|c| c.input.is_active));
    let personnel = RwSignal::new(current.as_ref().is_some_and(|c| c.input.personnel_cost));
    let vat_percent = RwSignal::new(
        current
            .as_ref()
            .and_then(|c| c.input.vat_percent)
            .map(format::percent)
            .unwrap_or_default(),
    );
    let busy = RwSignal::new(false);
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        // Bütün hatalar bir seferde.
        let mut client = ClientErrors::default();
        let name_text = name.get_untracked().trim().to_owned();
        if name_text.is_empty() {
            client.add("name", "Kategorinin adını yazın.");
        }
        let account_id = account.get_untracked();
        if account_id.is_none() {
            client.add("account_id", "Gider hesabını seçin.");
        }
        let vat = client.decimal("vat_percent", &vat_percent.get_untracked());
        if vat.is_some_and(|v| v < Decimal::ZERO || v > Decimal::ONE_HUNDRED) {
            client.add("vat_percent", "KDV oranı %0 ile %100 arasında olmalı.");
        }
        let (Some(account_id), true) = (account_id, client.is_empty()) else {
            general.set(Some(fix_summary(client.0.len())));
            errors.set(client.0);
            return;
        };
        let input = ExpenseCategoryInput {
            name: name_text,
            account_id,
            is_active: active.get_untracked(),
            personnel_cost: personnel.get_untracked(),
            vat_percent: vat,
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api_money::save_expense_category(id, &input).await {
                Ok(saved) => {
                    toasts.show(format!("Kategori kaydedildi: {}", saved.input.name));
                    on_done.run(());
                }
                Err(e) => {
                    show_save_error(&e, errors, general, Some("name"));
                    busy.set(false);
                }
            }
        });
    };
    let title = if creating {
        "Yeni kategori"
    } else {
        "Kategoriyi düzenle"
    };
    view! {
        <Panel title=title.to_owned() on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div class="grid gap-4 sm:grid-cols-2">
                    <TextField label="Ad" value=name errors field="name" max_length=100 />
                    <Field
                        label="Gider hesabı"
                        error=errors.get("account_id")
                        hint="Bu kategorinin fişleri muhasebede bu hesaba yazılır"
                    >
                        <select
                            class=INPUT
                            aria-invalid=errors.invalid("account_id")
                            on:change=move |event| account.set(event_target_value(&event).parse().ok())
                        >
                            <option value="" selected=move || account.with(Option::is_none)>"Seçin"</option>
                            {move || {
                                options
                                    .get()
                                    .into_iter()
                                    .map(|a| {
                                        let id = a.id;
                                        view! {
                                            <option
                                                value=id.to_string()
                                                selected=move || account.get() == Some(id)
                                            >
                                                {format!("{} {}", a.code, a.name)}
                                            </option>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </select>
                    </Field>
                    <TextField
                        label="KDV %"
                        value=vat_percent
                        errors
                        field="vat_percent"
                        input_mode="decimal"
                        numeric=true
                        hint="Masraf fişinde bu oran gelir; boşsa %16"
                    />
                </div>
                <Show when=move || !creating>
                    <Checkbox
                        label="Aktif"
                        checked=active
                        hint="(pasif kategori yeni fişlerde seçilemez; eski fişleri durur)"
                    />
                </Show>
                <Checkbox
                    label="Personel maliyetine sayılır"
                    checked=personnel
                    hint="(personel maliyeti raporu; ör. sosyal sigorta primleri)"
                />
                <ErrorAlert message=general />
                <FormActions busy on_cancel=on_close />
            </form>
        </Panel>
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::vat_of;

    #[test]
    fn vat_comes_out_of_a_total_that_includes_it() {
        // Yemek faturası: 1.890 TL, KDV %5 dahil → KDV 90, KDV hariç 1.800.
        assert_eq!(vat_of(dec!(1890), dec!(5), true), Some(dec!(90)));
        // Akaryakıt: 3.450 TL, %10 dahil → 313,636… → 313,64.
        assert_eq!(vat_of(dec!(3450), dec!(10), true), Some(dec!(313.64)));
        assert_eq!(vat_of(dec!(3450), dec!(0), true), Some(dec!(0)));
    }

    #[test]
    fn vat_is_added_to_a_total_that_excludes_it() {
        assert_eq!(vat_of(dec!(1000), dec!(16), false), Some(dec!(160)));
        assert_eq!(vat_of(dec!(0.09), dec!(5), false), Some(dec!(0)));
    }

    #[test]
    fn a_minus_hundred_rate_does_not_divide_by_zero() {
        assert_eq!(vat_of(dec!(100), dec!(-100), true), None);
    }
}
