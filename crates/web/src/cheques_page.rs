//! Alınan çekler (PLAN.md 6.3): portföy, vadeye kalan gün; tahsil, ciro, karşılıksız/iade.
//! Çekler kart olarak dizilir (telefonda da bütün bilgiler görünür); kartın tamamı çekin
//! alındığı tahsilatı açar. İşlem formları pencere değil, çekin kartının altında açılan
//! bölümlerdir; listede aynı anda yalnızca biri açık olur.

use std::collections::HashMap;

use dirhem_api_types::{
    AllocationInput, BounceCheque, Cheque, ChequeStatus, CollectCheque, EndorseCheque,
    MoneyAccount, Permission,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_money;
use crate::money_ui::{
    AccountSelect, PartyChoice, PartyPicker, SMALL_BUTTON, amount, iso, money, no_error, parse_iso,
    today,
};
use crate::ui::{
    AccountantNote, Badge, CARD_LINK, CARD_LIST, DANGER_BUTTON, EmptyState, ErrorAlert, Field,
    FilterField, INPUT, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON, PageHeader, Panel,
    SECONDARY_BUTTON, Toasts, Tone, can, sized_input,
};

fn status_label(status: ChequeStatus) -> (&'static str, Tone) {
    match status {
        ChequeStatus::Portfolio => ("portföyde", Tone::Info),
        ChequeStatus::Collected => ("tahsil edildi", Tone::Neutral),
        ChequeStatus::Endorsed => ("ciro edildi", Tone::Neutral),
        ChequeStatus::Bounced => ("karşılıksız", Tone::Warning),
        ChequeStatus::Returned => ("iade", Tone::Neutral),
    }
}

/// Durum süzgecinin seçenek değeri (`None`: tümü).
fn filter_key(filter: Option<ChequeStatus>) -> &'static str {
    match filter {
        Some(ChequeStatus::Portfolio) => "portfolio",
        Some(ChequeStatus::Collected) => "collected",
        Some(ChequeStatus::Endorsed) => "endorsed",
        Some(ChequeStatus::Bounced) => "bounced",
        Some(ChequeStatus::Returned) => "returned",
        None => "all",
    }
}

/// Çekin kartının altında açılan işlem formu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Collect,
    Endorse,
    Bounce,
}

/// Sayfa portföydeki çeklerle açılır.
const DEFAULT_FILTER: Option<ChequeStatus> = Some(ChequeStatus::Portfolio);

#[component]
pub fn ChequesPage() -> impl IntoView {
    let filter = RwSignal::new(DEFAULT_FILTER);
    let rows = LocalResource::new(move || api_money::cheques(filter.get()));
    // Açık form: (çek, işlem). Listede aynı anda yalnızca biri açılır.
    let action = RwSignal::new(None::<(Uuid, Action)>);
    let can_bounce = can(Permission::InvoiceCancel);
    let done = Callback::new(move |()| {
        action.set(None);
        rows.refetch();
    });
    let close = Callback::new(move |()| action.set(None));

    view! {
        <PageHeader
            title="Çekler"
            lead="Müşteriden alınan çekler. Çek alınırken müşterinin borcu kapanır; bankada tahsil edilince kur farkı o gün yazılır. Karşılıksız çıkarsa borç geri açılır. Karta tıklayınca çekin alındığı tahsilat açılır."
        />
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <FilterField label="Durum">
                <select
                    class=sized_input("w-48")
                    prop:value=move || filter_key(filter.get())
                    on:change=move |event| {
                        action.set(None);
                        filter
                            .set(
                                match event_target_value(&event).as_str() {
                                    "collected" => Some(ChequeStatus::Collected),
                                    "endorsed" => Some(ChequeStatus::Endorsed),
                                    "bounced" => Some(ChequeStatus::Bounced),
                                    "returned" => Some(ChequeStatus::Returned),
                                    "all" => None,
                                    _ => Some(ChequeStatus::Portfolio),
                                },
                            )
                    }
                >
                    <option value="portfolio">"Portföyde"</option>
                    <option value="collected">"Tahsil edilenler"</option>
                    <option value="endorsed">"Ciro edilenler"</option>
                    <option value="bounced">"Karşılıksızlar"</option>
                    <option value="returned">"İadeler"</option>
                    <option value="all">"Tümü"</option>
                </select>
            </FilterField>
        </div>
        {move || {
            let mut list: Vec<Cheque> = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                const HOW: &str = "Müşteriden çek alınca \"Tahsilatlar\"da yöntemi \"Çek\" olan bir tahsilat girin; çek buraya kendiliğinden gelir.";
                return match filter.get() {
                    None => view! { <EmptyState text="Henüz çek yok." hint=HOW /> }.into_any(),
                    Some(ChequeStatus::Portfolio) => {
                        view! {
                            <EmptyState text="Portföyde bekleyen çek yok." hint=HOW>
                                <button
                                    type="button"
                                    class=SECONDARY_BUTTON
                                    on:click=move |_| filter.set(None)
                                >
                                    "Tüm çekleri göster"
                                </button>
                            </EmptyState>
                        }
                            .into_any()
                    }
                    Some(_) => {
                        view! {
                            <EmptyState text="Bu durumda çek yok.">
                                <button
                                    type="button"
                                    class=SECONDARY_BUTTON
                                    on:click=move |_| filter.set(DEFAULT_FILTER)
                                >
                                    "Süzgeci temizle"
                                </button>
                            </EmptyState>
                        }
                            .into_any()
                    }
                };
            }
            // Portföydekiler üstte, vadesi yaklaşan önce.
            list.sort_by_key(|c| (c.status != ChequeStatus::Portfolio, c.due_date));
            let count = format!("{} çek", list.len());
            view! {
                <ul class=CARD_LIST aria-label="Çekler">
                    {list
                        .into_iter()
                        .map(|cheque| {
                            view! { <ChequeCard cheque action can_bounce on_done=done on_close=close /> }
                        })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki çek: solda çek no, banka, durum, müşteri ve vade; sağda tutar ve (portföydeyse)
/// işlem düğmeleri. Seçilen işlemin formu kartın hemen altında açılır.
#[component]
fn ChequeCard(
    cheque: Cheque,
    action: RwSignal<Option<(Uuid, Action)>>,
    #[prop(into)] can_bounce: Signal<bool>,
    on_done: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let id = cheque.id;
    let (text, tone) = status_label(cheque.status);
    let portfolio = cheque.status == ChequeStatus::Portfolio;
    let days = cheque.days_to_due;
    let urgent = portfolio && days <= 7;
    let due = if portfolio {
        format!(
            "vade {} · {}",
            format::date(cheque.due_date),
            if days < 0 {
                format!("{} gün geçti", -days)
            } else if days == 0 {
                "bugün".to_owned()
            } else {
                format!("{days} gün kaldı")
            },
        )
    } else {
        format!("vade {}", format::date(cheque.due_date))
    };
    let title = format!("{} · {}", cheque.cheque_no, cheque.bank_name);
    let drawer = match &cheque.drawer {
        Some(drawer) => format!(" · keşideci {drawer}"),
        None => String::new(),
    };
    // Bu kartın açık formu; başka kartın formu açılıp kapanınca yeniden çizilmez.
    let open = Memo::new(move |_| {
        action
            .get()
            .filter(|(cheque, _)| *cheque == id)
            .map(|(_, kind)| kind)
    });
    let start = move |kind: Action| move |_: leptos::ev::MouseEvent| action.set(Some((id, kind)));
    let stored = StoredValue::new(cheque.clone());

    view! {
        <li>
            <div class=LIST_CARD>
                <div class="min-w-0 flex-1 basis-64 break-words">
                    {match cheque.payment_id {
                        Some(payment) => {
                            view! { <A href=format!("/odeme/{payment}") attr:class=CARD_LINK>{title}</A> }
                                .into_any()
                        }
                        None => view! { <span class="font-medium text-slate-900">{title}</span> }.into_any(),
                    }}
                    <Badge text tone />
                    <p class="mt-0.5 text-sm text-slate-700">
                        <A
                            href=format!("/cariler/{}", cheque.party_id)
                            attr:class="relative z-10 text-sky-800 hover:underline"
                        >
                            {cheque.party_name.clone()}
                        </A>
                        {drawer}
                    </p>
                    <p
                        class="mt-0.5 text-xs"
                        class=("text-red-700", urgent)
                        class=("text-slate-500", !urgent)
                    >
                        {due}
                    </p>
                    {cheque
                        .endorsed_to_name
                        .clone()
                        .map(|name| {
                            view! { <p class="mt-0.5 text-xs text-slate-500">{format!("ciro: {name}")}</p> }
                        })}
                    {cheque
                        .notes
                        .clone()
                        .map(|notes| view! { <p class="mt-0.5 text-xs text-slate-500">{notes}</p> })}
                </div>
                <div class="ml-auto text-right">
                    <p class="whitespace-nowrap font-semibold tabular-nums">
                        {money(cheque.amount, cheque.currency)}
                    </p>
                    // Düğmeler, kartı kaplayan bağlantının üstündedir.
                    {portfolio
                        .then(|| {
                            view! {
                                <div class="relative z-10 mt-2 flex flex-wrap justify-end gap-2">
                                    <button type="button" class=SMALL_BUTTON on:click=start(Action::Collect)>
                                        "Tahsil"
                                    </button>
                                    <button type="button" class=SMALL_BUTTON on:click=start(Action::Endorse)>
                                        "Ciro"
                                    </button>
                                    <Show when=move || can_bounce.get()>
                                        <button
                                            type="button"
                                            class="rounded-lg border border-red-300 bg-white px-3 py-1.5 text-sm font-medium text-red-700 hover:bg-red-50"
                                            on:click=start(Action::Bounce)
                                        >
                                            "Karşılıksız / iade"
                                        </button>
                                    </Show>
                                </div>
                            }
                        })}
                </div>
            </div>
            {move || {
                open.get()
                    .map(|kind| {
                        let cheque = stored.get_value();
                        match kind {
                            Action::Collect => view! { <CollectPanel cheque on_done on_close /> }.into_any(),
                            Action::Endorse => view! { <EndorsePanel cheque on_done on_close /> }.into_any(),
                            Action::Bounce => view! { <BouncePanel cheque on_done on_close /> }.into_any(),
                        }
                    })
            }}
        </li>
    }
}

#[component]
fn CollectPanel(cheque: Cheque, on_done: Callback<()>, on_close: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let date = RwSignal::new(iso(today()));
    let account = RwSignal::new(None::<Uuid>);
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let list = Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let accounts_error = Signal::derive(move || match accounts.get() {
        Some(Err(error)) => Some(format!("Hesaplar yüklenemedi: {}", error.message())),
        _ => None,
    });
    let currency = cheque.currency;
    let id = cheque.id;
    let book = cheque.value_try;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(date) = parse_iso(&date.get_untracked()) else {
            error.set(Some("Tahsil tarihini seçin.".to_owned()));
            return;
        };
        let Some(account) = account.get_untracked() else {
            error.set(Some("Paranın girdiği hesabı seçin.".to_owned()));
            return;
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::collect_cheque(
                id,
                &CollectCheque {
                    date,
                    money_account_id: account,
                },
            )
            .await
            {
                Ok(_) => {
                    // Kur farkı: hesaba giren TL karşılığı ile çekin kayıtlı TL değeri arasındaki fark.
                    let day = iso(date);
                    let fx = match (
                        book,
                        api_money::account_movements(account, day.clone(), day).await,
                    ) {
                        (Some(book), Ok(statement)) => statement
                            .movements
                            .iter()
                            .find(|m| m.source_type == "cheque" && m.source_id == id)
                            .map(|m| m.try_in - book),
                        _ => None,
                    };
                    toasts.show(match fx {
                        Some(fx) if !fx.is_zero() => {
                            format!("Çek tahsil edildi. Kur farkı: {}", money(fx, Currency::Try))
                        }
                        _ => "Çek tahsil edildi.".to_owned(),
                    });
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    let foreign = currency != Currency::Try;
    view! {
        <Panel title=format!("Çek tahsili: {}", cheque.cheque_no) on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div>
                    <p class="text-sm text-slate-600">
                        {format!(
                            "{} · {}. Çek paraya çevrilince girilir: çek portföyden çıkar, para seçtiğiniz hesaba girer. Tahsil geri alınamaz; tarihi ve hesabı kontrol edin.",
                            cheque.party_name,
                            money(cheque.amount, currency),
                        )}
                    </p>
                    {foreign
                        .then(|| {
                            view! {
                                <p class="mt-1 text-sm text-slate-600">
                                    "Dövizli çekte, çekin kayıtlı TL değeri ile tahsil günü kuruyla TL karşılığı arasındaki fark kur farkı kârı ya da zararı olur."
                                    {book
                                        .map(|book| {
                                            format!(" Kayıtlı TL değeri: {}.", money(book, Currency::Try))
                                        })}
                                </p>
                            }
                        })}
                    <AccountantNote text="Çek 101 Alınan Çekler hesabından kayıtlı değeriyle çıkar, seçilen kasa ya da banka hesabına girer; kur farkı tahsil günü 646 (kâr) ya da 656 (zarar) hesabına yazılır." />
                </div>
                <div class="grid gap-4 sm:grid-cols-2">
                    <Field label="Tahsil tarihi" error=no_error()>
                        <input type="date" class=INPUT bind:value=date />
                    </Field>
                    <AccountSelect
                        label="Paranın girdiği hesap"
                        accounts=list
                        selected=account
                        filter=Callback::new(move |a: MoneyAccount| a.fields.currency == currency)
                        error=accounts_error
                    />
                </div>
                <ErrorAlert message=error />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        "Tahsil et"
                    </button>
                </div>
            </form>
        </Panel>
    }
}

#[component]
fn EndorsePanel(cheque: Cheque, on_done: Callback<()>, on_close: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let supplier = RwSignal::new(None::<PartyChoice>);
    let date = RwSignal::new(iso(today()));
    let rate = RwSignal::new(String::new());
    let settle = RwSignal::new(HashMap::<Uuid, String>::new());
    let currency = cheque.currency;
    let id = cheque.id;
    // Seçilen tedarikçinin açık alışları; tedarikçi değişince kutular boşalır.
    let open = LocalResource::new(move || {
        let party = supplier.with(|s| s.as_ref().map(|s| s.id));
        async move {
            match party {
                Some(party) => api_money::open_items(false, Some(party), None).await,
                None => Ok(Vec::new()),
            }
        }
    });
    Effect::new(move |previous: Option<Option<Uuid>>| {
        let current = supplier.with(|s| s.as_ref().map(|s| s.id));
        if previous.is_some_and(|p| p != current) {
            settle.set(HashMap::new());
        }
        current
    });
    let needs_rate = move || {
        open.get()
            .and_then(Result::ok)
            .unwrap_or_default()
            .iter()
            .any(|item| item.currency != currency)
    };
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let payment_id = Uuid::now_v7();
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(supplier) = supplier.get_untracked() else {
            error.set(Some("Tedarikçiyi seçin.".to_owned()));
            return;
        };
        let Some(date) = parse_iso(&date.get_untracked()) else {
            error.set(Some("Tarihi seçin.".to_owned()));
            return;
        };
        let allocations: Vec<AllocationInput> = settle
            .get_untracked()
            .iter()
            .filter_map(|(document, text)| {
                let value = amount(text)?;
                (!value.is_zero()).then_some(AllocationInput {
                    id: None,
                    document_id: *document,
                    settled_amount: value,
                })
            })
            .collect();
        let request = EndorseCheque {
            payment_id,
            date,
            supplier_id: supplier.id,
            conversion_rate: amount(&rate.get_untracked()),
            allocations,
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::endorse_cheque(id, &request).await {
                Ok(payment) => {
                    toasts.show(format!(
                        "Çek ciro edildi: {}",
                        payment.payment_no.unwrap_or_default()
                    ));
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <Panel title=format!("Çek cirosu: {}", cheque.cheque_no) on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <p class="text-sm text-slate-600">
                    {format!(
                        "{} tutarlı çek tedarikçiye verilir ve tedarikçinin açık alış faturalarını kapatır; kapatmayan kısmı tedarikçide avans olarak kalır. Ciro \"Ödemeler\"de ödeme olarak görünür; geri almak için o ödeme iptal edilir, çek portföye döner.",
                        money(cheque.amount, currency),
                    )}
                </p>
                <div class="grid gap-4 sm:grid-cols-2">
                    <PartyPicker label="Tedarikçi" role=PartyRole::Supplier selected=supplier />
                    <Field label="Tarih" error=no_error()>
                        <input type="date" class=INPUT bind:value=date />
                    </Field>
                </div>
                {move || {
                    if supplier.with(Option::is_none) {
                        return view! { <p class="text-sm text-slate-500">"Önce tedarikçiyi seçin."</p> }
                            .into_any();
                    }
                    let list = match open.get() {
                        None => return view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                        Some(Err(error)) => {
                            return view! {
                                <LoadError message=format!("Açık alışlar yüklenemedi: {}", error.message()) />
                            }
                                .into_any();
                        }
                        Some(Ok(list)) => list,
                    };
                    if list.is_empty() {
                        return view! {
                            <p class="text-sm text-slate-500">
                                "Açık alış faturası yok; çek tedarikçide avans olarak kalır."
                            </p>
                        }
                            .into_any();
                    }
                    view! {
                        <div>
                            <p class="text-sm font-medium text-slate-700">
                                "Kapatılacak alış faturaları"
                            </p>
                            <ul class="mt-1 divide-y divide-slate-100 text-sm">
                                {list
                                    .into_iter()
                                    .map(|item| {
                                        let document = item.document_id;
                                        view! {
                                            <li class="flex flex-wrap items-center justify-end gap-x-3 gap-y-1 py-2">
                                                <span class="min-w-0 flex-1 basis-40 break-words">
                                                    {item.document_no.clone()}
                                                    <span class="block text-xs text-slate-500">
                                                        {format!("vade {}", format::date(item.due_date))}
                                                    </span>
                                                </span>
                                                <span class="whitespace-nowrap tabular-nums">
                                                    {money(item.open_amount, item.currency)}
                                                </span>
                                                <input
                                                    type="text"
                                                    inputmode="decimal"
                                                    placeholder="0,00"
                                                    aria-label=format!("{} kapatılan", item.document_no)
                                                    class=format!("{} text-right tabular-nums", sized_input("w-32"))
                                                    prop:value=move || {
                                                        settle.with(|s| s.get(&document).cloned().unwrap_or_default())
                                                    }
                                                    on:input=move |event| {
                                                        let text = event_target_value(&event);
                                                        settle
                                                            .update(|s| {
                                                                s.insert(document, text);
                                                            });
                                                    }
                                                />
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </div>
                    }
                        .into_any()
                }}
                <Show when=needs_rate>
                    <div class="max-w-xs">
                        <Field
                            label="Çevirme kuru"
                            error=no_error()
                            hint="Fatura başka para birimindeyse: faturanın 1 birimi çekin kaç birimi eder"
                        >
                            <input
                                type="text"
                                inputmode="decimal"
                                class=format!("{INPUT} text-right tabular-nums")
                                bind:value=rate
                            />
                        </Field>
                    </div>
                </Show>
                <ErrorAlert message=error />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        "Ciro et"
                    </button>
                </div>
            </form>
        </Panel>
    }
}

#[component]
fn BouncePanel(cheque: Cheque, on_done: Callback<()>, on_close: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let date = RwSignal::new(iso(today()));
    let returned = RwSignal::new(false);
    let reason = RwSignal::new(String::new());
    let id = cheque.id;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(date) = parse_iso(&date.get_untracked()) else {
            error.set(Some("Tarihi seçin.".to_owned()));
            return;
        };
        let text = reason.get_untracked().trim().to_owned();
        if text.is_empty() {
            error.set(Some("Nedeni yazın.".to_owned()));
            return;
        }
        let is_return = returned.get_untracked();
        let request = BounceCheque {
            date,
            returned: is_return,
            reason: text,
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::bounce_cheque(id, &request).await {
                Ok(_) => {
                    toasts.show(if is_return {
                        "Çek iade edildi olarak işaretlendi; müşterinin borcu geri açıldı."
                    } else {
                        "Çek karşılıksız olarak işaretlendi; müşterinin borcu geri açıldı."
                    });
                    on_done.run(());
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <Panel title=format!("Karşılıksız / iade: {}", cheque.cheque_no) on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <p class="text-sm text-slate-600">
                    {format!(
                        "{} · {}. Çek ödenmediyse ya da müşteriye geri verildiyse girilir: çekin kapattığı faturalar yeniden açılır ve müşterinin borcu geri gelir. Bu işlem geri alınamaz.",
                        cheque.party_name,
                        money(cheque.amount, cheque.currency),
                    )}
                </p>
                <div class="grid gap-4 sm:grid-cols-2">
                    <Field label="Tarih" error=no_error()>
                        <input type="date" class=INPUT bind:value=date />
                    </Field>
                    <label class="flex items-center gap-2 text-sm sm:mt-6">
                        <input
                            type="checkbox"
                            class="h-4 w-4 rounded border-slate-300"
                            prop:checked=move || returned.get()
                            on:change=move |event| returned.set(event_target_checked(&event))
                        />
                        "Müşteriye iade edildi (karşılıksız değil)"
                    </label>
                </div>
                <Field label="Neden" error=no_error()>
                    <input type="text" class=INPUT bind:value=reason autocomplete="off" />
                </Field>
                <ErrorAlert message=error />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button type="submit" class=DANGER_BUTTON disabled=move || busy.get()>
                        {move || {
                            if returned.get() {
                                "İade edildi olarak işaretle"
                            } else {
                                "Karşılıksız olarak işaretle"
                            }
                        }}
                    </button>
                </div>
            </form>
        </Panel>
    }
}
