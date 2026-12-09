//! Geçiş günü açılışı (`/acilis`, `settings.edit`): fatura numarasının devri, kasa ve banka
//! bakiyeleri, açık kalemler ve tahmini maliyetli açılış stoğu.
//!
//! Sayfanın başında dört adımın listesi durur: yapılan adımın yanında ✓ ve günü, yapılmayanın
//! yanında ne zaman gerektiği. Sayfanın tek bir geçiş günü vardır (açılış daha önce yazıldıysa
//! onun günü): bakiyeler ve açık kalemler o günle yazılır.
//!
//! Her adım kendi açılış kaydını yazar ve geri alınamaz (iptal ucu yoktur). Bu yüzden gönderme
//! onay ister: onay ne yazılacağını söyler (hesap hesap tutarlar, para birimi başına toplamlar,
//! stok satırı ve bedel), o türden bir açılış daha önce yazıldıysa üstüne ikinci kez
//! yazılacağını, seçilen hesaplarda geçiş günü ve öncesinde hareket varsa bunu da. Onaylanan,
//! onay penceresi açılırken okunan formdur. Başarılı yazımdan sonra kutu boşalır ve ne
//! yazıldığını kendi para birimlerinde gösterir (TL karşılığı yalnız gri ikinci bilgi).
//!
//! Formdaki bütün hatalar bir seferde gösterilir: her hesabın ve satırın sorunu kendi altında.
//! Açık kalem ve stok satırları bu tarayıcıda saklanır; yazılmamış bakiye varken sayfadan
//! çıkılırsa sorulur.
//!
//! Eski programdan aktarım yapıldıysa (`/eski-program`) sayfanın başında önerinin notları
//! durur; açık kalem ve stok kutularındaki "Eski programdan doldur" satırları öneriyle doldurur.
//! Kontrol edilecek satırın altında önerinin notu görünür.

use dirhem_api_types::{
    InvoiceSeriesInput, MoneyAccountKind, OpeningAmount, OpeningDirection, OpeningEntry,
    OpeningItemInput, OpeningItemsInput, OpeningKind, OpeningMoneyBalance, OpeningMoneyInput,
    OpeningProposal, OpeningStatus, OpeningStockInput, OpeningStockLine, OpeningStockPreview,
    ProductKind, ProposedItem, ProposedStock,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::{Date, Month};
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_month;
use crate::ui::{
    AccountantNote, Confirm, ErrorAlert, INPUT, LEAD, LoadError, PRIMARY_BUTTON, SECONDARY_BUTTON,
    TABLE_BOX, TD, TH, THEAD, Toasts, Unsaved,
};

pub(crate) fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8)
        .unwrap_or(Date::MIN)
}

pub(crate) fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn parse_iso(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

fn decimal(text: &str) -> Option<Decimal> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    format::parse_decimal(text).ok()
}

/// Kutuya yazılan tutarın sorunu: okunamıyor (nedeniyle) ya da ikiden çok ondalık.
fn amount_problem(text: &str) -> Result<Decimal, String> {
    let value = format::parse_decimal(text).map_err(|error| error.to_string())?;
    if value.normalize().scale() > 2 {
        return Err("En çok iki ondalık yazın. Örnek: 1.250,50".to_owned());
    }
    Ok(value)
}

/// TL tutarı (para birimi kodu, öteki tutarlar gibi).
fn lira(value: Decimal) -> String {
    format!("{} TRY", format::decimal(value, 2))
}

/// Para birimi bazında toplam: "5.000,00 EUR + 1.200,00 TRY".
fn sums_text(amounts: impl IntoIterator<Item = (Currency, Decimal)>) -> String {
    let mut sums: Vec<(Currency, Decimal)> = Vec::new();
    for (currency, amount) in amounts {
        match sums.iter_mut().find(|(c, _)| *c == currency) {
            Some(sum) => sum.1 += amount,
            None => sums.push((currency, amount)),
        }
    }
    sums.into_iter()
        .map(|(currency, amount)| format!("{} {currency}", format::decimal(amount, 2)))
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Açılışın kendi para birimlerindeki tutarları: "Garanti Bankası EUR: 60.000,00 EUR · Kasa:
/// 1.050,50 TRY" ya da "Alacak: 12.000,00 EUR + 1.200,00 TRY · Borç: 3.000,00 EUR".
fn amounts_text(amounts: &[OpeningAmount]) -> String {
    let mut groups: Vec<(&str, Vec<(Currency, Decimal)>)> = Vec::new();
    for amount in amounts {
        match groups.iter_mut().find(|(label, _)| *label == amount.label) {
            Some((_, list)) => list.push((amount.currency, amount.amount)),
            None => groups.push((&amount.label, vec![(amount.currency, amount.amount)])),
        }
    }
    groups
        .into_iter()
        .map(|(label, list)| format!("{label}: {}", sums_text(list)))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// TL karşılığı: gri ikinci bilgi (kullanıcı TL yazmadı; muhasebe geçiş günü kuruyla çevirir).
fn lira_note(entry: &OpeningEntry) -> String {
    format!("Geçiş günü kuruyla karşılığı {}", lira(entry.total_try))
}

/// Açılışın geçiş günü: yazılmış ilk bakiye ya da açık kalem açılışının günü.
fn transition_day(status: &OpeningStatus) -> Option<Date> {
    status
        .entries
        .iter()
        .find(|entry| matches!(entry.kind, OpeningKind::Money | OpeningKind::Items))
        .map(|entry| entry.date)
}

const CARD: &str = "mt-4 max-w-5xl space-y-3 rounded-xl bg-white p-5 shadow-sm";
/// Etiketli alanın etiketi.
const LABEL: &str = "text-sm font-medium text-slate-700";
/// Satır kartındaki küçük etiket; geniş ekranda satırlar tek sıradır, etiket başlık satırındadır.
const ROW_LABEL: &str = "block text-xs text-slate-600 xl:sr-only";
/// Her onayın sonundaki cümle.
const NO_UNDO: &str = "Açılış kaydı geri alınamaz ve iptal edilemez.";
/// Bölümlerin kimlikleri: adım listesindeki "Kutuya git" buraya kaydırır.
const SERIES_ID: &str = "fatura-no";
const MONEY_ID: &str = "bakiyeler";
const ITEMS_ID: &str = "acik-kalemler";
const STOCK_ID: &str = "stok";

/// Sayfanın açılış durumu; adımlar "bu adım yapıldı" bilgisini buradan okur.
pub(crate) type Status = LocalResource<Result<OpeningStatus, api::ApiError>>;

/// Eski programdan aktarımın açılış önerisi.
pub(crate) type Proposal = LocalResource<Result<Option<OpeningProposal>, api::ApiError>>;

pub(crate) fn proposal_of(proposal: Proposal) -> Option<OpeningProposal> {
    proposal.get().and_then(Result::ok).flatten()
}

/// Kutuya yazılan tutar: "1.234,56".
fn amount_text(value: Decimal) -> String {
    format::decimal(value, 2)
}

/// Kutuya yazılan birim fiyat ya da maliyet: gereksiz sıfır olmadan, en az iki ondalık.
fn price_text(value: Decimal) -> String {
    let value = value.normalize();
    format::decimal(value, value.scale().max(2))
}

/// Önerinin satır notu (sarı, satırın altında).
fn row_note(note: Option<String>, columns: u32) -> impl IntoView {
    note.map(|note| {
        view! {
            <tr>
                <td colspan=columns class="pb-2 pr-2 text-xs text-amber-900">{note}</td>
            </tr>
        }
    })
}

/// Satırın hatası: satırın altında kırmızı yazılır. Satırda bir alan değişince silinir.
fn row_error(error: RwSignal<Option<String>>, columns: u32) -> impl IntoView {
    move || {
        error.get().map(|message| {
            view! {
                <tr>
                    <td colspan=columns class="pb-2 pr-2 text-xs font-medium text-red-700">{message}</td>
                </tr>
            }
        })
    }
}

/// Hatanın yazılacağı satırlar: sunucunun alan adı ("lines[3]") ve satırın hatası.
type RowMarks = Vec<(String, RwSignal<Option<String>>)>;

/// Kutunun altındaki hata metni: satıra ait olmayan hatalar (`others`) ve hatalı satır sayısı.
/// Bütün hatalar bir seferde gösterilir; kullanıcı birini düzeltip ötekini aramaz.
fn errors_summary(marked: usize, mut others: Vec<String>) -> String {
    if marked > 0 {
        others.push(format!(
            "{marked} satırda düzeltme gerekiyor. Satırların altındaki kırmızı yazıları okuyun."
        ));
    }
    others.join(" ")
}

/// Sunucunun alan hatalarını satırlara yazar ve kutunun altındaki metni döndürür.
fn mark_rows(error: &api::ApiError, marks: &RowMarks) -> String {
    let fields = error.field_errors();
    if fields.is_empty() {
        return error.message();
    }
    let mut marked = 0;
    let mut others = Vec::new();
    for field in fields {
        let row = marks.iter().find(|(name, _)| {
            field
                .field
                .strip_prefix(name.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        });
        match row {
            Some((_, row)) => row.update(|error| {
                *error = Some(match error.take() {
                    Some(before) => format!("{before} {}", field.message),
                    None => {
                        marked += 1;
                        field.message.clone()
                    }
                });
            }),
            None => others.push(field.message.clone()),
        }
    }
    errors_summary(marked, others)
}

/// "Eski programdan doldur" düğmesi: öneri varsa görünür.
#[component]
fn FillButton(proposal: Proposal, on_fill: Callback<OpeningProposal>) -> impl IntoView {
    view! {
        {move || {
            proposal_of(proposal).map(|found| {
                let found = StoredValue::new(found);
                view! {
                    <button
                        type="button"
                        class=SECONDARY_BUTTON
                        on:click=move |_| on_fill.run(found.get_value())
                    >
                        "Eski programdan doldur"
                    </button>
                }
            })
        }}
    }
}

/// Yazılmış açılışlardan bu türden olanlar (takipli okur).
fn written_before(status: Status, kind: OpeningKind) -> Vec<OpeningEntry> {
    entries_of(status.get().and_then(Result::ok), kind)
}

pub(crate) fn entries_of(status: Option<OpeningStatus>, kind: OpeningKind) -> Vec<OpeningEntry> {
    status
        .map(|status| {
            status
                .entries
                .into_iter()
                .filter(|entry| entry.kind == kind)
                .collect()
        })
        .unwrap_or_default()
}

/// Onay metnine eklenen uyarı: bu türden açılış daha önce yazıldıysa.
fn repeat_warning(status: Status, kind: OpeningKind) -> String {
    let entries = entries_of(status.get_untracked().and_then(Result::ok), kind);
    match entries.last() {
        Some(last) => format!(
            "\nDİKKAT: bu adım {} tarihinde zaten yapıldı. Onaylarsanız öncekinin üstüne ikinci \
             bir açılış yazılır; aynı tutarları yeniden giriyorsanız iki kez sayılır.",
            format::date(last.created_on)
        ),
        None => String::new(),
    }
}

/// Kutunun formu açık mı: bu türden açılış yazılmadıysa ya da kullanıcı "Bir açılış daha
/// gir"e bastıysa.
fn form_open(status: Status, kind: OpeningKind, again: RwSignal<bool>) -> Signal<bool> {
    Signal::derive(move || again.get() || written_before(status, kind).is_empty())
}

/// Kutunun başı, bu türden açılış yazıldıysa: hangi gün, kim, ne yazıldığı. Yazılan adımın
/// formu kapanır (`form_open`): kutuda yalnız bu yeşil bilgi ve "Bir açılış daha gir" kalır,
/// böylece aynı açılış yanlışlıkla ikinci kez yazılmaz. Düğme formu açar; bilgi o zaman sarı
/// uyarıya döner: yeni gönderim öncekinin üstüne ikinci bir açılış yazar.
#[component]
fn WrittenGate(status: Status, kind: OpeningKind, again: RwSignal<bool>) -> impl IntoView {
    move || {
        let entries = written_before(status, kind);
        let last = entries.last()?.clone();
        let open = again.get();
        let headline = if entries.len() == 1 {
            format!(
                "Bu adım {} tarihinde yapıldı ({}).",
                format::date(last.created_on),
                last.created_by
            )
        } else {
            format!(
                "Bu adım {} kez yapıldı; sonuncusu {} tarihinde ({}).",
                entries.len(),
                format::date(last.created_on),
                last.created_by
            )
        };
        let tone = if open {
            "rounded-lg border border-amber-300 bg-amber-50 px-3 py-2 text-sm text-amber-950"
        } else {
            "rounded-lg border border-emerald-200 bg-emerald-50 px-3 py-2 text-sm text-emerald-950"
        };
        let note_tone = if open {
            "block text-xs text-amber-800"
        } else {
            "block text-xs text-slate-600"
        };
        Some(view! {
            <div role="status" class=tone>
                <p class="font-medium">{if open { headline } else { format!("✓ {headline}") }}</p>
                <ul class="mt-1 list-disc space-y-0.5 pl-5">
                    {entries
                        .into_iter()
                        .map(|entry| {
                            let amounts = amounts_text(&entry.amounts);
                            let note = lira_note(&entry);
                            view! {
                                <li>
                                    {entry.description}
                                    {(!amounts.is_empty()).then(|| format!(" · {amounts}"))}
                                    <span class=note_tone>{note}</span>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
                {if open {
                    view! {
                        <p class="mt-1">
                            "Yeniden gönderirseniz öncekinin üstüne ikinci bir açılış yazılır; \
                             açılış kaydı geri alınamaz."
                        </p>
                        <button
                            type="button"
                            class="mt-1 text-sm font-medium text-sky-800 hover:underline"
                            on:click=move |_| again.set(false)
                        >
                            "Formu kapat"
                        </button>
                    }
                        .into_any()
                } else {
                    view! {
                        <div class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1">
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| again.set(true)
                            >
                                "Bir açılış daha gir"
                            </button>
                            <span class="text-xs text-slate-600">
                                "Yalnız eksik kalan kayıtlar için kullanın."
                            </span>
                        </div>
                    }
                        .into_any()
                }}
            </div>
        })
    }
}

/// Kutunun formu öneriyle kendiliğinden dolsun mu. `draft`: saklanan form varsa onun geldiği
/// yedek (bilinmiyorsa `None`).
///
/// Bu türden açılış yazıldıysa dolmaz: form ancak eksik kalan kayıtlar içindir. Saklanan form
/// yoksa dolar. Form başka bir yedekten geldiyse yeni yedeğin önerisi gelir. Form bu yedekten
/// geldiyse dokunulmaz: kullanıcının düzeltmeleri kalır. Formun nereden geldiği bilinmiyorsa
/// (elle yazıldı ya da yedeği saklamayan eski sürümde dolduruldu) da dokunulmaz: yazılanlar
/// kaybolmasın; kutu "Eski programdan doldur"u önerir (`FilledFrom`).
fn refills(written: bool, draft: Option<Option<&str>>, backup: &str) -> bool {
    !written
        && match draft {
            None => true,
            Some(Some(source)) => source != backup,
            Some(None) => false,
        }
}

/// Kutu açılınca bir kez, öneri ve açılış durumu gelince: form yeni yedeğin önerisiyle dolar
/// (`refills`) ya da saklanan form kalır. `fill` satırları kurar; öneride bu türden satır
/// yoksa `false` döner. Saklanan form vardıysa ne olduğu söylenir.
fn refill_once(
    status: Status,
    proposal: Proposal,
    kind: OpeningKind,
    source: RwSignal<Option<String>>,
    had_draft: bool,
    title: &'static str,
    fill: impl Fn(OpeningProposal) -> bool + 'static,
) {
    let toasts = expect_context::<Toasts>();
    let settled = StoredValue::new(false);
    Effect::new(move |_| {
        if settled.get_value() {
            return;
        }
        let (Some(Ok(found)), Some(Ok(state))) = (proposal.get(), status.get()) else {
            return;
        };
        settled.set_value(true);
        let written = !entries_of(Some(state), kind).is_empty();
        let filled = found.and_then(|found| {
            let stamp = found.taken_at.clone();
            let draft = had_draft.then(|| source.get_untracked());
            (refills(written, draft.as_ref().map(Option::as_deref), &stamp) && fill(found))
                .then_some(stamp)
        });
        match (filled, had_draft) {
            (Some(stamp), true) => {
                source.set(Some(stamp.clone()));
                toasts.show(format!(
                    "{title}: form {stamp} tarihli yeni yedekten yeniden dolduruldu."
                ));
            }
            (Some(stamp), false) => source.set(Some(stamp)),
            (None, true) => toasts.show(format!("{title}: yarım kalan form geri yüklendi.")),
            (None, false) => {}
        }
    });
}

/// Formun satırlarının nereden geldiği, bu türden açılış yazılmadıysa ve formda satır varsa:
/// bir yedekten geldiyse hangisinden; bilinmiyorsa ve bir aktarım varsa, o yedeğin önerisi için
/// "Eski programdan doldur".
#[component]
fn FilledFrom(
    status: Status,
    kind: OpeningKind,
    proposal: Proposal,
    source: RwSignal<Option<String>>,
    #[prop(into)] filled: Signal<bool>,
) -> impl IntoView {
    move || {
        if !filled.get() || !written_before(status, kind).is_empty() {
            return None;
        }
        match source.get() {
            Some(stamp) => Some(
                view! {
                    <p class="rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-950">
                        {format!(
                            "Satırlar eski programın {stamp} tarihli yedeğinden geldi. Her \
                             satırı kontrol edin, gerekirse düzeltin."
                        )}
                    </p>
                }
                .into_any(),
            ),
            None => proposal_of(proposal).map(|found| {
                view! {
                    <p class="rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-950">
                        {format!(
                            "Bu form bir yedekle eşleşmiyor: elle yazıldı ya da önceki sürümde \
                             dolduruldu. Son aktarılan yedek {}. O yedeğin satırları için \
                             \"Eski programdan doldur\"a basın; formdaki değişiklikler silinir.",
                            found.taken_at
                        )}
                    </p>
                }
                .into_any()
            }),
        }
    }
}

/// Az önce yazılanın özeti ve (varsa) gri ikinci bilgisi.
type Done = (String, Option<String>);

/// Adımın sonucu: az önce ne yazıldığı.
#[component]
fn Written(done: RwSignal<Option<Done>>) -> impl IntoView {
    move || {
        done.get().map(|(text, note)| {
            view! {
                <p role="status" class="rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-900">
                    <span class="font-medium">"Yazıldı: "</span>
                    {text}
                    {note.map(|note| view! { <span class="block text-xs text-slate-500">{note}</span> })}
                </p>
            }
        })
    }
}

/// Bölümü ekranın üstüne kaydırır.
fn scroll_to(id: &str) {
    if let Some(element) = document().get_element_by_id(id) {
        element.scroll_into_view();
    }
}

/// Sayfanın tek geçiş günü ve kullanıcının onu değiştirip değiştirmediği. Bakiyeler ve açık
/// kalemler bu günle yazılır. Açılış daha önce yazıldıysa onun günü gelir (aynı geçişin
/// parçası); yoksa eski programın yedeğinin günü (öneri o günün durumudur); yoksa bugün.
/// Kullanıcı değiştirdiyse dokunulmaz.
pub(crate) fn transition_day_signal(
    status: Status,
    proposal: Proposal,
) -> (RwSignal<String>, RwSignal<bool>) {
    let as_of = RwSignal::new(iso(today()));
    let as_of_chosen = RwSignal::new(false);
    Effect::new(move |_| {
        let written = status
            .get()
            .and_then(Result::ok)
            .and_then(|status| transition_day(&status));
        let backup = proposal_of(proposal).map(|found| found.as_of);
        if let Some(day) = written.or(backup)
            && !as_of_chosen.get_untracked()
        {
            as_of.set(iso(day));
        }
    });
    (as_of, as_of_chosen)
}

/// Geçiş günü kutusu ve ne işe yaradığı.
#[component]
pub(crate) fn TransitionDay(
    as_of: RwSignal<String>,
    as_of_chosen: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-end gap-x-4 gap-y-1">
            <label class="block w-48 space-y-1">
                <span class=LABEL>"Geçiş günü"</span>
                <input
                    type="date"
                    bind:value=as_of
                    on:input=move |_| as_of_chosen.set(true)
                    class=INPUT
                />
            </label>
            <p class="min-w-0 flex-1 basis-64 text-xs text-slate-600">
                "Kasa ve banka bakiyeleri ile açık kalemler bu günle yazılır. Bu günün akşamındaki \
                 bakiyeyi yazın; bu günden sonraki tahsilat ve ödemeleri Dirhem'e girin."
            </p>
        </div>
    }
}

#[component]
pub fn OpeningPage() -> impl IntoView {
    let status: Status = LocalResource::new(api_month::opening_status);
    let proposal: Proposal = LocalResource::new(api_month::opening_proposal);
    let refresh = Callback::new(move |()| status.refetch());
    let (as_of, as_of_chosen) = transition_day_signal(status, proposal);
    // Yazılmamış bakiye varken sayfadan çıkılırsa sorulur. (Açık kalem ve stok satırları bu
    // tarayıcıda saklanır; sayfadan çıkınca kaybolmaz.)
    let unsaved = expect_context::<Unsaved>();
    let money_typed = RwSignal::new(false);
    Effect::new(move |_| unsaved.dirty.set(money_typed.get()));
    on_cleanup(move || unsaved.dirty.set(false));
    view! {
        <h1 class="text-xl font-semibold">"Açılış (geçiş günü)"</h1>
        <p class=LEAD>
            "Önceki programdan geçişte bir kez yapılır: fatura numarası devralınır, kasa ve banka \
             bakiyeleri, ödenmemiş faturalar ve sayılan stok girilir. Her adım ayrı bir açılış kaydı \
             yazar ve geri alınamaz; göndermeden önce çıkan onay ne yazılacağını söyler. Eski \
             programdan aktarım yaptıysanız, açık kalem ve stok kutuları yedekten kendiliğinden \
             dolar: kontrol edip düzeltin."
        </p>
        <AccountantNote text="Her adım kendi açılış fişini yazar; karşı hesap 500 Sermaye'dir (müşavir değiştirebilir)." />
        <Checklist status as_of as_of_chosen />
        {move || proposal_of(proposal).map(|found| view! { <ProposalNotes proposal=found /> })}
        <SeriesBox status refresh />
        <MoneyBox status refresh as_of typed=money_typed />
        <ItemsBox status refresh proposal as_of />
        <StockBox status refresh proposal />
    }
}

/// Sayfanın başı: dört adımın listesi (yapıldıysa ✓ ve günü, yapılmadıysa ne zaman gerektiği),
/// sayfanın tek geçiş günü ve yazılan açılışlar.
#[component]
fn Checklist(
    status: Status,
    as_of: RwSignal<String>,
    as_of_chosen: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <section class=CARD aria-label="Açılış adımları">
            <h2 class="font-semibold">"Açılış adımları"</h2>
            {move || match status.get() {
                None => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(status)) => view! { <Steps status /> }.into_any(),
            }}
            <div class="border-t border-slate-100 pt-3">
                <TransitionDay as_of as_of_chosen />
            </div>
        </section>
    }
}

/// Adım listesi ve yazılan açılışlar.
#[component]
fn Steps(status: OpeningStatus) -> impl IntoView {
    let entries_of = |kind: OpeningKind| -> Vec<&OpeningEntry> {
        status.entries.iter().filter(|e| e.kind == kind).collect()
    };
    let done_text = |entries: &[&OpeningEntry]| -> Option<String> {
        let last = entries.last()?;
        Some(if entries.len() == 1 {
            format!(
                "{} tarihinde yapıldı ({}).",
                format::date(last.created_on),
                last.created_by
            )
        } else {
            format!(
                "{} kez yapıldı; sonuncusu {} tarihinde ({}).",
                entries.len(),
                format::date(last.created_on),
                last.created_by
            )
        })
    };
    let series = status
        .series_set_on
        .map(|day| format!("{} tarihinde yapıldı.", format::date(day)));
    let steps: [(&'static str, Option<String>, &'static str, &'static str); 4] = [
        (
            "Fatura numarasının devri",
            series,
            "Gerekirse: önceki programda bu yıl fatura kestiyseniz yapın.",
            SERIES_ID,
        ),
        (
            "Kasa ve banka bakiyeleri",
            done_text(&entries_of(OpeningKind::Money)),
            "Yapılmadı.",
            MONEY_ID,
        ),
        (
            "Açık kalemler",
            done_text(&entries_of(OpeningKind::Items)),
            "Yapılmadı: ödenmemiş faturaları ve borçları girin.",
            ITEMS_ID,
        ),
        (
            "Açılış stoğu",
            done_text(&entries_of(OpeningKind::Stock)),
            "Yapılmadı: sayılan stoğu girin.",
            STOCK_ID,
        ),
    ];
    let entries = status.entries.clone();
    view! {
        <ol class="divide-y divide-slate-100 text-sm">
            {steps
                .into_iter()
                .enumerate()
                .map(|(index, (title, done, todo, id))| {
                    let is_done = done.is_some();
                    let mark = if is_done { "✓".to_owned() } else { (index + 1).to_string() };
                    view! {
                        <li class="flex flex-wrap items-start gap-x-3 gap-y-1 py-2">
                            <span
                                aria-hidden="true"
                                class="mt-0.5 inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-semibold"
                                class=("bg-emerald-100", is_done)
                                class=("text-emerald-800", is_done)
                                class=("bg-amber-100", !is_done)
                                class=("text-amber-900", !is_done)
                            >
                                {mark}
                            </span>
                            <div class="min-w-0 flex-1 basis-48">
                                <p class="font-medium">{title}</p>
                                <p class="text-xs text-slate-600">{done.unwrap_or_else(|| todo.to_owned())}</p>
                            </div>
                            <button
                                type="button"
                                class="ml-9 text-sm font-medium text-sky-800 hover:underline sm:ml-0"
                                on:click=move |_| scroll_to(id)
                            >
                                "Kutuya git"
                            </button>
                        </li>
                    }
                })
                .collect_view()}
        </ol>
        {(!entries.is_empty()).then(|| view! {
            <h3 class="pt-1 text-sm font-semibold">"Yazılan açılışlar"</h3>
            <ul class="divide-y divide-slate-100 text-sm">
                {entries
                    .into_iter()
                    .map(|entry| {
                        let amounts = amounts_text(&entry.amounts);
                        view! {
                            <li class="min-w-0 break-words py-1.5">
                                {format!("{} · {}", format::date(entry.date), entry.description)}
                                {(!amounts.is_empty()).then(|| view! { <span class="block">{amounts}</span> })}
                                <span class="block text-xs text-slate-500">
                                    {format!(
                                        "{} tarihinde yazıldı · {} · {}",
                                        format::date(entry.created_on),
                                        entry.created_by,
                                        lira_note(&entry)
                                    )}
                                </span>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        })}
    }
}

/// Eski programdan gelen önerinin özeti ve notları.
#[component]
fn ProposalNotes(proposal: OpeningProposal) -> impl IntoView {
    let OpeningProposal {
        taken_at,
        items,
        stock,
        notes,
        ..
    } = proposal;
    let flagged = items.iter().filter(|item| item.note.is_some()).count()
        + stock.iter().filter(|line| line.note.is_some()).count();
    view! {
        <section class=CARD aria-label="Eski programdan öneri">
            <h2 class="font-semibold">"Eski programdan öneri"</h2>
            <p class="text-sm text-slate-600">
                {format!(
                    "{taken_at} tarihli yedekten: {} açık kalem, {} stok satırı. Açık kalem ve stok \
                     kutuları bu öneriyle kendiliğinden dolar; \"Eski programdan doldur\" kutuyu \
                     yeniden doldurur. Hiçbiri bir şey yazmaz. Satırları sayıma, ekstreye ve \
                     tedarikçinin ekstresine göre düzeltin, sonra gönderin.",
                    items.len(),
                    stock.len()
                )}
            </p>
            {(flagged > 0).then(|| view! {
                <p class="text-sm text-amber-900">
                    {format!("{flagged} satırın altında sarı not var: göndermeden önce bu satırları kontrol edin.")}
                </p>
            })}
            <ul class="space-y-2 text-sm">
                {notes
                    .into_iter()
                    .map(|note| view! {
                        <li class="break-words rounded-lg bg-amber-50 px-3 py-2 text-amber-900">{note}</li>
                    })
                    .collect_view()}
            </ul>
        </section>
    }
}

/// İşlem kutusunun ortak durumu: istek kimliği, meşgul, hata ve yazılanın özeti.
#[derive(Clone, Copy)]
struct Step {
    id: RwSignal<Uuid>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    /// Az önce yazılan açılışın özeti (kutuda "Yazıldı: …").
    done: RwSignal<Option<Done>>,
}

impl Step {
    fn new() -> Self {
        Self {
            id: RwSignal::new(Uuid::now_v7()),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            done: RwSignal::new(None),
        }
    }

    /// İsteği gönderir. Başarıda `written` formu temizler ve yazılanın özetini döndürür; adım
    /// yeni kimlik alır (bir sonraki gönderim ayrı bir açılıştır ve yeniden onay ister).
    /// Hatada satıra ait hatalar `marks` ile satırlara yazılır.
    fn run<F>(
        self,
        toasts: Toasts,
        toast: &'static str,
        refresh: Callback<()>,
        call: F,
        marks: RowMarks,
        written: impl FnOnce(&OpeningStatus) -> Done + 'static,
    ) where
        F: std::future::Future<Output = Result<OpeningStatus, api::ApiError>> + 'static,
    {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        spawn_local(async move {
            match call.await {
                Ok(status) => {
                    self.done.set(Some(written(&status)));
                    self.id.set(Uuid::now_v7());
                    toasts.show(toast);
                    refresh.run(());
                }
                Err(error) => self.error.set(Some(mark_rows(&error, &marks))),
            }
            self.busy.set(false);
        });
    }
}

/// Yazılan açılışın özeti: sunucunun döndürdüğü durumdaki kayıt, tutarlar kendi para
/// birimlerinde; TL karşılığı gri ikinci bilgi.
fn written_text(status: &OpeningStatus, id: Uuid) -> Done {
    match status.entries.iter().find(|entry| entry.id == id) {
        Some(entry) => {
            let amounts = amounts_text(&entry.amounts);
            let text = if amounts.is_empty() {
                entry.description.clone()
            } else {
                format!("{} · {amounts}", entry.description)
            };
            (text, Some(lira_note(entry)))
        }
        None => ("açılış kaydı.".to_owned(), None),
    }
}

/// Adımın gönder düğmesi: basınca `on_ask` formu okur ve onay sorusunu hazırlar (`pending`);
/// soru "Vazgeç" ve işin adını taşıyan onay düğmesiyle bir pencerede çıkar.
#[component]
fn SubmitWithConfirm(
    /// Düğmenin metni ("Bakiyeleri aç…").
    label: &'static str,
    /// Onay düğmesinin metni ("Bakiyeleri aç").
    confirm: &'static str,
    /// Onay sorusu; varken pencere açıktır.
    #[prop(into)]
    question: Signal<Option<String>>,
    busy: RwSignal<bool>,
    #[prop(optional, into)] disabled: Signal<bool>,
    on_ask: Callback<()>,
    /// İşi başlatır; bekleyen soruyu hemen okumalı: ardından `on_close` onu siler.
    on_confirm: Callback<()>,
    /// Bekleyen soruyu siler: vazgeçilince de onaydan sonra da çağrılır.
    on_close: Callback<()>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class=PRIMARY_BUTTON
            disabled=move || busy.get() || disabled.get()
            on:click=move |_| on_ask.run(())
        >
            {label}
        </button>
        <Show when=move || question.with(Option::is_some)>
            <Confirm
                question=Signal::derive(move || question.get().unwrap_or_default())
                confirm
                busy=Signal::derive(move || busy.get())
                on_confirm=Callback::new(move |()| {
                    on_confirm.run(());
                    on_close.run(());
                })
                on_cancel=on_close
            />
        </Show>
    }
}

/// "Dirhem'in son fatura numarası: 237 (sıradaki KM-2026-00238)." Önek firma ayarlarındadır.
fn series_text(status: &OpeningStatus) -> String {
    let year = today().year();
    let next = format!(
        "{}-{year}-{:05}",
        status.invoice_prefix,
        status.last_invoice_number + 1
    );
    let mut text = if status.last_invoice_number > 0 {
        format!(
            "Dirhem'in bu yılki son fatura numarası: {} (sıradaki {next}).",
            status.last_invoice_number
        )
    } else {
        format!("Dirhem bu yıl henüz fatura kesmedi (sıradaki {next}).")
    };
    text.push_str(
        " Önceki programda bu yıl daha büyük numaralı fatura kestiyseniz o numarayı yazın; \
         kesmediyseniz bu adım gerekmez. Numara küçültülemez.",
    );
    if let Some(form_no) = status.legacy_max_form_no {
        text.push_str(&format!(
            " Eski arşivdeki en büyük matbu numara {form_no}; sıradaki matbu numara bundan sonra \
             önerilir."
        ));
    }
    text
}

#[component]
fn SeriesBox(status: Status, refresh: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let step = Step::new();
    let year = RwSignal::new(today().year().to_string());
    let last = RwSignal::new(String::new());
    // Onay bekleyen devir ve sorusu.
    let pending = RwSignal::new(None::<(InvoiceSeriesInput, String)>);

    let ask = Callback::new(move |()| {
        step.error.set(None);
        let (Ok(year), Ok(last_number)) = (
            year.get_untracked().trim().parse::<i32>(),
            last.get_untracked().trim().parse::<i32>(),
        ) else {
            step.error.set(Some("Yılı ve numarayı yazın.".to_owned()));
            return;
        };
        let current = status.get_untracked().and_then(Result::ok);
        let prefix = current
            .as_ref()
            .map_or_else(|| "KM".to_owned(), |status| status.invoice_prefix.clone());
        // Bu yılın numarası biliniyor: küçültme isteği sunucuda sessizce yok sayılır.
        if year == today().year()
            && let Some(current) = &current
            && last_number <= current.last_invoice_number
        {
            step.error.set(Some(format!(
                "Numara küçültülemez: Dirhem'in bu yılki son numarası şu an {}. Daha büyük bir \
                 numara yazın.",
                current.last_invoice_number
            )));
            return;
        }
        let again = current
            .and_then(|status| status.series_set_on)
            .map(|date| {
                format!(
                    " Numara {} tarihinde zaten devralındı; yeniden devralmak numarayı yalnızca \
                     büyütür.",
                    format::date(date)
                )
            })
            .unwrap_or_default();
        let question = format!(
            "{year} yılının son fatura numarası {last_number} olarak devralınacak: sıradaki fatura \
             {prefix}-{year}-{:05} numarasını alır. Geri alınamaz: numara sonradan küçültülemez.{again}",
            last_number + 1
        );
        pending.set(Some((InvoiceSeriesInput { year, last_number }, question)));
    });
    let send = Callback::new(move |()| {
        let Some((input, _)) = pending.get_untracked() else {
            return;
        };
        step.run(
            toasts,
            "Fatura numarası devralındı.",
            refresh,
            async move { api_month::set_series(&input).await },
            Vec::new(),
            move |status| {
                pending.set(None);
                last.set(String::new());
                // Bu yılın numarasını sunucu söyler; başka yılınki durumda yoktur (o yılda daha
                // büyük bir numara kayıtlıysa sunucu onu korur).
                let text = if input.year == today().year() {
                    format!(
                        "{} yılının son fatura numarası {}; sıradaki fatura {}-{}-{:05}.",
                        input.year,
                        status.last_invoice_number,
                        status.invoice_prefix,
                        input.year,
                        status.last_invoice_number + 1
                    )
                } else {
                    format!(
                        "{} yılı için son fatura numarası {} olarak devralındı (o yılda daha \
                         büyük bir numara kayıtlıysa o geçerli kalır).",
                        input.year, input.last_number
                    )
                };
                (text, None)
            },
        );
    });

    view! {
        <section id=SERIES_ID class=CARD aria-label="Fatura numarasının devri">
            <h2 class="font-semibold">"Fatura numarasının devri"</h2>
            <p class="text-sm text-slate-600">
                {move || status.get().and_then(Result::ok).map(|s| series_text(&s)).unwrap_or_default()}
            </p>
            {move || {
                let date = status.get().and_then(Result::ok)?.series_set_on?;
                Some(view! {
                    <p class="rounded-lg border border-amber-300 bg-amber-50 px-3 py-2 text-sm text-amber-950">
                        <span class="font-medium">
                            {format!("Bu adım {} tarihinde yapıldı.", format::date(date))}
                        </span>
                        " Yeniden devralmak numarayı yalnızca büyütür; küçültülemez."
                    </p>
                })
            }}
            <div class="flex flex-wrap items-end gap-3">
                <div
                    class="flex flex-wrap items-end gap-3"
                    on:input=move |_| pending.set(None)
                >
                    <label class="block w-28 space-y-1">
                        <span class=LABEL>"Yıl"</span>
                        <input type="text" inputmode="numeric" bind:value=year class=INPUT />
                    </label>
                    <label class="block w-48 space-y-1">
                        <span class=LABEL>"Eski programın son numarası"</span>
                        <input type="text" inputmode="numeric" bind:value=last class=INPUT />
                    </label>
                </div>
                <SubmitWithConfirm
                    label="Devral…"
                    confirm="Devral"
                    question=Signal::derive(move || pending.get().map(|(_, question)| question))
                    busy=step.busy
                    on_ask=ask
                    on_confirm=send
                    on_close=Callback::new(move |()| pending.set(None))
                />
            </div>
            <ErrorAlert message=step.error />
            <Written done=step.done />
        </section>
    }
}

/// Onay metnine eklenen uyarı: seçilen hesaplarda geçiş günü ve öncesinde Dirhem'e girilmiş
/// hareket varsa. Açılış bakiyesi o hareketlerden önceki bakiye olmalı; yoksa hareketler iki kez
/// sayılır.
fn movement_warning(
    counts: &[dirhem_api_types::OpeningMovementCount],
    accounts: &[(Uuid, String)],
) -> String {
    accounts
        .iter()
        .filter_map(|(id, name)| {
            let count = counts.iter().find(|c| c.money_account_id == *id)?.count;
            (count > 0).then(|| {
                format!(
                    "\nDİKKAT: {name} hesabında bu gün ve öncesinde Dirhem'e girilmiş {count} \
                     hareket var. Yazdığınız bakiye bu hareketlerden önceki bakiye olmalı; yoksa \
                     hareketler iki kez sayılır."
                )
            })
        })
        .collect()
}

#[component]
pub(crate) fn MoneyBox(
    status: Status,
    refresh: Callback<()>,
    /// Sayfanın geçiş günü.
    as_of: RwSignal<String>,
    /// Yazılmamış tutar var mı (sayfadan çıkarken sorulur).
    typed: RwSignal<bool>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let step = Step::new();
    let again = RwSignal::new(false);
    let open = form_open(status, OpeningKind::Money, again);
    let accounts = LocalResource::new(|| api::money_accounts(false));
    // Hesap kimliği → girilen tutar.
    let amounts = RwSignal::new(Vec::<(Uuid, String)>::new());
    // Hesap kimliği → tutarın sorunu (hesabın altında kırmızı).
    let problems = RwSignal::new(Vec::<(Uuid, String)>::new());
    let amount_of = move |id: Uuid| {
        amounts.with(|list| {
            list.iter()
                .find(|(a, _)| *a == id)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        })
    };
    let problem_of = move |id: Uuid| {
        problems.with(|list| {
            list.iter()
                .find(|(a, _)| *a == id)
                .map(|(_, message)| message.clone())
        })
    };
    let set_amount = move |id: Uuid, value: String| {
        problems.update(|list| list.retain(|(a, _)| *a != id));
        amounts.update(|list| match list.iter_mut().find(|(a, _)| *a == id) {
            Some(entry) => entry.1 = value,
            None => list.push((id, value)),
        })
    };
    Effect::new(move |_| {
        typed.set(amounts.with(|list| list.iter().any(|(_, text)| !text.trim().is_empty())));
    });
    let pending = RwSignal::new(None::<(OpeningMoneyInput, String)>);
    // Hesapların hareketleri soruluyor (onay ondan sonra çıkar).
    let checking = RwSignal::new(false);

    let ask = Callback::new(move |()| {
        step.error.set(None);
        problems.set(Vec::new());
        // Bütün hatalar bir seferde: her hesabın sorunu kendi altında.
        let mut others = Vec::new();
        let date = parse_iso(&as_of.get_untracked());
        if date.is_none() {
            others.push("Sayfanın başındaki geçiş gününü seçin.".to_owned());
        }
        let known = accounts
            .get_untracked()
            .and_then(Result::ok)
            .unwrap_or_default();
        let mut found = Vec::new();
        let mut balances = Vec::new();
        let mut lines = Vec::new();
        let mut chosen = Vec::new();
        for account in &known {
            let text = amount_of(account.id);
            if text.trim().is_empty() {
                continue;
            }
            match amount_problem(&text) {
                Err(message) => found.push((account.id, message)),
                Ok(amount)
                    if amount.is_sign_negative()
                        && !amount.is_zero()
                        && account.fields.kind == MoneyAccountKind::Cash =>
                {
                    found.push((account.id, "Kasa bakiyesi eksi olamaz.".to_owned()));
                }
                Ok(amount) if amount.is_zero() => {}
                Ok(amount) => {
                    balances.push(OpeningMoneyBalance {
                        money_account_id: account.id,
                        amount,
                    });
                    lines.push((account.fields.name.clone(), account.fields.currency, amount));
                    chosen.push((account.id, account.fields.name.clone()));
                }
            }
        }
        let Some(date) = date.filter(|_| found.is_empty()) else {
            if !found.is_empty() {
                others.push(format!(
                    "{} hesapta düzeltme gerekiyor. Hesapların altındaki kırmızı yazıları okuyun.",
                    found.len()
                ));
            }
            step.error.set(Some(others.join(" ")));
            problems.set(found);
            return;
        };
        if balances.is_empty() {
            step.error.set(Some(
                "Bakiye girilmedi: en az bir hesabın tutarını yazın.".to_owned(),
            ));
            return;
        }
        let list = lines
            .iter()
            .map(|(name, currency, amount)| {
                format!("• {name}: {} {currency}", format::decimal(*amount, 2))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let total = sums_text(
            lines
                .iter()
                .map(|(_, currency, amount)| (*currency, *amount)),
        );
        let input = OpeningMoneyInput {
            id: step.id.get_untracked(),
            as_of: date,
            balances,
        };
        let count = lines.len();
        // Hesaplarda geçiş günü ve öncesinde hareket var mı: onay bunu da söyler.
        checking.set(true);
        spawn_local(async move {
            // Uyarı yardımcıdır: sorulamazsa onay uyarısız çıkar.
            let warning = api_month::money_movements(&iso(date))
                .await
                .map(|counts| movement_warning(&counts, &chosen))
                .unwrap_or_default();
            checking.set(false);
            let question = format!(
                "{} tarihiyle {count} hesabın açılış bakiyesi yazılacak:\n{list}\nToplam: {total}.{warning}{}\n{NO_UNDO}",
                format::date(date),
                repeat_warning(status, OpeningKind::Money)
            );
            pending.set(Some((input, question)));
        });
    });
    let send = Callback::new(move |()| {
        let Some((input, _)) = pending.get_untracked() else {
            return;
        };
        let id = input.id;
        step.run(
            toasts,
            "Kasa ve banka bakiyeleri açıldı.",
            refresh,
            async move { api_month::open_money(&input).await },
            Vec::new(),
            move |status| {
                // Kutu boşalır ve form kapanır: aynı tutarlar ikinci kez gönderilmesin.
                pending.set(None);
                amounts.set(Vec::new());
                again.set(false);
                written_text(status, id)
            },
        );
    });
    // Hesabın yazılmış açılış bakiyeleri: "Açılış bakiyesi 60.000,00 EUR (27.11.2026)".
    let opened_text = move |id: Uuid| -> Option<String> {
        let entries = written_before(status, OpeningKind::Money);
        let parts: Vec<String> = entries
            .iter()
            .flat_map(|entry| {
                entry
                    .amounts
                    .iter()
                    .filter(|a| a.money_account_id == Some(id))
                    .map(|a| {
                        format!(
                            "{} {} ({})",
                            format::decimal(a.amount, 2),
                            a.currency,
                            format::date(entry.date)
                        )
                    })
            })
            .collect();
        (!parts.is_empty()).then(|| format!("Açılış bakiyesi: {}", parts.join(" · ")))
    };

    view! {
        <section id=MONEY_ID class=CARD aria-label="Kasa ve banka bakiyeleri">
            <h2 class="font-semibold">"Kasa ve banka bakiyeleri"</h2>
            <p class="text-sm text-slate-600">
                "Her hesabın geçiş günü akşamındaki bakiyesini kendi para biriminde yazın; boş \
                 bırakılan hesap açılmaz. Ondalık için virgül kullanın: 1.250,50. Geçiş günü \
                 sayfanın başındadır."
            </p>
            <WrittenGate status kind=OpeningKind::Money again />
            <Show when=move || open.get()>
            <div class="space-y-3" on:input=move |_| pending.set(None)>
                {move || {
                    let list = match accounts.get() {
                        None => return view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                        Some(Err(error)) => {
                            return view! {
                                <LoadError message=format!("Hesaplar yüklenemedi: {}", error.message()) />
                            }
                                .into_any();
                        }
                        Some(Ok(list)) => list,
                    };
                    if list.is_empty() {
                        return view! {
                            <p class="text-sm text-slate-600">
                                "Henüz kasa ya da banka hesabı yok. "
                                <A href="/kasa-banka/yeni" attr:class="font-medium text-sky-800 underline">
                                    "Kasa ve banka hesabı açın"
                                </A>
                                "; açtıktan sonra bu sayfaya dönün."
                            </p>
                        }
                            .into_any();
                    }
                    list.into_iter()
                        .map(|account| {
                            let id = account.id;
                            let name = format!("{} ({})", account.fields.name, account.fields.currency);
                            view! {
                                <div class="text-sm">
                                    <label class="grid grid-cols-[minmax(0,1fr)_10rem] items-center gap-3">
                                        <span class="min-w-0 break-words">{name}</span>
                                        <input
                                            type="text"
                                            inputmode="decimal"
                                            prop:value=move || amount_of(id)
                                            on:input=move |event| set_amount(id, event_target_value(&event))
                                            aria-invalid=move || if problem_of(id).is_some() { "true" } else { "false" }
                                            class=format!("{INPUT} text-right tabular-nums")
                                        />
                                    </label>
                                    {move || opened_text(id).map(|text| view! {
                                        <p class="text-xs text-slate-500">{text}</p>
                                    })}
                                    {move || problem_of(id).map(|message| view! {
                                        <p class="text-xs font-medium text-red-700">{message}</p>
                                    })}
                                </div>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </div>
            <div class="flex flex-wrap gap-3">
                <SubmitWithConfirm
                    label="Bakiyeleri aç…"
                    confirm="Bakiyeleri aç"
                    question=Signal::derive(move || pending.get().map(|(_, question)| question))
                    busy=step.busy
                    disabled=Signal::derive(move || checking.get())
                    on_ask=ask
                    on_confirm=send
                    on_close=Callback::new(move |()| pending.set(None))
                />
            </div>
            <ErrorAlert message=step.error />
            </Show>
        </section>
    }
}

/// Açık kalem satırı (form).
#[derive(Clone)]
struct ItemRow {
    key: Uuid,
    party: RwSignal<String>,
    direction: RwSignal<OpeningDirection>,
    doc_no: RwSignal<String>,
    doc_date: RwSignal<String>,
    due_date: RwSignal<String>,
    currency: RwSignal<Currency>,
    amount: RwSignal<String>,
    /// Öneriden gelen satırın notu: belge tutarı ve kontrol edilecekler.
    note: Option<String>,
    /// Satırın hatası (satırın altında kırmızı).
    error: RwSignal<Option<String>>,
    /// Sorunlu alanlar (`aria-invalid`): "party", "doc_date", "due_date", "amount".
    bad: RwSignal<Vec<&'static str>>,
}

impl ItemRow {
    fn new() -> Self {
        Self {
            key: Uuid::now_v7(),
            party: RwSignal::new(String::new()),
            direction: RwSignal::new(OpeningDirection::Receivable),
            doc_no: RwSignal::new(String::new()),
            doc_date: RwSignal::new(String::new()),
            due_date: RwSignal::new(String::new()),
            currency: RwSignal::new(Currency::Eur),
            amount: RwSignal::new(String::new()),
            note: None,
            error: RwSignal::new(None),
            bad: RwSignal::new(Vec::new()),
        }
    }

    /// Önerilen açık kalemden satır.
    fn proposed(item: ProposedItem) -> Self {
        let partial = (item.doc_amount != item.amount).then(|| {
            format!(
                "Belge {} {}, kalan {}.",
                amount_text(item.doc_amount),
                item.currency,
                amount_text(item.amount)
            )
        });
        let note = match (partial, item.note) {
            (Some(partial), Some(note)) => Some(format!("{partial} {note}")),
            (partial, note) => partial.or(note),
        };
        Self {
            party: RwSignal::new(item.party_id.to_string()),
            direction: RwSignal::new(item.direction),
            doc_no: RwSignal::new(item.doc_no.unwrap_or_default()),
            doc_date: RwSignal::new(iso(item.doc_date)),
            due_date: RwSignal::new(iso(item.due_date)),
            currency: RwSignal::new(item.currency),
            amount: RwSignal::new(amount_text(item.amount)),
            note,
            ..Self::new()
        }
    }

    /// Taslaktan satır.
    fn from_draft(row: ItemDraftRow) -> Self {
        Self {
            party: RwSignal::new(row.party),
            direction: RwSignal::new(if row.direction == "payable" {
                OpeningDirection::Payable
            } else {
                OpeningDirection::Receivable
            }),
            doc_no: RwSignal::new(row.doc_no),
            doc_date: RwSignal::new(row.doc_date),
            due_date: RwSignal::new(row.due_date),
            currency: RwSignal::new(row.currency.parse().unwrap_or(Currency::Eur)),
            amount: RwSignal::new(row.amount),
            note: row.note,
            ..Self::new()
        }
    }

    /// Satırın taslağı. Alanları izler: taslak her değişiklikte yeniden saklanır.
    fn draft(&self) -> ItemDraftRow {
        ItemDraftRow {
            party: self.party.get(),
            direction: match self.direction.get() {
                OpeningDirection::Payable => "payable",
                OpeningDirection::Receivable => "receivable",
            }
            .to_owned(),
            doc_no: self.doc_no.get(),
            doc_date: self.doc_date.get(),
            due_date: self.due_date.get(),
            currency: self.currency.get().to_string(),
            amount: self.amount.get(),
            note: self.note.clone(),
        }
    }

    /// Hiçbir alanı doldurulmamış satır (atlanır).
    fn is_blank(&self) -> bool {
        self.party.with_untracked(String::is_empty)
            && [self.doc_no, self.doc_date, self.due_date, self.amount]
                .iter()
                .all(|field| field.with_untracked(|text| text.trim().is_empty()))
    }

    /// Satırın isteği; olmazsa satırın bütün sorunları (alan ve cümle).
    fn read(&self) -> Result<OpeningItemInput, Vec<(&'static str, String)>> {
        let mut problems = Vec::new();
        let party_id = self.party.get_untracked().parse::<Uuid>().ok();
        if party_id.is_none() {
            problems.push(("party", "Cari seçin ya da satırı silin.".to_owned()));
        }
        let doc_date = parse_iso(&self.doc_date.get_untracked());
        if doc_date.is_none() {
            problems.push(("doc_date", "Belge tarihini seçin.".to_owned()));
        }
        let due_date = parse_iso(&self.due_date.get_untracked());
        if due_date.is_none() {
            problems.push(("due_date", "Vadeyi seçin.".to_owned()));
        }
        if let (Some(doc), Some(due)) = (doc_date, due_date)
            && due < doc
        {
            problems.push(("due_date", "Vade belge tarihinden önce olamaz.".to_owned()));
        }
        let text = self.amount.get_untracked();
        let amount = if text.trim().is_empty() {
            problems.push(("amount", "Tutarı yazın.".to_owned()));
            None
        } else {
            match amount_problem(&text) {
                Ok(value) if value > Decimal::ZERO => Some(value),
                Ok(_) => {
                    problems.push(("amount", "Tutar sıfırdan büyük olmalı.".to_owned()));
                    None
                }
                Err(message) => {
                    problems.push(("amount", message));
                    None
                }
            }
        };
        match (party_id, doc_date, due_date, amount) {
            (Some(party_id), Some(doc_date), Some(due_date), Some(amount))
                if problems.is_empty() =>
            {
                Ok(OpeningItemInput {
                    id: self.key,
                    party_id,
                    direction: self.direction.get_untracked(),
                    doc_no: Some(self.doc_no.get_untracked()).filter(|t| !t.trim().is_empty()),
                    doc_date,
                    due_date,
                    currency: self.currency.get_untracked(),
                    amount,
                })
            }
            _ => Err(problems),
        }
    }

    /// Alanın `aria-invalid` değeri.
    fn invalid(&self, field: &'static str) -> impl Fn() -> &'static str + Copy + use<> {
        let bad = self.bad;
        move || {
            if bad.with(|list| list.contains(&field)) {
                "true"
            } else {
                "false"
            }
        }
    }
}

/// Açık kalem formunun taslağı: form her değişince bu tarayıcıda saklanır (açılış stoğu gibi).
/// Kalemler açılınca form boşalır; boş taslak geri yüklenmez.
#[derive(Serialize, Deserialize)]
struct ItemsDraft {
    rows: Vec<ItemDraftRow>,
    /// Satırların geldiği yedek ("27.11.2026 20:16"); yeni bir yedek aktarılınca form onun
    /// önerisiyle yeniden dolar (`refills`).
    #[serde(default)]
    source: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ItemDraftRow {
    party: String,
    direction: String,
    doc_no: String,
    doc_date: String,
    due_date: String,
    currency: String,
    amount: String,
    note: Option<String>,
}

const ITEMS_DRAFT_KEY: &str = "dirhem.acilis.kalemler";

impl ItemsDraft {
    /// Saklanan taslak; yalnız kullanıcının yazdığı bir şey varsa.
    fn load() -> Option<Self> {
        let text = StockDraft::storage()?
            .get_item(ITEMS_DRAFT_KEY)
            .ok()
            .flatten()?;
        serde_json::from_str::<Self>(&text)
            .ok()
            .filter(Self::has_content)
    }

    fn save(&self) {
        if let (Some(storage), Ok(text)) = (StockDraft::storage(), serde_json::to_string(self)) {
            let _ = storage.set_item(ITEMS_DRAFT_KEY, &text);
        }
    }

    fn has_content(&self) -> bool {
        self.rows.iter().any(|row| {
            [
                &row.party,
                &row.doc_no,
                &row.doc_date,
                &row.due_date,
                &row.amount,
            ]
            .iter()
            .any(|text| !text.trim().is_empty())
        })
    }
}

/// "2 boş satır atlanır." (yoksa boş metin).
fn skipped_text(skipped: usize) -> String {
    if skipped == 0 {
        String::new()
    } else {
        format!(" {skipped} boş satır atlanır.")
    }
}

/// Açık kalem satırının alanları geniş ekranda (`xl`) tek sırada: başlık satırı ve satırlar aynı
/// sütunlarla. Daha dar ekranda satır, etiketli alanlardan oluşan bir karttır (telefonda iki,
/// tablette dört sütun).
const ITEM_GRID: &str = "grid grid-cols-2 gap-x-3 gap-y-2 sm:grid-cols-4 xl:grid-cols-[minmax(9rem,1fr)_5.5rem_6rem_8.25rem_8.25rem_5rem_6.5rem_2.5rem] xl:items-center xl:gap-x-2";

#[component]
pub(crate) fn ItemsBox(
    status: Status,
    refresh: Callback<()>,
    proposal: Proposal,
    /// Sayfanın geçiş günü.
    as_of: RwSignal<String>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let step = Step::new();
    let parties = LocalResource::new(|| api::parties(String::new(), PartyRole::All, false));
    let again = RwSignal::new(false);
    let open = form_open(status, OpeningKind::Items, again);
    // Yarım kalan form geri gelir; form her değişince yeniden saklanır. Yeni bir yedek
    // aktarıldıysa form onun önerisiyle dolar.
    let draft = ItemsDraft::load();
    let had_draft = draft.is_some();
    let source = RwSignal::new(draft.as_ref().and_then(|draft| draft.source.clone()));
    let rows = RwSignal::new(match draft {
        Some(draft) => draft.rows.into_iter().map(ItemRow::from_draft).collect(),
        None => vec![ItemRow::new()],
    });
    Effect::new(move |_| {
        ItemsDraft {
            rows: rows.with(|rows| rows.iter().map(ItemRow::draft).collect()),
            source: source.get(),
        }
        .save();
    });
    let pending = RwSignal::new(None::<(OpeningItemsInput, String, RowMarks)>);
    refill_once(
        status,
        proposal,
        OpeningKind::Items,
        source,
        had_draft,
        "Açık kalemler",
        move |found| {
            let filled: Vec<ItemRow> = found.items.into_iter().map(ItemRow::proposed).collect();
            if filled.is_empty() {
                return false;
            }
            pending.set(None);
            rows.set(filled);
            true
        },
    );

    let ask = Callback::new(move |()| {
        step.error.set(None);
        // Bütün hatalar bir seferde: her satırın bütün sorunları kendi altında, ötekiler kutunun
        // altında.
        let mut others = Vec::new();
        let date = parse_iso(&as_of.get_untracked());
        if date.is_none() {
            others.push("Sayfanın başındaki geçiş gününü seçin.".to_owned());
        }
        let mut items = Vec::new();
        let mut marks = RowMarks::new();
        let mut marked = 0;
        let mut skipped = 0;
        for row in rows.get_untracked() {
            row.error.set(None);
            row.bad.set(Vec::new());
            if row.is_blank() {
                skipped += 1;
                continue;
            }
            match row.read() {
                Ok(item) => {
                    marks.push((format!("items[{}]", items.len()), row.error));
                    items.push(item);
                }
                Err(problems) => {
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
        let Some(date) = date.filter(|_| marked == 0 && others.is_empty()) else {
            step.error.set(Some(errors_summary(marked, others)));
            return;
        };
        if items.is_empty() {
            step.error.set(Some(
                "Açık kalem girilmedi: en az bir satırı doldurun.".to_owned(),
            ));
            return;
        }
        let total_of = |direction: OpeningDirection| {
            let text = sums_text(
                items
                    .iter()
                    .filter(|item| item.direction == direction)
                    .map(|item| (item.currency, item.amount)),
            );
            if text.is_empty() {
                "yok".to_owned()
            } else {
                text
            }
        };
        let question = format!(
            "{} kuruyla {} açık kalem yazılacak: alacak {}; borç {}.{} {NO_UNDO}{}",
            format::date(date),
            items.len(),
            total_of(OpeningDirection::Receivable),
            total_of(OpeningDirection::Payable),
            skipped_text(skipped),
            repeat_warning(status, OpeningKind::Items)
        );
        let input = OpeningItemsInput {
            id: step.id.get_untracked(),
            as_of: date,
            items,
        };
        pending.set(Some((input, question, marks)));
    });
    let send = Callback::new(move |()| {
        let Some((input, _, marks)) = pending.get_untracked() else {
            return;
        };
        let id = input.id;
        step.run(
            toasts,
            "Açık kalemler açıldı.",
            refresh,
            async move { api_month::open_items(&input).await },
            marks,
            move |status| {
                pending.set(None);
                rows.set(vec![ItemRow::new()]);
                again.set(false);
                written_text(status, id)
            },
        );
    });
    let party_options = move |row: ItemRow| {
        move || {
            parties
                .get()
                .and_then(Result::ok)
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    let id = p.id.to_string();
                    let selected = {
                        let id = id.clone();
                        move || row.party.with(|v| *v == id)
                    };
                    view! { <option value=id selected=selected>{p.fields.name}</option> }
                })
                .collect_view()
        }
    };

    view! {
        <section id=ITEMS_ID class=CARD aria-label="Açık kalemler">
            <h2 class="font-semibold">"Açık kalemler (ödenmemiş faturalar ve borçlar)"</h2>
            <p class="text-sm text-slate-600">
                "Her kalem sayfanın başındaki geçiş günü kuruyla açılır ve sonradan tahsilat ya da \
                 ödemeyle kapanır. Alacak için müşteri, borç için tedarikçi seçin. Satırlar bu \
                 tarayıcıda saklanır: sayfa yenilenince yazdıklarınız kaybolmaz."
            </p>
            <WrittenGate status kind=OpeningKind::Items again />
            <Show when=move || open.get()>
            <FilledFrom status kind=OpeningKind::Items proposal source filled=Signal::derive(move || rows.with(|rows| rows.iter().any(|row| !row.is_blank()))) />
            {move || {
                parties
                    .get()
                    .and_then(Result::err)
                    .map(|error| view! { <LoadError message=format!("Cariler yüklenemedi: {}", error.message()) /> })
            }}
            <div on:input=move |_| pending.set(None) on:change=move |_| pending.set(None)>
                // Geniş ekranda sütun başlıkları; dar ekranda her alanın kendi etiketi var.
                <div class=format!("{ITEM_GRID} hidden border-b border-slate-200 pb-1 text-xs font-semibold uppercase tracking-wide text-slate-500 xl:grid") aria-hidden="true">
                    <span class="col-span-2 xl:col-span-1">"Cari"</span>
                    <span>"Tür"</span>
                    <span>"Belge no"</span>
                    <span>"Belge tarihi"</span>
                    <span>"Vade"</span>
                    <span>"Para birimi"</span>
                    <span class="text-right">"Tutar"</span>
                    <span></span>
                </div>
                <ol class="space-y-3 xl:space-y-0 xl:divide-y xl:divide-slate-100">
                    <For each=move || rows.get() key=|row| row.key let:row>
                        {
                            let key = row.key;
                            let error = row.error;
                            let bad = row.bad;
                            let clear = move || {
                                error.set(None);
                                bad.set(Vec::new());
                            };
                            view! {
                                <li
                                    class="rounded-lg border border-slate-200 p-3 xl:rounded-none xl:border-0 xl:px-0 xl:py-1.5"
                                    on:input=move |_| clear()
                                    on:change=move |_| clear()
                                >
                                    <div class=ITEM_GRID>
                                        <label class="col-span-2 block xl:col-span-1">
                                            <span class=ROW_LABEL>"Cari"</span>
                                            <select
                                                aria-label="Cari"
                                                aria-invalid=row.invalid("party")
                                                class=INPUT
                                                on:change=move |e| row.party.set(event_target_value(&e))
                                            >
                                                <option value="">"Seçin"</option>
                                                {party_options(row.clone())}
                                            </select>
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Tür"</span>
                                            <select aria-label="Tür: alacak ya da borç" class=INPUT on:change=move |e| row.direction.set(if event_target_value(&e) == "payable" { OpeningDirection::Payable } else { OpeningDirection::Receivable })>
                                                <option value="receivable" selected=move || row.direction.get() == OpeningDirection::Receivable>"Alacak"</option>
                                                <option value="payable" selected=move || row.direction.get() == OpeningDirection::Payable>"Borç"</option>
                                            </select>
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Belge no"</span>
                                            <input type="text" aria-label="Belge no" bind:value=row.doc_no class=INPUT />
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Belge tarihi"</span>
                                            <input type="date" aria-label="Belge tarihi" aria-invalid=row.invalid("doc_date") bind:value=row.doc_date class=INPUT />
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Vade"</span>
                                            <input type="date" aria-label="Vade" aria-invalid=row.invalid("due_date") bind:value=row.due_date class=INPUT />
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Para birimi"</span>
                                            <select aria-label="Para birimi" class=INPUT on:change=move |e| if let Ok(c) = event_target_value(&e).parse() { row.currency.set(c) }>
                                                {Currency::ALL.into_iter().map(|c| view! { <option value=c.to_string() selected=move || row.currency.get() == c>{c.to_string()}</option> }).collect_view()}
                                            </select>
                                        </label>
                                        <label class="block">
                                            <span class=ROW_LABEL>"Tutar"</span>
                                            <input type="text" inputmode="decimal" aria-label="Tutar" aria-invalid=row.invalid("amount") bind:value=row.amount class=format!("{INPUT} text-right tabular-nums") />
                                        </label>
                                        <div class="col-span-2 flex justify-end sm:col-span-4 xl:col-span-1">
                                            <button
                                                type="button"
                                                aria-label="Satırı sil"
                                                class="text-sm text-red-700 hover:underline"
                                                on:click=move |_| {
                                                    pending.set(None);
                                                    rows.update(|list| list.retain(|r| r.key != key));
                                                }
                                            >
                                                "Sil"
                                            </button>
                                        </div>
                                    </div>
                                    {row.note.clone().map(|note| view! {
                                        <p class="mt-1 text-xs text-amber-900">{note}</p>
                                    })}
                                    {move || error.get().map(|message| view! {
                                        <p class="mt-1 text-xs font-medium text-red-700">{message}</p>
                                    })}
                                </li>
                            }
                        }
                    </For>
                </ol>
            </div>
            <div class="flex flex-wrap gap-3">
                <button
                    type="button"
                    class=SECONDARY_BUTTON
                    on:click=move |_| {
                        pending.set(None);
                        rows.update(|list| list.push(ItemRow::new()));
                    }
                >
                    "Satır ekle"
                </button>
                <FillButton
                    proposal
                    on_fill=Callback::new(move |found: OpeningProposal| {
                        pending.set(None);
                        step.error.set(None);
                        let stamp = found.taken_at.clone();
                        let filled: Vec<ItemRow> =
                            found.items.into_iter().map(ItemRow::proposed).collect();
                        if filled.is_empty() {
                            toasts.show("Öneride açık kalem yok.");
                        } else {
                            rows.set(filled);
                            source.set(Some(stamp));
                        }
                    })
                />
                <SubmitWithConfirm
                    label="Kalemleri aç…"
                    confirm="Kalemleri aç"
                    question=Signal::derive(move || pending.get().map(|(_, question, _)| question))
                    busy=step.busy
                    on_ask=ask
                    on_confirm=send
                    on_close=Callback::new(move |()| pending.set(None))
                />
            </div>
            <ErrorAlert message=step.error />
            </Show>
        </section>
    }
}

/// Açılış stoğu satırı (form).
#[derive(Clone)]
struct StockRow {
    key: Uuid,
    product: RwSignal<String>,
    expiry: RwSignal<String>,
    quantity: RwSignal<String>,
    typical: RwSignal<String>,
    /// Bilinen birim maliyet (EUR); boşsa satır toplam bedelden pay alır.
    cost: RwSignal<String>,
    /// Öneriden gelen maliyet tahmin mi. Kullanıcı maliyeti değiştirince kalkar: yazdığı
    /// maliyet bilinen maliyettir.
    estimated: RwSignal<bool>,
    /// Öneriden gelen satırın notu.
    note: Option<String>,
    /// Satırın hatası (satırın altında kırmızı).
    error: RwSignal<Option<String>>,
}

impl StockRow {
    fn new() -> Self {
        Self {
            key: Uuid::now_v7(),
            product: RwSignal::new(String::new()),
            expiry: RwSignal::new(String::new()),
            quantity: RwSignal::new(String::new()),
            typical: RwSignal::new(String::new()),
            cost: RwSignal::new(String::new()),
            estimated: RwSignal::new(false),
            note: None,
            error: RwSignal::new(None),
        }
    }

    /// Önerilen stok satırından satır.
    fn proposed(line: ProposedStock) -> Self {
        Self {
            key: Uuid::now_v7(),
            product: RwSignal::new(line.product_id.to_string()),
            expiry: RwSignal::new(line.expiry_date.map(iso).unwrap_or_default()),
            quantity: RwSignal::new(line.quantity.to_string()),
            typical: RwSignal::new(line.typical_price.map(price_text).unwrap_or_default()),
            cost: RwSignal::new(line.unit_cost_eur.map(price_text).unwrap_or_default()),
            estimated: RwSignal::new(line.cost_is_estimated && line.unit_cost_eur.is_some()),
            note: line.note,
            error: RwSignal::new(None),
        }
    }

    /// Taslaktan satır.
    fn from_draft(row: StockDraftRow) -> Self {
        Self {
            key: Uuid::now_v7(),
            product: RwSignal::new(row.product),
            expiry: RwSignal::new(row.expiry),
            quantity: RwSignal::new(row.quantity),
            typical: RwSignal::new(row.typical),
            cost: RwSignal::new(row.cost),
            estimated: RwSignal::new(row.estimated),
            note: row.note,
            error: RwSignal::new(None),
        }
    }

    /// Satırın taslağı. Alanları izler: taslak her değişiklikte yeniden saklanır.
    fn draft(&self) -> StockDraftRow {
        StockDraftRow {
            product: self.product.get(),
            expiry: self.expiry.get(),
            quantity: self.quantity.get(),
            typical: self.typical.get(),
            cost: self.cost.get(),
            estimated: self.estimated.get(),
            note: self.note.clone(),
        }
    }

    /// Satırın isteği. Ürünsüz boş satır atlanır (`None`); hata satırın altına yazılacak
    /// cümledir.
    fn line(&self) -> Result<Option<OpeningStockLine>, String> {
        let Ok(product_id) = self.product.get_untracked().parse::<Uuid>() else {
            return if self.has_details() {
                Err("Ürün seçin ya da satırı silin.".to_owned())
            } else {
                Ok(None)
            };
        };
        let quantity = self
            .quantity
            .get_untracked()
            .trim()
            .parse::<u32>()
            .map_err(|_| "Adedi yazın.".to_owned())?;
        let read = |field: RwSignal<String>, name: &str| -> Result<Option<Decimal>, String> {
            let text = field.get_untracked();
            if text.trim().is_empty() {
                return Ok(None);
            }
            decimal(&text)
                .map(Some)
                .ok_or_else(|| format!("{name} okunamadı."))
        };
        let typical_price = read(self.typical, "Tipik fiyat")?;
        let unit_cost_eur = read(self.cost, "Birim maliyet")?;
        Ok(Some(OpeningStockLine {
            product_id,
            expiry_date: parse_iso(&self.expiry.get_untracked()),
            quantity,
            typical_price,
            unit_cost_eur,
            cost_is_estimated: unit_cost_eur.is_some() && self.estimated.get_untracked(),
        }))
    }

    /// Satır boş: ürün seçilmemiş ve alanları yazılmamış.
    fn is_blank(&self) -> bool {
        self.product.with_untracked(String::is_empty) && !self.has_details()
    }

    /// Ürün dışındaki alanlardan biri doldurulmuş.
    fn has_details(&self) -> bool {
        [self.expiry, self.quantity, self.typical, self.cost]
            .iter()
            .any(|field| field.with_untracked(|text| !text.trim().is_empty()))
    }
}

/// Açılış stoğu formunun taslağı. Form her değişince bu tarayıcıda saklanır: sayfa yenilense,
/// kapanıp açılsa ya da program güncellense de yüzlerce satırlık elle yazılan form kaybolmaz.
/// Stok girilince form boşalır; boş taslak geri yüklenmez.
#[derive(Serialize, Deserialize)]
struct StockDraft {
    counted_on: String,
    total: String,
    rows: Vec<StockDraftRow>,
    /// Satırların geldiği yedek ("27.11.2026 20:16"); yeni bir yedek aktarılınca form onun
    /// önerisiyle yeniden dolar (`refills`).
    #[serde(default)]
    source: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StockDraftRow {
    product: String,
    expiry: String,
    quantity: String,
    typical: String,
    cost: String,
    estimated: bool,
    note: Option<String>,
}

const STOCK_DRAFT_KEY: &str = "dirhem.acilis.stok";

impl StockDraft {
    fn storage() -> Option<web_sys::Storage> {
        window().local_storage().ok().flatten()
    }

    /// Saklanan taslak; yalnız kullanıcının yazdığı bir şey varsa.
    fn load() -> Option<Self> {
        let text = Self::storage()?.get_item(STOCK_DRAFT_KEY).ok().flatten()?;
        serde_json::from_str::<Self>(&text)
            .ok()
            .filter(Self::has_content)
    }

    fn save(&self) {
        if let (Some(storage), Ok(text)) = (Self::storage(), serde_json::to_string(self)) {
            let _ = storage.set_item(STOCK_DRAFT_KEY, &text);
        }
    }

    fn has_content(&self) -> bool {
        !self.total.trim().is_empty()
            || self.rows.iter().any(|row| {
                [
                    &row.product,
                    &row.expiry,
                    &row.quantity,
                    &row.typical,
                    &row.cost,
                ]
                .iter()
                .any(|text| !text.trim().is_empty())
            })
    }
}

/// Dağıtımı gösterilen açılış stoğu: gönderilecek istek, sunucunun dağıtımı, atlanan boş
/// satır sayısı ve hataların yazılacağı satırlar. "Açılış stoğunu gir" tam olarak bu isteği
/// gönderir.
#[derive(Clone)]
struct Previewed {
    input: OpeningStockInput,
    result: OpeningStockPreview,
    skipped: usize,
    marks: RowMarks,
}

#[component]
pub(crate) fn StockBox(status: Status, refresh: Callback<()>, proposal: Proposal) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let step = Step::new();
    // Yarım kalan form geri gelir; form her değişince yeniden saklanır.
    // Yeni bir yedek aktarıldıysa form onun önerisiyle dolar.
    let draft = StockDraft::load();
    let had_draft = draft.is_some();
    let source = RwSignal::new(draft.as_ref().and_then(|draft| draft.source.clone()));
    let again = RwSignal::new(false);
    let open = form_open(status, OpeningKind::Stock, again);
    let counted_on = RwSignal::new(
        draft
            .as_ref()
            .map_or_else(|| iso(today()), |draft| draft.counted_on.clone()),
    );
    let total = RwSignal::new(
        draft
            .as_ref()
            .map(|draft| draft.total.clone())
            .unwrap_or_default(),
    );
    let products = LocalResource::new(|| api::products(String::new(), false));
    let rows = RwSignal::new(match draft {
        Some(draft) if !draft.rows.is_empty() => {
            draft.rows.into_iter().map(StockRow::from_draft).collect()
        }
        _ => vec![StockRow::new()],
    });
    Effect::new(move |_| {
        StockDraft {
            counted_on: counted_on.get(),
            total: total.get(),
            rows: rows.with(|rows| rows.iter().map(StockRow::draft).collect()),
            source: source.get(),
        }
        .save();
    });
    let preview = RwSignal::new(None::<Previewed>);
    // Dağıtım gösterildikten sonra form değişti: yeniden gösterilmeden girilemez.
    let stale = RwSignal::new(false);
    let previewing = RwSignal::new(false);
    let pending = RwSignal::new(None::<String>);
    // Formdaki her değişiklik gösterilen dağıtımı ve açık onayı geçersiz kılar.
    let changed = move || {
        pending.set(None);
        if preview.with_untracked(Option::is_some) {
            preview.set(None);
            stale.set(true);
        }
    };
    // Öneri yedeğin alındığı günün stoğudur: sayım günü de o gün olur.
    refill_once(
        status,
        proposal,
        OpeningKind::Stock,
        source,
        had_draft,
        "Açılış stoğu",
        move |found| {
            let day = found.as_of;
            let filled: Vec<StockRow> = found.stock.into_iter().map(StockRow::proposed).collect();
            if filled.is_empty() {
                return false;
            }
            changed();
            counted_on.set(iso(day));
            rows.set(filled);
            true
        },
    );

    // Formu okur: istek, atlanan boş satır sayısı ve hataların yazılacağı satırlar. Bütün
    // hatalar bir seferde: her satırın hatası kendi altında, ötekiler kutunun altında.
    let build = move || -> Result<(OpeningStockInput, usize, RowMarks), String> {
        let mut others = Vec::new();
        let counted = parse_iso(&counted_on.get_untracked());
        if counted.is_none() {
            others.push("Sayım gününü seçin.".to_owned());
        }
        let total_text = total.get_untracked();
        let total_cost_eur = if total_text.trim().is_empty() {
            Some(Decimal::ZERO)
        } else {
            decimal(&total_text)
        };
        if total_cost_eur.is_none() {
            others.push("Toplam bedel okunamadı.".to_owned());
        }
        let mut lines = Vec::new();
        let mut marks = RowMarks::new();
        let mut marked = 0;
        let mut skipped = 0;
        for row in rows.get_untracked() {
            row.error.set(None);
            match row.line() {
                Ok(Some(line)) => {
                    marks.push((format!("lines[{}]", lines.len()), row.error));
                    lines.push(line);
                }
                Ok(None) => skipped += 1,
                Err(message) => {
                    row.error.set(Some(message));
                    marked += 1;
                }
            }
        }
        let (Some(counted_on), Some(total_cost_eur), 0) = (counted, total_cost_eur, marked) else {
            return Err(errors_summary(marked, others));
        };
        if lines.is_empty() {
            return Err("Stok satırı yok: en az bir satırda ürünü seçip adedini yazın.".to_owned());
        }
        // Maliyeti ve tipik fiyatı olmayan satırları, SKT'yi ve toplam bedeli sunucu denetler:
        // hepsini bir seferde döndürür.
        Ok((
            OpeningStockInput {
                id: step.id.get_untracked(),
                counted_on,
                total_cost_eur,
                lines,
            },
            skipped,
            marks,
        ))
    };

    let show_preview = move |_| {
        pending.set(None);
        let (input, skipped, marks) = match build() {
            Ok(built) => built,
            Err(message) => return step.error.set(Some(message)),
        };
        step.error.set(None);
        previewing.set(true);
        spawn_local(async move {
            match api_month::opening_stock_preview(&input).await {
                Ok(result) => {
                    stale.set(false);
                    preview.set(Some(Previewed {
                        input,
                        result,
                        skipped,
                        marks,
                    }));
                }
                Err(error) => {
                    preview.set(None);
                    step.error.set(Some(mark_rows(&error, &marks)));
                }
            }
            previewing.set(false);
        });
    };
    let ask = Callback::new(move |()| {
        step.error.set(None);
        let Some(shown) = preview.get_untracked() else {
            return;
        };
        let pieces: u32 = shown.input.lines.iter().map(|line| line.quantity).sum();
        let total_eur: Decimal = shown.result.lines.iter().map(|line| line.share_eur).sum();
        let estimated = shown
            .result
            .lines
            .iter()
            .filter(|line| line.estimated)
            .count();
        pending.set(Some(format!(
            "{} sayımıyla {} satır stok girilecek: toplam {} adet, bedel {} EUR ({}). {} \
             satırın partisi \"tahmini maliyet\" olarak açılır.{} {NO_UNDO}{}",
            format::date(shown.input.counted_on),
            shown.input.lines.len(),
            pieces,
            format::decimal(total_eur, 2),
            lira(shown.result.total_try),
            estimated,
            skipped_text(shown.skipped),
            repeat_warning(status, OpeningKind::Stock)
        )));
    });
    let send = Callback::new(move |()| {
        // Gönderilen, dağıtımı gösterilen istektir (formun o anki hali değil).
        let Some(shown) = preview.get_untracked() else {
            pending.set(None);
            return;
        };
        let Previewed { input, marks, .. } = shown;
        let id = input.id;
        step.run(
            toasts,
            "Açılış stoğu girildi.",
            refresh,
            async move { api_month::open_stock(&input).await },
            marks,
            move |status| {
                pending.set(None);
                preview.set(None);
                stale.set(false);
                rows.set(vec![StockRow::new()]);
                total.set(String::new());
                again.set(false);
                written_text(status, id)
            },
        );
    });

    view! {
        <section id=STOCK_ID class=CARD aria-label="Açılış stoğu">
            <h2 class="font-semibold">"Açılış stoğu"</h2>
            <p class="text-sm text-slate-600">
                "Geçiş günü sayılan mal girilir. Birim maliyeti bilinen satır o maliyetle girer. \
                 Maliyeti boş satırlara toplu alımın tahmini bedeli \"miktar × tipik satış fiyatı\" \
                 oranında dağıtılır; tipik fiyat boşsa ürünün EUR liste fiyatı kullanılır. Tahmini \
                 maliyetli partiler \"tahmini maliyet\" olarak işaretlenir. Önce \"Dağıtımı göster\" \
                 ile kontrol edin; girilen, gösterilen dağıtımdır. Form bu tarayıcıda saklanır: \
                 sayfa yenilenince yazdıklarınız kaybolmaz."
            </p>
            <WrittenGate status kind=OpeningKind::Stock again />
            <Show when=move || open.get()>
            <FilledFrom status kind=OpeningKind::Stock proposal source filled=Signal::derive(move || rows.with(|rows| rows.iter().any(|row| !row.is_blank()))) />
            {move || {
                products
                    .get()
                    .and_then(Result::err)
                    .map(|error| view! { <LoadError message=format!("Ürünler yüklenemedi: {}", error.message()) /> })
            }}
            <div class="space-y-3" on:input=move |_| changed() on:change=move |_| changed()>
                <div class="flex flex-wrap gap-3">
                    <label class="block w-48 space-y-1">
                        <span class=LABEL>"Sayım günü"</span>
                        <input type="date" bind:value=counted_on class=INPUT />
                    </label>
                    <label class="block w-48 space-y-1">
                        <span class=LABEL>"Toplam bedel (EUR)"</span>
                        <input type="text" inputmode="decimal" bind:value=total class=format!("{INPUT} text-right tabular-nums") />
                        <span class="block text-xs text-slate-500">"Maliyeti boş satırlar içindir. Örnek: 20.000"</span>
                    </label>
                </div>
                <div class="overflow-x-auto">
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=TH>"Ürün"</th>
                                <th scope="col" class=TH>"SKT"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Adet"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Tipik fiyat (EUR)"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Birim maliyet (EUR)"</th>
                                <th scope="col" class=TH><span class="sr-only">"İşlem"</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            <For each=move || rows.get() key=|row| row.key let:row>
                                {
                                    let key = row.key;
                                    let error = row.error;
                                    view! {
                                        <tr on:input=move |_| error.set(None) on:change=move |_| error.set(None)>
                                            <td class="py-1 pr-2">
                                                <select aria-label="Ürün" class=format!("{INPUT} min-w-56") on:change=move |e| row.product.set(event_target_value(&e))>
                                                    <option value="">"Seçin"</option>
                                                    {move || {
                                                        products
                                                            .get()
                                                            .and_then(Result::ok)
                                                            .unwrap_or_default()
                                                            .into_iter()
                                                            .filter(|p| p.fields.kind == ProductKind::Goods)
                                                            .map(|p| {
                                                                let id = p.id.to_string();
                                                                let label = format!("{} · {}", p.fields.name, p.fields.code);
                                                                let selected = {
                                                                    let id = id.clone();
                                                                    move || row.product.with(|v| *v == id)
                                                                };
                                                                view! { <option value=id selected=selected>{label}</option> }
                                                            })
                                                            .collect_view()
                                                    }}
                                                </select>
                                            </td>
                                            <td class="py-1 pr-2"><input type="date" aria-label="SKT" bind:value=row.expiry class=INPUT /></td>
                                            <td class="py-1 pr-2"><input type="text" inputmode="numeric" aria-label="Adet" bind:value=row.quantity class=format!("{INPUT} min-w-20 text-right tabular-nums") /></td>
                                            <td class="py-1 pr-2"><input type="text" inputmode="decimal" aria-label="Tipik fiyat (EUR)" bind:value=row.typical class=format!("{INPUT} min-w-24 text-right tabular-nums") /></td>
                                            <td class="py-1 pr-2">
                                                <input
                                                    type="text"
                                                    inputmode="decimal"
                                                    aria-label="Birim maliyet (EUR)"
                                                    bind:value=row.cost
                                                    on:input=move |_| row.estimated.set(false)
                                                    class=format!("{INPUT} min-w-24 text-right tabular-nums")
                                                />
                                                <Show when=move || row.estimated.get()>
                                                    <span class="block text-right text-xs text-amber-900">"tahmini"</span>
                                                </Show>
                                            </td>
                                            <td class="py-1">
                                                <button
                                                    type="button"
                                                    aria-label="Satırı sil"
                                                    class="text-sm text-red-700 hover:underline"
                                                    on:click=move |_| {
                                                        changed();
                                                        rows.update(|list| list.retain(|r| r.key != key));
                                                    }
                                                >
                                                    "Sil"
                                                </button>
                                            </td>
                                        </tr>
                                        {row_note(row.note.clone(), 6)}
                                        {row_error(error, 6)}
                                    }
                                }
                            </For>
                        </tbody>
                    </table>
                </div>
            </div>
            <div class="flex flex-wrap gap-3">
                <button
                    type="button"
                    class=SECONDARY_BUTTON
                    on:click=move |_| {
                        changed();
                        rows.update(|list| list.push(StockRow::new()));
                    }
                >
                    "Satır ekle"
                </button>
                <FillButton
                    proposal
                    on_fill=Callback::new(move |found: OpeningProposal| {
                        changed();
                        step.error.set(None);
                        let stamp = found.taken_at.clone();
                        let filled: Vec<StockRow> =
                            found.stock.into_iter().map(StockRow::proposed).collect();
                        if filled.is_empty() {
                            toasts.show("Öneride stok satırı yok.");
                        } else {
                            rows.set(filled);
                            source.set(Some(stamp));
                        }
                    })
                />
                // Sıradaki iş öne çıkar: önce dağıtım, sonra giriş.
                <button
                    type="button"
                    class=move || if preview.with(Option::is_some) { SECONDARY_BUTTON } else { PRIMARY_BUTTON }
                    disabled=move || previewing.get() || step.busy.get()
                    on:click=show_preview
                >
                    {move || if previewing.get() { "Hesaplanıyor…" } else { "Dağıtımı göster" }}
                </button>
                <SubmitWithConfirm
                    label="Açılış stoğunu gir…"
                    confirm="Açılış stoğunu gir"
                    question=pending
                    busy=step.busy
                    disabled=Signal::derive(move || preview.with(Option::is_none))
                    on_ask=ask
                    on_confirm=send
                    on_close=Callback::new(move |()| pending.set(None))
                />
            </div>
            <Show when=move || preview.with(Option::is_none)>
                <p class="text-sm text-slate-600">
                    {move || {
                        if stale.get() {
                            "Form değişti. \"Dağıtımı göster\"e yeniden basın. \"Açılış stoğunu gir…\" ondan sonra açılır."
                        } else {
                            "Önce \"Dağıtımı göster\"e basın. \"Açılış stoğunu gir…\" ondan sonra açılır."
                        }
                    }}
                </p>
            </Show>
            <ErrorAlert message=step.error />
            {move || {
                preview
                    .get()
                    .map(|shown| {
                        let Previewed { result, skipped, .. } = shown;
                        view! {
                            <div class=TABLE_BOX>
                                <table class="w-full text-left text-sm">
                                    <thead class=THEAD>
                                        <tr>
                                            <th scope="col" class=TH>"Ürün"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Adet"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Tipik fiyat"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Bedel (EUR)"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Birim maliyet (EUR)"</th>
                                        </tr>
                                    </thead>
                                    <tbody class="divide-y divide-slate-100">
                                        {result
                                            .lines
                                            .into_iter()
                                            .map(|line| {
                                                view! {
                                                    <tr>
                                                        <td class=TD>{line.product}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{line.quantity}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{if line.typical_price.is_zero() { "—".to_owned() } else { format::unit_price(line.typical_price) }}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{format::decimal(line.share_eur, 2)}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>
                                                            {format::unit_price(line.unit_cost_eur)}
                                                            {line.estimated.then(|| view! { <span class="block text-xs text-amber-900">"tahmini"</span> })}
                                                        </td>
                                                    </tr>
                                                }
                                            })
                                            .collect_view()}
                                    </tbody>
                                </table>
                                <p class="px-4 py-2 text-xs text-slate-500">
                                    {format!(
                                        "Açılış günü kuru 1 EUR = {} TRY · toplam {}",
                                        format::decimal(result.eur_rate_try, 4),
                                        lira(result.total_try)
                                    )}
                                </p>
                                {(skipped > 0)
                                    .then(|| {
                                        view! {
                                            <p class="px-4 pb-2 text-xs text-amber-900">
                                                {format!(
                                                    "Ürün seçilmemiş {skipped} boş satır atlandı; girilecek olan yukarıdaki satırlardır."
                                                )}
                                            </p>
                                        }
                                    })}
                            </div>
                        }
                    })
            }}
            </Show>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_refill_only_from_a_new_backup() {
        let backup = "27.11.2026 20:16";
        // Saklanan form yok: dolar.
        assert!(refills(false, None, backup));
        // Önceki yedekten: yeni yedeğin önerisi gelir.
        assert!(refills(false, Some(Some("27.11.2026 09:55")), backup));
        // Aynı yedekten: düzeltmeler kalır.
        assert!(!refills(false, Some(Some(backup)), backup));
        // Nereden geldiği bilinmiyor: yazılanlar kaybolmasın.
        assert!(!refills(false, Some(None), backup));
        // Bu türden açılış yazıldı: form eksik kalanlar içindir.
        assert!(!refills(true, None, backup));
        assert!(!refills(true, Some(Some("27.11.2026 09:55")), backup));
    }
}
