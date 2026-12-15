//! Cari kartları: müşteriler ve tedarikçiler (PLAN.md 6.2).
//! `/cariler` kartlarla liste (bakiye, iletişim, koşullar); `/cariler/{id}` carinin sayfası (bakiye, borç/alacak, son
//! işlemler, kart bilgileri); `/cariler/{id}/duzenle` ve `/cariler/yeni` kart formu.
//! Pencere (modal) yok: her şey kendi sayfasında açılır, telefonda da tam ekran kullanılır.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

use dirhem_api_types::{
    CreditLimit, CurrencyBalance, Lookups, Party, PartyAccount, PartyBalance, PartyInput,
    PartySummary, PaymentDirection, Permission, SupplierOrigin, SupplierPaymentTerms,
};
use dirhem_domain::aging::{self, AgingStatus};
use dirhem_domain::format::{self, turkish_cmp};
use dirhem_domain::reminders::tel_link;
use dirhem_domain::{Currency, checks};
use leptos::ev::SubmitEvent;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::Decimal;
use time::Date;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_money;
use crate::buying_ui::today;
use crate::customer_prices::CustomerPrices;
use crate::history::CardHistory;
use crate::money_ui::{fix_summary, method_label, money, source_label, source_link};
use crate::ui::{
    AccountantNote, ActionIcon, BackLink, Badge, Checkbox, ClientErrors, ErrorAlert, Field,
    FormActions, FormErrors, INPUT, IconLink, LoadError, PageHeader, TextArea, TextField, Toasts,
    Tone, Unsaved, UnsavedGuard, can, grouped_iban, optional_text, show_save_error,
};

/// Sunucunun tek seferde döndürdüğü en çok kayıt.
const LIST_LIMIT: usize = 500;

/// Kart listesinin sırası.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Order {
    #[default]
    Name,
    Term,
    Currency,
    /// En eski açık faturası en eski olan önce; açık faturası olmayanlar sonda.
    Oldest,
}

/// Bakiyeye göre süzgeç.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum BalanceFilter {
    #[default]
    All,
    /// Bir para biriminde artı bakiyesi olan cariler.
    TheyOwe,
    /// Bir para biriminde eksi bakiyesi olan cariler.
    WeOwe,
}

impl BalanceFilter {
    fn matches(self, balance: Option<&PartyBalance>) -> bool {
        let any = |test: fn(&Decimal) -> bool| {
            balance.is_some_and(|b| b.balances.iter().any(|c| test(&c.amount)))
        };
        match self {
            Self::All => true,
            Self::TheyOwe => any(|amount| *amount > Decimal::ZERO),
            Self::WeOwe => any(|amount| *amount < Decimal::ZERO),
        }
    }

    /// Sıralamada ve kartta kullanılan açık faturalar: süzgeç alacaksa yalnız satış, borçsa
    /// yalnız alış tarafı.
    fn sides(self) -> (bool, bool) {
        match self {
            Self::All => (true, true),
            Self::TheyOwe => (true, false),
            Self::WeOwe => (false, true),
        }
    }

    /// Süzgecin tarafındaki en eski açık faturanın tarihi.
    fn oldest(self, balance: Option<&PartyBalance>) -> Option<Date> {
        let balance = balance?;
        let (receivable, payable) = self.sides();
        let receivable = balance.oldest_receivable.filter(|_| receivable);
        let payable = balance.oldest_payable.filter(|_| payable);
        receivable.into_iter().chain(payable).min()
    }
}

/// Listenin süzgeçleri. Sayfadan çıkınca da saklanır: carinin sayfasından listeye dönünce
/// arama yeniden yazılmasın.
#[derive(Clone, Default)]
struct ListFilter {
    search: String,
    role: PartyRole,
    show_inactive: bool,
    balance: BalanceFilter,
    order: Order,
}

thread_local! {
    static FILTER: RefCell<ListFilter> = RefCell::default();
}

/// Listenin adresi; carinin sayfasından dönüş buraya.
const LIST: &str = "/cariler";

/// Kartın adı carinin sayfasını açar; bağlantı bütün kartı kaplar (sağdaki ikonlar üstte kalır).
const CARD_LINK: &str = "font-medium text-slate-900 hover:text-sky-800 after:absolute after:inset-0 after:rounded-xl focus-visible:outline-none focus-visible:after:ring-2 focus-visible:after:ring-sky-600";

/// Metin bağlantısı.
const LINK: &str = "text-sky-800 hover:underline";

/// Bilgi kutusu (yükleniyor, boş liste, hata).
const NOTE_BOX: &str = "mt-4 rounded-xl bg-white px-4 py-6 text-center text-slate-500 shadow-sm";

#[component]
pub fn Parties() -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let navigate = use_navigate();

    let start = FILTER.with(|f| f.borrow().clone());
    let search = RwSignal::new(start.search);
    let role = RwSignal::new(start.role);
    let show_inactive = RwSignal::new(start.show_inactive);
    let balance_filter = RwSignal::new(start.balance);
    let order = RwSignal::new(start.order);
    Effect::new(move || {
        let filter = ListFilter {
            search: search.get(),
            role: role.get(),
            show_inactive: show_inactive.get(),
            balance: balance_filter.get(),
            order: order.get(),
        };
        FILTER.with(|f| *f.borrow_mut() = filter);
    });
    let parties = LocalResource::new(move || {
        let search = search.get();
        let role = role.get();
        let include_inactive = show_inactive.get();
        async move { api::parties(search, role, include_inactive).await }
    });
    // Bakiyeler tek istekle gelir; yalnız bakiyesi olan cariler listededir.
    let balances = LocalResource::new(api_money::party_balances);

    let role_button = move |value: PartyRole, label: &'static str| {
        view! {
            <button
                type="button"
                class="px-3 py-1.5 text-sm font-medium first:rounded-l-lg last:rounded-r-lg"
                class=("bg-sky-700", move || role.get() == value)
                class=("text-white", move || role.get() == value)
                class=("bg-white", move || role.get() != value)
                class=("hover:bg-slate-50", move || role.get() != value)
                aria-pressed=move || if role.get() == value { "true" } else { "false" }
                on:click=move |_| role.set(value)
            >
                {label}
            </button>
        }
    };

    view! {
        <PageHeader
            title="Cariler"
            lead="Müşteri ve tedarikçi kartları. Karta tıklayınca carinin hesabı açılır; sağdaki simgeler arama, ekstre, tahsilat ya da ödeme ve düzenleme içindir."
            action="Yeni cari"
            show_action=can_edit
            on_action=Callback::new(move |()| navigate("/cariler/yeni", Default::default()))
        />

        <div class="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2">
            <input
                type="search"
                placeholder="Unvan, vergi no ya da telefon"
                aria-label="Cari ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-sm")
            />
            <div
                role="group"
                aria-label="Cari türü"
                class="inline-flex divide-x divide-slate-300 rounded-lg border border-slate-300"
            >
                {role_button(PartyRole::All, "Tümü")}
                {role_button(PartyRole::Customer, "Müşteriler")}
                {role_button(PartyRole::Supplier, "Tedarikçiler")}
            </div>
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
                "Bakiye"
                <select
                    class="rounded-lg border border-slate-300 bg-white px-2 py-1.5 text-sm"
                    on:change=move |event| {
                        balance_filter
                            .set(
                                match event_target_value(&event).as_str() {
                                    "alacak" => BalanceFilter::TheyOwe,
                                    "borc" => BalanceFilter::WeOwe,
                                    _ => BalanceFilter::All,
                                },
                            );
                    }
                >
                    <option value="hepsi" selected=move || balance_filter.get() == BalanceFilter::All>
                        "Tümü"
                    </option>
                    <option
                        value="alacak"
                        selected=move || balance_filter.get() == BalanceFilter::TheyOwe
                    >
                        "Bize borçlu"
                    </option>
                    <option value="borc" selected=move || balance_filter.get() == BalanceFilter::WeOwe>
                        "Biz borçluyuz"
                    </option>
                </select>
            </label>
            <label class="flex items-center gap-2 text-sm text-slate-700">
                "Sıra"
                <select
                    class="rounded-lg border border-slate-300 bg-white px-2 py-1.5 text-sm"
                    on:change=move |event| {
                        order
                            .set(
                                match event_target_value(&event).as_str() {
                                    "vade" => Order::Term,
                                    "para" => Order::Currency,
                                    "eski-borc" => Order::Oldest,
                                    _ => Order::Name,
                                },
                            );
                    }
                >
                    <option value="unvan" selected=move || order.get() == Order::Name>"Unvan"</option>
                    <option value="vade" selected=move || order.get() == Order::Term>"Vade"</option>
                    <option value="para" selected=move || order.get() == Order::Currency>
                        "Para birimi"
                    </option>
                    <option value="eski-borc" selected=move || order.get() == Order::Oldest>
                        "En eski borç"
                    </option>
                </select>
            </label>
        </div>

        {move || {
            let mut rows = match parties.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                Some(Ok(rows)) => rows,
            };
            let filter = balance_filter.get();
            let order = order.get();
            // Bakiyeler gelmeden kartlar görünür; gelince bakiye satırı eklenir. Hata olursa
            // (yetki, bağlantı) kartlar bakiyesiz kalır. Bakiyeye göre süzgeç ya da sıra
            // seçiliyse liste bakiyeleri bekler.
            let balance_of: Option<HashMap<Uuid, PartyBalance>> = match balances.get() {
                Some(Ok(list)) => Some(list.into_iter().map(|b| (b.party_id, b)).collect()),
                Some(Err(error)) if filter != BalanceFilter::All || order == Order::Oldest => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                None if filter != BalanceFilter::All || order == Order::Oldest => {
                    return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any();
                }
                _ => None,
            };
            let balance = |id: &Uuid| balance_of.as_ref().and_then(|all| all.get(id));
            rows.retain(|party| filter.matches(balance(&party.id)));
            rows.sort_by(|a, b| {
                let (a_id, b_id) = (a.id, b.id);
                let (a, b) = (&a.fields, &b.fields);
                let by_name = turkish_cmp(&a.name, &b.name);
                match order {
                    Order::Name => by_name,
                    Order::Term => a.payment_term_days.cmp(&b.payment_term_days).then(by_name),
                    Order::Currency => a
                        .default_currency
                        .map(|c| c.code())
                        .cmp(&b.default_currency.map(|c| c.code()))
                        .then(by_name),
                    // Açık faturası olmayan (`None`) sona gider.
                    Order::Oldest => {
                        let key = |id: Uuid| {
                            let date = filter.oldest(balance(&id));
                            (date.is_none(), date)
                        };
                        key(a_id).cmp(&key(b_id)).then(by_name)
                    }
                }
            });
            if rows.is_empty() {
                let searched = !search.with(|s| s.trim().is_empty());
                let text = match (filter, searched) {
                    (_, true) => format!("\"{}\" için cari bulunamadı.", search.get().trim()),
                    (BalanceFilter::All, false) => "Cari yok.".to_owned(),
                    (BalanceFilter::TheyOwe, false) => "Bize borçlu cari yok.".to_owned(),
                    (BalanceFilter::WeOwe, false) => "Borçlu olduğumuz cari yok.".to_owned(),
                };
                return view! { <p class=NOTE_BOX>{text}</p> }.into_any();
            }
            let count = if rows.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} cari gösteriliyor; aramayı daraltın.")
            } else {
                format!("{} cari", rows.len())
            };
            let today = today();
            view! {
                <ul class="mt-4 grid gap-2 lg:grid-cols-2" aria-label="Cariler">
                    {rows
                        .into_iter()
                        .map(|party| {
                            let found = balance(&party.id);
                            let balances = balance_of
                                .as_ref()
                                .map(|_| found.map(|b| b.balances.clone()).unwrap_or_default());
                            let oldest = oldest_lines(filter, found, today);
                            view! { <PartyCard party balances oldest can_edit /> }
                        })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-600">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Kartta en eski açık faturanın satırı: ad, tarih ile gün ve bekleme gününe göre renk.
struct OldestLine {
    label: String,
    when: String,
    tone: &'static str,
}

/// Carinin en eski açık faturaları, süzgecin tarafında. İki taraf da varsa satırlar "satış" ve
/// "alış" diye ayrılır.
fn oldest_lines(
    filter: BalanceFilter,
    balance: Option<&PartyBalance>,
    today: Date,
) -> Vec<OldestLine> {
    let Some(balance) = balance else {
        return Vec::new();
    };
    let (receivable, payable) = filter.sides();
    let sides: Vec<(&str, Date)> = [
        balance
            .oldest_receivable
            .filter(|_| receivable)
            .map(|d| ("satış", d)),
        balance
            .oldest_payable
            .filter(|_| payable)
            .map(|d| ("alış", d)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let both = sides.len() > 1;
    sides
        .into_iter()
        .map(|(kind, date)| {
            let days = aging::waiting_days(date, today);
            let what = if both {
                format!("En eski açık {kind} faturası")
            } else {
                "En eski açık fatura".to_owned()
            };
            let tone = match AgingStatus::from_waiting_days(days) {
                AgingStatus::Waiting => "text-slate-600",
                AgingStatus::Attention => "text-amber-800",
                AgingStatus::Late => "text-orange-800",
                AgingStatus::Critical => "text-red-700",
            };
            OldestLine {
                label: format!("{what}:"),
                when: format!("{} · {days} gün", format::date(date)),
                tone,
            }
        })
        .collect()
}

/// Listedeki cari: solda ad, bakiye ve kısa bilgiler; sağda yapılabilecek işlemler.
/// `balances`: `None` bakiyeler henüz gelmedi, boş liste carinin bakiyesi yok.
/// `oldest`: en eski açık faturanın satırları.
#[component]
fn PartyCard(
    party: Party,
    balances: Option<Vec<CurrencyBalance>>,
    oldest: Vec<OldestLine>,
    #[prop(into)] can_edit: Signal<bool>,
) -> impl IntoView {
    let id = party.id;
    let fields = party.fields;
    let inactive = !fields.is_active;
    let name = fields.name.clone();
    let join =
        |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let contact = join(vec![fields.phone.clone(), fields.email.clone()]);
    let terms = join(vec![
        fields.tax_no.as_ref().map(|no| format!("VN {no}")),
        fields.default_currency.map(|c| c.to_string()),
        fields
            .payment_term_days
            .map(|days| format!("{days} gün vade")),
    ]);
    let line = |text: String| {
        (!text.is_empty()).then(|| view! { <p class="mt-0.5 text-sm text-slate-600">{text}</p> })
    };

    view! {
        <li
            class="relative flex items-start gap-2 rounded-xl bg-white py-2 pl-4 pr-2 shadow-sm hover:ring-1 hover:ring-slate-200"
            class=("opacity-60", inactive)
        >
            <div class="min-w-0 flex-1 break-words py-1.5">
                <A href=format!("/cariler/{id}") attr:class=CARD_LINK>{name}</A>
                {fields.is_customer.then(|| view! { <Badge text="müşteri" tone=Tone::Info /> })}
                {fields.is_supplier.then(|| view! { <Badge text="tedarikçi" tone=Tone::Warning /> })}
                {inactive.then(|| view! { <Badge text="pasif" /> })}
                {balances.map(|balances| view! { <CardBalance balances /> })}
                {oldest
                    .into_iter()
                    .map(|line| {
                        view! {
                            <p class=format!("mt-0.5 text-sm {}", line.tone)>
                                {line.label}
                                " "
                                <span class="whitespace-nowrap">{line.when}</span>
                            </p>
                        }
                    })
                    .collect_view()}
                {line(contact)}
                {line(terms)}
            </div>
            // İkonlar adın kapladığı bağlantının üstünde; telefonda üçerli satırlara sarılır.
            <div class="relative z-10 flex max-w-[7.5rem] shrink-0 flex-wrap justify-end sm:max-w-none">
                <PartyActions id fields=fields.clone() can_edit with_text=false />
            </div>
        </li>
    }
}

/// Karttaki bakiye satırı: para birimi başına tutar ve kimin borçlu olduğu.
#[component]
fn CardBalance(balances: Vec<CurrencyBalance>) -> impl IntoView {
    if balances.is_empty() {
        return view! { <p class="mt-0.5 text-sm text-slate-500">"Bakiye yok"</p> }.into_any();
    }
    view! {
        <p class="mt-0.5 flex flex-wrap gap-x-4 text-sm" aria-label="Bakiye">
            {balances
                .into_iter()
                .map(|balance| {
                    let (state, tone) = if balance.amount > Decimal::ZERO {
                        ("bize borçlu", "text-slate-600")
                    } else {
                        ("biz borçluyuz", "text-amber-800")
                    };
                    view! {
                        <span>
                            <span class="whitespace-nowrap font-semibold tabular-nums text-slate-900">
                                {money(balance.amount.abs(), balance.currency)}
                            </span>
                            " "
                            <span class=tone>{state}</span>
                        </span>
                    }
                })
                .collect_view()}
        </p>
    }
        .into_any()
}

/// Carinin işlemleri: arama, ekstre, tahsilat/ödeme, eski faturalar (sayfada), düzenleme.
#[component]
fn PartyActions(
    id: Uuid,
    fields: PartyInput,
    #[prop(into)] can_edit: Signal<bool>,
    /// Carinin kendi sayfası: ikonların yanında adı yazar, "Eski faturalar" da çıkar.
    with_text: bool,
) -> impl IntoView {
    let text = move |label: &str| with_text.then(|| label.to_owned());
    // Pasif cari yeni belgelerde görünmez: tahsilat ve ödeme önerilmez.
    let active = fields.is_active;
    view! {
        {fields
            .phone
            .clone()
            .map(|phone| {
                view! {
                    <IconLink
                        icon=ActionIcon::Phone
                        label=format!("Ara: {phone}")
                        href=tel_link(&phone)
                        text=text("Ara")
                    />
                }
            })}
        <IconLink
            icon=ActionIcon::Statement
            label="Ekstre"
            href=format!("/vade?ekstre={id}")
            text=text("Ekstre")
        />
        {(active && fields.is_customer)
            .then(|| {
                view! {
                    <IconLink
                        icon=ActionIcon::Collect
                        label="Tahsilat gir"
                        href=format!("/tahsilat/yeni?cari={id}")
                        text=text("Tahsilat")
                    />
                }
            })}
        {(active && fields.is_supplier)
            .then(|| {
                view! {
                    <IconLink
                        icon=ActionIcon::Pay
                        label="Ödeme gir"
                        href=format!("/odemeler/yeni?cari={id}")
                        text=text("Ödeme")
                    />
                }
            })}
        // Carinin sayfasında belge başlatma: fatura ve teklif bu müşteriyle açılır.
        {(with_text && active && fields.is_customer)
            .then(|| {
                view! {
                    <IconLink
                        icon=ActionIcon::Invoice
                        label="Fatura kes"
                        href=format!("/satis/yeni?cari={id}")
                        text=text("Fatura kes")
                    />
                    <IconLink
                        icon=ActionIcon::Quote
                        label="Teklif ver"
                        href=format!("/teklifler/yeni?cari={id}")
                        text=text("Teklif ver")
                    />
                }
            })}
        {(with_text && fields.is_customer)
            .then(|| {
                view! {
                    <IconLink
                        icon=ActionIcon::Archive
                        label="Eski faturalar"
                        href=format!("/eski-faturalar?cari={id}")
                        text=text("Eski faturalar")
                    />
                }
            })}
        {move || {
            can_edit
                .get()
                .then(|| {
                    view! {
                        <IconLink
                            icon=ActionIcon::Edit
                            label="Düzenle"
                            href=format!("/cariler/{id}/duzenle")
                            text=text("Düzenle")
                        />
                    }
                })
        }}
    }
}

/// Carinin sayfalarından hangisi.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// `/cariler/{id}`: özet (bakiye, son işlemler, kart bilgileri).
    Overview,
    /// `/cariler/{id}/duzenle`: kart formu.
    Edit,
}

/// `/cariler/yeni`, `/cariler/{id}` ya da `/cariler/{id}/duzenle`. Her adres kendi bileşeniyle
/// açılır: aramadan başka bir cariye geçince sayfa yeniden yüklenir.
#[component]
pub fn PartyPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/cariler/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let lookups = LocalResource::new(api::lookups);
    move || {
        let lookups = match lookups.get() {
            None => return view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                return view! { <LoadError message=error.message() /> }.into_any();
            }
            Some(Ok(lookups)) => lookups,
        };
        let Some(key) = key.get() else {
            return ().into_any();
        };
        if key == "yeni" {
            return view! { <PartyEditor party=None lookups /> }.into_any();
        }
        let (id, view) = match key.split_once('/') {
            None => (key.as_str(), View::Overview),
            Some((id, "duzenle")) => (id, View::Edit),
            Some(_) => ("", View::Overview),
        };
        match id.parse::<Uuid>() {
            Ok(id) => view! { <PartyLoader id view lookups /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Cari bulunamadı."</p> }.into_any(),
        }
    }
}

#[component]
fn PartyLoader(id: Uuid, view: View, lookups: Lookups) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Party, String>>);
    spawn_local(async move {
        state.set(Some(api::party(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=LIST label="Cariler" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(party)) => match view {
            View::Overview => view! { <PartyOverview party /> }.into_any(),
            View::Edit => {
                view! { <PartyEditor party=Some(party) lookups=lookups.clone() /> }.into_any()
            }
        },
    }
}

/// Sayfa başlığı ve üstünde geri bağlantısı.
#[component]
fn PageTitle(title: String, back_href: String, back_label: String) -> impl IntoView {
    view! {
        <BackLink href=back_href label=back_label />
        <h1 class="min-w-0 break-words text-xl font-semibold">{title}</h1>
    }
}

/// Beyaz kutu (bölüm).
const SECTION: &str = "mt-4 rounded-xl bg-white p-4 shadow-sm";

/// Carinin sayfası: işlemler, hesap özeti, son işlemler, kart bilgileri, anlaşmalı fiyatlar,
/// geçmiş. Düzenleme ayrı sayfada (`/cariler/{id}/duzenle`).
#[component]
fn PartyOverview(party: Party) -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let id = party.id;
    let fields = party.fields;
    let summary = RwSignal::new(None::<Result<PartySummary, String>>);
    spawn_local(async move {
        summary.set(Some(
            api_money::party_summary(id).await.map_err(|e| e.message()),
        ));
    });
    let limits = fields.credit_limits.clone();
    let is_customer = fields.is_customer;
    let name = fields.name.clone();

    view! {
        <PageTitle title=fields.name.clone() back_href=LIST.to_owned() back_label="Cariler".to_owned() />
        <div class="mt-1">
            {fields.is_customer.then(|| view! { <Badge text="müşteri" tone=Tone::Info /> })}
            {fields.is_supplier.then(|| view! { <Badge text="tedarikçi" tone=Tone::Warning /> })}
            {(!fields.is_active).then(|| view! { <Badge text="pasif" /> })}
        </div>
        <div class="mt-3 flex flex-wrap gap-2">
            <PartyActions id fields=fields.clone() can_edit with_text=true />
        </div>

        {move || match summary.get() {
            None => view! { <p class=SECTION>"Hesap özeti yükleniyor…"</p> }.into_any(),
            Some(Err(message)) => {
                view! { <LoadError message /> }.into_any()
            }
            Some(Ok(summary)) => {
                view! {
                    <SummaryView id name=name.clone() summary limits=limits.clone() is_customer />
                }
                    .into_any()
            }
        }}

        <CardDetails id fields can_edit />

        <section class=format!("{SECTION} space-y-3")>
            {is_customer.then(|| view! { <CustomerPrices customer_id=id /> })}
            <CardHistory entity_type="party" entity_id=id />
        </section>
    }
}

/// Hesap özeti: para birimi başına bakiye kartı, tahsilat/ödeme bilgisi, son işlemler.
#[component]
fn SummaryView(
    id: Uuid,
    /// Carinin adı: hareket açıklamasının sonundaki ad bu sayfada tekrarlanmaz.
    name: String,
    summary: PartySummary,
    limits: Vec<CreditLimit>,
    is_customer: bool,
) -> impl IntoView {
    if summary.accounts.is_empty() {
        return view! {
            <section class=SECTION aria-label="Hesap özeti">
                <h2 class="font-semibold">"Hesap"</h2>
                <p class="mt-1 text-sm text-slate-500">"Henüz cari hareketi yok."</p>
            </section>
        }
        .into_any();
    }
    let total = (summary.accounts.len() > 1)
        .then_some(summary.total_eur)
        .flatten();
    let advances = summary.advances;
    let cards = summary
        .accounts
        .into_iter()
        .map(|account| {
            let limit = is_customer
                .then(|| limits.iter().find(|l| l.currency == account.currency))
                .flatten()
                .map(|l| l.amount);
            // Bu para birimindeki eşlenmemiş avans: carinin verdiği (tahsilat) ve bizim
            // verdiğimiz (ödeme).
            let advance = |direction: PaymentDirection| {
                advances
                    .iter()
                    .filter(|a| a.currency == account.currency && a.direction == direction)
                    .map(|a| a.unapplied)
                    .sum::<Decimal>()
            };
            let advance_in = advance(PaymentDirection::In);
            let advance_out = advance(PaymentDirection::Out);
            view! { <AccountCard party=id account limit advance_in advance_out /> }
        })
        .collect_view();

    let mut facts: Vec<AnyView> = Vec::new();
    if let Some(total) = total {
        facts.push(
            view! {
                <li>
                    "Toplam bakiye (bugünün kuruyla): "
                    <span class="font-medium tabular-nums">{money(total, Currency::Eur)}</span>
                </li>
            }
            .into_any(),
        );
    }
    for (label, payment) in [
        ("Son tahsilat", summary.last_collection),
        ("Son ödeme", summary.last_disbursement),
    ] {
        if let Some(payment) = payment {
            let text = format!(
                "{} · {} · {}",
                format::date(payment.payment_date),
                money(payment.amount, payment.currency),
                method_label(payment.method)
            );
            facts.push(
                view! {
                    <li>
                        {format!("{label}: ")}
                        <A href=format!("/odeme/{}", payment.id) attr:class=LINK>{text}</A>
                    </li>
                }
                .into_any(),
            );
        }
    }
    // Eşlenmemiş avans kendi kaydında bir faturaya eşlenir ("Eşlenmemiş kısmı belgelere eşle").
    for advance in &advances {
        let label = if advance.import_prepayment {
            "İthalat ön ödemesi: "
        } else {
            "Eşlenmemiş avans: "
        };
        let text = format!(
            "{} · {}",
            money(advance.unapplied, advance.currency),
            advance.payment_no.clone().unwrap_or_default()
        );
        let hint = if advance.import_prepayment {
            " Mal gelince faturaya sayılır."
        } else {
            " Faturaya eşlemek için kayda basın."
        };
        facts.push(
            view! {
                <li>
                    {label}
                    <A href=format!("/odeme/{}", advance.payment_id) attr:class=LINK>{text}</A>
                    <span class="text-slate-500">{hint}</span>
                </li>
            }
            .into_any(),
        );
    }
    for cheques in summary.portfolio_cheques {
        facts.push(
            view! {
                <li>
                    "Portföydeki çek: "
                    <A href="/cekler" attr:class=LINK>
                        {format!("{} adet · {}", cheques.count, money(cheques.amount, cheques.currency))}
                    </A>
                </li>
            }
            .into_any(),
        );
    }

    let recent = summary
        .recent
        .into_iter()
        .map(|movement| {
            let link = source_link(&movement.source_type, movement.source_id);
            // Ödeme kaydı cariden geliyorsa (alacak) tahsilattır.
            let kind = match movement.source_type.as_str() {
                "payment" if !movement.credit.is_zero() => "Tahsilat",
                "payment" => "Ödeme",
                other => source_label(other),
            };
            let description = movement
                .description
                .strip_suffix(&format!(" · {name}"))
                .map_or_else(|| movement.description.clone(), str::to_owned);
            // Artı: carinin bize borcu arttı (satış faturası, yaptığımız ödeme); eksi: azaldı
            // (tahsilat, alış faturası). "Borç/alacak" sözcükleri ofiste ters anlaşılıyordu.
            let signed = if movement.debit.is_zero() {
                format!("−{}", money(movement.credit, movement.currency))
            } else {
                format!("+{}", money(movement.debit, movement.currency))
            };
            view! {
                <li class="flex items-start justify-between gap-3 px-4 py-2.5">
                    <div class="min-w-0 break-words">
                        {match link {
                            Some(href) => {
                                view! { <A href attr:class=LINK>{description}</A> }.into_any()
                            }
                            None => view! { <span>{description}</span> }.into_any(),
                        }}
                        <span class="block text-xs text-slate-500">
                            {format!("{} · {kind}", format::date(movement.date))}
                        </span>
                    </div>
                    <div class="shrink-0 text-right">
                        <span class="block whitespace-nowrap tabular-nums">{signed}</span>
                    </div>
                </li>
            }
        })
        .collect_view();

    view! {
        <section class="mt-4 grid gap-3 sm:grid-cols-2 xl:grid-cols-3" aria-label="Hesap özeti">
            {cards}
        </section>
        {(!facts.is_empty())
            .then(|| {
                view! { <ul class=format!("{SECTION} space-y-1 text-sm text-slate-700")>{facts}</ul> }
            })}
        <section class="mt-4 rounded-xl bg-white shadow-sm" aria-label="Son işlemler">
            <div class="flex items-center justify-between gap-3 px-4 pt-4">
                <h2 class="font-semibold">"Son işlemler"</h2>
                <A href=format!("/vade?ekstre={id}") attr:class=format!("text-sm {LINK}")>
                    "Tüm hareketler →"
                </A>
            </div>
            <p class="px-4 text-xs text-slate-500">
                "Artı tutar carinin bize borcunu artırır, eksi tutar azaltır."
            </p>
            <ul class="mt-2 divide-y divide-slate-100 pb-1 text-sm">{recent}</ul>
        </section>
    }
    .into_any()
}

/// Bir para birimindeki hesap: bakiye, açık ve vadesi geçmiş kalemler, eşlenmemiş avans,
/// risk limiti. Borç ve alacak toplamları müşavir satırındadır.
#[component]
fn AccountCard(
    party: Uuid,
    account: PartyAccount,
    limit: Option<Decimal>,
    /// Carinin bize verdiği ve bizim cariye verdiğimiz, faturaya eşlenmemiş avans.
    advance_in: Decimal,
    advance_out: Decimal,
) -> impl IntoView {
    let currency = account.currency;
    let amount = |value: Decimal| format::decimal(value, 2);
    let (state, tone) = match account.balance.cmp(&Decimal::ZERO) {
        Ordering::Greater => ("Cari bize borçlu", "text-slate-600"),
        Ordering::Less => ("Biz cariye borçluyuz", "text-amber-800"),
        Ordering::Equal => ("Hesap kapalı", "text-emerald-700"),
    };
    let row = |label: String, value: String, alert: bool| {
        view! {
            <dt class="text-slate-500" class=("text-red-700", alert)>{label}</dt>
            <dd class="text-right tabular-nums" class=("font-medium", alert) class=("text-red-700", alert)>
                {value}
            </dd>
        }
    };
    // Açık tutar, onu oluşturan belgelerin listesini (hesap bildirisi) açar: "300,00 TRY
    // nereden geliyor?" sorusunun cevabı oradadır; açılış kalemi oradan düzeltilir.
    let open_row = move |label: &'static str, value: Decimal| {
        view! {
            <dt class="text-slate-500">{label}</dt>
            <dd class="text-right tabular-nums">
                <A
                    href=format!("/vade?ekstre={party}&tur=acik")
                    attr:class=LINK
                    attr:aria-label=format!("{label} {} {currency}: açık belgeleri göster", amount(value))
                >
                    {amount(value)}
                </A>
            </dd>
        }
    };
    let mut rows: Vec<AnyView> = Vec::new();
    if !account.receivable_open.is_zero() {
        rows.push(open_row("Açık alacak", account.receivable_open).into_any());
    }
    if !account.receivable_overdue.is_zero() {
        rows.push(
            row(
                "Vadesi geçmiş alacak".to_owned(),
                amount(account.receivable_overdue),
                true,
            )
            .into_any(),
        );
    }
    if !account.payable_open.is_zero() {
        rows.push(open_row("Açık borcumuz", account.payable_open).into_any());
    }
    if !account.payable_overdue.is_zero() {
        rows.push(
            row(
                "Vadesi geçmiş borcumuz".to_owned(),
                amount(account.payable_overdue),
                true,
            )
            .into_any(),
        );
    }
    if !advance_in.is_zero() {
        rows.push(row("Carinin avansı".to_owned(), amount(advance_in), false).into_any());
    }
    if !advance_out.is_zero() {
        rows.push(row("Verdiğimiz avans".to_owned(), amount(advance_out), false).into_any());
    }
    // Bakiye açık tutarlardan farklıysa nedeni yazar: "3.784,85 bize borçlu" ile "Açık alacak
    // 3.830,75" yan yana açıklamasız duruyordu.
    let expected = account.receivable_open - account.payable_open;
    let explain = (expected != account.balance
        && !(advance_in.is_zero() && advance_out.is_zero()))
    .then(|| {
        view! {
            <p class="mt-2 text-xs text-slate-600">
                "Bakiye açık tutarlardan avans kadar farklıdır: avans henüz bir faturaya eşlenmedi."
            </p>
        }
    });
    let totals = format!(
        "Cari hesabın borç toplamı {}, alacak toplamı {}.",
        amount(account.debit),
        amount(account.credit)
    );
    if let Some(limit) = limit {
        let left = limit - account.balance.max(Decimal::ZERO);
        let text = if left < Decimal::ZERO {
            format!("{} · aşıldı", amount(limit))
        } else {
            format!("{} · kalan {}", amount(limit), amount(left))
        };
        rows.push(row("Risk limiti".to_owned(), text, left < Decimal::ZERO).into_any());
    }
    view! {
        <div class="rounded-xl bg-white p-4 shadow-sm">
            <div class="text-sm font-medium text-slate-500">{format!("{currency} hesabı")}</div>
            <div class="mt-1 text-2xl font-semibold tabular-nums">
                {money(account.balance.abs(), currency)}
            </div>
            <div class=format!("text-sm {tone}")>{state}</div>
            <dl class="mt-3 grid grid-cols-[1fr_auto] gap-x-4 gap-y-1 text-sm">{rows}</dl>
            {explain}
            <AccountantNote text=totals />
        </div>
    }
}

/// Kartın yazılı bilgileri (yalnız dolu olanlar).
#[component]
fn CardDetails(
    id: Uuid,
    fields: PartyInput,
    #[prop(into)] can_edit: Signal<bool>,
) -> impl IntoView {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    let mut add = |label: &'static str, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            rows.push((label, value));
        }
    };
    add("Vergi dairesi", fields.tax_office);
    add("Vergi no", fields.tax_no);
    add(
        "e-Fatura",
        fields.is_e_invoice_user.then(|| "Kullanıyor".to_owned()),
    );
    add("Telefon", fields.phone);
    add("E-posta", fields.email);
    add("Adres", fields.address);
    add(
        "Para birimi",
        fields.default_currency.map(|c| c.to_string()),
    );
    add("Vade", fields.payment_term_days.map(|d| format!("{d} gün")));
    add(
        "İskonto",
        (!fields.default_discount_percent.is_zero())
            .then(|| format!("%{}", format::percent(fields.default_discount_percent))),
    );
    if fields.is_supplier {
        add(
            "Yer",
            fields.supplier_origin.map(|o| {
                match o {
                    SupplierOrigin::Abroad => "Yurt dışı",
                    SupplierOrigin::Turkey => "Türkiye",
                    SupplierOrigin::Trnc => "KKTC",
                }
                .to_owned()
            }),
        );
        add(
            "Ödeme koşulu",
            fields.supplier_payment_terms.map(|t| {
                match t {
                    SupplierPaymentTerms::Prepaid => "Ön ödemeli",
                    SupplierPaymentTerms::Deferred => "Vadeli",
                }
                .to_owned()
            }),
        );
        add("IBAN", fields.iban.as_deref().map(grouped_iban));
        add("SWIFT", fields.swift);
    }
    add("Notlar", fields.notes);
    let empty = rows.is_empty();
    view! {
        <section class=SECTION aria-label="Kart bilgileri">
            <div class="flex items-center justify-between gap-3">
                <h2 class="font-semibold">"Kart bilgileri"</h2>
                <Show when=move || can_edit.get()>
                    <A href=format!("/cariler/{id}/duzenle") attr:class=format!("text-sm {LINK}")>
                        "Düzenle"
                    </A>
                </Show>
            </div>
            {if empty {
                view! { <p class="mt-1 text-sm text-slate-500">"Kart bilgisi girilmemiş."</p> }
                    .into_any()
            } else {
                view! {
                    <dl class="mt-2 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[auto_1fr]">
                        {rows
                            .into_iter()
                            .map(|(label, value)| {
                                view! {
                                    <dt class="text-slate-500">{label}</dt>
                                    <dd class="-mt-2 whitespace-pre-line break-words sm:mt-0">{value}</dd>
                                }
                            })
                            .collect_view()}
                    </dl>
                }
                    .into_any()
            }}
        </section>
    }
}

/// Yeni cari ya da kartı düzenleme sayfası. Kaydedince carinin sayfasına döner.
#[component]
fn PartyEditor(party: Option<Party>, lookups: Lookups) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    // Vazgeç: var olan carinin sayfasına, yeni caride listeye.
    let back_href = party
        .as_ref()
        .map_or_else(|| LIST.to_owned(), |p| format!("/cariler/{}", p.id));
    let back = {
        let navigate = navigate.clone();
        let back_href = back_href.clone();
        Callback::new(move |()| navigate(&back_href, Default::default()))
    };
    let saved = Callback::new(move |(party, created): (Party, bool)| {
        let name = party.fields.name;
        toasts.show(if created {
            format!("Cari eklendi: {name}")
        } else {
            format!("Cari kaydedildi: {name}")
        });
        navigate(&format!("/cariler/{}", party.id), Default::default());
    });
    let (title, back_label) = match &party {
        None => ("Yeni cari".to_owned(), "Cariler".to_owned()),
        Some(p) => ("Cariyi düzenle".to_owned(), p.fields.name.clone()),
    };

    view! {
        <PageTitle title back_href back_label />
        <section class="mt-4 rounded-xl bg-white shadow-sm">
            <PartyForm party lookups on_close=back on_saved=saved />
        </section>
    }
}

/// Cari ekleme ve düzenleme formu. `party` yoksa yeni caridir.
#[component]
fn PartyForm(
    party: Option<Party>,
    lookups: Lookups,
    on_close: Callback<()>,
    on_saved: Callback<(Party, bool)>,
) -> impl IntoView {
    let creating = party.is_none();
    // Yeni kartın kimliği form açılırken bir kez üretilir: tekrar gönderim ikinci kayıt açmaz.
    let id = party.as_ref().map_or_else(Uuid::now_v7, |p| p.id);
    let start = party.map(|p| p.fields);
    let text = |value: Option<&String>| RwSignal::new(value.cloned().unwrap_or_default());
    let field = |pick: fn(&PartyInput) -> Option<&String>| text(start.as_ref().and_then(pick));

    // Belgedeki "Yeni müşteri aç" aranan unvanı ve türü adreste gönderir
    // (`party_search::new_party_href`).
    let (asked_name, asked_supplier) = use_query_map().with_untracked(|q| {
        (
            q.get("unvan").filter(|_| creating),
            creating && q.get("tur").as_deref() == Some("tedarikci"),
        )
    });
    let name = text(start.as_ref().map(|p| &p.name).or(asked_name.as_ref()));
    let is_customer = RwSignal::new(start.as_ref().map_or(!asked_supplier, |p| p.is_customer));
    let is_supplier = RwSignal::new(start.as_ref().map_or(asked_supplier, |p| p.is_supplier));
    let tax_office = field(|p| p.tax_office.as_ref());
    let tax_no = field(|p| p.tax_no.as_ref());
    let address = field(|p| p.address.as_ref());
    let phone = field(|p| p.phone.as_ref());
    let email = field(|p| p.email.as_ref());
    let notes = field(|p| p.notes.as_ref());
    let iban = RwSignal::new(
        start
            .as_ref()
            .and_then(|p| p.iban.as_deref().map(grouped_iban))
            .unwrap_or_default(),
    );
    let swift = field(|p| p.swift.as_ref());
    let currency = RwSignal::new(start.as_ref().and_then(|p| p.default_currency));
    let payment_term_days = RwSignal::new(
        start
            .as_ref()
            .and_then(|p| p.payment_term_days)
            .map(|d| d.to_string())
            .unwrap_or_default(),
    );
    let discount = RwSignal::new(
        start
            .as_ref()
            .map(|p| p.default_discount_percent)
            .filter(|d| !d.is_zero())
            .map(format::percent)
            .unwrap_or_default(),
    );
    // Her para birimi için bir risk limiti kutusu; boş = limit yok.
    let limits: Vec<(Currency, RwSignal<String>)> = lookups
        .currencies
        .iter()
        .map(|info| {
            let amount = start
                .as_ref()
                .and_then(|p| p.credit_limits.iter().find(|l| l.currency == info.code))
                .map(|l| format::decimal(l.amount, 2))
                .unwrap_or_default();
            (info.code, RwSignal::new(amount))
        })
        .collect();
    let origin = RwSignal::new(start.as_ref().and_then(|p| p.supplier_origin));
    let terms = RwSignal::new(start.as_ref().and_then(|p| p.supplier_payment_terms));
    let is_active = RwSignal::new(start.as_ref().is_none_or(|p| p.is_active));
    let is_e_invoice_user = RwSignal::new(start.as_ref().is_some_and(|p| p.is_e_invoice_user));
    // Firma e-Fatura kesmiyorsa kart e-Fatura'dan söz etmez (işaretli kart dışında).
    let settings = LocalResource::new(api::settings);
    let asks_e_invoice = Signal::derive(move || {
        is_e_invoice_user.get()
            || settings
                .get()
                .and_then(Result::ok)
                .is_some_and(|settings| settings.e_invoice)
    });

    let errors = FormErrors::new();
    let general_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Yazılan form sayfadan çıkarken ya da yenilerken sessizce kaybolmasın.
    let unsaved = expect_context::<Unsaved>();
    // Yalnızca yeni caride unvana odaklanır: var olan kartı açmak telefonda klavyeyi açmasın.
    let first_input = NodeRef::<html::Input>::new();
    Effect::new(move || {
        if creating && let Some(input) = first_input.get() {
            let _ = input.focus();
        }
    });

    let submit = {
        let limits = limits.clone();
        move |event: SubmitEvent| {
            event.prevent_default();
            if busy.get_untracked() {
                return;
            }
            general_error.set(None);
            // Sunucunun kuralları burada da denetlenir: bir basışta bütün sorunlar görünür
            // (önce yalnız sayı alanları, ikinci basışta unvan ve e-posta görünüyordu).
            let mut client = ClientErrors::default();
            let name_text = name.get_untracked().trim().to_owned();
            if name_text.is_empty() {
                client.add("name", "Unvanı yazın.");
            }
            let customer = is_customer.get_untracked();
            let supplier = is_supplier.get_untracked();
            if !customer && !supplier {
                client.add(
                    "roles",
                    "\"Müşteri\", \"Tedarikçi\" ya da ikisini birden işaretleyin.",
                );
            }
            if let Some(email) = optional_text(&email.get_untracked())
                && !checks::looks_like_email(&email)
            {
                client.add("email", "E-posta adresi geçersiz. Örnek: info@firma.com");
            }
            if let Some(iban) = optional_text(&iban.get_untracked())
                && !checks::is_valid_iban(&checks::compact_upper(&iban))
            {
                client.add("iban", "IBAN geçersiz. Harfleri ve rakamları kontrol edin.");
            }
            if let Some(swift) = optional_text(&swift.get_untracked())
                && !checks::is_valid_swift(&checks::compact_upper(&swift))
            {
                client.add(
                    "swift",
                    "SWIFT kodu 8 ya da 11 karakter olmalı. Örnek: ISBKTRIS",
                );
            }
            let payment_term_days =
                client.whole("payment_term_days", &payment_term_days.get_untracked());
            if payment_term_days.is_some_and(|days| days > 3650) {
                client.add("payment_term_days", "Vade en çok 3650 gün olabilir.");
            }
            // İskonto ve risk limiti yalnız müşteride gönderilir (sunucu öbüründe siler).
            let discount = if customer {
                let value = client
                    .decimal("default_discount_percent", &discount.get_untracked())
                    .unwrap_or(Decimal::ZERO);
                if value.is_sign_negative() && !value.is_zero() {
                    client.add("default_discount_percent", "İskonto eksi olamaz.");
                } else if value > Decimal::from(100) {
                    client.add("default_discount_percent", "İskonto en çok %100 olabilir.");
                } else if value.normalize().scale() > 2 {
                    client.add(
                        "default_discount_percent",
                        "İskontoyu en çok 2 ondalıkla yazın. Örnek: 12,5",
                    );
                }
                value
            } else {
                Decimal::ZERO
            };
            let credit_limits: Vec<CreditLimit> = if customer {
                limits
                    .iter()
                    .filter_map(|(currency, amount)| {
                        let amount = client.decimal("credit_limits", &amount.get_untracked())?;
                        if amount.is_sign_negative() && !amount.is_zero() {
                            client.add("credit_limits", "Risk limiti eksi olamaz.");
                        }
                        Some(CreditLimit {
                            currency: *currency,
                            amount,
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if !client.is_empty() {
                general_error.set(Some(fix_summary(client.0.len())));
                errors.set(client.0);
                return;
            }
            let input = PartyInput {
                name: name_text,
                is_customer: customer,
                is_supplier: supplier,
                tax_office: optional_text(&tax_office.get_untracked()),
                tax_no: optional_text(&tax_no.get_untracked()),
                address: optional_text(&address.get_untracked()),
                phone: optional_text(&phone.get_untracked()),
                email: optional_text(&email.get_untracked()),
                default_currency: currency.get_untracked(),
                payment_term_days,
                default_discount_percent: discount,
                credit_limits,
                supplier_origin: origin.get_untracked(),
                supplier_payment_terms: terms.get_untracked(),
                iban: optional_text(&iban.get_untracked()),
                swift: optional_text(&swift.get_untracked()),
                notes: optional_text(&notes.get_untracked()),
                is_active: is_active.get_untracked(),
                is_e_invoice_user: customer && is_e_invoice_user.get_untracked(),
            };
            errors.clear();
            busy.set(true);
            spawn_local(async move {
                match api::save_party(id, &input).await {
                    Ok(party) => {
                        unsaved.dirty.set(false);
                        on_saved.run((party, creating));
                    }
                    Err(error) => {
                        show_save_error(&error, errors, general_error, None);
                        // Alan hataları alanların altında; kutu kaç yerde olduğunu söyler.
                        let count = error.field_errors().len();
                        if count > 0 {
                            general_error.set(Some(fix_summary(count)));
                        }
                        busy.set(false);
                    }
                }
            });
        }
    };

    let currencies = lookups.currencies.clone();

    view! {
        <UnsavedGuard>
        <form on:submit=submit novalidate class="space-y-4 px-4 py-4 sm:px-5">
            <TextField
                label="Unvan"
                value=name
                errors
                field="name"
                max_length=200
                node_ref=first_input
            />
            <div>
                <div class="flex flex-wrap gap-x-6 gap-y-2">
                    <Checkbox label="Müşteri" checked=is_customer />
                    <Checkbox label="Tedarikçi" checked=is_supplier />
                </div>
                {move || {
                    errors
                        .get("roles")
                        .get()
                        .map(|message| {
                            view! { <p class="mt-1 text-sm text-red-700">{message}</p> }
                        })
                }}
            </div>

            <div class="grid gap-4 sm:grid-cols-2">
                <TextField label="Vergi dairesi" value=tax_office errors field="tax_office" />
                <TextField label="Vergi no" value=tax_no errors field="tax_no" />
                <TextField
                    label="Telefon"
                    value=phone
                    errors
                    field="phone"
                    input_type="tel"
                    autocomplete="tel"
                />
                <TextField
                    label="E-posta"
                    value=email
                    errors
                    field="email"
                    input_type="email"
                    autocomplete="email"
                />
            </div>
            <TextArea label="Adres" value=address errors field="address" rows=2 />

            <div class="grid gap-4 sm:grid-cols-2">
                <Field label="Varsayılan para birimi" error=errors.get("default_currency")>
                    <select
                        class=INPUT
                        on:change=move |event| {
                            currency.set(event_target_value(&event).parse().ok());
                        }
                    >
                        <option value="" selected=move || currency.get().is_none()>
                            "—"
                        </option>
                        {currencies
                            .iter()
                            .map(|info| {
                                let code = info.code;
                                view! {
                                    <option
                                        value=code.to_string()
                                        selected=move || currency.get() == Some(code)
                                    >
                                        {format!("{} {}", code, info.symbol)}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </Field>
                <TextField
                    label="Vade (gün)"
                    value=payment_term_days
                    errors
                    field="payment_term_days"
                    input_mode="numeric"
                    numeric=true
                    hint="Örnek: 30, 60, 90"
                />
            </div>

            <Show when=move || is_customer.get()>
                <fieldset class="space-y-3 rounded-lg border border-slate-200 p-3">
                    <legend class="px-1 text-sm font-semibold text-slate-700">"Müşteri"</legend>
                    <Show when=move || asks_e_invoice.get()>
                        <Checkbox
                            label="e-Fatura kullanıyor"
                            checked=is_e_invoice_user
                            hint="(vergi no alanına 9 haneli VKN yazılır)"
                        />
                    </Show>
                    <TextField
                        label="Varsayılan iskonto (%)"
                        value=discount
                        errors
                        field="default_discount_percent"
                        input_mode="decimal"
                        numeric=true
                        class="sm:w-1/2"
                    />
                    <div class="space-y-1">
                        <span class="block text-sm font-medium text-slate-700">"Risk limiti"</span>
                        <div class="grid gap-2 sm:grid-cols-3">
                            {limits
                                .iter()
                                .map(|(code, amount)| {
                                    let amount = *amount;
                                    view! {
                                        <div class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2">
                                            <input
                                                type="text"
                                                inputmode="decimal"
                                                autocomplete="off"
                                                aria-label=format!("Risk limiti {code}")
                                                bind:value=amount
                                                aria-invalid=errors.invalid("credit_limits")
                                                class=format!("{INPUT} text-right tabular-nums")
                                            />
                                            <span class="text-sm text-slate-600">{code.to_string()}</span>
                                        </div>
                                    }
                                })
                                .collect_view()}
                        </div>
                        {move || match errors.get("credit_limits").get() {
                            Some(message) => {
                                view! { <span class="block text-sm text-red-700">{message}</span> }
                                    .into_any()
                            }
                            None => {
                                view! {
                                    <span class="block text-xs text-slate-500">
                                        "Boş bırakılan para biriminde limit yok."
                                    </span>
                                }
                                    .into_any()
                            }
                        }}
                    </div>
                </fieldset>
            </Show>

            <Show when=move || is_supplier.get()>
                <fieldset class="space-y-3 rounded-lg border border-slate-200 p-3">
                    <legend class="px-1 text-sm font-semibold text-slate-700">"Tedarikçi"</legend>
                    <div class="grid gap-4 sm:grid-cols-2">
                        <Field label="Yer" error=errors.get("supplier_origin")>
                            <select
                                class=INPUT
                                on:change=move |event| {
                                    origin
                                        .set(
                                            match event_target_value(&event).as_str() {
                                                "abroad" => Some(SupplierOrigin::Abroad),
                                                "turkey" => Some(SupplierOrigin::Turkey),
                                                "trnc" => Some(SupplierOrigin::Trnc),
                                                _ => None,
                                            },
                                        );
                                }
                            >
                                <option value="" selected=move || origin.get().is_none()>"—"</option>
                                <option value="abroad" selected=move || origin.get() == Some(SupplierOrigin::Abroad)>
                                    "Yurt dışı"
                                </option>
                                <option value="turkey" selected=move || origin.get() == Some(SupplierOrigin::Turkey)>
                                    "Türkiye"
                                </option>
                                <option value="trnc" selected=move || origin.get() == Some(SupplierOrigin::Trnc)>
                                    "KKTC"
                                </option>
                            </select>
                        </Field>
                        <Field label="Ödeme koşulu" error=errors.get("supplier_payment_terms")>
                            <select
                                class=INPUT
                                on:change=move |event| {
                                    terms
                                        .set(
                                            match event_target_value(&event).as_str() {
                                                "prepaid" => Some(SupplierPaymentTerms::Prepaid),
                                                "deferred" => Some(SupplierPaymentTerms::Deferred),
                                                _ => None,
                                            },
                                        );
                                }
                            >
                                <option value="" selected=move || terms.get().is_none()>"—"</option>
                                <option
                                    value="prepaid"
                                    selected=move || terms.get() == Some(SupplierPaymentTerms::Prepaid)
                                >
                                    "Ön ödemeli"
                                </option>
                                <option
                                    value="deferred"
                                    selected=move || terms.get() == Some(SupplierPaymentTerms::Deferred)
                                >
                                    "Vadeli"
                                </option>
                            </select>
                        </Field>
                        <TextField
                            label="IBAN"
                            value=iban
                            errors
                            field="iban"
                            class="sm:col-span-2"
                            hint="Boşluklu yazılabilir: TR33 0006 1005 …"
                        />
                        <TextField label="SWIFT" value=swift errors field="swift" max_length=11 />
                    </div>
                </fieldset>
            </Show>

            <TextArea label="Notlar" value=notes errors field="notes" rows=2 />

            <Show when=move || !creating>
                <Checkbox
                    label="Aktif"
                    checked=is_active
                    hint="(pasif cari listelerde ve yeni belgelerde görünmez)"
                />
            </Show>

            <ErrorAlert message=general_error />
            <FormActions busy on_cancel=on_close />
        </form>
        </UnsavedGuard>
    }
}
