//! Vade ve bakiyeler (PLAN.md 6.2, 6.3): vade listesi, bakiye listesi, cari ekstresi ve
//! hesap bildirisi (carinin açık faturaları, bekleme günü ve durumuyla).
//!
//! Sekme ve ekstredeki cari adreste durur; adres değişince (sayfadaki cari bağlantısı, menü,
//! geri/ileri) ekran da değişir, ekstrede seçilen cari adrese yazılır:
//!   `/vade`                vade listesi
//!   `/vade?sekme=bakiye`   bakiye listesi
//!   `/vade?sekme=ekstre`   cari ekstresi, cari seçilmemiş
//!   `/vade?ekstre=<cari>`  o carinin ekstresi
//!   `/vade?ekstre=<cari>&tur=acik`  o carinin hesap bildirisi (açık faturaları)

use std::collections::BTreeMap;

use dirhem_api_types::{
    DocumentKind, OpenItem, OpenStatement, OpenStatementSection, PartyBalance, PaymentDirection,
    Statement, StatementLine,
};
use dirhem_domain::aging::{self, AgingStatus};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_money;
use crate::money_ui::{PartyChoice, PartyPicker, money, movement_label, no_error, source_link};
use crate::share::{SharePdf, file_safe};
use crate::ui::{
    EmptyState, Field, FilterField, INPUT, LEAD, LoadError, NOTE_BOX, SECONDARY_BUTTON, TABLE_BOX,
    TD, TH, THEAD, sized_input,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dues,
    Balances,
    Statement,
}

impl Tab {
    fn href(self) -> &'static str {
        match self {
            Self::Dues => "/vade",
            Self::Balances => "/vade?sekme=bakiye",
            Self::Statement => "/vade?sekme=ekstre",
        }
    }
}

fn statement_href(party: Uuid) -> String {
    format!("/vade?ekstre={party}")
}

/// Ekstre sekmesinin adresi: seçili cari ve görünüm (hareketler ya da açık faturalar).
fn statement_view_href(party: Option<Uuid>, open: bool) -> String {
    let base = match party {
        Some(id) => statement_href(id),
        None => Tab::Statement.href().to_owned(),
    };
    if open {
        format!("{base}&tur=acik")
    } else {
        base
    }
}

#[component]
pub fn DuesPage() -> impl IntoView {
    let query = use_query_map();
    let requested = Memo::new(move |_| {
        query.with(|q| q.get_str("ekstre").and_then(|id| id.parse::<Uuid>().ok()))
    });
    // Ekstre sekmesinde açık faturalar (hesap bildirisi) mı gösteriliyor.
    let open = Memo::new(move |_| query.with(|q| q.get_str("tur") == Some("acik")));
    let tab = Memo::new(move |_| {
        query.with(|q| match (q.get_str("ekstre"), q.get_str("sekme")) {
            (Some(_), _) | (None, Some("ekstre")) => Tab::Statement,
            (None, Some("bakiye")) => Tab::Balances,
            _ => Tab::Dues,
        })
    });
    let navigate = use_navigate();
    let tab_button = move |value: Tab, label: &'static str| {
        let navigate = navigate.clone();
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
                    // Açık sekmeye yeniden basmak ekstredeki cariyi silmesin.
                    if tab.get_untracked() != value {
                        navigate(value.href(), Default::default());
                    }
                }
            >
                {label}
            </button>
        }
    };
    view! {
        <h1 class="text-xl font-semibold">"Vade ve bakiyeler"</h1>
        <p class=LEAD>
            "Kim ne kadar borçlu ve vadesi ne zaman: açık faturalar, cari bakiyeleri ve cari ekstresi."
        </p>
        <div class="mt-3 flex gap-1 border-b border-slate-200">
            {tab_button(Tab::Dues, "Vade listesi")}
            {tab_button(Tab::Balances, "Bakiye listesi")}
            {tab_button(Tab::Statement, "Cari ekstresi")}
        </div>
        {move || match tab.get() {
            Tab::Dues => view! { <DueList /> }.into_any(),
            Tab::Balances => view! { <BalanceList /> }.into_any(),
            Tab::Statement => view! { <StatementView requested open /> }.into_any(),
        }}
    }
}

#[component]
fn DueList() -> impl IntoView {
    let receivable = RwSignal::new(true);
    let overdue_only = RwSignal::new(false);
    let rows = LocalResource::new(move || api_money::open_items(receivable.get(), None, None));
    view! {
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <FilterField label="Yön">
                <select
                    class=sized_input("w-56")
                    prop:value=move || if receivable.get() { "receivable" } else { "payable" }
                    on:change=move |event| receivable.set(event_target_value(&event) != "payable")
                >
                    <option value="receivable">"Alacaklar (müşteri)"</option>
                    <option value="payable">"Borçlar (tedarikçi)"</option>
                </select>
            </FilterField>
            <label class="flex items-center gap-2 py-2 text-sm">
                <input
                    type="checkbox"
                    class="h-4 w-4 rounded border-slate-300"
                    prop:checked=move || overdue_only.get()
                    on:change=move |event| overdue_only.set(event_target_checked(&event))
                />
                "Yalnızca vadesi gelen ve geçenler"
            </label>
        </div>
        {move || {
            let all: Vec<OpenItem> = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            // Hiç açık fatura yoksa yapılacak iş yoktur; hata gibi görünmez.
            if all.is_empty() {
                return if receivable.get() {
                    view! {
                        <EmptyState
                            text="Tahsil edilmemiş satış faturası yok."
                            hint="Fatura kesilince burada görünür; tahsilatı girilip kapatılınca listeden çıkar."
                        />
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Ödenmemiş alış faturası yok."
                            hint="Alış faturası kesinleşince burada görünür; ödemesi girilip kapatılınca listeden çıkar."
                        />
                    }
                        .into_any()
                };
            }
            let list: Vec<OpenItem> = all
                .into_iter()
                .filter(|i| !overdue_only.get() || i.overdue_days >= 0)
                .collect();
            if list.is_empty() {
                return view! {
                    <EmptyState text="Vadesi gelen ya da geçen fatura yok; açık faturaların vadesi ileride.">
                        <button
                            type="button"
                            class=SECONDARY_BUTTON
                            on:click=move |_| overdue_only.set(false)
                        >
                            "Süzgeci temizle"
                        </button>
                    </EmptyState>
                }
                    .into_any();
            }
            let mut totals: BTreeMap<String, (Currency, Decimal, Decimal)> = BTreeMap::new();
            for item in &list {
                let entry = totals
                    .entry(item.currency.to_string())
                    .or_insert((item.currency, Decimal::ZERO, Decimal::ZERO));
                entry.1 += item.open_amount;
                if item.overdue_days > 0 {
                    entry.2 += item.open_amount;
                }
            }
            view! {
                <div class="mt-4 flex flex-wrap gap-3">
                    {totals
                        .into_values()
                        .map(|(currency, total, overdue)| view! {
                            <div class="rounded-lg bg-white px-4 py-2 text-sm shadow-sm">
                                <span class="font-semibold tabular-nums">{money(total, currency)}</span>
                                {(!overdue.is_zero()).then(|| view! {
                                    <span class="ml-2 text-red-700">{format!("vadesi geçen {}", money(overdue, currency))}</span>
                                })}
                            </div>
                        })
                        .collect_view()}
                </div>
                // Geniş ekranda tablo gibi sütunlar; telefonda kart: solda cari, belge ve vade,
                // sağda tutar. Her bilgi bir kez yazılır, yalnız yeri değişir.
                <ul class=LIST_BOX aria-label="Açık faturalar">
                    <li aria-hidden="true" class=format!("hidden {THEAD} px-4 py-2.5 font-semibold sm:grid {DUE_COLUMNS}")>
                        <span>"Cari"</span>
                        <span>"Belge"</span>
                        <span>"Vade"</span>
                        <span class="text-right">"Açık tutar"</span>
                    </li>
                    {list
                        .into_iter()
                        .map(|item| {
                            let late = item.overdue_days > 0;
                            let party = item.party_id;
                            let days = if item.overdue_days > 0 {
                                format!("{} gün geçti", item.overdue_days)
                            } else if item.overdue_days == 0 {
                                "bugün".to_owned()
                            } else {
                                format!("{} gün kaldı", -item.overdue_days)
                            };
                            view! {
                                <li class=format!("{DUE_ROW} {DUE_COLUMNS}") class=("bg-red-50", late)>
                                    <div class="col-start-1 row-start-1 min-w-0 break-words">
                                        <A href=statement_href(party) attr:class="text-sky-800 hover:underline">
                                            {item.party_name.clone()}
                                        </A>
                                    </div>
                                    <div class="row-start-2 min-w-0 sm:col-start-2 sm:row-start-1">
                                        <span class="whitespace-nowrap">{item.document_no.clone()}</span>
                                        <span class="ml-1.5 text-xs text-slate-500 sm:ml-0 sm:block">
                                            {format::date(item.document_date)}
                                        </span>
                                    </div>
                                    <div
                                        class="row-start-3 text-xs sm:col-start-3 sm:row-start-1 sm:text-sm"
                                        class=("text-red-700", late)
                                    >
                                        <span class="sm:hidden">"Vade "</span>
                                        <span class="whitespace-nowrap">{format::date(item.due_date)}</span>
                                        <span class="ml-1.5 text-xs sm:ml-0 sm:block">{days}</span>
                                    </div>
                                    <div class="col-start-2 row-span-3 row-start-1 whitespace-nowrap text-right font-medium tabular-nums sm:col-start-4 sm:row-span-1 sm:font-normal">
                                        {money(item.open_amount, item.currency)}
                                    </div>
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

/// Satır listesinin kabı (vade listesi ve ekstre).
const LIST_BOX: &str =
    "mt-4 divide-y divide-slate-100 overflow-hidden rounded-xl bg-white text-sm shadow-sm";
/// Satır: telefonda iki sütun (bilgi, tutar), geniş ekranda tablonun sütunları.
const DUE_ROW: &str = "grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-0.5 px-4 py-2.5";
/// Vade listesinin geniş ekran sütunları: cari, belge, vade, tutar.
const DUE_COLUMNS: &str =
    "sm:grid-cols-[minmax(0,2fr)_minmax(0,1.4fr)_minmax(0,1fr)_minmax(7rem,auto)] sm:gap-x-4";

#[component]
fn BalanceList() -> impl IntoView {
    let rows = LocalResource::new(api_money::party_balances);
    view! {
        <p class="mt-3 text-sm text-slate-600">
            "Artı bakiye cari bize borçlu, eksi bakiye biz cariye borçluyuz. Toplam güncel kurla EUR karşılığıdır."
        </p>
        {move || {
            let list: Vec<PartyBalance> = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Bakiyesi olan cari yok."
                        hint="Fatura kesildikçe, tahsilat ve ödeme girildikçe cariler burada görünür."
                    />
                }
                    .into_any();
            }
            let grand: Decimal = list.iter().filter_map(|b| b.total_eur).sum();
            view! {
                <div class=TABLE_BOX>
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=TH>"Cari"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Bakiye"</th>
                                <th scope="col" class=format!("{TH} text-right")>"EUR karşılığı"</th>
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {list
                                .into_iter()
                                    .map(|row| {
                                        let party = row.party_id;
                                        view! {
                                            <tr>
                                                <td class=TD>
                                                    <A href=statement_href(party) attr:class="text-sky-800 hover:underline">
                                                        {row.party_name.clone()}
                                                    </A>
                                                </td>
                                                <td class=format!("{TD} text-right tabular-nums")>
                                                    {row.balances
                                                        .iter()
                                                        .map(|b| view! {
                                                            <span class="block whitespace-nowrap" class=("text-red-700", b.amount < Decimal::ZERO)>
                                                                {money(b.amount, b.currency)}
                                                            </span>
                                                        })
                                                        .collect_view()}
                                                </td>
                                                <td class=format!("{TD} whitespace-nowrap text-right tabular-nums")>
                                                    {row.total_eur.map(|t| money(t, Currency::Eur)).unwrap_or_else(|| "—".to_owned())}
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()}
                        </tbody>
                        <tfoot class="border-t border-slate-200 font-semibold">
                            <tr>
                                <td class=TD colspan="2">"Toplam"</td>
                                <td class=format!("{TD} text-right tabular-nums")>{money(grand, Currency::Eur)}</td>
                            </tr>
                        </tfoot>
                    </table>
                </div>
            }
            .into_any()
        }}
    }
}

#[component]
fn StatementView(requested: Memo<Option<Uuid>>, open: Memo<bool>) -> impl IntoView {
    let party = RwSignal::new(None::<PartyChoice>);
    // Adresteki cari okunamadıysa nedeni (bulunamadı, bağlantı).
    let party_problem = RwSignal::new(None::<String>);
    // Adresteki cari ekrana gelir (bağlantı, geri/ileri).
    Effect::new(move |_| {
        let wanted = requested.get();
        party_problem.set(None);
        if party.with_untracked(|p| p.as_ref().map(|p| p.id)) == wanted {
            return;
        }
        match wanted {
            None => party.set(None),
            Some(id) => leptos::task::spawn_local(async move {
                let found = api::party(id).await;
                // Yanıt gelene kadar adres başka cariye geçtiyse eskisi yazılmaz.
                if requested.try_get_untracked() != Some(Some(id)) {
                    return;
                }
                match found {
                    Ok(found) => party.set(Some(PartyChoice::from_party(&found))),
                    Err(error) => {
                        party_problem.set(Some(format!("Cari yüklenemedi: {}", error.message())))
                    }
                }
            }),
        }
    });
    // Listeden seçilen cari adrese yazılır: geri tuşu ve adresi paylaşmak çalışır.
    let navigate = use_navigate();
    Effect::new({
        let navigate = navigate.clone();
        move |_| {
            if let Some(id) = party.with(|p| p.as_ref().map(|p| p.id))
                && requested.get_untracked() != Some(id)
            {
                navigate(
                    &statement_view_href(Some(id), open.get_untracked()),
                    Default::default(),
                );
            }
        }
    });
    let currency = RwSignal::new(String::new());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    // Para birimi seçilmezse carinin bütün para birimleri gelir, her biri kendi bölümünde:
    // tek para birimi gösterilince carinin öteki para birimindeki borcu görünmüyordu.
    let statement = LocalResource::new(move || {
        let party = party.with(|p| p.as_ref().map(|p| p.id));
        let code: Option<Currency> = currency.get().parse().ok();
        let (from, to) = (from.get(), to.get());
        let wanted = !open.get();
        async move {
            match party {
                Some(id) if wanted => Some(api_money::statements(id, code, from, to).await),
                _ => None,
            }
        }
    });
    // Hesap bildirisi: bugün açık faturalar; tarih aralığı yoktur.
    let open_statement = LocalResource::new(move || {
        let party = party.with(|p| p.as_ref().map(|p| p.id));
        let code: Option<Currency> = currency.get().parse().ok();
        let wanted = open.get();
        async move {
            match party {
                Some(id) if wanted => Some(api_money::open_statement(id, code).await),
                _ => None,
            }
        }
    });
    let view_button = move |value: bool, label: &'static str| {
        let navigate = navigate.clone();
        view! {
            <button
                type="button"
                aria-pressed=move || if open.get() == value { "true" } else { "false" }
                class="rounded-lg border px-3 py-1.5 text-sm font-medium"
                class=("border-sky-700", move || open.get() == value)
                class=("bg-sky-50", move || open.get() == value)
                class=("text-sky-900", move || open.get() == value)
                class=("border-slate-300", move || open.get() != value)
                class=("bg-white", move || open.get() != value)
                on:click=move |_| {
                    if open.get_untracked() != value {
                        let id = party.with_untracked(|p| p.as_ref().map(|p| p.id));
                        navigate(&statement_view_href(id, value), Default::default());
                    }
                }
            >
                {label}
            </button>
        }
    };
    view! {
        <div role="group" aria-label="Ekstrede göster" class="mt-4 flex flex-wrap gap-1">
            {view_button(false, "Hareketler")}
            {view_button(true, "Açık faturalar")}
        </div>
        <div class="mt-3 grid gap-4 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-4">
            <div class="sm:col-span-2">
                <PartyPicker label="Cari" role=PartyRole::All selected=party filter=true />
            </div>
            <Field label="Para birimi" error=no_error()>
                <select class=INPUT on:change=move |event| currency.set(event_target_value(&event))>
                    <option value="">"Bütün para birimleri"</option>
                    {Currency::ALL
                        .into_iter()
                        .map(|code| view! { <option value=code.to_string()>{code.to_string()}</option> })
                        .collect_view()}
                </select>
            </Field>
            // Hesap bildirisi bugünü gösterir: tarih aralığı yalnız hareketlerde.
            <Show when=move || !open.get()>
                <div class="grid grid-cols-2 gap-2">
                    <Field label="Başlangıç" error=no_error()>
                        <input type="date" class=INPUT bind:value=from />
                    </Field>
                    <Field label="Bitiş" error=no_error()>
                        <input type="date" class=INPUT bind:value=to />
                    </Field>
                </div>
            </Show>
        </div>
        {move || {
            party.with(|p| p.as_ref().map(|p| (p.id, p.name.clone()))).map(|(id, name)| {
                let code = currency.get();
                let (href, file_name, title) = if open.get() {
                    let query = if code.is_empty() { String::new() } else { format!("?currency={code}") };
                    (
                        format!("/api/v1/parties/{id}/open-statement.pdf{query}"),
                        format!("hesap-bildirisi-{}.pdf", file_safe(&name)),
                        format!("Hesap bildirisi · {name}"),
                    )
                } else {
                    let mut query = Vec::new();
                    for (key, value) in [("currency", code), ("from", from.get()), ("to", to.get())] {
                        if !value.is_empty() {
                            query.push(format!("{key}={value}"));
                        }
                    }
                    (
                        format!("/api/v1/parties/{id}/statement.pdf?{}", query.join("&")),
                        format!("ekstre-{}.pdf", file_safe(&name)),
                        format!("Cari ekstresi · {name}"),
                    )
                };
                view! {
                    <div class="mt-3 flex items-center justify-end gap-4">
                        <SharePdf url=href.clone() file_name title />
                        <a href=href target="_blank" rel="noopener" class="text-sm font-medium text-sky-800 hover:underline">
                            "PDF olarak aç"
                        </a>
                    </div>
                }
            })
        }}
        {move || {
            if let Some(message) = party_problem.get() {
                return view! { <LoadError message /> }.into_any();
            }
            // Cari seçili (ya da adresten geliyor) ama ekstresi henüz gelmediyse bekleniyor.
            let waiting = party.with(Option::is_some) || requested.get().is_some();
            let chosen = party.with(Option::is_some);
            let pick_party = || {
                view! {
                    <EmptyState
                        text="Ekstre için cariyi seçin."
                        hint="Yukarıdaki \"Cari\" kutusuna unvanını ya da vergi numarasını yazın."
                    />
                }
                    .into_any()
            };
            if open.get() {
                return match open_statement.get() {
                    Some(Some(Err(error))) => view! { <LoadError message=error.message() /> }.into_any(),
                    Some(Some(Ok(statement))) if chosen => view! { <OpenStatementView statement /> }.into_any(),
                    _ if waiting => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    _ => pick_party(),
                };
            }
            match statement.get() {
                Some(Some(Err(error))) => view! { <LoadError message=error.message() /> }.into_any(),
                Some(Some(Ok(statements))) if chosen => {
                    let many = statements.len() > 1;
                    let note = many.then(|| {
                        let codes = statements
                            .iter()
                            .map(|s| s.currency.code())
                            .collect::<Vec<_>>()
                            .join(", ");
                        view! {
                            <p class="mt-4 text-sm text-slate-700">
                                {format!(
                                    "Carinin {} para biriminde hesabı var: {codes}. Her biri ayrı bölümdedir.",
                                    statements.len(),
                                )}
                            </p>
                        }
                    });
                    view! {
                        {note}
                        {statements
                            .into_iter()
                            .map(|statement| view! { <StatementTable statement /> })
                            .collect_view()}
                    }
                        .into_any()
                }
                _ if waiting => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                _ => pick_party(),
            }
        }}
    }
}

/// Hesap bildirisinin geniş ekran sütunları: tarih, fatura, vade, tutar, kalan, bekleme,
/// gecikme, durum. Daha dar ekranda her fatura bir karttır.
const OPEN_COLUMNS: &str = "lg:grid-cols-[6.5rem_minmax(0,1fr)_6.5rem_minmax(6rem,auto)_minmax(6rem,auto)_5rem_5rem_6.5rem] lg:gap-x-3";

/// Durumun satır rengi ve rozeti: DİKKAT sarı, GECİKMİŞ turuncu, KRİTİK kırmızı.
fn status_colors(status: AgingStatus) -> (&'static str, &'static str) {
    match status {
        AgingStatus::Waiting => ("", "bg-slate-100 text-slate-700"),
        AgingStatus::Attention => ("bg-amber-50", "bg-amber-100 text-amber-900"),
        AgingStatus::Late => ("bg-orange-50", "bg-orange-100 text-orange-900"),
        AgingStatus::Critical => ("bg-red-50", "bg-red-100 text-red-800"),
    }
}

/// Hesap bildirisi: rapor tarihi, para birimi başına açık faturalar ve açıklama.
#[component]
fn OpenStatementView(statement: OpenStatement) -> impl IntoView {
    if statement.sections.is_empty() {
        return view! {
            <EmptyState
                text="Carinin açık faturası yok."
                hint="Bütün faturalar ödenmiş. Eşlenmemiş tahsilat ya da ödeme de yok."
            />
        }
        .into_any();
    }
    view! {
        <p class="mt-4 text-sm text-slate-700">
            {format!("Rapor tarihi {}. Bekleme ve gecikme bu güne göredir.", format::date(statement.as_of))}
        </p>
        {statement
            .sections
            .into_iter()
            .map(|section| view! { <OpenStatementTable section /> })
            .collect_view()}
        <p class="mt-3 text-xs text-slate-500">{aging::NOTE}</p>
    }
    .into_any()
}

/// Hesap bildirisinin bir bölümü. Geniş ekranda tablo; telefonda kart: solda fatura, tarih,
/// vade ve bekleme, sağda kalan, durum, tutar ve gecikme.
#[component]
fn OpenStatementTable(section: OpenStatementSection) -> impl IntoView {
    let code = section.currency;
    let (title, headline, unapplied_label) = match section.direction {
        PaymentDirection::In => ("Açık faturalar", "Bakiye", "Eşlenmemiş tahsilat"),
        PaymentDirection::Out => (
            "Ödenecek alış faturaları",
            "Bizim borcumuz",
            "Eşlenmemiş ödeme",
        ),
    };
    let row = format!("{DUE_ROW} {OPEN_COLUMNS}");
    let total_row = format!("{DUE_ROW} {OPEN_COLUMNS}");
    let label_cell = "col-start-1 row-start-1 lg:col-span-4";
    let value_cell =
        "col-start-2 row-start-1 whitespace-nowrap text-right tabular-nums lg:col-start-5";
    let empty = section.items.is_empty();
    view! {
        <section class="mt-4" aria-label=format!("{title} · {code}")>
            <div class="flex flex-wrap items-baseline justify-between gap-x-3">
                <h2 class="font-semibold">{format!("{title} · {code}")}</h2>
                <span class="text-sm text-slate-600 tabular-nums">
                    {format!("{headline} {}", money(section.net, code))}
                </span>
            </div>
            <ul class=format!("{LIST_BOX} mt-2")>
                <li aria-hidden="true" class=format!("hidden {THEAD} px-4 py-2.5 font-semibold lg:grid {OPEN_COLUMNS}")>
                    <span>"Tarih"</span>
                    <span>"Fatura"</span>
                    <span>"Vade"</span>
                    <span class="text-right">"Tutar"</span>
                    <span class="text-right">{format!("Kalan ({code})")}</span>
                    <span class="text-right">"Bekleme"</span>
                    <span class="text-right">"Gecikme"</span>
                    <span>"Durum"</span>
                </li>
                {empty
                    .then(|| {
                        view! { <li class="px-4 py-4 text-slate-500">"Açık fatura yok."</li> }
                    })}
                {section
                    .items
                    .into_iter()
                    .map(|item| {
                        let (row_fill, badge) = status_colors(item.status);
                        let link = match item.document_kind {
                            DocumentKind::SalesInvoice => source_link("sales_invoice", item.document_id),
                            DocumentKind::PurchaseInvoice => source_link("purchase_invoice", item.document_id),
                            DocumentKind::Opening => source_link("opening_item", item.document_id),
                        };
                        let number = item.document_no.clone();
                        view! {
                            <li class=format!("{row} {row_fill}")>
                                <div class="col-start-1 row-start-1 min-w-0 break-words font-medium lg:col-start-2 lg:font-normal">
                                    {match link {
                                        Some(href) => view! { <A href=href attr:class="text-sky-800 hover:underline">{number}</A> }.into_any(),
                                        None => view! { <span>{number}</span> }.into_any(),
                                    }}
                                </div>
                                <span class="col-start-1 row-start-2 text-xs text-slate-600 lg:col-start-1 lg:row-start-1 lg:text-sm lg:text-slate-900">
                                    <span class="lg:hidden">"Tarih "</span>
                                    {format::date(item.document_date)}
                                </span>
                                <span class="col-start-1 row-start-3 text-xs text-slate-600 lg:col-start-3 lg:row-start-1 lg:text-sm lg:text-slate-900">
                                    <span class="lg:hidden">"Vade "</span>
                                    {format::date(item.due_date)}
                                </span>
                                <span class="col-start-1 row-start-4 text-xs text-slate-600 tabular-nums lg:col-start-6 lg:row-start-1 lg:text-right lg:text-sm lg:text-slate-900">
                                    <span class="lg:hidden">"Bekleme "</span>
                                    {format!("{} gün", item.waiting_days)}
                                </span>
                                <span class="col-start-2 row-start-1 whitespace-nowrap text-right font-medium tabular-nums lg:col-start-5 lg:font-normal">
                                    {format::decimal(item.open_amount, 2)}
                                </span>
                                <span class="col-start-2 row-start-2 text-right lg:col-start-8 lg:row-start-1 lg:text-left">
                                    <span class=format!("inline-block rounded px-1.5 py-0.5 text-xs font-semibold {badge}")>
                                        {item.status.label()}
                                    </span>
                                </span>
                                <span class="col-start-2 row-start-3 whitespace-nowrap text-right text-xs text-slate-600 tabular-nums lg:col-start-4 lg:row-start-1 lg:text-sm lg:text-slate-900">
                                    <span class="lg:hidden">"Tutar "</span>
                                    {format::decimal(item.gross_amount, 2)}
                                </span>
                                <span class="col-start-2 row-start-4 whitespace-nowrap text-right text-xs text-red-700 tabular-nums lg:col-start-7 lg:row-start-1 lg:text-sm">
                                    {item.overdue_days.map(|days| view! {
                                        <span class="lg:hidden">"Gecikme "</span>
                                        {format!("{days} gün")}
                                    })}
                                </span>
                            </li>
                        }
                    })
                    .collect_view()}
                <li class=format!("{total_row} font-semibold")>
                    <span class=label_cell>"Toplam açık"</span>
                    <span class=value_cell>{format::decimal(section.total_open, 2)}</span>
                </li>
                {(!section.unapplied.is_zero()).then(|| view! {
                    <li class=total_row.clone()>
                        <span class=label_cell>{unapplied_label}</span>
                        <span class=value_cell>{format!("−{}", format::decimal(section.unapplied, 2))}</span>
                    </li>
                    <li class=format!("{total_row} font-semibold")>
                        <span class=label_cell>"Net bakiye"</span>
                        <span class=value_cell>{money(section.net, code)}</span>
                    </li>
                })}
            </ul>
        </section>
    }
}

/// Ekstrenin geniş ekran sütunları: tarih, açıklama, borç, alacak, bakiye.
const STATEMENT_COLUMNS: &str = "sm:grid-cols-[6.5rem_minmax(0,1fr)_minmax(6rem,auto)_minmax(6rem,auto)_minmax(7rem,auto)] sm:gap-x-4";

/// Bir para biriminin ekstresi. Geniş ekranda tablo gibi borç, alacak ve bakiye sütunları;
/// telefonda kart: solda açıklama (tarihiyle), sağda artı ya da eksi tutar ve bakiye. Her tutar
/// bir kez yazılır: geniş ekranda borç ya da alacak sütununa, telefonda sağa yerleşir.
/// Geçiş öncesi hareketler (eski faturalar, geçmiş tahsilat ve ödemeler): bilgi içindir,
/// ekstrenin bakiyesine girmez. Geçiş günündeki bakiye açılış kalemleridir (devirden sonra).
#[component]
fn StatementHistory(history: Vec<StatementLine>, code: Currency) -> impl IntoView {
    let count = history.len();
    let invoices: Decimal = history.iter().map(|line| line.debit).sum();
    let collections: Decimal = history.iter().map(|line| line.credit).sum();
    view! {
        <details class=format!("{LIST_BOX} mt-2 px-4 py-2")>
            <summary class="cursor-pointer text-sm font-medium">
                {format!("Geçiş öncesi: {count} hareket")}
            </summary>
            <p class="mt-1 text-xs text-slate-600">
                "Eski programdaki faturalar ve aktarım dosyasındaki tahsilatlar. Bu satırlar bakiyeye girmez. Geçiş günündeki borç, aşağıdaki açılış kalemleridir."
            </p>
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {history
                    .into_iter()
                    .map(|line| {
                        let link = source_link(&line.source_type, line.source_id);
                        let (value, sign) = if line.debit.is_zero() {
                            (line.credit, "−")
                        } else {
                            (line.debit, "+")
                        };
                        view! {
                            <li class="flex items-baseline justify-between gap-3 py-1.5 text-slate-600">
                                <span class="min-w-0 break-words">
                                    <span class="whitespace-nowrap">{format::date(line.date)}</span>
                                    " · "
                                    {match link {
                                        Some(href) => view! { <A href=href attr:class="text-sky-800 hover:underline">{line.description.clone()}</A> }.into_any(),
                                        None => view! { <span>{line.description.clone()}</span> }.into_any(),
                                    }}
                                </span>
                                <span class="whitespace-nowrap tabular-nums">{format!("{sign}{}", format::decimal(value, 2))}</span>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            <p class="mt-2 text-xs text-slate-600 tabular-nums">
                {format!(
                    "Faturalar {} · tahsilatlar {}",
                    money(invoices, code),
                    money(collections, code)
                )}
            </p>
        </details>
    }
}

#[component]
fn StatementTable(statement: Statement) -> impl IntoView {
    let code = statement.currency;
    let empty = statement.lines.is_empty();
    let row = format!("{DUE_ROW} {STATEMENT_COLUMNS}");
    // Telefonda tutarın altındaki bakiye; geniş ekranda kendi sütununda.
    let balance_cell = "col-start-2 row-start-2 whitespace-nowrap text-right text-xs tabular-nums text-slate-500 sm:col-start-5 sm:row-start-1 sm:text-sm sm:text-slate-900";
    view! {
        <section class="mt-4" aria-label=format!("{code} ekstresi")>
            <div class="flex flex-wrap items-baseline justify-between gap-x-3">
                <h2 class="font-semibold">{format!("{code} hesabı")}</h2>
                <span class="text-sm text-slate-600 tabular-nums">
                    {format!("Bakiye {}", money(statement.closing_balance, code))}
                </span>
            </div>
            {(!statement.history.is_empty()).then(|| {
                let history = statement.history.clone();
                view! { <StatementHistory history code /> }
            })}
            <ul class=format!("{LIST_BOX} mt-2")>
                <li aria-hidden="true" class=format!("hidden {THEAD} px-4 py-2.5 font-semibold sm:grid {STATEMENT_COLUMNS}")>
                    <span>"Tarih"</span>
                    <span>"Açıklama"</span>
                    <span class="text-right">"Borç"</span>
                    <span class="text-right">"Alacak"</span>
                    <span class="text-right">{format!("Bakiye ({code})")}</span>
                </li>
                <li class=format!("{row} bg-slate-50")>
                    <span class="col-start-1 row-start-1 min-w-0 sm:col-span-4">
                        {format!("Devir ({})", statement.party_name)}
                    </span>
                    <span class="col-start-2 row-start-1 whitespace-nowrap text-right tabular-nums sm:col-start-5">
                        {money(statement.opening_balance, code)}
                    </span>
                </li>
                {empty
                    .then(|| {
                        view! { <li class="px-4 py-6 text-center text-slate-500">"Bu dönemde hareket yok."</li> }
                    })}
                {statement
                    .lines
                    .into_iter()
                    .map(|line| {
                        let link = source_link(&line.source_type, line.source_id);
                        let debit = !line.debit.is_zero();
                        let label = movement_label(&line.source_type, !line.credit.is_zero());
                        let (value, sign, place) = if debit {
                            (line.debit, "+", "sm:col-start-3")
                        } else {
                            (line.credit, "−", "sm:col-start-4")
                        };
                        let date = format::date(line.date);
                        view! {
                            <li class=row.clone()>
                                <span class="hidden whitespace-nowrap sm:col-start-1 sm:row-start-1 sm:block">
                                    {date.clone()}
                                </span>
                                <div class="col-start-1 row-span-2 row-start-1 min-w-0 break-words sm:col-start-2 sm:row-span-1">
                                    {match link {
                                        Some(href) => view! { <A href=href attr:class="text-sky-800 hover:underline">{line.description.clone()}</A> }.into_any(),
                                        None => view! { <span>{line.description.clone()}</span> }.into_any(),
                                    }}
                                    <span class="block text-xs text-slate-500">
                                        <span class="sm:hidden">{format!("{date} · ")}</span>
                                        {label}
                                    </span>
                                </div>
                                <span class=format!(
                                    "col-start-2 row-start-1 whitespace-nowrap text-right tabular-nums {place}",
                                )>
                                    <span class="sm:hidden">{sign}</span>
                                    {format::decimal(value, 2)}
                                </span>
                                <span class=balance_cell>
                                    <span class="sm:hidden">"bakiye "</span>
                                    {format::decimal(line.balance, 2)}
                                </span>
                            </li>
                        }
                    })
                    .collect_view()}
                <li class=format!("{row} font-semibold")>
                    <span class="col-start-1 row-start-1 sm:col-span-4">"Kapanış"</span>
                    <span class="col-start-2 row-start-1 whitespace-nowrap text-right tabular-nums sm:col-start-5">
                        {money(statement.closing_balance, code)}
                    </span>
                </li>
            </ul>
        </section>
    }
}
