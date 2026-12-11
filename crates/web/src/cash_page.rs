//! Kasa ve banka işlemleri (PLAN.md 6.4; Faz 2 3.7): virman ve döviz bozdurma, işletme
//! sahibinin aldığı/koyduğu para, son işlemler ve iptalleri (`/kasa-banka` sayfasında;
//! `money_accounts`), hesap dökümü (`/hesap-hareketleri/{id}`).
//!
//! Pencere (modal) yok: formlar düğmelerinin, iptal bölümü iptal edilen satırın altında açılır.

use dirhem_api_types::{
    DocumentStatus, MoneyAccount, MoneyTransferInput, OwnerMovementDirection, OwnerMovementInput,
    Permission,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_location;
use time::Date;
use uuid::Uuid;

use crate::api;
use crate::api_money;
use crate::money_ui::{
    AccountSelect, ReasonPanel, SMALL_BUTTON, amount, iso, money, movement_label, no_error,
    parse_iso, source_link, today,
};
use crate::ui::{
    AccountantNote, ActionIcon, BackLink, DateWarnings, EmptyState, ErrorAlert, Field, FilterField,
    INPUT, IconLink, LEAD, LoadError, NOTE_BOX, PRIMARY_BUTTON, Panel, SECONDARY_BUTTON, TABLE_BOX,
    TD, TH, THEAD, Toasts, can, sized_input, status_badge,
};

/// Düğmelerin altında açılan form. Hesap verildiyse form, para o hesaba girecek biçimde açılır:
/// eksi kasanın kartındaki düğmeler böyle açar (`money_accounts::ShortCash`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CashForm {
    /// Virman / bozdurma; `into` giren hesap.
    Transfer { into: Option<Uuid> },
    /// Sahip hareketi; `deposit_into` verildiyse "Kasaya koydu" ve o hesap seçilidir.
    Owner { deposit_into: Option<Uuid> },
}

/// Kasa/banka sayfasındaki işlem düğmeleri ("Virman / bozdurma", "Kasaya koy / kasadan al");
/// formları düğmelerin hemen altında açılır, aynı anda yalnızca biri. İşlem kaydedilince
/// `on_done` çağrılır (bakiyeler ve son işlemler yenilensin). Açık form `open`'dadır; sayfa
/// tutar: eksi kasanın kartı da form açar.
#[component]
pub fn CashActions(open: RwSignal<Option<CashForm>>, on_done: Callback<()>) -> impl IntoView {
    let done = Callback::new(move |()| {
        open.set(None);
        on_done.run(());
    });
    let close = Callback::new(move |()| open.set(None));
    let expanded = move |transfer: bool| {
        move || {
            let shown = match open.get() {
                Some(CashForm::Transfer { .. }) => transfer,
                Some(CashForm::Owner { .. }) => !transfer,
                None => false,
            };
            if shown { "true" } else { "false" }
        }
    };

    view! {
        <div class="mt-5 flex flex-wrap items-center justify-between gap-2">
            <h2 class="font-semibold">"Hesaplar"</h2>
            <div class="flex flex-wrap gap-2">
                <button
                    type="button"
                    class=SMALL_BUTTON
                    aria-expanded=expanded(true)
                    on:click=move |_| open.set(Some(CashForm::Transfer { into: None }))
                >
                    "Virman / bozdurma"
                </button>
                <button
                    type="button"
                    class=SMALL_BUTTON
                    aria-expanded=expanded(false)
                    on:click=move |_| open.set(Some(CashForm::Owner { deposit_into: None }))
                >
                    "Kasaya koy / kasadan al"
                </button>
            </div>
        </div>
        {move || match open.get() {
            Some(CashForm::Transfer { into }) => {
                Some(view! { <TransferPanel into on_done=done on_close=close /> }.into_any())
            }
            Some(CashForm::Owner { deposit_into }) => {
                Some(view! { <OwnerPanel deposit_into on_done=done on_close=close /> }.into_any())
            }
            None => None,
        }}
    }
}

/// Son işlemler listesinin bir satırı: virman, bozdurma ya da sahip hareketi.
struct Move {
    date: Date,
    is_transfer: bool,
    id: Uuid,
    text: String,
    status: DocumentStatus,
}

/// Son virmanlar ve sahip hareketleri; iptal. `version` değişince yeniden okunur.
#[component]
pub fn RecentMoves(#[prop(into)] version: Signal<u32>, on_changed: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_cancel = can(Permission::InvoiceCancel);
    let transfers = LocalResource::new(move || {
        version.track();
        api_money::transfers()
    });
    let owner = LocalResource::new(move || {
        version.track();
        api_money::owner_movements()
    });
    // İptal bölümü açık olan satır: (virman mı, kimlik). Aynı anda yalnızca biri açılır.
    let cancelling = RwSignal::new(None::<(bool, Uuid)>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let confirm = Callback::new(move |reason: String| {
        let Some((is_transfer, id)) = cancelling.get_untracked() else {
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = if is_transfer {
                api_money::cancel_transfer(id, reason).await.map(|_| ())
            } else {
                api_money::cancel_owner_movement(id, reason)
                    .await
                    .map(|_| ())
            };
            match result {
                Ok(()) => {
                    cancelling.set(None);
                    toasts.show("İşlem iptal edildi.");
                    on_changed.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    });

    view! {
        <h2 class="mt-6 font-semibold">"Son işlemler"</h2>
        <p class="mt-1 text-sm text-slate-600">
            "Son virmanlar, bozdurmalar ve işletme sahibinin hareketleri."
            <Show when=move || can_cancel.get()>
                " Yanlış girilen işlem \"İptal et\" ile geri alınır."
            </Show>
        </p>
        {move || {
            let (transfers, owner) = match (transfers.get(), owner.get()) {
                (None, _) | (_, None) => {
                    return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any();
                }
                (Some(Err(error)), _) | (_, Some(Err(error))) => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                (Some(Ok(transfers)), Some(Ok(owner))) => (transfers, owner),
            };
            let mut items: Vec<Move> = Vec::new();
            for t in transfers.into_iter().take(10) {
                let text = if t.from_currency == t.to_currency {
                    format!(
                        "Virman: {} → {} · {}",
                        t.from_account_name,
                        t.to_account_name,
                        money(t.from_amount, t.from_currency),
                    )
                } else {
                    format!(
                        "Bozdurma: {} {} → {} {}{}",
                        t.from_account_name,
                        money(t.from_amount, t.from_currency),
                        t.to_account_name,
                        money(t.to_amount, t.to_currency),
                        if t.fx_difference_try.is_zero() {
                            String::new()
                        } else {
                            format!(" · kur farkı {}", money(t.fx_difference_try, Currency::Try))
                        },
                    )
                };
                items.push(Move {
                    date: t.transfer_date,
                    is_transfer: true,
                    id: t.id,
                    text,
                    status: t.status,
                });
            }
            for m in owner.into_iter().take(10) {
                let text = format!(
                    "{}: {} · {}",
                    match m.input.direction {
                        OwnerMovementDirection::Withdrawal => "Sahip kasadan aldı",
                        OwnerMovementDirection::Deposit => "Sahip kasaya koydu",
                    },
                    m.money_account_name,
                    money(m.input.amount, m.currency),
                );
                items.push(Move {
                    date: m.input.moved_on,
                    is_transfer: false,
                    id: m.id,
                    text,
                    status: m.status,
                });
            }
            if items.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz virman ya da sahip hareketi yok."
                        hint="Hesaplar arasında para aktarmak için yukarıdaki \"Virman / bozdurma\"ya basın."
                    />
                }
                    .into_any();
            }
            items.sort_by_key(|item| std::cmp::Reverse(item.date));
            view! {
                <ul
                    class="mt-2 divide-y divide-slate-100 rounded-xl bg-white px-4 text-sm shadow-sm"
                    aria-label="Son işlemler"
                >
                    {items
                        .into_iter()
                        .map(|item| {
                            let key = (item.is_transfer, item.id);
                            let posted = item.status == DocumentStatus::Posted;
                            let cancelled = item.status == DocumentStatus::Cancelled;
                            let title = if item.is_transfer {
                                "Virman iptal edilsin mi?"
                            } else {
                                "Sahip hareketi iptal edilsin mi?"
                            };
                            view! {
                                <li class="py-2.5">
                                    <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
                                        <span
                                            class="min-w-0 flex-1 basis-56 break-words"
                                            class=("text-slate-500", cancelled)
                                        >
                                            {format::date(item.date)}
                                            " · "
                                            {item.text}
                                            {status_badge(item.status)}
                                        </span>
                                        <Show when=move || posted && can_cancel.get()>
                                            <button
                                                type="button"
                                                class="text-sm font-medium text-red-700 hover:underline"
                                                on:click=move |_| {
                                                    error.set(None);
                                                    cancelling.set(Some(key));
                                                }
                                            >
                                                "İptal et"
                                            </button>
                                        </Show>
                                    </div>
                                    // İptal bölümü iptal edilen satırın hemen altında açılır.
                                    <Show when=move || cancelling.get() == Some(key)>
                                        <ReasonPanel
                                            title=title
                                            explanation="İşlem ters kayıtla geri alınır ve hesapların bakiyesi eski haline döner. İptal geri alınamaz; gerekirse işlemi yeniden girersiniz."
                                            busy
                                            error
                                            on_confirm=confirm
                                            on_close=Callback::new(move |()| cancelling.set(None))
                                        />
                                    </Show>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Hesaplar yüklenemediyse formun üstünde nedeni yazar: boş seçim kutusu "hesap yok" gibi
/// görünmesin.
fn accounts_error(
    accounts: LocalResource<Result<Vec<MoneyAccount>, api::ApiError>>,
) -> impl IntoView {
    move || match accounts.get() {
        Some(Err(error)) => Some(view! {
            <LoadError message=format!("Hesaplar yüklenemedi: {}", error.message()) />
        }),
        _ => None,
    }
}

#[component]
fn TransferPanel(
    /// Giren hesap seçili başlar.
    into: Option<Uuid>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let list = Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let from = RwSignal::new(None::<Uuid>);
    let to = RwSignal::new(into);
    let date = RwSignal::new(iso(today()));
    let from_amount = RwSignal::new(String::new());
    let to_amount = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let currency_of = move |id: Option<Uuid>| -> Option<Currency> {
        let id = id?;
        list.with(|l| l.iter().find(|a| a.id == id).map(|a| a.fields.currency))
    };
    let exchange = move || {
        let (a, b) = (currency_of(from.get()), currency_of(to.get()));
        a.is_some() && b.is_some() && a != b
    };
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let id = Uuid::now_v7();
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let (Some(from_id), Some(to_id)) = (from.get_untracked(), to.get_untracked()) else {
            error.set(Some("İki hesabı da seçin.".to_owned()));
            return;
        };
        if from_id == to_id {
            error.set(Some("Çıkan ve giren hesap aynı olamaz.".to_owned()));
            return;
        }
        let Some(value) = amount(&from_amount.get_untracked()) else {
            error.set(Some("Çıkan tutarı yazın (örnek: 1.234,56).".to_owned()));
            return;
        };
        let is_exchange = exchange();
        let to_value = amount(&to_amount.get_untracked());
        if is_exchange && to_value.is_none() {
            error.set(Some(
                "Bozdurmada giren tutarı da yazın: bankanın verdiği tutar.".to_owned(),
            ));
            return;
        }
        let Some(transfer_date) = parse_iso(&date.get_untracked()) else {
            error.set(Some("Tarihi seçin.".to_owned()));
            return;
        };
        let input = MoneyTransferInput {
            transfer_date,
            from_account_id: from_id,
            to_account_id: to_id,
            from_amount: value,
            to_amount: if is_exchange { to_value } else { None },
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::save_transfer(id, &input).await {
                Ok(saved) => {
                    let what = if is_exchange { "Bozdurma" } else { "Virman" };
                    toasts.show(if saved.fx_difference_try.is_zero() {
                        format!("{what} kaydedildi.")
                    } else {
                        format!(
                            "{what} kaydedildi. Kur farkı: {}",
                            money(saved.fx_difference_try, Currency::Try)
                        )
                    });
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    let all = Callback::new(|_: MoneyAccount| true);
    view! {
        <Panel title="Virman / döviz bozdurma".to_owned() on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div>
                    <p class="text-sm text-slate-600">
                        "Bir hesaptan ötekine para aktarır. Hesapların para birimi aynıysa virman, farklıysa \
                         döviz bozdurmadır: bozdurmada bankanın verdiği tutarı siz yazarsınız, aradaki fark kur \
                         farkı kârı ya da zararı olur. İşlem hemen kesinleşir; yanlışsa \"Son işlemler\"den \
                         iptal edilir."
                    </p>
                    <AccountantNote text="Bozdurmada satılan döviz kayıtlı TL değeriyle çıkar; alınan parayla arasındaki fark 646 (kâr) ya da 656 (zarar) hesabına yazılır." />
                </div>
                {accounts_error(accounts)}
                <div class="grid gap-4 sm:grid-cols-2">
                    <AccountSelect label="Çıkan hesap" accounts=list selected=from filter=all />
                    <AccountSelect label="Giren hesap" accounts=list selected=to filter=all />
                    <Field label="Çıkan tutar" error=no_error()>
                        <input
                            type="text"
                            inputmode="decimal"
                            placeholder="0,00"
                            class=format!("{INPUT} text-right tabular-nums")
                            bind:value=from_amount
                        />
                    </Field>
                    <Show when=exchange>
                        <Field label="Giren tutar" error=no_error() hint="Bozdurmada bankanın verdiği tutar">
                            <input
                                type="text"
                                inputmode="decimal"
                                placeholder="0,00"
                                class=format!("{INPUT} text-right tabular-nums")
                                bind:value=to_amount
                            />
                        </Field>
                    </Show>
                    <Field label="Tarih" error=no_error()>
                        <input type="date" class=INPUT bind:value=date />
                    </Field>
                    <DateWarnings date=date class="order-last col-span-full" />
                    <Field label="Not" error=no_error()>
                        <input type="text" class=INPUT bind:value=notes />
                    </Field>
                </div>
                <ErrorAlert message=error />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        {move || if exchange() { "Bozdurmayı kaydet" } else { "Virmanı kaydet" }}
                    </button>
                </div>
            </form>
        </Panel>
    }
}

#[component]
fn OwnerPanel(
    /// Verildiyse form "Kasaya koydu" ve bu hesap seçili başlar.
    deposit_into: Option<Uuid>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let list = Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let account = RwSignal::new(deposit_into);
    let withdrawal = RwSignal::new(deposit_into.is_none());
    let date = RwSignal::new(iso(today()));
    let value = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let id = Uuid::now_v7();
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(account_id) = account.get_untracked() else {
            error.set(Some("Hesabı seçin.".to_owned()));
            return;
        };
        let Some(amount_value) = amount(&value.get_untracked()) else {
            error.set(Some("Tutarı yazın (örnek: 1.234,56).".to_owned()));
            return;
        };
        let Some(moved_on) = parse_iso(&date.get_untracked()) else {
            error.set(Some("Tarihi seçin.".to_owned()));
            return;
        };
        let direction = if withdrawal.get_untracked() {
            OwnerMovementDirection::Withdrawal
        } else {
            OwnerMovementDirection::Deposit
        };
        let input = OwnerMovementInput {
            moved_on,
            direction,
            money_account_id: account_id,
            amount: amount_value,
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::save_owner_movement(id, &input).await {
                Ok(_) => {
                    toasts.show("Sahip hareketi kaydedildi.");
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <Panel title="Kasaya koy / kasadan al".to_owned() on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div>
                    <p class="text-sm text-slate-600">
                        "İşletme sahibinin kasadan ya da bankadan kendisi için aldığı, ya da kendi cebinden \
                         koyduğu para. Gider ya da gelir sayılmaz. İşlem hemen kesinleşir; yanlışsa \"Son \
                         işlemler\"den iptal edilir."
                    </p>
                    <AccountantNote text="331 Ortaklara Borçlar hesabına yazılır." />
                </div>
                {accounts_error(accounts)}
                <div class="grid gap-4 sm:grid-cols-2">
                    <Field label="İşlem" error=no_error()>
                        <select
                            class=INPUT
                            on:change=move |event| withdrawal.set(event_target_value(&event) != "deposit")
                        >
                            <option value="withdrawal" selected=move || withdrawal.get()>
                                "Kasadan aldı"
                            </option>
                            <option value="deposit" selected=move || !withdrawal.get()>
                                "Kasaya koydu"
                            </option>
                        </select>
                    </Field>
                    <AccountSelect
                        label="Hesap"
                        accounts=list
                        selected=account
                        filter=Callback::new(|_: MoneyAccount| true)
                    />
                    <Field label="Tutar" error=no_error()>
                        <input
                            type="text"
                            inputmode="decimal"
                            placeholder="0,00"
                            class=format!("{INPUT} text-right tabular-nums")
                            bind:value=value
                        />
                    </Field>
                    <Field label="Tarih" error=no_error()>
                        <input type="date" class=INPUT bind:value=date />
                    </Field>
                    <DateWarnings date=date class="order-last col-span-full" />
                </div>
                <Field label="Not" error=no_error()>
                    <input type="text" class=INPUT bind:value=notes />
                </Field>
                <ErrorAlert message=error />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        "Hareketi kaydet"
                    </button>
                </div>
            </form>
        </Panel>
    }
}

/// Hesap dökümü: `/hesap-hareketleri/{id}`.
#[component]
pub fn AccountMovementsPage() -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let location = use_location();
    let id = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/hesap-hareketleri/")
                .and_then(|rest| rest.trim_end_matches('/').parse::<Uuid>().ok())
        })
    });
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let statement = LocalResource::new(move || {
        let (id, from, to) = (id.get(), from.get(), to.get());
        async move {
            match id {
                Some(id) => Some(api_money::account_movements(id, from, to).await),
                None => None,
            }
        }
    });
    // Tarih aralığı listeyi daraltıyor mu (boş dökümün metni buna göre değişir).
    let filtered = move || !from.with(String::is_empty) || !to.with(String::is_empty);
    let clear = move |_| {
        from.set(String::new());
        to.set(String::new());
    };
    view! {
        <BackLink href="/kasa-banka" label="Kasa ve banka" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {move || match statement.get() {
                    Some(Some(Ok(s))) => format!("{} · hareketler", s.account.name),
                    _ => "Hesap hareketleri".to_owned(),
                }}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                {move || {
                    id.get()
                        .filter(|_| can_edit.get())
                        .map(|id| {
                            view! {
                                <IconLink
                                    icon=ActionIcon::Edit
                                    label="Hesabı düzenle"
                                    href=format!("/kasa-banka/{id}/duzenle")
                                    text=Some("Düzenle".to_owned())
                                />
                            }
                        })
                }}
            </div>
        </div>
        <p class=LEAD>
            "Hesaba giren ve çıkan paralar, her hareketten sonraki bakiyeyle. Açıklamaya tıklayınca hareketin kendi kaydı açılır."
        </p>
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <FilterField label="Başlangıç">
                <input type="date" class=sized_input("w-40") bind:value=from />
            </FilterField>
            <FilterField label="Bitiş">
                <input type="date" class=sized_input("w-40") bind:value=to />
            </FilterField>
        </div>
        {move || match statement.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(None) => view! { <p class=NOTE_BOX>"Hesap bulunamadı."</p> }.into_any(),
            Some(Some(Err(error))) => view! { <LoadError message=error.message() /> }.into_any(),
            Some(Some(Ok(s))) => {
                let code = s.account.currency;
                let empty = s.movements.is_empty();
                view! {
                    // Telefonda iki sütun: açıklama (tarihiyle) ve alt alta tutar ile bakiye; geniş
                    // ekranda giren, çıkan ve bakiye ayrı sütunlardadır. Sütunlar `colspan` yerine
                    // gizlenen hücrelerle hizalanır (gizli hücre sütun tutmaz).
                    <div class=TABLE_BOX>
                        <table class="w-full text-left text-sm">
                            <thead class=THEAD>
                                <tr>
                                    <th scope="col" class=format!("hidden {TH} sm:table-cell")>"Tarih"</th>
                                    <th scope="col" class=TH>"Açıklama"</th>
                                    <th scope="col" class=format!("hidden {TH} text-right sm:table-cell")>"Giren"</th>
                                    <th scope="col" class=format!("hidden {TH} text-right sm:table-cell")>"Çıkan"</th>
                                    <th scope="col" class=format!("hidden {TH} text-right sm:table-cell")>"Bakiye"</th>
                                    <th scope="col" class=format!("hidden {TH} text-right md:table-cell")>"TL bakiye"</th>
                                    <th scope="col" class=format!("{TH} text-right sm:hidden")>"Tutar / bakiye"</th>
                                </tr>
                            </thead>
                            <tbody class="divide-y divide-slate-100">
                                <tr class="bg-slate-50">
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=TD>"Devir"</td>
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=format!("hidden {TD} whitespace-nowrap text-right tabular-nums sm:table-cell")>{money(s.opening, code)}</td>
                                    <td class=format!("hidden {TD} whitespace-nowrap text-right tabular-nums md:table-cell")>{money(s.opening_try, Currency::Try)}</td>
                                    <td class=format!("{TD} whitespace-nowrap text-right tabular-nums sm:hidden")>{money(s.opening, code)}</td>
                                </tr>
                                {empty
                                    .then(|| {
                                        let text = if filtered() {
                                            "Bu tarih aralığında hareket yok."
                                        } else {
                                            "Bu hesapta henüz hareket yok. Tahsilat, ödeme, masraf ve virmanlar kesinleşince burada görünür."
                                        };
                                        // Tek hücre bütün sütunları kaplar: dar ekranda gizlenen
                                        // sütunlar sayılmaz, metin bir kez yazılır.
                                        view! {
                                            <tr>
                                                <td colspan="7" class="px-4 py-6 text-center text-slate-500">{text}</td>
                                            </tr>
                                        }
                                    })}
                                {s.movements
                                    .into_iter()
                                    .map(|m| {
                                        let link = source_link(&m.source_type, m.source_id);
                                        let date = format::date(m.date);
                                        let incoming = !m.money_in.is_zero();
                                        let outgoing = !m.money_out.is_zero();
                                        // Telefondaki tek tutar: giren artı, çıkan eksi.
                                        let signed = if incoming {
                                            format!("+{}", format::decimal(m.money_in, 2))
                                        } else if outgoing {
                                            format!("−{}", format::decimal(m.money_out, 2))
                                        } else {
                                            "—".to_owned()
                                        };
                                        view! {
                                            <tr>
                                                <td class=format!("hidden {TD} whitespace-nowrap sm:table-cell")>{date.clone()}</td>
                                                <td class=TD>
                                                    <span class="block text-xs text-slate-500 sm:hidden">{date}</span>
                                                    {match link {
                                                        Some(href) => view! { <A href=href attr:class="text-sky-800 hover:underline">{m.description.clone()}</A> }.into_any(),
                                                        None => view! { <span>{m.description.clone()}</span> }.into_any(),
                                                    }}
                                                    // Fiş numarası müşavir içindir: ekranda yazmaz,
                                                    // üstüne gelince görünür.
                                                    <span
                                                        class="block text-xs text-slate-500"
                                                        title=format!("Muhasebe fiş no {}", m.entry_no)
                                                    >
                                                        {movement_label(&m.source_type, incoming)}
                                                    </span>
                                                </td>
                                                <td class=format!("hidden {TD} text-right tabular-nums sm:table-cell")>{incoming.then(|| format::decimal(m.money_in, 2))}</td>
                                                <td class=format!("hidden {TD} text-right tabular-nums sm:table-cell")>{outgoing.then(|| format::decimal(m.money_out, 2))}</td>
                                                <td class=format!("hidden {TD} text-right tabular-nums sm:table-cell")>{format::decimal(m.balance, 2)}</td>
                                                <td class=format!("hidden {TD} text-right tabular-nums md:table-cell")>{format::decimal(m.balance_try, 2)}</td>
                                                <td class=format!("{TD} whitespace-nowrap text-right align-top tabular-nums sm:hidden")>
                                                    <span
                                                        class="block font-medium"
                                                        class=("text-emerald-700", incoming)
                                                        class=("text-red-700", !incoming && outgoing)
                                                    >
                                                        {signed}
                                                    </span>
                                                    <span class="block text-xs text-slate-500">
                                                        {format!("bakiye {}", format::decimal(m.balance, 2))}
                                                    </span>
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()}
                            </tbody>
                            <tfoot class="border-t border-slate-200 font-semibold">
                                <tr>
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=TD>"Kapanış"</td>
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=format!("hidden {TD} sm:table-cell")></td>
                                    <td class=format!("hidden {TD} whitespace-nowrap text-right tabular-nums sm:table-cell")>{money(s.closing, code)}</td>
                                    <td class=format!("hidden {TD} whitespace-nowrap text-right tabular-nums md:table-cell")>{money(s.closing_try, Currency::Try)}</td>
                                    <td class=format!("{TD} whitespace-nowrap text-right tabular-nums sm:hidden")>{money(s.closing, code)}</td>
                                </tr>
                            </tfoot>
                        </table>
                    </div>
                    {(empty && filtered())
                        .then(|| {
                            view! {
                                <div class="mt-3">
                                    <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                        "Süzgeci temizle"
                                    </button>
                                </div>
                            }
                        })}
                }
                    .into_any()
            }
        }}
    }
}
