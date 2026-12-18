//! Tahsilat ve ödeme (PLAN.md 6.3; Faz 2 3.6): kart listesi, taslak editörü (açık kalemleri
//! kapatma), kesinleşmiş görünüm (eşleştirmeler, kur farkı, geri alma, sonradan eşleme, iptal).
//!
//! Adresler: `/tahsilat`, `/odemeler` (listeler); `/tahsilat/yeni`, `/odemeler/yeni`
//! (`?cari=<cari>` ile cari seçili, `?fatura=<belge>` ile o belgenin açık tutarı satırında,
//! `?dosya=<ithalat dosyası>` ile ön ödeme); `/tahsilat/{id}`, `/odemeler/{id}` ve yönden
//! bağımsız `/odeme/{id}`.
//!
//! Pencere (modal) yok: iptal bölümü başlığın altında, "Geri al" onayı satırında açılır.

use std::collections::{BTreeMap, HashMap};

use dirhem_api_types::{
    AllocationInput, ChequeInput, ChequeStatus, DocumentKind, DocumentStatus, FieldError,
    MatchPayment, MoneyAccount, MoneyAccountKind, OpenItem, Payment, PaymentDirection,
    PaymentInput, PaymentMethod, PaymentSummary, Permission,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;
use uuid::Uuid;

use crate::api::{self, ApiError, PartyRole};
use crate::api_buying;
use crate::api_money;
use crate::history::CardHistory;
use crate::money_ui::{
    AccountSelect, Attachments, CurrencySelect, PartyChoice, PartyPicker, ReasonPanel,
    SMALL_BUTTON, amount, amount_text, fix_summary, iso, method_label, money, no_error, parse_iso,
    today,
};
use crate::ui::{
    ACTION_BAR, AccountantNote, BackLink, Badge, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton,
    DateWarnings, EmptyState, ErrorAlert, Field, FilterField, FormErrors, INPUT, LEAD, LIST_CARD,
    LoadError, NOTE_BOX, PRIMARY_BUTTON, PageHeader, Panel, SECONDARY_BUTTON, THEAD, Toasts,
    Unsaved, UnsavedGuard, can, error_row, message_row, sized_input, status_badge,
};

fn base(direction: PaymentDirection) -> &'static str {
    match direction {
        PaymentDirection::In => "/tahsilat",
        PaymentDirection::Out => "/odemeler",
    }
}

fn noun(direction: PaymentDirection) -> &'static str {
    match direction {
        PaymentDirection::In => "Tahsilat",
        PaymentDirection::Out => "Ödeme",
    }
}

/// Listeye dönüş bağlantısının metni: listenin adı.
fn back_label(direction: PaymentDirection) -> &'static str {
    match direction {
        PaymentDirection::In => "Tahsilatlar",
        PaymentDirection::Out => "Ödemeler",
    }
}

/// Açık kalem tablosunun hücreleri: telefonda daha dar.
const CTH: &str = "px-2 py-2.5 font-semibold sm:px-4";
const CTD: &str = "px-2 py-2.5 sm:px-4";

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Ödemeden kalan `left` (ödemenin para biriminde) ile bir belgeye yazılacak tutar:
/// (belgenin para biriminde kapatılan, ödemeden düşen). `rate`: belge başka para birimindeyse
/// 1 belge birimi = `rate` ödeme birimi; aynı para biriminde `None`. "Vade sırasıyla dağıt" ve
/// "Kapat" kutusu aynı kuralı kullanır.
fn share(open: Decimal, left: Decimal, rate: Option<Decimal>) -> (Decimal, Decimal) {
    if left <= Decimal::ZERO || open <= Decimal::ZERO {
        return (Decimal::ZERO, Decimal::ZERO);
    }
    match rate {
        None => {
            let take = open.min(left);
            (take, take)
        }
        Some(rate) => {
            // Ödemeyi aşmamak için belge tutarı aşağı yuvarlanır.
            let most = (left / rate).round_dp_with_strategy(2, RoundingStrategy::ToZero);
            let take = open.min(most);
            (take, round2(take * rate))
        }
    }
}

/// Bir kayıt kendi para birimindeki belgeleri ve en çok bir başka para birimini kapatır.
fn third_currency_note(names: &str) -> String {
    format!(
        "{names} belgeler bu kayıtla kapatılmaz: bir kayıt kendi para birimindeki belgeleri ve en çok bir başka para birimini kapatır."
    )
}

/// "Kapat" kutusunun kabul edilmeyen işareti.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    /// Başka bir para birimindeki belgeye zaten tutar yazılı.
    ThirdCurrency(Currency),
    /// Ödemeden kalan yok.
    NothingLeft,
}

/// "Kapat" kutusu işaretlenince belgeye yazılacak tutar (belgenin para biriminde).
/// `left`: ödemeden kalan, ödemenin para biriminde; `None` ise tutar boştur ve belgenin açık
/// tutarının tamamı yazılır. `rate`: başka para birimindeki belge için 1 belge birimi = `rate`
/// ödeme birimi. Kur yoksa tamamı yazılır; kur ve aşım uyarılarını form gösterir.
fn pick_amount(
    item: &OpenItem,
    list: &[OpenItem],
    entries: &HashMap<Uuid, String>,
    payment_currency: Currency,
    left: Option<Decimal>,
    rate: Option<Decimal>,
) -> Result<Decimal, Refused> {
    let filled = |other: &OpenItem| {
        entries
            .get(&other.document_id)
            .and_then(|t| amount(t))
            .is_some_and(|v| !v.is_zero())
    };
    if item.currency != payment_currency
        && list.iter().any(|other| {
            other.currency != payment_currency && other.currency != item.currency && filled(other)
        })
    {
        return Err(Refused::ThirdCurrency(item.currency));
    }
    let Some(left) = left else {
        return Ok(item.open_amount);
    };
    let take = if item.currency == payment_currency {
        share(item.open_amount, left, None).0
    } else if let Some(rate) = rate {
        share(item.open_amount, left, Some(rate)).0
    } else {
        item.open_amount
    };
    if take <= Decimal::ZERO {
        return Err(Refused::NothingLeft);
    }
    Ok(take)
}

// ---------------------------------------------------------------------------
// Listeler
// ---------------------------------------------------------------------------

#[component]
pub fn CollectionsPage() -> impl IntoView {
    view! { <PaymentList direction=PaymentDirection::In /> }
}

#[component]
pub fn DisbursementsPage() -> impl IntoView {
    view! { <PaymentList direction=PaymentDirection::Out /> }
}

/// Listenin yöne göre değişen metinleri.
#[derive(Clone, Copy)]
struct ListText {
    title: &'static str,
    lead: &'static str,
    new: &'static str,
    search: &'static str,
    empty: &'static str,
    empty_hint: &'static str,
    filtered: &'static str,
    /// Sayının yanındaki ad: "12 tahsilat".
    unit: &'static str,
}

fn list_text(direction: PaymentDirection) -> ListText {
    match direction {
        PaymentDirection::In => ListText {
            title: "Tahsilatlar",
            lead: "Müşterilerden alınan paralar (havale, nakit, çek). Tahsilat girilirken hangi faturaları kapattığı işaretlenir; kalan kısım müşterinin avansı olur.",
            new: "Yeni tahsilat",
            search: "Tahsilatlarda ara",
            empty: "Henüz tahsilat yok.",
            empty_hint: "\"Yeni tahsilat\" ile ilkini girin.",
            filtered: "Bu aramaya ve süzgece uyan tahsilat yok.",
            unit: "tahsilat",
        },
        PaymentDirection::Out => ListText {
            title: "Ödemeler",
            lead: "Tedarikçilere yapılan ödemeler. Ödeme girilirken hangi alış faturalarını kapattığı işaretlenir; kalan kısım tedarikçide avans olur.",
            new: "Yeni ödeme",
            search: "Ödemelerde ara",
            empty: "Henüz ödeme yok.",
            empty_hint: "\"Yeni ödeme\" ile ilkini girin.",
            filtered: "Bu aramaya ve süzgece uyan ödeme yok.",
            unit: "ödeme",
        },
    }
}

#[component]
fn PaymentList(direction: PaymentDirection) -> impl IntoView {
    let search = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let rows = LocalResource::new(move || {
        let (search, status) = (search.get(), status.get());
        async move { api_money::payments(direction, search, status).await }
    });
    let navigate = use_navigate();
    let text = list_text(direction);
    let open_new =
        Callback::new(move |()| navigate(&format!("{}/yeni", base(direction)), Default::default()));
    // Arama ya da süzgeç listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || !search.with(|s| s.trim().is_empty()) || !status.with(String::is_empty);
    let clear = move |_| {
        search.set(String::new());
        status.set(String::new());
    };

    view! {
        <PageHeader
            title=text.title
            lead=text.lead
            action=text.new
            show_action=true
            on_action=open_new
        />
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Numara ya da cari"
                aria-label=text.search
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-xs")
            />
            <FilterField label="Durum">
                <select
                    class=sized_input("w-40")
                    prop:value=move || status.get()
                    on:change=move |event| status.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    <option value="draft">"Taslaklar"</option>
                    <option value="posted">"Kesinleşenler"</option>
                    <option value="cancelled">"İptaller"</option>
                </select>
            </FilterField>
        </div>
        {move || {
            let list: Vec<PaymentSummary> = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text=text.filtered>
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! { <EmptyState text=text.empty hint=text.empty_hint /> }.into_any()
                };
            }
            let count = format!("{} {}", list.len(), text.unit);
            view! {
                <ul class=CARD_LIST aria-label=text.title>
                    {list.into_iter().map(|row| view! { <PaymentCard row /> }).collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki tahsilat ya da ödeme: solda numara, durum, cari, tarih ve yöntem; sağda tutar.
#[component]
fn PaymentCard(row: PaymentSummary) -> impl IntoView {
    let href = format!("{}/{}", base(row.direction), row.id);
    let number = row
        .payment_no
        .clone()
        .unwrap_or_else(|| "Taslak".to_owned());
    let cancelled = row.status == DocumentStatus::Cancelled;
    let details = format!(
        "{} · {}",
        format::date(row.payment_date),
        method_label(row.method)
    );
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{number}</A>
                {status_badge(row.status)}
                <p class="mt-0.5 text-sm text-slate-700">{row.party_name}</p>
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {money(row.amount, row.currency)}
                </p>
                {(!row.unapplied.is_zero())
                    .then(|| {
                        view! {
                            <p class="whitespace-nowrap text-xs text-amber-800">
                                {format!("eşlenmemiş {}", money(row.unapplied, row.currency))}
                            </p>
                        }
                    })}
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Sayfa
// ---------------------------------------------------------------------------

/// `/tahsilat/…`, `/odemeler/…`, `/odeme/{id}`.
#[component]
pub fn PaymentPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        let path = location.pathname.get();
        let query = location.search.get();
        for (prefix, direction) in [
            ("/tahsilat/", Some(PaymentDirection::In)),
            ("/odemeler/", Some(PaymentDirection::Out)),
            ("/odeme/", None),
        ] {
            if let Some(rest) = path.strip_prefix(prefix) {
                let file = query
                    .trim_start_matches('?')
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("dosya="))
                    .and_then(|id| id.parse::<Uuid>().ok());
                return Some((direction, rest.trim_end_matches('/').to_owned(), file));
            }
        }
        None
    });
    move || match key.get() {
        None => ().into_any(),
        Some((Some(direction), key, file)) if key == "yeni" => {
            view! { <Editor direction initial=None import_file=file /> }.into_any()
        }
        Some((_, key, _)) => match key.parse::<Uuid>() {
            Ok(id) => view! { <Loader id /> }.into_any(),
            Err(_) => view! { <p class=NOTE_BOX>"Kayıt bulunamadı."</p> }.into_any(),
        },
    }
}

#[component]
fn Loader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<Payment, String>>);
    spawn_local(async move {
        state.set(Some(api_money::payment(id).await.map_err(|e| e.message())));
    });
    let replace = Callback::new(move |payment: Payment| state.set(Some(Ok(payment))));
    move || match state.get() {
        None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! { <LoadError message /> }.into_any(),
        Some(Ok(payment)) if payment.status == DocumentStatus::Draft => {
            let direction = payment.direction;
            view! { <Editor direction initial=Some(payment) import_file=None on_posted=replace /> }
                .into_any()
        }
        Some(Ok(payment)) => view! { <PaymentView payment on_changed=replace /> }.into_any(),
    }
}

// ---------------------------------------------------------------------------
// Editör
// ---------------------------------------------------------------------------

/// Ödeme gününün kuruyla önerilen çevirme kuru: 1 birim belge para birimi kaç birim ödeme
/// para birimi eder (sunucudaki `conversion_rate` ile aynı anlam).
#[derive(Clone, PartialEq)]
enum Suggested {
    Found {
        rate: Decimal,
        rate_date: Option<Date>,
        stale: bool,
    },
    Missing,
}

/// Bir para biriminin TL kuru, kurun tarihi ve eski olup olmadığı.
async fn lira_rate(day: String, currency: Currency) -> Option<(Decimal, Option<Date>, bool)> {
    if currency == Currency::Try {
        return Some((Decimal::ONE, None, false));
    }
    let found = api::rate_for(day, currency).await.ok()?;
    Some((found.rate, Some(found.rate_date), found.stale))
}

/// İki para biriminin TL kurlarından çevirme kuru: belge kuru ÷ ödeme kuru. Kur türü ve
/// tarih kuralı sunucunun belgeye uyguladığıyla aynıdır (`/api/v1/rates/for`).
async fn suggest_rate(day: String, document: Currency, payment: Currency) -> Suggested {
    match (
        lira_rate(day.clone(), document).await,
        lira_rate(day, payment).await,
    ) {
        (Some((document_rate, document_day, old_a)), Some((payment_rate, payment_day, old_b)))
            if payment_rate > Decimal::ZERO =>
        {
            Suggested::Found {
                rate: (document_rate / payment_rate)
                    .round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero)
                    .normalize(),
                rate_date: document_day.or(payment_day),
                stale: old_a || old_b,
            }
        }
        _ => Suggested::Missing,
    }
}

/// Kur kutusundaki yazım: en az iki, en çok altı ondalık.
fn rate_text(rate: Decimal) -> String {
    format::decimal(rate, rate.normalize().scale().clamp(2, 6))
}

/// Ekranda alanı olan sunucu hataları; ötekiler alttaki kutuda yazı olarak görünür.
const SHOWN_FIELDS: [&str; 11] = [
    "party_id",
    "payment_date",
    "amount",
    "money_account_id",
    "cheque.cheque_no",
    "cheque.bank_name",
    "cheque.drawer",
    "cheque.due_date",
    "conversion_rate",
    "notes",
    "allocations",
];

/// İstemcide bulunan sorunlar: alan hataları ve belge satırlarının hataları.
type Problems = (Vec<FieldError>, HashMap<Uuid, String>);

#[component]
fn Editor(
    direction: PaymentDirection,
    initial: Option<Payment>,
    import_file: Option<Uuid>,
    #[prop(optional)] on_posted: Option<Callback<Payment>>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let creating = initial.is_none();
    let id = initial.as_ref().map_or_else(Uuid::now_v7, |p| p.id);
    let saved_once = RwSignal::new(initial.is_some());
    let import_file = initial
        .as_ref()
        .and_then(|p| p.import_file_id)
        .or(import_file);
    // Kaydedilmemiş değişiklik: alanlara yazılınca `UnsavedGuard`, cari seçilince ve tutar
    // dağıtılınca burası işaretler; kaydedince temizlenir.
    let unsaved = expect_context::<Unsaved>();

    let party = RwSignal::new(initial.as_ref().map(|p| PartyChoice {
        id: p.party_id,
        name: p.party_name.clone(),
        currency: Some(p.currency),
    }));
    // Adresle (`?cari=`, `?fatura=`, `?dosya=`) gelen cari: kullanıcının değişikliği sayılmaz.
    let preset = StoredValue::new(None::<Uuid>);
    let query = use_query_map();
    // `?fatura=`: faturanın sayfasından gelindi; o belgenin açık tutarı satırına yazılır.
    let wanted_document = StoredValue::new(if creating && import_file.is_none() {
        query.with_untracked(|q| q.get("fatura").and_then(|id| id.parse::<Uuid>().ok()))
    } else {
        None
    });
    // `?cari=` ile gelen cari yeni kayıtta seçili başlar (teslimattan "Tahsilat gir");
    // yalnız `?fatura=` geldiyse cari faturadan bulunur.
    if creating && import_file.is_none() {
        let given = query.with_untracked(|q| q.get("cari").and_then(|id| id.parse::<Uuid>().ok()));
        let document = wanted_document.get_value();
        if given.is_some() || document.is_some() {
            spawn_local(async move {
                let party_id = match (given, document) {
                    (Some(id), _) => Some(id),
                    (None, Some(document)) => match direction {
                        PaymentDirection::In => api::sales_invoice(document)
                            .await
                            .ok()
                            .map(|i| i.customer_id),
                        PaymentDirection::Out => api_buying::purchase_invoice(document)
                            .await
                            .ok()
                            .map(|i| i.supplier_id),
                    },
                    (None, None) => None,
                };
                if let Some(id) = party_id
                    && let Ok(found) = api::party(id).await
                {
                    preset.set_value(Some(found.id));
                    party.set(Some(PartyChoice::from_party(&found)));
                }
            });
        }
    }
    // İthalat ön ödemesinde tedarikçi dosyadan gelir: sunucu başkasını kabul etmez.
    let file_no = RwSignal::new(None::<String>);
    let file_problem = RwSignal::new(None::<String>);
    if let Some(file) = import_file {
        spawn_local(async move {
            match api_buying::import_file(file).await {
                Ok(found) => {
                    if creating {
                        // Para birimi önerisi için tedarikçinin kartı; okunamazsa adı dosyadan.
                        let choice = match api::party(found.supplier_id).await {
                            Ok(supplier) => PartyChoice::from_party(&supplier),
                            Err(_) => PartyChoice {
                                id: found.supplier_id,
                                name: found.supplier_name.clone(),
                                currency: None,
                            },
                        };
                        preset.set_value(Some(choice.id));
                        party.set(Some(choice));
                    }
                    file_no.set(Some(found.file_no));
                }
                Err(error) => file_problem.set(Some(format!(
                    "İthalat dosyası yüklenemedi: {}",
                    error.message()
                ))),
            }
        });
    }
    let date = RwSignal::new(
        initial
            .as_ref()
            .map_or_else(|| iso(today()), |p| iso(p.payment_date)),
    );
    let method = RwSignal::new(
        initial
            .as_ref()
            .map_or(PaymentMethod::Transfer, |p| p.method),
    );
    let account = RwSignal::new(initial.as_ref().and_then(|p| p.money_account_id));
    let currency = RwSignal::new(initial.as_ref().map_or(Currency::Eur, |p| p.currency));
    let total = RwSignal::new(
        initial
            .as_ref()
            .map(|p| amount_text(p.amount))
            .unwrap_or_default(),
    );
    let cheque = initial.as_ref().and_then(|p| p.cheque.clone());
    let cheque_no = RwSignal::new(
        cheque
            .as_ref()
            .map(|c| c.cheque_no.clone())
            .unwrap_or_default(),
    );
    let bank_name = RwSignal::new(
        cheque
            .as_ref()
            .map(|c| c.bank_name.clone())
            .unwrap_or_default(),
    );
    let drawer = RwSignal::new(
        cheque
            .as_ref()
            .and_then(|c| c.drawer.clone())
            .unwrap_or_default(),
    );
    let due = RwSignal::new(cheque.as_ref().map(|c| iso(c.due_date)).unwrap_or_default());
    let rate = RwSignal::new(
        initial
            .as_ref()
            .and_then(|p| p.conversion_rate)
            .map(rate_text)
            .unwrap_or_default(),
    );
    // Kullanıcı kuru kendisi yazdıysa öneri onun üstüne yazılmaz (taslağın kuru da yazılmıştır).
    let rate_typed = RwSignal::new(
        initial
            .as_ref()
            .is_some_and(|p| p.conversion_rate.is_some()),
    );
    let notes = RwSignal::new(
        initial
            .as_ref()
            .and_then(|p| p.notes.clone())
            .unwrap_or_default(),
    );
    // Kapatılacak tutarlar: belge kimliği → kutudaki yazı.
    let settle = RwSignal::new(
        initial
            .as_ref()
            .map(|p| {
                p.allocations
                    .iter()
                    .map(|a| (a.document_id, amount_text(a.settled_amount)))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default(),
    );

    Effect::new(move |previous: Option<Option<Uuid>>| {
        let current = party.with(|p| p.as_ref().map(|p| p.id));
        if previous.is_some_and(|p| p != current) {
            // Carinin para birimi önerisi yalnızca yeni kayıtta uygulanır.
            if creating && let Some(code) = party.with(|p| p.as_ref().and_then(|p| p.currency)) {
                currency.set(code);
                settle.set(HashMap::new());
            }
            // Cari seçimi arama kutusundan yapılır (alan değişikliği sayılmaz): burada işaretlenir.
            if current.is_some() && preset.get_value() == current {
                preset.set_value(None);
            } else {
                unsaved.dirty.set(true);
            }
        }
        current
    });
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    // Hesap para birimine bağlıdır: para birimi değişince seçili hesap geçersiz kalır. Yeni para
    // birimindeki hesap (`?hesap=` ile gelen) kalır.
    Effect::new(move |previous: Option<Currency>| {
        let current = currency.get();
        if previous.is_some_and(|p| p != current) {
            let fits = account.get_untracked().is_some_and(|id| {
                account_list.with_untracked(|list| {
                    list.iter()
                        .any(|a| a.id == id && a.fields.currency == current)
                })
            });
            if !fits {
                account.set(None);
            }
        }
        current
    });
    // `?hesap=`: "Kasa ve banka"da bir hesabın "Tahsilat gir" düğmesinden gelindi. Yöntem, para
    // birimi ve hesap o hesaba göre başlar (bir kez; hesaplar yüklenince).
    let wanted_account = StoredValue::new(if creating && import_file.is_none() {
        query.with_untracked(|q| q.get("hesap").and_then(|id| id.parse::<Uuid>().ok()))
    } else {
        None
    });
    Effect::new(move |_| {
        let Some(id) = wanted_account.get_value() else {
            return;
        };
        let Some(found) = account_list.with(|list| list.iter().find(|a| a.id == id).cloned())
        else {
            return;
        };
        wanted_account.set_value(None);
        method.set(match found.fields.kind {
            MoneyAccountKind::Cash => PaymentMethod::Cash,
            MoneyAccountKind::Bank => PaymentMethod::Transfer,
        });
        currency.set(found.fields.currency);
        account.set(Some(id));
    });
    let open_items = LocalResource::new(move || {
        let party = party.with(|p| p.as_ref().map(|p| p.id));
        async move {
            match party {
                Some(id) if import_file.is_none() => {
                    api_money::open_items(direction == PaymentDirection::In, Some(id), None).await
                }
                _ => Ok(Vec::new()),
            }
        }
    });
    // Taslakta eşlenmiş ama artık açık listede olmayan belge yoktur (taslak açık tutarı
    // düşürmez); yine de kutuları yalnızca listedeki belgeler için gösteriyoruz.
    let items = move || open_items.get().and_then(Result::ok).unwrap_or_default();
    // `?fatura=` ile gelen belge listede görününce açık tutarı satırına yazılır (bir kez).
    // Tutar henüz yazılmadıysa kayıt belgenin para birimi ve açık tutarıyla başlar.
    Effect::new(move || {
        let Some(wanted) = wanted_document.get_value() else {
            return;
        };
        if let Some(item) = items().into_iter().find(|i| i.document_id == wanted) {
            wanted_document.set_value(None);
            if total.with_untracked(|t| t.trim().is_empty()) {
                currency.set(item.currency);
                total.set(amount_text(item.open_amount));
            }
            settle.update(|s| {
                s.insert(wanted, amount_text(item.open_amount));
            });
        }
    });

    let filled = |entries: &HashMap<Uuid, String>, item: &OpenItem| {
        entries
            .get(&item.document_id)
            .and_then(|t| amount(t))
            .is_some_and(|v| !v.is_zero())
    };
    // Ödemeden başka para birimindeki belgelerin para birimi (bir ödeme en çok birini
    // kapatır): önce tutar yazılmış belgenin, yoksa vadesi en eski belgenin.
    let other_currency = Memo::new(move |_| {
        let code = currency.get();
        let entries = settle.get();
        let mut list = items();
        list.retain(|i| i.currency != code);
        list.sort_by_key(|i| (i.due_date, i.document_date));
        list.iter()
            .find(|i| filled(&entries, i))
            .or(list.first())
            .map(|i| i.currency)
    });
    let suggestion = LocalResource::new(move || {
        let day = date.get();
        let document = other_currency.get();
        let payment = currency.get();
        async move {
            let document = document?;
            parse_iso(&day)?;
            Some(suggest_rate(day, document, payment).await)
        }
    });
    // Öneri gelince kutuya yazılır; kullanıcı kendi kurunu yazdıysa dokunulmaz. Tarih
    // değişince öneri yenilenir.
    Effect::new(move || {
        let Some(Some(found)) = suggestion.get() else {
            return;
        };
        if rate_typed.get_untracked() {
            return;
        }
        match found {
            Suggested::Found { rate: value, .. } => rate.set(rate_text(value)),
            Suggested::Missing => rate.set(String::new()),
        }
    });

    let conversion = move || amount(&rate.get()).filter(|r| *r > Decimal::ZERO);
    let paid_of = move |item: &OpenItem, settled: Decimal| -> Option<Decimal> {
        if item.currency == currency.get() {
            Some(settled)
        } else {
            conversion().map(|r| round2(settled * r))
        }
    };
    let applied = Memo::new(move |_| {
        let entries = settle.get();
        items()
            .iter()
            .filter_map(|item| {
                let settled = amount(entries.get(&item.document_id)?)?;
                paid_of(item, settled)
            })
            .sum::<Decimal>()
    });
    let needs_rate = move || {
        let entries = settle.get();
        let code = currency.get();
        items()
            .iter()
            .any(|item| item.currency != code && filled(&entries, item))
    };
    // Kur kutusu: başka para birimli belgeye tutar yazıldıysa ya da carinin bu para biriminde
    // açık belgesi hiç yoksa (dağıtmadan önce kur görünsün).
    let show_rate = move || {
        let code = currency.get();
        needs_rate()
            || (other_currency.get().is_some() && !items().iter().any(|i| i.currency == code))
    };

    // "Vade sırasıyla dağıt"ın ve "Kapat" kutusunun açıklaması: dağıtılamayan belgeler sessizce
    // atlanmaz.
    let distribute_note = RwSignal::new(None::<String>);
    // Tutar boşken "Kapat" kutusu işaretlendi: tutar işaretli belgelerin toplamıdır. Kullanıcı
    // tutarı yazınca ya da "Vade sırasıyla dağıt"a basınca tutar artık kendiliğinden değişmez.
    let total_from_picks = RwSignal::new(false);
    Effect::new(move || {
        if total_from_picks.get() {
            let sum = applied.get();
            total.set(if sum.is_zero() {
                String::new()
            } else {
                amount_text(sum)
            });
        }
    });
    // "Kapat" kutusu: işaretlenen belgeye tutardan kalan yazılır; işaret sırası dağıtım
    // sırasıdır. İşaret kaldırılınca belgenin tutarı silinir.
    let pick = Callback::new(move |(id, on): (Uuid, bool)| {
        distribute_note.set(None);
        unsaved.dirty.set(true);
        if !on {
            settle.update(|s| {
                s.remove(&id);
            });
            return;
        }
        let list = items();
        let Some(item) = list.iter().find(|i| i.document_id == id) else {
            return;
        };
        let typed = amount(&total.get_untracked())
            .filter(|v| *v > Decimal::ZERO)
            .filter(|_| !total_from_picks.get_untracked());
        let left = typed.map(|value| value - applied.get_untracked());
        let conversion = amount(&rate.get_untracked())
            .filter(|r| *r > Decimal::ZERO)
            .filter(|_| other_currency.get_untracked() == Some(item.currency));
        let entries = settle.get_untracked();
        let take = match pick_amount(
            item,
            &list,
            &entries,
            currency.get_untracked(),
            left,
            conversion,
        ) {
            Ok(take) => take,
            Err(Refused::ThirdCurrency(code)) => {
                distribute_note.set(Some(third_currency_note(code.code())));
                return;
            }
            Err(Refused::NothingLeft) => {
                distribute_note.set(Some(
                    "Tutarın tamamı dağıtıldı. Başka belge için bir işareti kaldırın ya da tutarı artırın."
                        .to_owned(),
                ));
                return;
            }
        };
        if left.is_none() {
            total_from_picks.set(true);
        }
        settle.update(|s| {
            s.insert(id, amount_text(take));
        });
    });
    let distribute = move |_| {
        distribute_note.set(None);
        total_from_picks.set(false);
        let Some(mut left) = amount(&total.get_untracked()).filter(|v| *v > Decimal::ZERO) else {
            distribute_note.set(Some("Önce tutarı yazın.".to_owned()));
            return;
        };
        let code = currency.get_untracked();
        let other = other_currency.get_untracked();
        let conversion = amount(&rate.get_untracked()).filter(|r| *r > Decimal::ZERO);
        let mut list = items();
        list.sort_by_key(|i| (i.due_date, i.document_date));
        let mut entries = HashMap::new();
        let mut no_rate = false;
        let mut third = Vec::new();
        for item in list {
            if left <= Decimal::ZERO {
                break;
            }
            let rate = if item.currency == code {
                None
            } else if Some(item.currency) != other {
                if !third.contains(&item.currency) {
                    third.push(item.currency);
                }
                continue;
            } else if let Some(r) = conversion {
                Some(r)
            } else {
                no_rate = true;
                continue;
            };
            let (take, used) = share(item.open_amount, left, rate);
            if take > Decimal::ZERO {
                entries.insert(item.document_id, amount_text(take));
                left -= used;
            }
        }
        let mut notes = Vec::new();
        if no_rate && let Some(other) = other {
            notes.push(format!(
                "{other} belgelere tutar dağıtılmadı: çevirme kuru yok. Kuru yazın, sonra yeniden \"Vade sırasıyla dağıt\"a basın."
            ));
        }
        if !third.is_empty() {
            let names = third
                .iter()
                .map(|c| c.code())
                .collect::<Vec<_>>()
                .join(", ");
            notes.push(third_currency_note(&names));
        }
        if entries.is_empty() && notes.is_empty() {
            notes.push("Dağıtılacak açık belge yok.".to_owned());
        }
        distribute_note.set((!notes.is_empty()).then(|| notes.join(" ")));
        settle.set(entries);
        unsaved.dirty.set(true);
    };

    let errors = FormErrors::new();
    let row_errors = RwSignal::new(HashMap::<Uuid, String>::new());
    // Gönderilen eşlemelerin sırası: sunucunun `allocations[2]` hatası hangi belgenin?
    let sent = StoredValue::new(Vec::<Uuid>::new());
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Taslak kaydedildi, kesinleştirme onayı bekleniyor: özet bu kayıttan okunur.
    let confirming = RwSignal::new(None::<Payment>);
    let post_error = RwSignal::new(None::<String>);
    // Özet açıkken forma yazılırsa özet artık kaydedilen taslağı anlatmaz: kapanır, kullanıcı
    // yeniden "Kesinleştir…"e basar (taslak yeniden kaydedilir).
    Effect::new(move || {
        if unsaved.dirty.get() {
            confirming.set(None);
        }
    });

    // Bütün alanlar bir seferde denetlenir: ilk sorunda durulmaz.
    let build = move || -> Result<PaymentInput, Problems> {
        let mut problems = ClientErrors::default();
        let mut rows = HashMap::new();
        let chosen = party.get_untracked();
        if chosen.is_none() {
            problems.add("party_id", "Cariyi seçin.");
        }
        let payment_date = parse_iso(&date.get_untracked());
        if payment_date.is_none() {
            problems.add("payment_date", "Tarihi seçin.");
        }
        let total_text = total.get_untracked();
        let value = if total_text.trim().is_empty() {
            problems.add("amount", "Tutarı yazın. Örnek: 1.234,56");
            None
        } else {
            problems.decimal("amount", &total_text)
        };
        if value.is_some_and(|v| v <= Decimal::ZERO) {
            problems.add("amount", "Tutar sıfırdan büyük olmalı.");
        }
        let method_value = method.get_untracked();
        let by_cheque = method_value == PaymentMethod::Cheque;
        if !by_cheque && account.get_untracked().is_none() {
            problems.add("money_account_id", "Hesabı seçin.");
        }
        let cheque = if by_cheque {
            let number = cheque_no.get_untracked().trim().to_owned();
            if number.is_empty() {
                problems.add("cheque.cheque_no", "Çek numarasını yazın.");
            }
            let bank = bank_name.get_untracked().trim().to_owned();
            if bank.is_empty() {
                problems.add("cheque.bank_name", "Çekin bankasını yazın.");
            }
            let due_date = parse_iso(&due.get_untracked());
            if due_date.is_none() {
                problems.add("cheque.due_date", "Çekin vadesini seçin.");
            }
            due_date.map(|due_date| ChequeInput {
                cheque_no: number,
                bank_name: bank,
                drawer: Some(drawer.get_untracked().trim().to_owned()).filter(|d| !d.is_empty()),
                due_date,
            })
        } else {
            None
        };
        let code = currency.get_untracked();
        let entries = settle.get_untracked();
        let mut allocations = Vec::new();
        let mut converted = None;
        for item in items() {
            let Some(text) = entries.get(&item.document_id) else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            let settled = match format::parse_decimal(text) {
                Ok(settled) => settled,
                Err(error) => {
                    rows.insert(item.document_id, error.to_string());
                    continue;
                }
            };
            if settled.is_zero() {
                continue;
            }
            if settled < Decimal::ZERO {
                rows.insert(item.document_id, "Tutar sıfırdan büyük olmalı.".to_owned());
                continue;
            }
            if settled > item.open_amount {
                rows.insert(
                    item.document_id,
                    format!(
                        "Açık tutar {}; daha fazlası kapatılamaz.",
                        money(item.open_amount, item.currency)
                    ),
                );
                continue;
            }
            if item.currency != code {
                converted = Some(item.currency);
            }
            allocations.push(AllocationInput {
                id: None,
                document_id: item.document_id,
                settled_amount: settled,
            });
        }
        // Kur yalnızca başka para birimli belge kapatılıyorsa gönderilir.
        let conversion_rate = match converted {
            None => None,
            Some(other) => {
                let text = rate.get_untracked();
                if text.trim().is_empty() {
                    problems.add(
                        "conversion_rate",
                        format!("Çevirme kurunu yazın: 1 {other} kaç {code} eder."),
                    );
                    None
                } else {
                    let read = problems.decimal("conversion_rate", &text);
                    if read.is_some_and(|r| r <= Decimal::ZERO) {
                        problems.add("conversion_rate", "Kur sıfırdan büyük olmalı.");
                    }
                    read
                }
            }
        };
        if let Some(value) = value
            && applied.get_untracked() > value
        {
            problems.add(
                "allocations",
                format!(
                    "Kapatılan tutar {} {} aşıyor.",
                    match direction {
                        PaymentDirection::In => "tahsilatı",
                        PaymentDirection::Out => "ödemeyi",
                    },
                    money(applied.get_untracked() - value, code)
                ),
            );
        }
        match (chosen, payment_date, value) {
            (Some(chosen), Some(payment_date), Some(value))
                if problems.is_empty() && rows.is_empty() =>
            {
                Ok(PaymentInput {
                    direction,
                    party_id: chosen.id,
                    payment_date,
                    method: method_value,
                    money_account_id: if by_cheque {
                        None
                    } else {
                        account.get_untracked()
                    },
                    cheque,
                    currency: code,
                    amount: value,
                    conversion_rate,
                    import_file_id: import_file,
                    notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
                    allocations,
                })
            }
            _ => Err((problems.0, rows)),
        }
    };

    // Sorunları alanlarına dağıtır; alttaki kutu kaç yerde düzeltme gerektiğini söyler.
    let show_problems = move |(list, rows): Problems| {
        let mut shown = Vec::new();
        let mut loose = Vec::new();
        for error in list {
            if SHOWN_FIELDS.contains(&error.field.as_str()) {
                shown.push(error);
            } else {
                loose.push(error.message);
            }
        }
        let count = shown.len() + rows.len() + loose.len();
        let mut text = fix_summary(count);
        for message in loose {
            text.push(' ');
            text.push_str(&message);
        }
        errors.set(shown);
        row_errors.set(rows);
        general.set(Some(text));
    };
    let show_server_error = move |error: &ApiError| {
        let fields = error.field_errors();
        if fields.is_empty() {
            general.set(Some(error.message()));
            return;
        }
        let order = sent.get_value();
        let mut list = Vec::new();
        let mut rows = HashMap::new();
        for field in fields {
            let document = field
                .field
                .strip_prefix("allocations[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| order.get(n));
            match document {
                Some(document) => {
                    rows.entry(*document)
                        .or_insert_with(|| field.message.clone());
                }
                None => list.push(field.clone()),
            }
        }
        show_problems((list, rows));
    };

    // Taslağı kaydeder; `then_confirm` ise kesinleştirme onayını açar.
    let save = move |then_confirm: bool| {
        if busy.get_untracked() {
            return;
        }
        errors.clear();
        row_errors.set(HashMap::new());
        general.set(None);
        let input = match build() {
            Ok(input) => input,
            Err(problems) => {
                show_problems(problems);
                return;
            }
        };
        sent.set_value(input.allocations.iter().map(|a| a.document_id).collect());
        busy.set(true);
        spawn_local(async move {
            let saved = api_money::save_payment(id, &input).await;
            busy.set(false);
            match saved {
                Ok(payment) => {
                    unsaved.dirty.set(false);
                    if !saved_once.get_untracked() {
                        saved_once.set(true);
                        // Adres kalıcı olsun (yenileyince taslak açılsın) ama sayfa yeniden kurulmasın.
                        if let Ok(history) = window().history() {
                            let _ = history.replace_state_with_url(
                                &leptos::wasm_bindgen::JsValue::NULL,
                                "",
                                Some(&format!("{}/{id}", base(direction))),
                            );
                        }
                    }
                    if then_confirm {
                        post_error.set(None);
                        confirming.set(Some(payment));
                    } else {
                        toasts.show("Taslak kaydedildi.");
                    }
                }
                Err(error) => show_server_error(&error),
            }
        });
    };
    let do_post = {
        let navigate = navigate.clone();
        Callback::new(move |()| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            post_error.set(None);
            let navigate = navigate.clone();
            spawn_local(async move {
                let result = api_money::post_payment(id).await;
                busy.set(false);
                match result {
                    Ok(payment) => {
                        confirming.set(None);
                        toasts.show(format!(
                            "{} kesinleşti: {}",
                            noun(direction),
                            payment.payment_no.clone().unwrap_or_default()
                        ));
                        match on_posted {
                            Some(callback) => callback.run(payment),
                            None => navigate(
                                &format!("{}/{}", base(direction), payment.id),
                                Default::default(),
                            ),
                        }
                    }
                    Err(error) => {
                        let detail = error
                            .field_errors()
                            .iter()
                            .map(|e| e.message.clone())
                            .collect::<Vec<_>>()
                            .join(" ");
                        post_error.set(Some(if detail.is_empty() {
                            error.message()
                        } else {
                            detail
                        }));
                    }
                }
            });
        })
    };

    let go_list = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate(base(direction), Default::default()))
    };
    let delete = Callback::new(move |()| {
        unsaved.dirty.set(false);
        if !saved_once.get_untracked() {
            go_list.run(());
            return;
        }
        spawn_local(async move {
            match api_money::delete_payment(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    go_list.run(());
                }
                Err(error) => general.set(Some(error.message())),
            }
        });
    });

    let role = match direction {
        PaymentDirection::In => PartyRole::Customer,
        PaymentDirection::Out => PartyRole::Supplier,
    };
    let title = match (direction, import_file.is_some(), creating) {
        (PaymentDirection::Out, true, _) => "İthalat ön ödemesi",
        (PaymentDirection::In, _, true) => "Yeni tahsilat",
        (PaymentDirection::In, _, false) => "Taslak tahsilat",
        (PaymentDirection::Out, false, true) => "Yeni ödeme",
        (PaymentDirection::Out, false, false) => "Taslak ödeme",
    };
    let lead = match (direction, import_file.is_some()) {
        (PaymentDirection::Out, true) => {
            "Tedarikçiye mal gelmeden yapılan ödeme. Fatura kapatmaz; mal gelince faturaya sayılır."
        }
        (PaymentDirection::In, _) => {
            "Müşteriden alınan parayı girin. Hangi faturaları kapattığını yazın; kalan kısım müşterinin avansı olur."
        }
        (PaymentDirection::Out, false) => {
            "Tedarikçiye yapılan ödemeyi girin. Hangi alış faturalarını kapattığını yazın; kalan kısım tedarikçide avans olur."
        }
    };
    // Sütun başlığındaki para birimi: bütün açık belgeler aynı para birimindeyse.
    let column_currency = move || {
        let list = items();
        let first = list.first()?.currency;
        list.iter().all(|i| i.currency == first).then_some(first)
    };
    let row_payment = Signal::derive(move || (currency.get(), conversion()));
    let other_code = move || other_currency.get().map(|c| c.code()).unwrap_or_default();
    view! {
        <UnsavedGuard>
        <BackLink href=base(direction) label=back_label(direction) />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {title}
                {status_badge(DocumentStatus::Draft)}
            </h1>
        </div>
        <p class=LEAD>{lead}</p>
        <section class="mt-4 space-y-4 rounded-xl bg-white p-4 shadow-sm sm:p-5">
            <div class="grid gap-4 sm:grid-cols-3">
                <div class="sm:col-span-2">
                    <PartyPicker
                        label=match direction {
                            PaymentDirection::In => "Müşteri",
                            PaymentDirection::Out => "Tedarikçi",
                        }
                        role
                        selected=party
                        // Ön ödemede tedarikçi dosyanınkidir; dosya okunamadıysa elle seçilir.
                        disabled=Signal::derive(move || {
                            import_file.is_some() && file_problem.with(Option::is_none)
                        })
                        error=errors.get("party_id")
                    />
                </div>
                <Field label="Tarih" error=errors.get("payment_date")>
                    <input
                        type="date"
                        class=INPUT
                        aria-invalid=errors.invalid("payment_date")
                        bind:value=date
                    />
                </Field>
                <DateWarnings date=date currency=currency class="col-span-full" />
            </div>
            <div class="grid gap-4 sm:grid-cols-4">
                <Field label="Yöntem" error=no_error()>
                    <select
                        class=INPUT
                        on:change=move |event| {
                            method.set(match event_target_value(&event).as_str() {
                                "cash" => PaymentMethod::Cash,
                                "cheque" => PaymentMethod::Cheque,
                                _ => PaymentMethod::Transfer,
                            });
                            account.set(None);
                        }
                    >
                        <option value="transfer" selected=move || method.get() == PaymentMethod::Transfer>
                            "Havale/EFT"
                        </option>
                        <option value="cash" selected=move || method.get() == PaymentMethod::Cash>
                            "Nakit"
                        </option>
                        {(direction == PaymentDirection::In)
                            .then(|| {
                                view! {
                                    <option value="cheque" selected=move || method.get() == PaymentMethod::Cheque>
                                        "Çek"
                                    </option>
                                }
                            })}
                    </select>
                </Field>
                <CurrencySelect label="Para birimi" selected=currency />
                <Field label="Tutar" error=errors.get("amount")>
                    <input
                        type="text"
                        inputmode="decimal"
                        class=format!("{INPUT} text-right tabular-nums")
                        aria-invalid=errors.invalid("amount")
                        bind:value=total
                        on:input=move |_| total_from_picks.set(false)
                        placeholder="0,00"
                    />
                </Field>
                <Show when=move || method.get() != PaymentMethod::Cheque>
                    <AccountSelect
                        label=match direction {
                            PaymentDirection::In => "Giren hesap",
                            PaymentDirection::Out => "Çıkan hesap",
                        }
                        accounts=account_list
                        selected=account
                        filter=Callback::new(move |a: MoneyAccount| {
                            a.fields.currency == currency.get()
                                && match method.get() {
                                    PaymentMethod::Cash => a.fields.kind == MoneyAccountKind::Cash,
                                    _ => a.fields.kind == MoneyAccountKind::Bank,
                                }
                        })
                        error=Signal::derive(move || match accounts.get() {
                            Some(Err(error)) => Some(format!("Hesaplar yüklenemedi: {}", error.message())),
                            _ => errors.get("money_account_id").get(),
                        })
                        money_in=direction == PaymentDirection::Out
                    />
                </Show>
            </div>
            <Show when=move || method.get() == PaymentMethod::Cheque>
                <div class="grid gap-4 rounded-lg bg-slate-50 p-3 sm:grid-cols-4">
                    <Field label="Çek no" error=errors.get("cheque.cheque_no")>
                        <input
                            type="text"
                            class=INPUT
                            aria-invalid=errors.invalid("cheque.cheque_no")
                            bind:value=cheque_no
                        />
                    </Field>
                    <Field label="Banka" error=errors.get("cheque.bank_name")>
                        <input
                            type="text"
                            class=INPUT
                            aria-invalid=errors.invalid("cheque.bank_name")
                            bind:value=bank_name
                        />
                    </Field>
                    <Field label="Keşideci" error=errors.get("cheque.drawer") hint="Müşteriden farklıysa">
                        <input
                            type="text"
                            class=INPUT
                            aria-invalid=errors.invalid("cheque.drawer")
                            bind:value=drawer
                        />
                    </Field>
                    <Field label="Vade" error=errors.get("cheque.due_date")>
                        <input
                            type="date"
                            class=INPUT
                            aria-invalid=errors.invalid("cheque.due_date")
                            bind:value=due
                        />
                    </Field>
                </div>
            </Show>
            {import_file
                .map(|file| {
                    view! {
                        <div class="rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-900">
                            <p>
                                {move || match file_no.get() {
                                    Some(no) => format!("Bu ödeme {no} numaralı ithalat dosyasının ön ödemesidir. "),
                                    None => "Bu ödeme bir ithalat dosyasının ön ödemesidir. ".to_owned(),
                                }}
                                "Fatura kapatmaz: tedarikçide avans olarak durur ve mal gelince kendiliğinden faturaya sayılır. Tedarikçi dosyadan gelir. "
                                <A href=format!("/ithalat/{file}") attr:class="font-medium underline">"Dosyaya git"</A>
                            </p>
                            <AccountantNote text="Ön ödeme 159 Verilen Sipariş Avansları hesabına yazılır." />
                        </div>
                        <ErrorAlert message=file_problem />
                    }
                })}
            <Field label="Not" error=errors.get("notes")>
                <input type="text" class=INPUT aria-invalid=errors.invalid("notes") bind:value=notes />
            </Field>
        </section>

        <Show when=move || import_file.is_none()>
            <section class="mt-4 rounded-xl bg-white p-3 shadow-sm sm:p-5">
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <h2 class="font-semibold">"Kapatılacak belgeler"</h2>
                    <button type="button" class=SMALL_BUTTON on:click=distribute>
                        "Vade sırasıyla dağıt"
                    </button>
                </div>
                {move || {
                    distribute_note
                        .get()
                        .map(|note| view! { <p class="mt-2 text-sm text-amber-800">{note}</p> })
                }}
                <div class="mt-2 overflow-x-auto">
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=CTH>"Belge"</th>
                                <th scope="col" class=format!("hidden {CTH} sm:table-cell")>"Tarih"</th>
                                <th scope="col" class=format!("hidden {CTH} sm:table-cell")>"Vade"</th>
                                <th scope="col" class=format!("hidden {CTH} text-right sm:table-cell")>"Açık tutar"</th>
                                <th scope="col" class=format!("{CTH} text-center")>"Kapat"</th>
                                <th scope="col" class=format!("{CTH} text-right")>
                                    {move || match column_currency() {
                                        Some(code) => format!("Kapatılan ({code})"),
                                        None => "Kapatılan".to_owned(),
                                    }}
                                </th>
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {move || {
                                if party.with(Option::is_none) {
                                    return message_row("Önce cariyi seçin.".to_owned(), 6);
                                }
                                let list = match open_items.get() {
                                    None => return message_row("Yükleniyor…".to_owned(), 6),
                                    Some(Err(error)) => {
                                        return error_row(
                                            format!("Açık belgeler yüklenemedi: {}", error.message()),
                                            6,
                                        );
                                    }
                                    Some(Ok(list)) => list,
                                };
                                if list.is_empty() {
                                    return message_row(
                                        "Açık belge yok; tutarın tamamı avans olarak kalır.".to_owned(),
                                        6,
                                    );
                                }
                                list.into_iter()
                                    .map(|item| {
                                        let document = item.document_id;
                                        let error = Signal::derive(move || {
                                            row_errors.with(|rows| rows.get(&document).cloned())
                                        });
                                        view! { <OpenItemRow item settle error payment=row_payment on_pick=pick /> }
                                    })
                                    .collect_view()
                                    .into_any()
                            }}
                        </tbody>
                        // Para birimi başına toplam: açık tutarlar ve yazılan "Kapatılan"
                        // tutarlar. Farklı para birimleri toplanmaz.
                        <tfoot class="border-t border-slate-200">
                            {move || {
                                if party.with(Option::is_none) {
                                    return ().into_any();
                                }
                                let Some(Ok(list)) = open_items.get() else {
                                    return ().into_any();
                                };
                                if list.len() < 2 {
                                    return ().into_any();
                                }
                                let mut totals: BTreeMap<&'static str, (Currency, Decimal, Decimal)> = BTreeMap::new();
                                for item in &list {
                                    let entry = totals
                                        .entry(item.currency.code())
                                        .or_insert((item.currency, Decimal::ZERO, Decimal::ZERO));
                                    entry.1 += item.open_amount;
                                    entry.2 += settle
                                        .with(|s| s.get(&item.document_id).and_then(|t| amount(t)))
                                        .unwrap_or_default();
                                }
                                totals
                                    .into_values()
                                    .map(|(code, open, settled)| {
                                        view! {
                                            <tr class="font-medium">
                                                <td class=format!("{CTD} whitespace-nowrap")>
                                                    {format!("Toplam açık · {code}")}
                                                    <span class="block text-xs tabular-nums text-slate-600 sm:hidden">
                                                        {money(open, code)}
                                                    </span>
                                                </td>
                                                <td class=format!("hidden {CTD} sm:table-cell") colspan="2"></td>
                                                <td class=format!("hidden {CTD} whitespace-nowrap text-right tabular-nums sm:table-cell")>
                                                    {money(open, code)}
                                                </td>
                                                <td class=CTD></td>
                                                <td class=format!("{CTD} whitespace-nowrap text-right tabular-nums")>
                                                    {(!settled.is_zero()).then(|| money(settled, code))}
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()
                                    .into_any()
                            }}
                        </tfoot>
                    </table>
                </div>
                <Show when=show_rate>
                    <div class="mt-3 max-w-sm">
                        <Field label="Çevirme kuru" error=errors.get("conversion_rate")>
                            <span class="flex items-center gap-2">
                                <span class="whitespace-nowrap text-sm text-slate-600">
                                    {move || format!("1 {} =", other_code())}
                                </span>
                                <input
                                    type="text"
                                    inputmode="decimal"
                                    class=format!("{INPUT} text-right tabular-nums")
                                    aria-invalid=errors.invalid("conversion_rate")
                                    prop:value=move || rate.get()
                                    on:input=move |event| {
                                        let text = event_target_value(&event);
                                        rate_typed.set(!text.trim().is_empty());
                                        rate.set(text);
                                    }
                                />
                                <span class="text-sm text-slate-600">{move || currency.get().code()}</span>
                            </span>
                        </Field>
                        <p class="mt-1 text-xs text-slate-500">
                            {move || {
                                let day = parse_iso(&date.get()).map(format::date).unwrap_or_default();
                                let other = other_code();
                                match suggestion.get().flatten() {
                                    None => "Kur bakılıyor…".to_owned(),
                                    Some(Suggested::Missing) => format!(
                                        "{day} için {other} kuru bulunamadı. Bankanın uyguladığı kuru yazın."
                                    ),
                                    Some(Suggested::Found { rate: value, rate_date, stale }) => {
                                        let from = rate_date.map(format::date).unwrap_or(day);
                                        let mut text = format!(
                                            "{from} kuru: 1 {other} = {} {}. Banka başka bir kur uyguladıysa onu yazın.",
                                            rate_text(value),
                                            currency.get(),
                                        );
                                        if stale {
                                            text.push_str(" Bu kur eski; Kurlar sayfasına bakın.");
                                        }
                                        text
                                    }
                                }
                            }}
                        </p>
                    </div>
                </Show>
                {move || {
                    // Sunucunun eşleme için söylediği (ör. eşlenen tutar ödemeyi aşıyor); aşım
                    // aşağıda zaten yazıyorsa ikinci kez yazılmaz.
                    let over = amount(&total.get()).is_some_and(|t| applied.get() > t);
                    errors
                        .get("allocations")
                        .get()
                        .filter(|_| !over)
                        .map(|message| view! { <p class="mt-3 text-sm text-red-700">{message}</p> })
                }}
                {move || {
                    let code = currency.get();
                    let total_value = amount(&total.get()).unwrap_or_default();
                    if total_value.is_zero() {
                        return ().into_any();
                    }
                    if needs_rate() && conversion().is_none() {
                        // Kur yokken eşlenen tutar hesaplanamaz: avans kaldı denmez.
                        return view! {
                            <p class="mt-3 text-right text-sm text-amber-800">
                                {format!(
                                    "Çevirme kurunu yazın. Kur olmadan {} belgelerin {} karşılığı hesaplanamaz.",
                                    other_code(),
                                    code,
                                )}
                            </p>
                        }
                            .into_any();
                    }
                    let left = total_value - applied.get();
                    if left < Decimal::ZERO {
                        // Sunucu bu hâliyle kabul etmez: hata olarak görünür.
                        return view! {
                            <p role="alert" class="mt-3 rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                                {format!(
                                    "Kapatılan tutar {} {} aşıyor. \"Kapatılan\" kutularındaki tutarları azaltın ya da tutarı artırın.",
                                    match direction {
                                        PaymentDirection::In => "tahsilatı",
                                        PaymentDirection::Out => "ödemeyi",
                                    },
                                    money(-left, code),
                                )}
                            </p>
                        }
                            .into_any();
                    }
                    let text = if left.is_zero() {
                        "Tutarın tamamı belgelere eşleniyor.".to_owned()
                    } else {
                        format!("Eşlenmeyen {} carinin hesabında avans olarak kalır.", money(left, code))
                    };
                    view! { <p class="mt-3 text-right text-sm text-slate-700">{text}</p> }.into_any()
                }}
            </section>
        </Show>

        <div class="mt-4">
            <ErrorAlert message=general />
        </div>

        // Kesinleştirme onayı sayfanın içinde, işlem düğmelerinin hemen üstünde açılır.
        <Show when=move || confirming.with(Option::is_some)>
            <div data-no-dirty class="mt-4">
                <Panel
                    title=match direction {
                        PaymentDirection::In => "Tahsilatı kesinleştir".to_owned(),
                        PaymentDirection::Out => "Ödemeyi kesinleştir".to_owned(),
                    }
                    on_close=Callback::new(move |()| confirming.set(None))
                >
                    <div class="space-y-4 px-5 py-4 text-sm">
                        {move || {
                            confirming
                                .get()
                                .map(|payment| view! { <PostSummary payment open=items() /> })
                        }}
                        <ErrorAlert message=post_error />
                        <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| confirming.set(None)
                            >
                                "Vazgeç"
                            </button>
                            <button
                                type="button"
                                class=PRIMARY_BUTTON
                                disabled=move || busy.get()
                                on:click=move |_| do_post.run(())
                            >
                                {move || if busy.get() { "Kesinleşiyor…" } else { "Kesinleştir" }}
                            </button>
                        </div>
                    </div>
                </Panel>
            </div>
        </Show>

        <div class=ACTION_BAR>
            <ConfirmButton
                label="Taslağı sil"
                question="Bu taslak silinecek. Kesinleşmediği için hesaplara ve faturalara etkisi yok; silinen taslak geri getirilemez."
                confirm="Sil"
                danger=true
                on_confirm=delete
            />
            <button
                type="button"
                class=SECONDARY_BUTTON
                data-kaydet=""
                disabled=move || busy.get()
                on:click=move |_| save(false)
            >
                "Taslağı kaydet"
            </button>
            // Onay bölümü açıkken kesinleştirme düğmesi oradadır.
            <Show when=move || confirming.with(Option::is_none)>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get()
                    on:click=move |_| save(true)
                >
                    {move || if busy.get() { "Kaydediliyor…" } else { "Kesinleştir…" }}
                </button>
            </Show>
        </div>
        </UnsavedGuard>
    }
}

/// Kesinleştirme onayında okunacak özet: kim, ne kadar, hangi hesap, hangi belgeler tamamen
/// ya da kısmen kapanır, ne kadarı avans kalır.
#[component]
fn PostSummary(payment: Payment, open: Vec<OpenItem>) -> impl IntoView {
    let currency = payment.currency;
    let direction = payment.direction;
    let place = match (&payment.cheque, &payment.money_account_name) {
        (Some(cheque), _) => format!(
            "{} · {} · vade {}",
            cheque.cheque_no,
            cheque.bank_name,
            format::date(cheque.due_date)
        ),
        (None, Some(account)) => account.clone(),
        (None, None) => String::new(),
    };
    let place_label = match (payment.method, direction) {
        (PaymentMethod::Cheque, _) => "Çek",
        (_, PaymentDirection::In) => "Giren hesap",
        (_, PaymentDirection::Out) => "Çıkan hesap",
    };
    let documents = payment
        .allocations
        .iter()
        .filter(|a| !a.voided)
        .map(|a| {
            let remaining = open
                .iter()
                .find(|i| i.document_id == a.document_id)
                .map(|i| i.open_amount - a.settled_amount);
            let settled = money(a.settled_amount, a.document_currency);
            let mut text = match remaining {
                Some(left) if left > Decimal::ZERO => format!(
                    "{}: {settled} kapanır, {} açık kalır",
                    a.document_no,
                    money(left, a.document_currency)
                ),
                _ => format!(
                    "{}: {settled} kapanır, belge tamamen kapanır",
                    a.document_no
                ),
            };
            if a.document_currency != currency {
                text.push_str(&format!(" ({} karşılığı)", money(a.paid_amount, currency)));
            }
            view! { <li>{text}</li> }
        })
        .collect_view();
    let has_documents = payment.allocations.iter().any(|a| !a.voided);
    let rest = if payment.import_file_id.is_some() {
        "İthalat ön ödemesi fatura kapatmaz; mal gelince faturaya sayılır.".to_owned()
    } else if payment.unapplied.is_zero() {
        "Tutarın tamamı belgelere eşleniyor.".to_owned()
    } else {
        format!(
            "Eşlenmeyen {} carinin hesabında avans olarak kalır.",
            money(payment.unapplied, currency)
        )
    };
    let effect = match (payment.method, direction) {
        (PaymentMethod::Cheque, _) => "Kesinleşince çek portföye girer ve belgeler kapanır.",
        (_, PaymentDirection::In) => "Kesinleşince para hesaba girer ve belgeler kapanır.",
        (_, PaymentDirection::Out) => "Kesinleşince para hesaptan çıkar ve belgeler kapanır.",
    };
    view! {
        <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            <dt class="text-slate-500">"Cari"</dt>
            <dd class="font-medium">{payment.party_name.clone()}</dd>
            <dt class="text-slate-500">"Tarih"</dt>
            <dd>{format::date(payment.payment_date)}</dd>
            <dt class="text-slate-500">"Tutar"</dt>
            <dd class="font-semibold tabular-nums">{money(payment.amount, currency)}</dd>
            <dt class="text-slate-500">{place_label}</dt>
            <dd>{place}</dd>
        </dl>
        {has_documents
            .then(|| {
                view! {
                    <div>
                        <p class="font-medium">"Kapanan belgeler"</p>
                        <ul class="mt-1 list-disc space-y-0.5 pl-5">{documents}</ul>
                    </div>
                }
            })}
        <p class="font-medium">{rest}</p>
        <p class="text-slate-700">
            {effect}
            " Kesinleşen kayıt değiştirilemez; yanlışsa iptal edilip yeniden girilir."
        </p>
    }
}

/// Açık belge satırı. `payment` verilirse (editör) belge başka para birimindeyse kapatılan
/// tutarın ödeme para birimindeki karşılığı kutunun altında yazar. `on_pick` verilirse satırda
/// "Kapat" kutusu vardır: kapatılan tutarı yazılı satır işaretli görünür.
#[component]
fn OpenItemRow(
    item: OpenItem,
    settle: RwSignal<HashMap<Uuid, String>>,
    #[prop(optional, into)] error: Signal<Option<String>>,
    /// Ödemenin para birimi ve çevirme kuru.
    #[prop(optional, into)]
    payment: Option<Signal<(Currency, Option<Decimal>)>>,
    /// Kutu işaretlenince ya da işareti kaldırılınca: (belge, işaretli mi).
    #[prop(optional)]
    on_pick: Option<Callback<(Uuid, bool)>>,
) -> impl IntoView {
    let id = item.document_id;
    let picked = move || {
        settle.with(|s| {
            s.get(&id)
                .and_then(|t| amount(t))
                .is_some_and(|v| !v.is_zero())
        })
    };
    let label = match item.document_kind {
        DocumentKind::Opening => format!("{} (açılış)", item.document_no),
        _ => item.document_no.clone(),
    };
    let overdue = item.overdue_days > 0;
    let document_currency = item.currency;
    // "362,00 EUR = 19.989,28 TRY": kapatılan tutarın ödeme para birimindeki karşılığı.
    let equivalent = move || {
        let (code, rate) = payment?.get();
        if code == document_currency {
            return None;
        }
        let settled = settle
            .with(|s| s.get(&id).and_then(|t| amount(t)))
            .filter(|v| !v.is_zero())?;
        Some(match rate {
            Some(rate) => format!("= {}", money(round2(settled * rate), code)),
            None => "kur yazılınca hesaplanır".to_owned(),
        })
    };
    view! {
        <tr>
            <td class=format!("{CTD} whitespace-nowrap")>
                {match item.document_kind {
                    DocumentKind::SalesInvoice => {
                        view! {
                            <A href=format!("/satis/{id}") attr:class="text-sky-800 hover:underline">{label}</A>
                        }
                            .into_any()
                    }
                    DocumentKind::PurchaseInvoice => {
                        view! {
                            <A href=format!("/alis/{id}") attr:class="text-sky-800 hover:underline">{label}</A>
                        }
                            .into_any()
                    }
                    DocumentKind::Opening => {
                        view! {
                            <A href=format!("/acilis-kalemi/{id}") attr:class="text-sky-800 hover:underline">{label}</A>
                        }
                            .into_any()
                    }
                }}
                // Telefonda vade ve açık tutar belgenin altında: kapatılan kutusu ekrana sığar.
                <span class="block text-xs sm:hidden" class=("text-red-700", overdue)>
                    {format!("vade {}", format::date(item.due_date))}
                </span>
                <span class="block text-xs tabular-nums text-slate-600 sm:hidden">
                    {format!("açık {}", money(item.open_amount, item.currency))}
                </span>
            </td>
            <td class=format!("hidden {CTD} whitespace-nowrap sm:table-cell")>{format::date(item.document_date)}</td>
            <td class=format!("hidden {CTD} whitespace-nowrap sm:table-cell") class=("text-red-700", overdue)>
                {format::date(item.due_date)}
                {overdue.then(|| view! { <span class="ml-1 text-xs">{format!("({} gün geçti)", item.overdue_days)}</span> })}
            </td>
            <td class=format!("hidden {CTD} whitespace-nowrap text-right tabular-nums sm:table-cell")>
                {money(item.open_amount, item.currency)}
            </td>
            {on_pick
                .map(|pick| {
                    view! {
                        <td class=format!("{CTD} w-10 text-center")>
                            <input
                                type="checkbox"
                                class="h-5 w-5 rounded border-slate-300 align-middle"
                                aria-label=format!("{} kapatılsın", item.document_no)
                                prop:checked=picked
                                on:change=move |event| {
                                    let input: web_sys::HtmlInputElement = event_target(&event);
                                    pick.run((id, input.checked()));
                                    // Kabul edilmeyen işaret (tutar bitti, kur yok) işaretli kalmaz.
                                    input.set_checked(untrack(picked));
                                }
                            />
                        </td>
                    }
                })}
            <td class=format!("{CTD} w-28 sm:w-44")>
                <input
                    type="text"
                    inputmode="decimal"
                    aria-label=format!("{} kapatılan", item.document_no)
                    placeholder=document_currency.code()
                    class=format!("{INPUT} text-right tabular-nums")
                    aria-invalid=move || if error.with(Option::is_some) { "true" } else { "false" }
                    prop:value=move || settle.with(|s| s.get(&id).cloned().unwrap_or_default())
                    on:input=move |event| {
                        let text = event_target_value(&event);
                        settle.update(|s| {
                            s.insert(id, text);
                        });
                    }
                />
                {move || {
                    equivalent()
                        .map(|text| {
                            view! { <span class="mt-0.5 block text-right text-xs tabular-nums text-slate-500">{text}</span> }
                        })
                }}
                {move || {
                    error
                        .get()
                        .map(|message| view! { <span class="mt-0.5 block text-xs text-red-700">{message}</span> })
                }}
            </td>
        </tr>
    }
}

// ---------------------------------------------------------------------------
// Kesinleşmiş görünüm
// ---------------------------------------------------------------------------

#[component]
fn PaymentView(payment: Payment, on_changed: Callback<Payment>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_cancel = can(Permission::InvoiceCancel);
    let id = payment.id;
    let direction = payment.direction;
    let posted = payment.status == DocumentStatus::Posted;
    let currency = payment.currency;
    let cancelling = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let is_cheque = payment.method == PaymentMethod::Cheque;
    // Müşteriden alınan çek portföyden çıktıysa (tahsil, ciro, karşılıksız) tahsilat iptal
    // edilemez, eşleştirmesi geri alınamaz: sunucu reddeder, düğmeler gösterilmez.
    let cheque_gone = direction == PaymentDirection::In
        && payment
            .cheque
            .as_ref()
            .is_some_and(|c| c.status != ChequeStatus::Portfolio);

    let void = move |allocation: Uuid| {
        spawn_local(async move {
            match api_money::void_allocation(allocation).await {
                Ok(updated) => {
                    toasts.show("Eşleştirme geri alındı.");
                    on_changed.run(updated);
                }
                Err(error) => toasts.show(error.message()),
            }
        });
    };
    let confirm_cancel = Callback::new(move |reason: String| {
        busy.set(true);
        spawn_local(async move {
            match api_money::cancel_payment(id, reason).await {
                Ok(updated) => {
                    cancelling.set(false);
                    toasts.show(format!("{} iptal edildi.", noun(direction)));
                    on_changed.run(updated);
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    });

    let heading = format!(
        "{} {}",
        noun(direction),
        payment.payment_no.clone().unwrap_or_default()
    );
    let cancel_title = format!("{} iptal edilsin mi?", heading.trim());
    let where_text = match (&payment.cheque, &payment.money_account_name) {
        (Some(cheque), _) => format!(
            "Çek {} · {} · vade {}",
            cheque.cheque_no,
            cheque.bank_name,
            format::date(cheque.due_date)
        ),
        (None, Some(account)) => account.clone(),
        (None, None) => String::new(),
    };
    // Dövizli kaydın TL (ve EUR) karşılığı; hesap kodları `AccountantNote`ta.
    let book = match (payment.amount_try, payment.amount_eur, payment.rate_try) {
        (Some(try_amount), Some(eur), Some(rate)) if currency != Currency::Try => {
            let mut values = format!("TL karşılığı {}", money(try_amount, Currency::Try));
            if currency != Currency::Eur {
                values.push_str(&format!(" · EUR karşılığı {}", money(eur, Currency::Eur)));
            }
            Some(match (is_cheque, direction) {
                // Çek, kapattığı faturaların kuruyla girer; kur farkı tahsil günü yazılır.
                (true, PaymentDirection::In) => (
                    format!(
                        "Çek, kapattığı faturaların kuruyla kaydedildi: {values}. Kur farkı, çek tahsil ya da ciro edilince yazılır."
                    ),
                    Some(
                        "Çek 101 Alınan Çekler hesabına, kapattığı alacakların kayıtlı (defter) değeriyle girer; kur farkı tahsil ya da ciro günü yazılır.",
                    ),
                ),
                (true, PaymentDirection::Out) => (
                    format!("Çek, portföydeki kayıtlı değeriyle verildi: {values}."),
                    Some(
                        "Çek 101 Alınan Çekler hesabından kayıtlı (defter) değeriyle çıkar; kur farkı ciro günü yazılır.",
                    ),
                ),
                (false, _) => (format!("Kur {} · {values}", format::decimal(rate, 4)), None),
            })
        }
        _ => None,
    };
    let unapplied = payment.unapplied;
    let can_match = posted && !unapplied.is_zero() && payment.import_file_id.is_none();
    let party_id = payment.party_id;
    let allocations = payment.allocations.clone();
    let match_box = can_match.then(|| {
        let payment = payment.clone();
        view! { <MatchBox payment on_changed /> }
    });
    // Eşleştirmedeki ödeme tarafının adı: "tahsilattan 120,00 EUR".
    let paid_label = match direction {
        PaymentDirection::In => "tahsilattan",
        PaymentDirection::Out => "ödemeden",
    };

    view! {
        <BackLink href=base(direction) label=back_label(direction) />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {heading}
                {status_badge(payment.status)}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                <Show when=move || posted && !cheque_gone && can_cancel.get()>
                    <button
                        type="button"
                        class="rounded-lg border border-red-300 bg-white px-4 py-2 text-sm font-medium text-red-700 hover:bg-red-50"
                        on:click=move |_| {
                            error.set(None);
                            cancelling.set(true);
                        }
                    >
                        "İptal et"
                    </button>
                </Show>
            </div>
        </div>
        // İptal bölümü sayfanın içinde, düğmenin altında açılır.
        <Show when=move || cancelling.get()>
            <ReasonPanel
                title=cancel_title.clone()
                explanation="Kayıt ters kayıtla geri alınır: eşleştirmeleri kalkar, kapattığı faturalar yeniden açılır ve hesabın bakiyesi eski haline döner. İptal geri alınamaz; gerekirse kaydı yeniden girersiniz."
                busy
                error
                on_confirm=confirm_cancel
                on_close=Callback::new(move |()| cancelling.set(false))
            />
        </Show>
        <section class="mt-4 grid gap-3 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 sm:p-5">
            <div>
                <span class="text-slate-500">"Cari: "</span>
                <A href=format!("/cariler/{party_id}") attr:class="font-medium text-sky-800 hover:underline">
                    {payment.party_name.clone()}
                </A>
            </div>
            <div><span class="text-slate-500">"Tarih: "</span>{format::date(payment.payment_date)}</div>
            <div><span class="text-slate-500">"Yöntem: "</span>{method_label(payment.method)}" · "{where_text}</div>
            <div class="font-semibold">{money(payment.amount, currency)}</div>
            {book
                .map(|(text, note)| {
                    view! {
                        <div class="text-slate-600 sm:col-span-2">
                            {text}
                            {note.map(|note| view! { <AccountantNote text=note /> })}
                        </div>
                    }
                })}
            {(!unapplied.is_zero())
                .then(|| {
                    view! {
                        <div class="sm:col-span-2 text-amber-900">
                            {format!("Eşlenmemiş (avans): {}", money(unapplied, currency))}
                        </div>
                    }
                })}
            {(posted && cheque_gone)
                .then(|| {
                    view! {
                        <div class="text-slate-600 sm:col-span-2">
                            "Bu tahsilatın çeki artık portföyde değil (tahsil, ciro ya da karşılıksız); tahsilat iptal edilemez, eşleştirmeleri geri alınamaz."
                        </div>
                    }
                })}
            {payment.import_file_id.map(|file| view! {
                <div class="sm:col-span-2">
                    "İthalat ön ödemesi · "
                    <A href=format!("/ithalat/{file}") attr:class="text-sky-800 hover:underline">"dosyaya git"</A>
                </div>
            })}
            {payment.cancel_reason.clone().map(|reason| view! {
                <div class="sm:col-span-2 text-red-800">{format!("İptal nedeni: {reason}")}</div>
            })}
            {payment.notes.clone().map(|notes| view! { <div class="sm:col-span-2 text-slate-600">{notes}</div> })}
        </section>

        <section class="mt-4 rounded-xl bg-white shadow-sm">
            <h2 class="border-b border-slate-100 px-4 py-3 font-semibold">"Kapatılan belgeler"</h2>
            {if allocations.is_empty() {
                view! {
                    <p class="px-4 py-6 text-center text-sm text-slate-500">
                        {if payment.import_file_id.is_some() {
                            "İthalat ön ödemesi fatura kapatmaz."
                        } else if can_match {
                            "Bu kayıt henüz hiçbir belgeyi kapatmıyor. Aşağıdan açık belgelere eşleyebilirsiniz."
                        } else {
                            "Bu kayıt hiçbir belgeyi kapatmıyor."
                        }}
                    </p>
                }
                    .into_any()
            } else {
                view! {
                    <ul class="divide-y divide-slate-100" aria-label="Kapatılan belgeler">
                        {allocations
                            .into_iter()
                            .map(|a| {
                                let allocation_id = a.id;
                                let voided = a.voided;
                                let document = match a.document_kind {
                                    DocumentKind::SalesInvoice => view! {
                                        <A href=format!("/satis/{}", a.document_id) attr:class="font-medium text-sky-800 hover:underline">
                                            {a.document_no.clone()}
                                        </A>
                                    }
                                    .into_any(),
                                    DocumentKind::PurchaseInvoice => view! {
                                        <A href=format!("/alis/{}", a.document_id) attr:class="font-medium text-sky-800 hover:underline">
                                            {a.document_no.clone()}
                                        </A>
                                    }
                                    .into_any(),
                                    DocumentKind::Opening => view! {
                                        <A href=format!("/acilis-kalemi/{}", a.document_id) attr:class="font-medium text-sky-800 hover:underline">
                                            {format!("{} (açılış)", a.document_no)}
                                        </A>
                                    }
                                    .into_any(),
                                };
                                let fx = a.fx_difference_try;
                                let converted = a.document_currency != currency;
                                view! {
                                    <li class="px-4 py-3" class=("text-slate-500", voided)>
                                        <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                                            <div class="min-w-0 flex-1 basis-48 break-words">
                                                {document}
                                                {voided.then(|| view! { <Badge text="geri alındı" /> })}
                                                <p class="mt-0.5 text-xs text-slate-500">
                                                    {format!("belge tarihi {}", format::date(a.document_date))}
                                                </p>
                                            </div>
                                            <div class="ml-auto text-right text-sm">
                                                <p class="whitespace-nowrap font-semibold tabular-nums">
                                                    {money(a.settled_amount, a.document_currency)}
                                                </p>
                                                {converted
                                                    .then(|| {
                                                        view! {
                                                            <p class="whitespace-nowrap text-xs tabular-nums text-slate-500">
                                                                {format!("{paid_label} {}", money(a.paid_amount, currency))}
                                                            </p>
                                                        }
                                                    })}
                                                {(!fx.is_zero())
                                                    .then(|| {
                                                        view! {
                                                            <p
                                                                class="whitespace-nowrap text-xs tabular-nums"
                                                                class=("text-emerald-700", fx > Decimal::ZERO && !voided)
                                                                class=("text-red-700", fx < Decimal::ZERO && !voided)
                                                            >
                                                                {format!("kur farkı {}", money(fx, Currency::Try))}
                                                            </p>
                                                        }
                                                    })}
                                            </div>
                                        </div>
                                        <Show when=move || posted && !voided && !cheque_gone && can_cancel.get()>
                                            <div class="mt-2 flex justify-end text-slate-900">
                                                <ConfirmButton
                                                    label="Geri al"
                                                    class=SMALL_BUTTON
                                                    question="Bu eşleştirme geri alınacak: belge yeniden açılır, tutar carinin avansına döner. Bugünün tarihiyle kaydedilir. Sonradan aşağıdaki \"Eşle\" ile yeniden eşleyebilirsiniz."
                                                    danger=true
                                                    on_confirm=Callback::new(move |()| void(allocation_id))
                                                />
                                            </div>
                                        </Show>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any()
            }}
        </section>

        {match_box}

        <div class="mt-4 space-y-3">
            <Attachments entity_type="payment" entity_id=id />
            <CardHistory entity_type="payment" entity_id=id />
        </div>
    }
}

/// Kesinleşmiş ödemenin eşlenmemiş kısmını açık belgelere eşleme.
#[component]
fn MatchBox(payment: Payment, on_changed: Callback<Payment>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = payment.id;
    let direction = payment.direction;
    let party = payment.party_id;
    let open = LocalResource::new(move || {
        api_money::open_items(direction == PaymentDirection::In, Some(party), None)
    });
    let settle = RwSignal::new(HashMap::<Uuid, String>::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let note = RwSignal::new(None::<String>);
    let currency = payment.currency;
    let unapplied = payment.unapplied;
    // Başka para birimindeki belge kaydın kuruyla eşlenir (sunucu da öyle hesaplar).
    let rate = payment.conversion_rate.filter(|r| *r > Decimal::ZERO);
    // "Kapat" kutusu: işaretlenen belgeye eşlenmemiş kısımdan kalan yazılır.
    let pick = Callback::new(move |(document, on): (Uuid, bool)| {
        note.set(None);
        if !on {
            settle.update(|s| {
                s.remove(&document);
            });
            return;
        }
        let list = open
            .get_untracked()
            .and_then(Result::ok)
            .unwrap_or_default();
        let Some(item) = list.iter().find(|i| i.document_id == document) else {
            return;
        };
        let entries = settle.get_untracked();
        let used: Decimal = list
            .iter()
            .filter_map(|i| {
                let settled = amount(entries.get(&i.document_id)?)?;
                if i.currency == currency {
                    Some(settled)
                } else {
                    rate.map(|r| round2(settled * r))
                }
            })
            .sum();
        match pick_amount(
            item,
            &list,
            &entries,
            currency,
            Some(unapplied - used),
            rate,
        ) {
            Ok(take) => settle.update(|s| {
                s.insert(document, amount_text(take));
            }),
            Err(Refused::ThirdCurrency(code)) => note.set(Some(third_currency_note(code.code()))),
            Err(Refused::NothingLeft) => note.set(Some(
                "Eşlenmemiş kısmın tamamı dağıtıldı. Başka belge için bir işareti kaldırın."
                    .to_owned(),
            )),
        }
    });
    let has_items = move || {
        open.get()
            .and_then(Result::ok)
            .is_some_and(|list| !list.is_empty())
    };
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        let entries = settle.get_untracked();
        let allocations: Vec<AllocationInput> = entries
            .iter()
            .filter_map(|(document, text)| {
                let value = amount(text)?;
                (!value.is_zero()).then(|| AllocationInput {
                    id: Some(Uuid::now_v7()),
                    document_id: *document,
                    settled_amount: value,
                })
            })
            .collect();
        if allocations.is_empty() {
            error.set(Some(
                "Eşlenecek tutarı belgenin \"kapatılan\" kutusuna yazın.".to_owned(),
            ));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_money::match_payment(id, &MatchPayment { allocations }).await {
                Ok(updated) => {
                    toasts.show("Eşlendi.");
                    on_changed.run(updated);
                }
                Err(e) => error.set(Some(e.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <section class="mt-4 rounded-xl bg-white p-3 shadow-sm sm:p-5">
            <h2 class="font-semibold">"Eşlenmemiş kısmı belgelere eşle"</h2>
            <p class="mt-1 text-sm text-slate-600">
                {format!(
                    "Eşlenmemiş {} carinin avansı olarak duruyor. Bir belgeye saymak için satırdaki kutuyu işaretleyin ya da tutarı yazın. Sonra \"Eşle\"ye basın.",
                    money(payment.unapplied, payment.currency),
                )}
            </p>
            {move || note.get().map(|text| view! { <p class="mt-2 text-sm text-amber-800">{text}</p> })}
            <div class="mt-2 overflow-x-auto">
                <table class="w-full text-left text-sm">
                    <tbody class="divide-y divide-slate-100">
                        {move || {
                            let list = match open.get() {
                                None => return message_row("Yükleniyor…".to_owned(), 6),
                                Some(Err(error)) => {
                                    return error_row(
                                        format!("Açık belgeler yüklenemedi: {}", error.message()),
                                        6,
                                    );
                                }
                                Some(Ok(list)) => list,
                            };
                            if list.is_empty() {
                                return message_row(
                                    "Carinin açık belgesi yok; tutar avans olarak kalır.".to_owned(),
                                    6,
                                );
                            }
                            list.into_iter()
                                .map(|item| view! { <OpenItemRow item settle on_pick=pick /> })
                                .collect_view()
                                .into_any()
                        }}
                    </tbody>
                </table>
            </div>
            <ErrorAlert message=error />
            <Show when=has_items>
                <div class="mt-3 flex justify-end">
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                        "Eşle"
                    </button>
                </div>
            </Show>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use dirhem_api_types::{DocumentKind, OpenItem, PaymentDirection};
    use dirhem_domain::Currency;
    use rust_decimal::{Decimal, dec};
    use time::Date;
    use uuid::Uuid;

    use super::{Refused, pick_amount, share};

    fn item(currency: Currency, open: Decimal) -> OpenItem {
        OpenItem {
            document_kind: DocumentKind::SalesInvoice,
            document_id: Uuid::now_v7(),
            direction: PaymentDirection::In,
            document_no: "KM-1".to_owned(),
            party_id: Uuid::nil(),
            party_name: String::new(),
            document_date: Date::MIN,
            due_date: Date::MIN,
            overdue_days: 0,
            currency,
            gross_amount: open,
            open_amount: open,
        }
    }

    #[test]
    fn a_picked_document_takes_what_is_left_or_all_of_it() {
        let eur = item(Currency::Eur, dec!(580));
        let list = vec![eur.clone()];
        let none = HashMap::new();
        // Tutar boş: açık tutarın tamamı.
        assert_eq!(
            pick_amount(&eur, &list, &none, Currency::Eur, None, None),
            Ok(dec!(580))
        );
        // Tutardan 468 kaldı.
        assert_eq!(
            pick_amount(&eur, &list, &none, Currency::Eur, Some(dec!(468)), None),
            Ok(dec!(468))
        );
        // Tutar bitti.
        assert_eq!(
            pick_amount(&eur, &list, &none, Currency::Eur, Some(dec!(0)), None),
            Err(Refused::NothingLeft)
        );
    }

    #[test]
    fn a_picked_document_in_a_third_currency_is_refused() {
        let usd = item(Currency::Usd, dec!(100));
        let eur = item(Currency::Eur, dec!(200));
        let list = vec![usd.clone(), eur.clone()];
        let entries = HashMap::from([(usd.document_id, "50,00".to_owned())]);
        // TL ödeme: USD belgeye tutar yazılı, EUR belge kapatılmaz.
        assert_eq!(
            pick_amount(
                &eur,
                &list,
                &entries,
                Currency::Try,
                Some(dec!(1000)),
                Some(dec!(51))
            ),
            Err(Refused::ThirdCurrency(Currency::Eur))
        );
        // Kur yoksa başka para birimindeki belgenin tamamı yazılır; form kur ister.
        assert_eq!(
            pick_amount(
                &usd,
                &list,
                &HashMap::new(),
                Currency::Try,
                Some(dec!(1000)),
                None
            ),
            Ok(dec!(100))
        );
    }

    #[test]
    fn a_document_in_the_payment_currency_takes_what_is_left() {
        // 700 EUR ödeme: önce 232'lik belge işaretlenir, sonra 580'lik belgeye 468 kalır.
        assert_eq!(share(dec!(232), dec!(700), None), (dec!(232), dec!(232)));
        assert_eq!(share(dec!(580), dec!(468), None), (dec!(468), dec!(468)));
        // Tutar bitti: belgeye bir şey yazılmaz.
        assert_eq!(
            share(dec!(310), dec!(0), None),
            (Decimal::ZERO, Decimal::ZERO)
        );
        assert_eq!(
            share(dec!(310), dec!(-5), None),
            (Decimal::ZERO, Decimal::ZERO)
        );
    }

    #[test]
    fn a_document_in_another_currency_never_takes_more_than_the_payment() {
        // 1.000 TL ödeme, kur 1 EUR = 51,30 TL: 19,49 EUR (999,84 TL); 19,50 EUR ödemeyi aşar.
        assert_eq!(
            share(dec!(250), dec!(1000), Some(dec!(51.30))),
            (dec!(19.49), dec!(999.84))
        );
        // Belgenin açık tutarı yetiyorsa tamamı kapanır.
        assert_eq!(
            share(dec!(10), dec!(1000), Some(dec!(51.30))),
            (dec!(10), dec!(513.00))
        );
    }
}
