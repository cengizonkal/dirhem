//! Kasa ve banka hesapları (PLAN.md 6.4). `/kasa-banka` hesap kartları (tür, para birimi, IBAN,
//! bakiye) ile hesaplar arası işlemleri (`cash_page`) gösterir; karta tıklayınca hesabın
//! hareketleri açılır. Karttaki "Para girişi" o hesaba para girmesinin yollarını açar
//! (`WaysIn`). Hesap formu kendi sayfasındadır: `/kasa-banka/yeni` ve
//! `/kasa-banka/{id}/duzenle` (değişiklik geçmişindeki `/kasa-banka/{id}` bağlantısı da aynı
//! formu açar). Pencere (modal) yok.
//!
//! Hesap planındaki alt hesap (ör. `102.01`) hesap açılırken sunucuda kendiliğinden oluşur.

use std::collections::HashMap;

use dirhem_api_types::{
    Lookups, MoneyAccount, MoneyAccountBalance, MoneyAccountInput, MoneyAccountKind, Permission,
};
use dirhem_domain::{Currency, format};
use leptos::ev::SubmitEvent;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api;
use crate::api_money;
use crate::cash_page::{CashActions, CashForm, RecentMoves};
use crate::history::CardHistory;
use crate::money_ui::{SMALL_BUTTON, money};
use crate::ui::{
    AccountantNote, ActionIcon, BackLink, Badge, CARD_LINK, CARD_LIST, Checkbox, EmptyState,
    ErrorAlert, Field, FormActions, FormErrors, Guard, INPUT, IconLink, LIST_CARD, LoadError,
    NOTE_BOX, PageHeader, SECONDARY_BUTTON, TextField, Toasts, can, grouped_iban, optional_text,
    show_save_error,
};

/// Listenin adresi; formdan dönüş buraya.
const LIST: &str = "/kasa-banka";

#[component]
pub fn MoneyAccounts() -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let navigate = use_navigate();

    let show_inactive = RwSignal::new(false);
    // Virman, sahip hareketi ve iptal bakiyeleri değiştirir: sayaç artınca bakiyeler ve son
    // işlemler yeniden okunur.
    let version = RwSignal::new(0_u32);
    let accounts = LocalResource::new(move || {
        let include_inactive = show_inactive.get();
        async move { api::money_accounts(include_inactive).await }
    });
    let balances = LocalResource::new(move || {
        version.track();
        api_money::account_balances()
    });
    let changed = Callback::new(move |()| version.update(|v| *v += 1));
    // Hesapların üstünde açılan form (virman, sahip hareketi). Kartlardaki "Para girişi"
    // yolları da açar.
    let cash_form = RwSignal::new(None::<CashForm>);
    // "Para girişi" yolları açık olan kart; aynı anda yalnız biri.
    let ways_open = RwSignal::new(None::<Uuid>);
    // Bağlantıyla (`?giris=`) açılan kart: görünür yere bir kez kayar.
    let scroll_to = StoredValue::new(None::<Uuid>);
    // Az önce açılan hesap (`?acildi=`): sıradaki iş açılış bakiyesidir.
    let query = use_query_map();
    let opened = Memo::new(move |_| {
        query.with(|q| q.get_str("acildi").and_then(|id| id.parse::<Uuid>().ok()))
    });
    let close_opened = {
        let navigate = navigate.clone();
        move |_| navigate(LIST, Default::default())
    };
    // "Kasa eksiye düşer" hatasının düğmeleri sayfayı form açık getirir: `?virman=` o kasaya
    // virmanı, `?koy=` o kasaya sahip hareketini ("Kasaya koydu") açar. `?giris=` hesabın
    // "Para girişi" yollarını açar: formlardaki hesap alanının bağlantısı (`AccountSelect`).
    Effect::new(move |_| {
        let account =
            |key: &str| query.with(|q| q.get_str(key).and_then(|id| id.parse::<Uuid>().ok()));
        if let Some(id) = account("giris") {
            scroll_to.set_value(Some(id));
            ways_open.set(Some(id));
        }
        if let Some(into) = account("virman") {
            cash_form.set(Some(CashForm::Transfer { into: Some(into) }));
        } else if let Some(into) = account("koy") {
            cash_form.set(Some(CashForm::Owner {
                deposit_into: Some(into),
            }));
        }
    });

    view! {
        <PageHeader
            title="Kasa ve banka"
            lead="Kasa ve banka hesapları, bakiyeleri ve hesaplar arasındaki para hareketleri. Her hesap tek para birimindedir; her para birimi için ayrı hesap açın. Karta tıklayınca hesabın hareketleri açılır."
            action="Yeni hesap"
            show_action=can_edit
            on_action=Callback::new(move |()| navigate("/kasa-banka/yeni", Default::default()))
        />
        <AccountantNote text="Hesap açılınca hesap planında kendi alt hesabı oluşur: kasalar 100, bankalar 102 altında." />
        {move || {
            let id = opened.get()?;
            let name = accounts
                .get()
                .and_then(Result::ok)?
                .into_iter()
                .find(|a| a.id == id)?
                .fields
                .name;
            let close = close_opened.clone();
            Some(view! {
                <div role="status" class="mt-4 flex items-start gap-3 rounded-xl bg-sky-50 px-4 py-3 text-sm text-sky-900">
                    <p class="min-w-0 flex-1">
                        {format!("Hesap açıldı: {name}. Hesapta şu an para varsa, bakiyesini açılış sayfasında yazın. ")}
                        <A href="/acilis" attr:class="font-medium underline">
                            "Açılış bakiyesini yazın →"
                        </A>
                    </p>
                    <button type="button" class="shrink-0 text-sky-800 hover:underline" on:click=close>
                        "Tamam"
                    </button>
                </div>
            })
        }}

        <CashActions open=cash_form on_done=changed />

        <label class="mt-3 flex items-center gap-2 text-sm text-slate-700">
            <input
                type="checkbox"
                class="h-4 w-4 rounded border-slate-300"
                prop:checked=move || show_inactive.get()
                on:change=move |event| show_inactive.set(event_target_checked(&event))
            />
            "Pasifleri de göster"
        </label>

        {move || {
            let rows = match accounts.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(rows)) => rows,
            };
            // Bakiyeler ayrı istekle gelir: gelmeden kartlar görünür, gelince tutar eklenir.
            // Yüklenemezse kartlar bakiyesiz kalır ve nedeni üstte yazar.
            let (mut balance_of, balance_error) = match balances.get() {
                None => (None, None),
                Some(Err(error)) => (None, Some(error.message())),
                Some(Ok(list)) => (
                    Some(list.into_iter().map(|b| (b.id, b)).collect::<HashMap<_, _>>()),
                    None,
                ),
            };
            if rows.is_empty() {
                // Bakiye listesi pasif hesapları da içerir: hesap var ama hepsi pasif olabilir.
                let only_inactive = !show_inactive.get()
                    && balance_of.as_ref().is_some_and(|all| !all.is_empty());
                return if only_inactive {
                    view! {
                        <EmptyState text="Aktif kasa ya da banka hesabı yok; hesapların hepsi pasif.">
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| show_inactive.set(true)
                            >
                                "Pasifleri de göster"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    let hint = if can_edit.get() {
                        "\"Yeni hesap\" ile ilk kasanızı ya da banka hesabınızı açın."
                    } else {
                        "Hesap açmak için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir; yöneticinize sorun."
                    };
                    view! { <EmptyState text="Henüz kasa ya da banka hesabı yok." hint=hint /> }
                        .into_any()
                };
            }
            view! {
                {balance_error
                    .map(|message| {
                        view! { <LoadError message=format!("Bakiyeler yüklenemedi: {message}") /> }
                    })}
                <ul class=CARD_LIST aria-label="Kasa ve banka hesapları">
                    {rows
                        .into_iter()
                        .map(|account| {
                            let balance = balance_of.as_mut().and_then(|all| all.remove(&account.id));
                            view! { <AccountCard account balance can_edit cash_form ways_open scroll_to /> }
                        })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}

        <RecentMoves version on_changed=changed />
    }
}

fn kind_label(kind: MoneyAccountKind) -> &'static str {
    match kind {
        MoneyAccountKind::Cash => "Kasa",
        MoneyAccountKind::Bank => "Banka",
    }
}

/// Hesaba para girmesinin yolları; her yolun kendi düğmesi vardır. Virman ve sahip hareketi bu
/// hesap seçili açılır; tahsilat formu da bu hesapla başlar (`?hesap=`). Kullanıcı karttaki
/// "Para girişi"ne basınca açılır. `short` eksi bakiyeli kasadır: yollar kendiliğinden açıktır ve
/// başında kırmızı uyarı vardır; kasaya giren para kaydedilene kadar o kasadan çıkış yazılmaz.
#[component]
fn WaysIn(
    id: Uuid,
    kind: MoneyAccountKind,
    short: bool,
    cash_form: RwSignal<Option<CashForm>>,
) -> impl IntoView {
    // Açılış sayfasını yalnız firma ayarlarını değiştirebilen açar.
    let can_open = can(Permission::SettingsEdit);
    let row = "flex flex-wrap items-center gap-x-3 gap-y-1";
    let what = "min-w-0 flex-1 basis-52 text-slate-700";
    let (opening, collection, transfer) = match kind {
        MoneyAccountKind::Cash => (
            "Geçiş günü kasada duran para",
            "Müşterinin nakit ödemesi",
            "Bankadan çekilen ya da bozdurulan para",
        ),
        MoneyAccountKind::Bank => (
            "Geçiş günü hesapta duran para",
            "Müşterinin havalesi",
            "Başka hesaptan gelen ya da bozdurulan para",
        ),
    };
    let label = if short {
        "Kasaya giren parayı kaydetme yolları"
    } else {
        "Para girişi yolları"
    };
    view! {
        // Kartı kaplayan bağlantının üstündedir.
        <div
            class="relative z-10 mt-2 basis-full rounded-lg px-3 py-2 text-sm"
            class=("bg-red-50", short)
            class=("bg-slate-50", !short)
            data-para-girisi-yollari=""
        >
            {if short {
                view! {
                    <p class="font-medium text-red-800">
                        "Kasa eksi bakiye veremez. Bu kasadan çıkış kaydedilmez. Önce kasaya giren parayı kaydedin:"
                    </p>
                }
            } else {
                view! { <p class="font-medium text-slate-800">"Para nereden geldi?"</p> }
            }}
            <ul class="mt-2 space-y-2" aria-label=label>
                <Show when=move || can_open.get()>
                    <li class=row>
                        <span class=what>{opening}</span>
                        <A href="/acilis" attr:class=SMALL_BUTTON>"Açılış bakiyesi gir"</A>
                    </li>
                </Show>
                <li class=row>
                    <span class=what>{collection}</span>
                    <A href=format!("/tahsilat/yeni?hesap={id}") attr:class=SMALL_BUTTON>
                        "Tahsilat gir"
                    </A>
                </li>
                <li class=row>
                    <span class=what>{transfer}</span>
                    <button
                        type="button"
                        class=SMALL_BUTTON
                        on:click=move |_| cash_form.set(Some(CashForm::Transfer { into: Some(id) }))
                    >
                        "Virman / bozdurma"
                    </button>
                </li>
                <li class=row>
                    <span class=what>"İşletme sahibinin koyduğu para"</span>
                    <button
                        type="button"
                        class=SMALL_BUTTON
                        on:click=move |_| {
                            cash_form.set(Some(CashForm::Owner { deposit_into: Some(id) }));
                        }
                    >
                        "Kasaya koy"
                    </button>
                </li>
            </ul>
            {short
                .then(|| {
                    view! {
                        <p class="mt-2 text-slate-700">
                            "Bir ödeme aslında bankadan yapıldıysa, o ödemeyi iptal edin ve bankadan yeniden girin."
                        </p>
                    }
                })}
        </div>
    }
}

/// Listedeki hesap: solda ad, tür, para birimi ve IBAN; sağda bakiye, "Para girişi" ve
/// düzenleme simgesi. Kartın tamamı hesabın hareketlerini açar. `balance`: `None` bakiye henüz
/// gelmedi (ya da yüklenemedi). `ways_open`: "Para girişi" yolları açık olan kart;
/// `scroll_to`: bağlantıyla açılan, görünür yere kayacak kart.
#[component]
fn AccountCard(
    account: MoneyAccount,
    balance: Option<MoneyAccountBalance>,
    #[prop(into)] can_edit: Signal<bool>,
    cash_form: RwSignal<Option<CashForm>>,
    ways_open: RwSignal<Option<Uuid>>,
    scroll_to: StoredValue<Option<Uuid>>,
) -> impl IntoView {
    let id = account.id;
    let fields = account.fields;
    let kind = fields.kind;
    let inactive = !fields.is_active;
    let iban = fields.iban.as_deref().map(grouped_iban);
    // Kasa eksi bakiye veremez (Tek Düzen, 100 Kasa); göçten önce eksiye düşmüş kasaya yeni çıkış
    // yazılmaz. Yollar uyarıyla birlikte açık durur; eksik giriş kaydedilince uyarı kalkar.
    let short_cash = balance
        .as_ref()
        .is_some_and(|b| b.kind == MoneyAccountKind::Cash && b.balance < Decimal::ZERO);
    let open = move || ways_open.get() == Some(id);
    // Başka sayfadaki "Para girişi" bağlantısıyla gelindiyse (`?giris=`) kart görünür yere
    // kayar: hesaplar çoksa kart ekranın altında kalabilir. Bir kez: bakiyeler yenilenince
    // kartlar yeniden kurulur, sayfa yeniden kaymaz.
    let card = NodeRef::<html::Li>::new();
    Effect::new(move |_| {
        if scroll_to.get_value() == Some(id)
            && let Some(card) = card.get()
        {
            scroll_to.set_value(None);
            card.scroll_into_view();
        }
    });
    view! {
        <li node_ref=card class=LIST_CARD class=("opacity-60", inactive)>
            <div class="min-w-0 flex-1 basis-56 break-words">
                <A href=format!("/hesap-hareketleri/{id}") attr:class=CARD_LINK>
                    {fields.name.clone()}
                </A>
                {inactive.then(|| view! { <Badge text="pasif" /> })}
                <p class="mt-0.5 text-sm text-slate-700">
                    {format!("{} · {}", kind_label(fields.kind), fields.currency)}
                </p>
                {iban.map(|iban| view! { <p class="mt-0.5 text-xs text-slate-500">{format!("IBAN {iban}")}</p> })}
            </div>
            <div class="ml-auto flex items-start gap-1">
                {balance
                    .map(|balance| {
                        let negative = balance.balance.is_sign_negative() && !balance.balance.is_zero();
                        view! {
                            <div class="py-0.5 text-right">
                                <p
                                    class="whitespace-nowrap font-semibold tabular-nums"
                                    class=("text-red-700", negative)
                                >
                                    {money(balance.balance, balance.currency)}
                                </p>
                                {(balance.currency != Currency::Try)
                                    .then(|| {
                                        view! {
                                            <p class="whitespace-nowrap text-xs text-slate-500">
                                                // Tutarın yanında kod yok: "TL karşılığı … TRY"
                                                // aynı parayı iki adla söylerdi.
                                                {format!(
                                                    "TL karşılığı {}",
                                                    format::decimal(balance.balance_try, 2),
                                                )}
                                            </p>
                                        }
                                    })}
                            </div>
                        }
                    })}
                // Düğme ve simge, kartı kaplayan bağlantının üstündedir. Eksi kasada yollar zaten
                // açıktır; pasif hesaba para girmez.
                {(!inactive && !short_cash)
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class=format!("relative z-10 ml-2 {SMALL_BUTTON}")
                                aria-expanded=move || if open() { "true" } else { "false" }
                                on:click=move |_| {
                                    ways_open.update(|now| *now = (*now != Some(id)).then_some(id));
                                }
                            >
                                "Para girişi"
                            </button>
                        }
                    })}
                {move || {
                    can_edit
                        .get()
                        .then(|| {
                            view! {
                                <div class="relative z-10 -my-1.5 -mr-2">
                                    <IconLink
                                        icon=ActionIcon::Edit
                                        label="Düzenle"
                                        href=format!("/kasa-banka/{id}/duzenle")
                                    />
                                </div>
                            }
                        })
                }}
            </div>
            {if short_cash {
                view! { <WaysIn id kind short=true cash_form /> }.into_any()
            } else {
                view! {
                    <Show when=open>
                        <WaysIn id kind short=false cash_form />
                    </Show>
                }
                    .into_any()
            }}
        </li>
    }
}

/// `/kasa-banka/yeni`, `/kasa-banka/{id}/duzenle` ve `/kasa-banka/{id}`: hesap formu. Her adres
/// kendi bileşeniyle açılır: başka bir hesaba geçince form yeniden yüklenir.
#[component]
pub fn MoneyAccountPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/kasa-banka/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    let lookups = LocalResource::new(api::lookups);
    view! {
        // Hesap açmak ve değiştirmek izin ister; izni olmayan formun yerine nedenini okur.
        <Guard permission=Permission::CardWrite>
            {move || {
                let lookups = match lookups.get() {
                    None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    Some(Err(error)) => {
                        return view! { <LoadError message=error.message() /> }.into_any();
                    }
                    Some(Ok(lookups)) => lookups,
                };
                let Some(key) = key.get() else {
                    return ().into_any();
                };
                if key == "yeni" {
                    return view! { <AccountEditor account=None lookups /> }.into_any();
                }
                let id = key.strip_suffix("/duzenle").unwrap_or(&key);
                match id.parse::<Uuid>() {
                    Ok(id) => view! { <AccountLoader id lookups /> }.into_any(),
                    Err(_) => {
                        view! {
                            <BackLink href=LIST label="Kasa ve banka" />
                            <p class=NOTE_BOX>"Hesap bulunamadı."</p>
                        }
                            .into_any()
                    }
                }
            }}
        </Guard>
    }
}

#[component]
fn AccountLoader(id: Uuid, lookups: Lookups) -> impl IntoView {
    let state = RwSignal::new(None::<Result<MoneyAccount, String>>);
    spawn_local(async move {
        state.set(Some(api::money_account(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href=LIST label="Kasa ve banka" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(account)) => {
            view! { <AccountEditor account=Some(account) lookups=lookups.clone() /> }.into_any()
        }
    }
}

/// Yeni hesap ya da hesabı düzenleme sayfası. Kaydedince listeye döner.
#[component]
fn AccountEditor(account: Option<MoneyAccount>, lookups: Lookups) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let back = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate(LIST, Default::default()))
    };
    // Yeni hesaptan sonraki adım açılış bakiyesidir: açılışı yapabilen kullanıcı listede
    // bağlantısını görür (`?acildi=<hesap>`).
    let can_open = can(Permission::SettingsEdit);
    let saved = Callback::new(move |(account, created): (MoneyAccount, bool)| {
        let name = account.fields.name;
        toasts.show(if created {
            format!("Hesap açıldı: {name}")
        } else {
            format!("Hesap kaydedildi: {name}")
        });
        if created && can_open.get_untracked() {
            navigate(&format!("{LIST}?acildi={}", account.id), Default::default());
        } else {
            navigate(LIST, Default::default());
        }
    });
    let existing = account.as_ref().map(|a| a.id);
    let title = if account.is_none() {
        "Yeni kasa/banka hesabı"
    } else {
        "Hesabı düzenle"
    };

    view! {
        <BackLink href=LIST label="Kasa ve banka" />
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">{title}</h1>
        </div>
        <section class="mt-4 max-w-2xl rounded-xl bg-white shadow-sm">
            <AccountForm account lookups on_close=back on_saved=saved />
        </section>
        {existing
            .map(|id| {
                view! {
                    <div class="mt-4 max-w-2xl">
                        <CardHistory entity_type="money_account" entity_id=id />
                    </div>
                }
            })}
    }
}

/// Hesap ekleme ve düzenleme formu. `account` yoksa yeni hesaptır.
#[component]
fn AccountForm(
    account: Option<MoneyAccount>,
    lookups: Lookups,
    on_close: Callback<()>,
    on_saved: Callback<(MoneyAccount, bool)>,
) -> impl IntoView {
    let creating = account.is_none();
    // Yeni hesabın kimliği form açılırken bir kez üretilir: tekrar gönderim ikinci hesap açmaz.
    let id = account.as_ref().map_or_else(Uuid::now_v7, |a| a.id);
    let account_code = account.as_ref().map(|a| a.account_code.clone());
    let start = account.map(|a| a.fields);
    // `?para=TRY&tur=kasa`: hesap seçicinin "hesap açın" bağlantısından gelindi; yeni hesap
    // eksik olan türde ve para biriminde başlar.
    let (wanted_kind, wanted_currency) = use_query_map().with_untracked(|q| {
        let kind = match q.get_str("tur") {
            Some("kasa") => Some(MoneyAccountKind::Cash),
            Some("banka") => Some(MoneyAccountKind::Bank),
            _ => None,
        };
        (
            kind,
            q.get_str("para").and_then(|c| c.parse::<Currency>().ok()),
        )
    });
    let kind = RwSignal::new(
        start
            .as_ref()
            .map_or(wanted_kind.unwrap_or(MoneyAccountKind::Bank), |a| a.kind),
    );
    let name = RwSignal::new(start.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let currency = RwSignal::new(
        start
            .as_ref()
            .map_or(wanted_currency.unwrap_or(Currency::Eur), |a| a.currency),
    );
    let iban = RwSignal::new(
        start
            .as_ref()
            .and_then(|a| a.iban.as_deref().map(grouped_iban))
            .unwrap_or_default(),
    );
    let is_active = RwSignal::new(start.as_ref().is_none_or(|a| a.is_active));

    let errors = FormErrors::new();
    let general_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Yalnızca yeni hesapta ada odaklanır: var olan hesabı açmak telefonda klavyeyi açmasın.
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
        let kind_value = kind.get_untracked();
        let input = MoneyAccountInput {
            kind: kind_value,
            name: name.get_untracked().trim().to_owned(),
            currency: currency.get_untracked(),
            iban: match kind_value {
                MoneyAccountKind::Bank => optional_text(&iban.get_untracked()),
                MoneyAccountKind::Cash => None,
            },
            is_active: is_active.get_untracked(),
        };
        errors.clear();
        general_error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::save_money_account(id, &input).await {
                Ok(account) => on_saved.run((account, creating)),
                Err(error) => {
                    show_save_error(&error, errors, general_error, Some("name"));
                    busy.set(false);
                }
            }
        });
    };

    let currencies = lookups.currencies;
    let fixed_hint = if creating {
        "Tür ve para birimi hesap açıldıktan sonra değiştirilemez."
    } else {
        "Açılmış hesabın türü ve para birimi değişmez."
    };

    view! {
        <form on:submit=submit novalidate class="space-y-4 px-5 py-4">
            <div class="grid gap-4 sm:grid-cols-2">
                <Field label="Tür" error=errors.get("kind") hint=Some(fixed_hint)>
                    <select
                        class=INPUT
                        disabled=!creating
                        on:change=move |event| {
                            kind.set(
                                if event_target_value(&event) == "cash" {
                                    MoneyAccountKind::Cash
                                } else {
                                    MoneyAccountKind::Bank
                                },
                            );
                        }
                    >
                        <option value="bank" selected=move || kind.get() == MoneyAccountKind::Bank>
                            "Banka"
                        </option>
                        <option value="cash" selected=move || kind.get() == MoneyAccountKind::Cash>
                            "Kasa"
                        </option>
                    </select>
                </Field>
                <Field label="Para birimi" error=errors.get("currency")>
                    <select
                        class=INPUT
                        disabled=!creating
                        on:change=move |event| {
                            if let Ok(code) = event_target_value(&event).parse() {
                                currency.set(code);
                            }
                        }
                    >
                        {currencies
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
                </Field>
            </div>
            <TextField
                label="Hesap adı"
                value=name
                errors
                field="name"
                max_length=100
                node_ref=first_input
                hint="Örnek: İş Bankası EUR, Kasa TL"
            />
            <Show when=move || kind.get() == MoneyAccountKind::Bank>
                <TextField label="IBAN" value=iban errors field="iban" hint="İsteğe bağlı." />
            </Show>
            {account_code
                .map(|code| {
                    view! { <AccountantNote text=format!("Hesap planındaki kodu: {code}.") /> }
                })}
            <Show when=move || !creating>
                <Checkbox
                    label="Aktif"
                    checked=is_active
                    hint="(pasif hesap yeni belgelerde seçilemez)"
                />
            </Show>
            <ErrorAlert message=general_error />
            <FormActions busy on_cancel=on_close />
        </form>
    }
}
