//! Vade hatırlatmaları (Faz 5 3.1): `/hatirlatmalar`.
//!
//! Telefonda tek elle kullanılır: her kalem büyük bir kart. Aynı müşterinin bugünkü alacakları
//! tek kartta toplanır; müşteriye elle ulaşmak için hazır mesaj (WhatsApp'ta açılır ya da
//! kopyalanır), arama ve cari ekstresi PDF'inin paylaşılması. "Hatırlatıldı" kalemi kuraldaki
//! sonraki güne, "Ertele" seçilen güne kadar listeden düşürür. Dönemi gelen tekrarlayan gider
//! "Fişi kes…" ile tek adımda masraf fişine döner: bölüm kartın altında açılır
//! (`recurring_expenses_page::RunPanel`). "Bu dönemi atla" geri alınamadığı için onay ister.
//!
//! Ana sayfanın küçük kartı (`RemindersCard`) ve firma ayarlarındaki kural alanları
//! (`RuleFields`) da buradadır.

use dirhem_api_types::{
    DocumentKind, Expense, Reminder, ReminderAction, ReminderKind, ReminderLogEntry,
    ReminderLogInput, ReminderRules, Reminders,
};
use dirhem_domain::format;
use dirhem_domain::reminders::{self as rules, DueLine};
use js_sys::{Function, Reflect};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::{JsCast, JsValue};
use leptos_router::components::A;
use time::{Date, Duration};
use uuid::Uuid;

use crate::api::{self, ApiError, get, post};
use crate::money_ui::{iso, money, no_error, parse_iso, today};
use crate::recurring_expenses_page::RunPanel;
use crate::share::{SharePdf, file_safe};
use crate::ui::{
    ClientErrors, ConfirmButton, EmptyState, Field, FormErrors, INPUT, LEAD, LoadError, TextField,
    Toasts,
};

const CARD: &str = "rounded-xl bg-white p-4 shadow-sm";
const LINK: &str = "text-sm font-medium text-sky-800 hover:underline";
/// Parmakla rahat basılan düğmeler.
const ACTION: &str = "inline-flex min-h-11 items-center justify-center rounded-xl px-4 py-2.5 text-base font-semibold disabled:opacity-60";
const PRIMARY: &str = "bg-sky-700 text-white hover:bg-sky-800";
const SECONDARY: &str = "border border-slate-300 bg-white text-slate-800 hover:bg-slate-50";
const CONTACT: &str = "inline-flex min-h-11 items-center justify-center rounded-xl border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-800 hover:bg-slate-50";
const WHATSAPP: &str = "inline-flex min-h-11 items-center justify-center rounded-xl bg-emerald-600 px-3 py-2 text-sm font-semibold text-white hover:bg-emerald-700";

pub async fn reminders() -> Result<Reminders, ApiError> {
    get("/api/v1/reminders").await
}

async fn save_log(input: &ReminderLogInput) -> Result<ReminderLogEntry, ApiError> {
    post("/api/v1/reminders/log", input).await
}

/// "7 gün kaldı", "bugün", "5 gün geçti".
fn days_text(days_left: i32) -> String {
    match days_left {
        0 => "bugün".to_owned(),
        d if d > 0 => format!("{d} gün kaldı"),
        d => format!("{} gün geçti", -d),
    }
}

fn due_line(reminder: &Reminder) -> String {
    let what = if reminder.kind == ReminderKind::RecurringExpense {
        "gün"
    } else {
        "vade"
    };
    format!(
        "{what} {} · {}",
        format::date(reminder.due_date),
        days_text(reminder.days_left)
    )
}

/// Kaydın tek satırlık özeti: "24.11.2026 14:05 · Ayşe: ertelendi (28.11.2026) · Cuma ödeyecek".
fn last_text(entry: &ReminderLogEntry) -> String {
    let mut text = format!(
        "{} · {}: {}",
        entry.at,
        entry.user_name,
        entry.action.label()
    );
    if entry.action == ReminderAction::Snoozed
        && let Some(next) = entry.next_on
    {
        text.push_str(&format!(" ({})", format::date(next)));
    }
    if let Some(note) = &entry.note {
        text.push_str(" · ");
        text.push_str(note);
    }
    text
}

/// Panoya kopyalar (`navigator.clipboard`); tarayıcı izin vermezse `false`.
fn copy_text(text: &str) -> bool {
    let navigator = window().navigator();
    let Ok(clipboard) = Reflect::get(&navigator, &JsValue::from_str("clipboard")) else {
        return false;
    };
    if clipboard.is_undefined() || clipboard.is_null() {
        return false;
    }
    let Ok(write) = Reflect::get(&clipboard, &JsValue::from_str("writeText"))
        .and_then(|f| f.dyn_into::<Function>())
    else {
        return false;
    };
    write.call1(&clipboard, &JsValue::from_str(text)).is_ok()
}

/// Kalemin belgesine bağlantı.
fn source_href(reminder: &Reminder) -> Option<String> {
    match (reminder.kind, reminder.document_kind) {
        (ReminderKind::Receivable, Some(DocumentKind::SalesInvoice)) => {
            Some(format!("/satis/{}", reminder.source_id))
        }
        (ReminderKind::Receivable, Some(DocumentKind::Opening)) => {
            Some(format!("/acilis-kalemi/{}", reminder.source_id))
        }
        (ReminderKind::Receivable, _) => reminder
            .party_id
            .map(|party| format!("/vade?ekstre={party}")),
        (ReminderKind::Cheque, _) => Some("/cekler".to_owned()),
        (ReminderKind::RecurringExpense, _) => Some("/giderler?sekme=tekrarlayan".to_owned()),
        (ReminderKind::LoanInstallment, _) => Some("/krediler".to_owned()),
    }
}

/// Ekrandaki gruplar: bir müşterinin alacakları birlikte, çek ve gider tek tek.
#[derive(Clone)]
struct Group {
    kind: ReminderKind,
    items: Vec<Reminder>,
}

fn groups(list: &[Reminder]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for item in list {
        if item.kind == ReminderKind::Receivable
            && let Some(group) = out
                .iter_mut()
                .find(|g| g.kind == item.kind && g.items[0].party_id == item.party_id)
        {
            group.items.push(item.clone());
            continue;
        }
        out.push(Group {
            kind: item.kind,
            items: vec![item.clone()],
        });
    }
    out
}

/// Müşteriye gönderilecek hazır metin.
fn message(group: &Group, today: Date, company: &str) -> String {
    let first = &group.items[0];
    let party = first.party_name.clone().unwrap_or_default();
    match group.kind {
        ReminderKind::Cheque => {
            let bank = first
                .title
                .split_once(" · ")
                .map(|(_, bank)| bank.to_owned())
                .unwrap_or_default();
            rules::cheque_message(
                &party,
                &bank,
                first.document_no.as_deref().unwrap_or_default(),
                first.amount,
                first.currency,
                first.due_date,
                today,
                company,
            )
        }
        _ => rules::receivable_message(
            &party,
            &group
                .items
                .iter()
                .map(|item| DueLine {
                    document_no: item.document_no.clone(),
                    document_date: item.document_date,
                    amount: item.amount,
                    currency: item.currency,
                    due: item.due_date,
                })
                .collect::<Vec<_>>(),
            today,
            company,
        ),
    }
}

// ---------------------------------------------------------------------------
// Sayfa
// ---------------------------------------------------------------------------

/// `/hatirlatmalar`.
#[component]
pub fn RemindersPage() -> impl IntoView {
    let list = LocalResource::new(reminders);
    let settings = LocalResource::new(api::settings);
    let company = Signal::derive(move || {
        settings
            .get()
            .and_then(Result::ok)
            .map(|s| s.fields.legal_name)
            .unwrap_or_default()
    });
    let changed = Callback::new(move |()| list.refetch());
    let section = move |title: &'static str, kind: ReminderKind, data: &Reminders| {
        let groups: Vec<Group> = groups(&data.today)
            .into_iter()
            .filter(|g| g.kind == kind)
            .collect();
        let date = data.date;
        (!groups.is_empty()).then(|| {
            view! {
                <section class="mt-5" aria-label=title>
                    <h2 class="text-sm font-semibold uppercase tracking-wide text-slate-500">
                        {format!("{title} ({})", groups.len())}
                    </h2>
                    <div class="mt-2 space-y-3">
                        {groups
                            .into_iter()
                            .map(|group| view! { <GroupCard group date company on_changed=changed /> })
                            .collect_view()}
                    </div>
                </section>
            }
        })
    };
    view! {
        <div class="max-w-2xl">
            <h1 class="text-xl font-semibold">"Hatırlatmalar"</h1>
            <p class=LEAD>
                "Vadesi yaklaşan ya da geçen alacaklar, çekler, tekrarlayan giderler ve kredi taksitleri. \
                 Müşteriyi arayın ya da mesaj gönderin, sonra ne olduğunu kaydedin."
            </p>
            {move || match list.get() {
                None => view! { <p class="mt-4 text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(data)) => {
                    // Yapılacak bir şey olmaması hata değildir: sade bir kutu.
                    let summary = if data.today.is_empty() {
                        view! {
                            <EmptyState
                                text="Bugün hatırlatılacak bir şey yok."
                                hint="Vadesi yaklaşan alacak, çek, gider ya da kredi taksiti olunca burada görünür."
                            />
                        }
                            .into_any()
                    } else {
                        view! {
                            <p class=LEAD>
                                {format!("{} · bugün {} kalem", format::date(data.date), data.today.len())}
                            </p>
                        }
                            .into_any()
                    };
                    view! {
                        {summary}
                        {section("Alacaklar", ReminderKind::Receivable, &data)}
                        {section("Çekler", ReminderKind::Cheque, &data)}
                        {section("Tekrarlayan giderler", ReminderKind::RecurringExpense, &data)}
                        {section("Kredi taksitleri", ReminderKind::LoanInstallment, &data)}
                        <Later list=data.later.clone() on_changed=changed />
                        <p class="mt-6 text-xs text-slate-600">
                            "Müşteriye program kendiliğinden mesaj göndermez. Kural (kaç gün kala, kaç günde bir) "
                            <A href="/ayarlar" attr:class="underline">"firma ayarlarında"</A>
                            "."
                        </p>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

/// Bir müşterinin alacakları, bir çek ya da bir giderin dönemi.
#[component]
fn GroupCard(
    group: Group,
    date: Date,
    #[prop(into)] company: Signal<String>,
    on_changed: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let first = group.items[0].clone();
    let kind = group.kind;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let snoozing = RwSignal::new(false);
    let running = RwSignal::new(false);
    let show_text = RwSignal::new(false);
    let items = StoredValue::new(group.items.clone());

    // Kartın bütün kalemlerine aynı kaydı yazar.
    let record = Callback::new(
        move |(action, until, note): (ReminderAction, Option<Date>, Option<String>)| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            error.set(None);
            let list = items.get_value();
            spawn_local(async move {
                let mut failed = None;
                for item in &list {
                    let input = ReminderLogInput {
                        id: Uuid::now_v7(),
                        kind: item.kind,
                        source_id: item.source_id,
                        item_date: item.item_date,
                        action,
                        snooze_until: until,
                        note: note.clone(),
                    };
                    if let Err(e) = save_log(&input).await {
                        failed = Some(e.message());
                        break;
                    }
                }
                busy.set(false);
                match failed {
                    Some(message) => error.set(Some(message)),
                    None => {
                        snoozing.set(false);
                        toasts.show(match action {
                            ReminderAction::Reminded => "Hatırlatıldı olarak işaretlendi.",
                            ReminderAction::Snoozed => "Hatırlatma ertelendi.",
                            ReminderAction::Skipped => "Bu dönem atlandı.",
                        });
                        on_changed.run(());
                    }
                }
            });
        },
    );

    let header = match kind {
        ReminderKind::Receivable => first.party_name.clone().unwrap_or_default(),
        _ => first.title.clone(),
    };
    let subtitle = match kind {
        ReminderKind::Receivable => None,
        ReminderKind::Cheque => first.party_name.clone(),
        ReminderKind::RecurringExpense => {
            first.party_name.clone().map(|p| format!("veresiye · {p}"))
        }
        ReminderKind::LoanInstallment => first.party_name.clone(),
    };
    let overdue = group.items.iter().any(|i| i.days_left < 0);
    let rows = group
        .items
        .iter()
        .map(|item| {
            let href = source_href(item);
            let label = match kind {
                ReminderKind::Receivable => item.title.clone(),
                _ => money(item.amount, item.currency),
            };
            let late = item.days_left < 0;
            view! {
                <li class="py-2">
                    <div class="flex items-baseline justify-between gap-3">
                        {match href {
                            Some(href) => view! { <A href=href attr:class="font-medium text-sky-800 hover:underline">{label}</A> }.into_any(),
                            None => view! { <span class="font-medium">{label}</span> }.into_any(),
                        }}
                        {(kind == ReminderKind::Receivable).then(|| view! {
                            <span class="whitespace-nowrap font-semibold tabular-nums">{money(item.amount, item.currency)}</span>
                        })}
                    </div>
                    <div class="text-sm" class=("text-red-700", late) class=("text-slate-600", !late)>
                        {due_line(item)}
                    </div>
                    {item.last.as_ref().map(|entry| view! {
                        <div class="mt-0.5 text-xs text-slate-500">{format!("Son: {}", last_text(entry))}</div>
                    })}
                </li>
            }
        })
        .collect_view();

    // Müşteriye ulaşma: mesaj, WhatsApp, arama, ekstre.
    // Yalnızca müşteriyle ilgili kalemlerde (yeni bir kaynak eklenirse kendiliğinden çıkmaz).
    let contact = matches!(kind, ReminderKind::Receivable | ReminderKind::Cheque).then(|| {
        let group = group.clone();
        let text = Signal::derive(move || message(&group, date, &company.get()));
        let phone = first.phone.clone();
        let whatsapp = {
            let phone = phone.clone();
            move || {
                phone
                    .as_deref()
                    .and_then(|p| rules::whatsapp_link(p, &text.get()))
            }
        };
        let statement = (kind == ReminderKind::Receivable)
            .then_some(first.party_id)
            .flatten()
            .map(|party| {
                let name = first.party_name.clone().unwrap_or_default();
                let url = format!(
                    "/api/v1/parties/{party}/statement.pdf?currency={}",
                    first.currency
                );
                (url, format!("ekstre-{}.pdf", file_safe(&name)), format!("Cari ekstresi · {name}"))
            });
        let copy = move |_| {
            if copy_text(&text.get_untracked()) {
                toasts.show("Mesaj kopyalandı.");
            } else {
                show_text.set(true);
                toasts.show("Kopyalanamadı; metni seçip kopyalayın.");
            }
        };
        view! {
            <div class="mt-3 flex flex-wrap gap-2">
                {move || whatsapp().map(|href| view! {
                    <a href=href target="_blank" rel="noopener" class=WHATSAPP>
                        "WhatsApp"
                    </a>
                })}
                {phone.clone().map(|p| view! {
                    <a href=rules::tel_link(&p) class=CONTACT>{format!("Ara · {p}")}</a>
                })}
                <button type="button" class=CONTACT on:click=copy>"Mesajı kopyala"</button>
                <button type="button" class=CONTACT on:click=move |_| show_text.update(|v| *v = !*v)>
                    {move || if show_text.get() { "Metni gizle" } else { "Metni gör" }}
                </button>
                {statement.map(|(url, file_name, title)| view! {
                    <SharePdf url=url.clone() file_name title class=CONTACT />
                    <a href=url target="_blank" rel="noopener" class=CONTACT>"Ekstre PDF"</a>
                })}
            </div>
            <Show when=move || show_text.get()>
                <textarea
                    readonly
                    rows="8"
                    aria-label="Mesaj metni"
                    class=format!("{INPUT} mt-2 text-sm")
                    prop:value=move || text.get()
                    on:focus=move |event| {
                        if let Some(area) = event
                            .target()
                            .and_then(|t| t.dyn_into::<leptos::web_sys::HtmlTextAreaElement>().ok())
                        {
                            area.select();
                        }
                    }
                ></textarea>
            </Show>
        }
    });

    let template_id = first.source_id;
    let period = first.period;
    let opened = Callback::new(move |_: Expense| {
        running.set(false);
        toasts.show("Masraf fişi kesildi.");
        on_changed.run(());
    });
    view! {
        <article class=CARD class=("ring-1", overdue) class=("ring-red-200", overdue)>
            <h3 class="text-lg font-semibold leading-snug">{header}</h3>
            {subtitle.map(|s| view! { <p class="text-sm text-slate-600">{s}</p> })}
            <ul class="divide-y divide-slate-100">{rows}</ul>
            {contact}
            <div class="mt-3 grid grid-cols-2 gap-2">
                {if kind == ReminderKind::RecurringExpense {
                    view! {
                        <button type="button" class=format!("{ACTION} {PRIMARY}") disabled=move || busy.get()
                            on:click=move |_| {
                                snoozing.set(false);
                                running.set(true);
                            }>
                            "Fişi kes…"
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button type="button" class=format!("{ACTION} {PRIMARY}") disabled=move || busy.get()
                            on:click=move |_| record.run((ReminderAction::Reminded, None, None))>
                            "Hatırlatıldı"
                        </button>
                    }
                    .into_any()
                }}
                <button type="button" class=format!("{ACTION} {SECONDARY}") disabled=move || busy.get()
                    on:click=move |_| {
                        running.set(false);
                        snoozing.update(|v| *v = !*v);
                    }>
                    "Ertele…"
                </button>
            </div>
            <Show when=move || snoozing.get()>
                <SnoozePanel
                    date
                    allow_skip=kind == ReminderKind::RecurringExpense
                    busy
                    on_confirm=record
                    on_close=Callback::new(move |()| snoozing.set(false))
                />
            </Show>
            {move || error.get().map(|message| view! { <p role="alert" class="mt-2 text-sm text-red-700">{message}</p> })}
        </article>
        // Fiş bölümü kartın hemen altında açılır.
        {move || {
            (running.get() && period.is_some()).then(|| view! {
                <RunPanel
                    template_id
                    period=period.unwrap_or(date)
                    on_done=opened
                    on_close=Callback::new(move |()| running.set(false))
                />
            })
        }}
    }
}

/// Erteleme: hazır günler ya da tarih, isteğe bağlı not. Giderde "Bu dönemi atla" da vardır.
#[component]
fn SnoozePanel(
    date: Date,
    allow_skip: bool,
    busy: RwSignal<bool>,
    on_confirm: Callback<(ReminderAction, Option<Date>, Option<String>)>,
    on_close: Callback<()>,
) -> impl IntoView {
    let until = RwSignal::new(iso(date + Duration::days(3)));
    let note = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let chip = move |label: &'static str, days: i64| {
        let value = iso(date + Duration::days(days));
        let current = value.clone();
        view! {
            <button
                type="button"
                class="rounded-lg px-3 py-2 text-sm font-medium"
                class=("bg-sky-700", {
                    let current = current.clone();
                    move || until.get() == current
                })
                class=("text-white", {
                    let current = current.clone();
                    move || until.get() == current
                })
                class=("bg-slate-100", move || until.get() != current)
                on:click=move |_| until.set(value.clone())
            >
                {label}
            </button>
        }
    };
    let note_value = move || Some(note.get_untracked().trim().to_owned()).filter(|n| !n.is_empty());
    let confirm = move |_| {
        let Some(day) = parse_iso(&until.get_untracked()) else {
            problem.set(Some("Günü seçin.".to_owned()));
            return;
        };
        if day < date {
            problem.set(Some("Bugün ya da sonrası olmalı.".to_owned()));
            return;
        }
        problem.set(None);
        on_confirm.run((ReminderAction::Snoozed, Some(day), note_value()));
    };
    view! {
        <div class="mt-3 space-y-3 rounded-lg bg-slate-50 p-3">
            <div class="flex flex-wrap gap-2">
                {chip("Yarın", 1)}
                {chip("3 gün sonra", 3)}
                {chip("1 hafta sonra", 7)}
            </div>
            <Field label="Yeniden hatırlatılacağı gün" error=problem>
                <input type="date" class=INPUT bind:value=until />
            </Field>
            <Field label="Not" error=no_error() hint="Ör. cuma ödeyecekmiş">
                <input type="text" class=INPUT bind:value=note maxlength="500" />
            </Field>
            <div class="grid grid-cols-2 gap-2">
                <button type="button" class=format!("{ACTION} {PRIMARY}") disabled=move || busy.get() on:click=confirm>
                    "Ertele"
                </button>
                <button type="button" class=format!("{ACTION} {SECONDARY}") on:click=move |_| on_close.run(())>
                    "Vazgeç"
                </button>
            </div>
            // Atlanan dönem arayüzden geri getirilemez: onay ister.
            {allow_skip.then(|| view! {
                <ConfirmButton
                    label="Bu dönemi atla"
                    question="Bu dönem için masraf fişi kesilmeyecek ve dönem bir daha hatırlatılmayacak. Geri alınamaz."
                    confirm="Dönemi atla"
                    class="text-sm font-medium text-red-800 hover:underline disabled:opacity-60"
                    danger=true
                    disabled=busy
                    on_confirm=Callback::new(move |()| {
                        on_confirm.run((ReminderAction::Skipped, None, note_value()))
                    })
                />
            })}
        </div>
    }
}

/// Hatırlatılmış ya da ertelenmiş, sırası sonra gelecek kalemler; "Bugüne al" geri getirir.
#[component]
fn Later(list: Vec<Reminder>, on_changed: Callback<()>) -> impl IntoView {
    if list.is_empty() {
        return ().into_any();
    }
    let total = list.len();
    let rows = list
        .into_iter()
        .map(|item| {
            let busy = RwSignal::new(false);
            let problem = RwSignal::new(None::<String>);
            let next = item
                .last
                .as_ref()
                .and_then(|l| l.next_on)
                .map(format::date)
                .unwrap_or_default();
            let who = item.last.as_ref().map(last_text).unwrap_or_default();
            let party = item.party_name.clone().filter(|_| item.kind != ReminderKind::RecurringExpense);
            let bring_back = move |_| {
                busy.set(true);
                problem.set(None);
                let input = ReminderLogInput {
                    id: Uuid::now_v7(),
                    kind: item.kind,
                    source_id: item.source_id,
                    item_date: item.item_date,
                    action: ReminderAction::Snoozed,
                    snooze_until: Some(today()),
                    note: None,
                };
                spawn_local(async move {
                    match save_log(&input).await {
                        Ok(_) => on_changed.run(()),
                        // Hata, düğmenin olduğu satırda kalır.
                        Err(e) => problem.set(Some(e.message())),
                    }
                    busy.set(false);
                });
            };
            view! {
                <li class="flex items-start justify-between gap-3 py-2">
                    <div class="min-w-0">
                        <div class="font-medium">
                            {party.map(|p| format!("{p} · ")).unwrap_or_default()}{item.title.clone()}
                        </div>
                        <div class="text-sm text-slate-600">
                            {format!("{} · sıradaki {next}", money(item.amount, item.currency))}
                        </div>
                        <div class="text-xs text-slate-500">{who}</div>
                        {move || {
                            problem
                                .get()
                                .map(|message| {
                                    view! { <p role="alert" class="mt-1 text-sm text-red-700">{message}</p> }
                                })
                        }}
                    </div>
                    <button type="button" class=format!("{CONTACT} shrink-0 whitespace-nowrap") disabled=move || busy.get() on:click=bring_back>
                        "Bugüne al"
                    </button>
                </li>
            }
        })
        .collect_view();
    view! {
        <details class=format!("{CARD} mt-5")>
            <summary class="cursor-pointer text-sm font-semibold text-slate-700">
                {format!("Ertelenen ve hatırlatılanlar ({total})")}
            </summary>
            <ul class="mt-2 divide-y divide-slate-100">{rows}</ul>
        </details>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Ana sayfa kartı ve telefon kutucuğu
// ---------------------------------------------------------------------------

/// Ana sayfadaki "Bugünkü hatırlatmalar" kartı.
#[component]
pub fn RemindersCard() -> impl IntoView {
    let list = LocalResource::new(reminders);
    view! {
        <section class="rounded-xl bg-white p-5 shadow-sm">
            <div class="flex items-baseline justify-between">
                <h2 class="font-semibold">"Bugünkü hatırlatmalar"</h2>
                <A href="/hatirlatmalar" attr:class=LINK>"Hatırlatmalar"</A>
            </div>
            {move || {
                let data = list.get().and_then(Result::ok)?;
                // Vadesi geçen alacaklar "Vadesi geçen alacaklar" kartında: aynı satır iki kartta
                // görünmesin.
                let late = |r: &Reminder| r.kind == ReminderKind::Receivable && r.days_left < 0;
                let overdue = data.today.iter().filter(|r| late(r)).count();
                let shown: Vec<&Reminder> = data.today.iter().filter(|r| !late(r)).collect();
                let overdue_note = (overdue > 0).then(|| view! {
                    <p class="mt-2 text-xs text-slate-500">
                        {format!("Vadesi geçen {overdue} alacak \"Vadesi geçen alacaklar\" kartında.")}
                    </p>
                });
                if shown.is_empty() {
                    let text = if overdue > 0 {
                        "Bugün hatırlatılacak başka bir şey yok."
                    } else {
                        "Bugün hatırlatılacak bir şey yok."
                    };
                    return Some(view! {
                        <p class="mt-2 text-sm text-slate-500">{text}</p>
                        {overdue_note}
                    }.into_any());
                }
                let count = |kind: ReminderKind| shown.iter().filter(|r| r.kind == kind).count();
                let summary = [
                    (count(ReminderKind::Receivable), "alacak"),
                    (count(ReminderKind::Cheque), "çek"),
                    (count(ReminderKind::RecurringExpense), "gider"),
                    (count(ReminderKind::LoanInstallment), "kredi taksiti"),
                ]
                .into_iter()
                .filter(|(n, _)| *n > 0)
                .map(|(n, what)| format!("{n} {what}"))
                .collect::<Vec<_>>()
                .join(" · ");
                Some(view! {
                    <p class="mt-1 text-sm text-slate-600">{summary}</p>
                    <ul class="mt-2 divide-y divide-slate-100 text-sm">
                        {shown.into_iter().take(6).map(|r| {
                            let label = match (&r.party_name, r.kind) {
                                (Some(party), ReminderKind::Receivable | ReminderKind::Cheque) => format!("{party} · {}", r.title),
                                _ => r.title.clone(),
                            };
                            let late = r.days_left < 0;
                            // Satır kendi belgesini (fatura, çek, şablon, kredi) açar.
                            let name = match source_href(r) {
                                Some(href) => view! {
                                    <A href=href attr:class="text-slate-900 underline decoration-slate-300 underline-offset-2 hover:text-sky-800 hover:decoration-sky-800">{label}</A>
                                }.into_any(),
                                None => view! { <span>{label}</span> }.into_any(),
                            };
                            view! {
                                <li class="flex justify-between gap-3 py-1.5">
                                    <span class="min-w-0 break-words">{name}</span>
                                    <span class="whitespace-nowrap tabular-nums" class=("text-red-700", late)>
                                        {format!("{} · {}", money(r.amount, r.currency), days_text(r.days_left))}
                                    </span>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    {overdue_note}
                }
                .into_any())
            }}
        </section>
    }
}

// ---------------------------------------------------------------------------
// Firma ayarları: kural
// ---------------------------------------------------------------------------

/// Firma ayarları formundaki hatırlatma kuralı alanları.
#[derive(Clone, Copy)]
pub struct RuleFields {
    receivable: RwSignal<String>,
    repeat: RwSignal<String>,
    cheque: RwSignal<String>,
    recurring: RwSignal<String>,
}

impl RuleFields {
    pub fn new(rules: &ReminderRules) -> Self {
        Self {
            receivable: RwSignal::new(rules.receivable_days_before.to_string()),
            repeat: RwSignal::new(rules.overdue_repeat_days.to_string()),
            cheque: RwSignal::new(rules.cheque_days_before.to_string()),
            recurring: RwSignal::new(rules.recurring_days_before.to_string()),
        }
    }

    /// Alanları okur; okunamayan alanın hatası `client`'a eklenir.
    pub fn read(self, client: &mut ClientErrors) -> ReminderRules {
        let mut day = |field: &str, value: RwSignal<String>| {
            let text = value.get_untracked();
            match client.whole(field, &text) {
                Some(n) => n,
                None => {
                    client.add(field, "Gün sayısını yazın (0 da olabilir).");
                    0
                }
            }
        };
        ReminderRules {
            receivable_days_before: day("receivable_days_before", self.receivable),
            overdue_repeat_days: day("overdue_repeat_days", self.repeat),
            cheque_days_before: day("cheque_days_before", self.cheque),
            recurring_days_before: day("recurring_days_before", self.recurring),
        }
    }

    pub fn view(self, errors: FormErrors) -> impl IntoView {
        view! {
            <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                <h2 class="font-semibold">"Vade hatırlatmaları"</h2>
                <p class="text-sm text-slate-600">
                    "Hatırlatmalar programda görünür (ana sayfa, Hatırlatmalar); müşteriye kendiliğinden mesaj gitmez."
                </p>
                <div class="grid gap-4 sm:grid-cols-2">
                    <TextField label="Alacak: vadesine kaç gün kala" value=self.receivable errors
                        field="receivable_days_before" input_mode="numeric" numeric=true hint="0: vade günü" />
                    <TextField label="Vadesi geçince kaç günde bir" value=self.repeat errors
                        field="overdue_repeat_days" input_mode="numeric" numeric=true
                        hint="Vade günü ve sonra bu aralıkla; 0: yeniden hatırlatma yok" />
                    <TextField label="Çek: vadesine kaç gün kala" value=self.cheque errors
                        field="cheque_days_before" input_mode="numeric" numeric=true hint="Portföydeki alınan çekler" />
                    <TextField label="Tekrarlayan gider: kaç gün önce" value=self.recurring errors
                        field="recurring_days_before" input_mode="numeric" numeric=true hint="Kira, elektrik gibi şablonlar" />
                </div>
            </section>
        }
    }
}
