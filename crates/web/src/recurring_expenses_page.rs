//! Tekrarlayan giderler (Faz 5 3.2): giderler sayfasının "Tekrarlayan" sekmesi (şablon listesi,
//! ekleme, düzenleme, pasife alma) ve bir dönemin masraf fişini kesen bölüm (`RunPanel`;
//! hatırlatmalardan da açılır). Formlar pencere değildir: "Yeni şablon" düğmesinin ya da
//! şablonun satırının altında açılır. Fiş kesilince kesinleşir; tutar her dönem düzeltilebilir.

use dirhem_api_types::{
    Expense, Frequency, MoneyAccount, Permission, RecurringExpense, RecurringExpenseInput,
    RecurringExpenseRun,
};
use dirhem_domain::reminders::period_label;
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;
use uuid::Uuid;

use crate::api::{self, ApiError, PartyRole, get, post, put};
use crate::api_money;
use crate::expenses_page::usual_currency;
use crate::money_ui::{
    AccountSelect, CurrencySelect, PartyChoice, PartyPicker, SMALL_BUTTON, amount, amount_text,
    fix_summary, iso, money, no_error, parse_iso, today,
};
use crate::ui::{
    ActionIcon, Badge, CARD_LIST, Checkbox, ClientErrors, EmptyState, ErrorAlert, Field,
    FormActions, FormErrors, INPUT, IconButton, LoadError, NOTE_BOX, PRIMARY_BUTTON, Panel,
    SECONDARY_BUTTON, Toasts, can, show_save_error,
};

pub async fn templates() -> Result<Vec<RecurringExpense>, ApiError> {
    get("/api/v1/recurring-expenses").await
}

pub async fn template(id: Uuid) -> Result<RecurringExpense, ApiError> {
    get(&format!("/api/v1/recurring-expenses/{id}")).await
}

async fn save_template(
    id: Uuid,
    input: &RecurringExpenseInput,
) -> Result<RecurringExpense, ApiError> {
    put(&format!("/api/v1/recurring-expenses/{id}"), input).await
}

async fn open_expense(id: Uuid, request: &RecurringExpenseRun) -> Result<Expense, ApiError> {
    post(&format!("/api/v1/recurring-expenses/{id}/expense"), request).await
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// "Aylık · ayın 5'i".
fn schedule_text(input: &RecurringExpenseInput) -> String {
    format!(
        "{} · ayın {}. günü",
        input.frequency.label(),
        input.day_of_month
    )
}

fn payment_text(template: &RecurringExpense) -> String {
    template
        .money_account_name
        .clone()
        .or_else(|| {
            template
                .payee_name
                .clone()
                .map(|p| format!("veresiye · {p}"))
        })
        .unwrap_or_default()
}

fn estimated_gross(input: &RecurringExpenseInput) -> Decimal {
    let vat = input
        .vat_amount
        .unwrap_or_else(|| round2(input.net_amount * input.vat_percent / Decimal::ONE_HUNDRED));
    input.net_amount + vat
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// Açık bölüm: listede aynı anda yalnızca biri.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// Yeni şablon formu ("Yeni şablon" düğmesinin altında).
    New,
    /// Şablonun formu (satırının altında).
    Edit(Uuid),
    /// Şablonun bir döneminin fişi (satırının altında).
    Run(Uuid, Date),
}

/// Giderler sayfasının "Tekrarlayan" sekmesi.
#[component]
pub fn RecurringExpenses() -> impl IntoView {
    let can_edit = can(Permission::CardWrite);
    let rows = LocalResource::new(templates);
    let open = RwSignal::new(None::<Open>);
    let toasts = expect_context::<Toasts>();
    let close = Callback::new(move |()| open.set(None));
    let saved = Callback::new(move |()| {
        open.set(None);
        rows.refetch();
    });
    let cut = Callback::new(move |expense: Expense| {
        open.set(None);
        rows.refetch();
        toasts.show(format!(
            "Masraf fişi kesildi: {}",
            expense.input.description
        ));
    });
    view! {
        <div class="mt-4 flex flex-wrap items-start justify-between gap-3">
            <p class="min-w-0 max-w-2xl flex-1 basis-64 text-sm text-slate-600">
                "Kira, elektrik gibi her dönem tekrarlanan giderlerin şablonları. Dönemi gelen şablon \
                 Hatırlatmalar'da görünür; \"Fişi kes…\" o dönemin masraf fişini keser (tutar o sırada \
                 düzeltilebilir)."
            </p>
            <Show when=move || can_edit.get()>
                <button type="button" class=PRIMARY_BUTTON on:click=move |_| open.set(Some(Open::New))>
                    "Yeni şablon"
                </button>
            </Show>
        </div>
        // Yeni şablon formu düğmenin altında açılır.
        <Show when=move || open.get() == Some(Open::New)>
            <TemplateForm current=None on_saved=saved on_close=close />
        </Show>
        {move || {
            let list = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                let hint = if can_edit.get() {
                    "Kira, elektrik gibi her dönem gelen bir gider için \"Yeni şablon\"a basın; dönemi gelince Hatırlatmalar'da görünür."
                } else {
                    "Şablon eklemek için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir."
                };
                return view! { <EmptyState text="Henüz tekrarlayan gider şablonu yok." hint=hint /> }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Tekrarlayan gider şablonları">
                    {list
                        .into_iter()
                        .map(|template| {
                            view! { <TemplateRow template open can_edit on_saved=saved on_cut=cut /> }
                        })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Listedeki şablon: solda gider, dönem ve sıradaki fiş; sağda tutar ve işlemler. "Fişi kes…"
/// ve "Düzenle" bölümü satırın altında açar.
#[component]
fn TemplateRow(
    template: RecurringExpense,
    open: RwSignal<Option<Open>>,
    can_edit: Signal<bool>,
    on_saved: Callback<()>,
    on_cut: Callback<Expense>,
) -> impl IntoView {
    let id = template.id;
    let active = template.input.is_active;
    let next = template.next_period.zip(template.next_due);
    let next_text = match (active, next) {
        (false, _) => "Pasif: hatırlatılmaz.".to_owned(),
        (true, Some((period, due))) => format!(
            "Sıradaki: {} · {}",
            period_label(template.input.frequency, period),
            format::date(due)
        ),
        (true, None) => "Sıradaki dönem yok.".to_owned(),
    };
    let last = template.last_expense.as_ref().map(|last| {
        format!(
            "son fiş {} · {}",
            format::date(last.expense_date),
            money(last.gross_amount, template.input.currency)
        )
    });
    let details = [
        Some(template.category_name.clone()),
        Some(schedule_text(&template.input)),
        Some(payment_text(&template)).filter(|p| !p.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let close = Callback::new(move |()| open.set(None));
    // Bu satırın açık bölümü; başka satırdaki açılıp kapanma bunu yeniden kurmaz.
    let mine = Memo::new(move |_| {
        open.get()
            .filter(|open| matches!(open, Open::Edit(t) | Open::Run(t, _) if *t == id))
    });
    let current = template.clone();
    view! {
        <li class="rounded-xl bg-white px-4 py-3 shadow-sm">
            <div class="flex flex-wrap items-start gap-x-4 gap-y-2">
                <div class="min-w-0 flex-1 basis-64 break-words" class=("opacity-60", !active)>
                    <span class="font-medium">{template.input.description.clone()}</span>
                    {(!active).then(|| view! { <Badge text="pasif" /> })}
                    <p class="mt-0.5 text-xs text-slate-500">{details}</p>
                    <p class="mt-0.5 text-sm text-slate-700">{next_text}</p>
                    {last.map(|last| view! { <p class="text-xs text-slate-500">{last}</p> })}
                </div>
                <div class="ml-auto flex flex-col items-end gap-2">
                    <p class="whitespace-nowrap font-semibold tabular-nums" class=("opacity-60", !active)>
                        {money(estimated_gross(&template.input), template.input.currency)}
                    </p>
                    <div class="flex flex-wrap items-center justify-end gap-2">
                        {next
                            .filter(|_| active)
                            .map(|(period, _)| {
                                view! {
                                    <button
                                        type="button"
                                        class=SMALL_BUTTON
                                        on:click=move |_| open.set(Some(Open::Run(id, period)))
                                    >
                                        "Fişi kes…"
                                    </button>
                                }
                            })}
                        <Show when=move || can_edit.get()>
                            <IconButton
                                icon=ActionIcon::Edit
                                label="Düzenle"
                                on_click=Callback::new(move |()| open.set(Some(Open::Edit(id))))
                            />
                        </Show>
                    </div>
                </div>
            </div>
            {move || match mine.get() {
                Some(Open::Run(template_id, period)) => {
                    view! { <RunPanel template_id period on_done=on_cut on_close=close /> }.into_any()
                }
                Some(Open::Edit(_)) => {
                    view! { <TemplateForm current=Some(current.clone()) on_saved on_close=close /> }
                        .into_any()
                }
                _ => ().into_any(),
            }}
        </li>
    }
}

// ---------------------------------------------------------------------------
// Şablon formu
// ---------------------------------------------------------------------------

/// Şablon ekleme ve düzenleme formu: düğmenin ya da satırın altında açılan bölüm.
#[component]
fn TemplateForm(
    current: Option<RecurringExpense>,
    on_saved: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let categories = LocalResource::new(api_money::expense_categories);
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let account_list =
        Signal::derive(move || accounts.get().and_then(Result::ok).unwrap_or_default());
    let id = current.as_ref().map_or_else(Uuid::now_v7, |t| t.id);
    let input = current.as_ref().map(|t| t.input.clone());
    let text = |value: Option<String>| RwSignal::new(value.unwrap_or_default());

    let description = text(input.as_ref().map(|i| i.description.clone()));
    let category = RwSignal::new(input.as_ref().map(|i| i.category_id));
    let on_credit = RwSignal::new(input.as_ref().is_some_and(|i| i.payee_id.is_some()));
    let account = RwSignal::new(input.as_ref().and_then(|i| i.money_account_id));
    let supplier = RwSignal::new(current.as_ref().and_then(|t| {
        Some(PartyChoice {
            id: t.input.payee_id?,
            name: t.payee_name.clone().unwrap_or_default(),
            currency: None,
        })
    }));
    let currency = RwSignal::new(input.as_ref().map_or(Currency::Try, |i| i.currency));
    // Yeni şablonda para birimi etkin hesapların para birimiyle başlar; kullanıcı seçtiyse
    // dokunulmaz.
    let currency_chosen = RwSignal::new(input.is_some());
    Effect::new(move |_| {
        let list = account_list.get();
        if !currency_chosen.get_untracked()
            && let Some(usual) = usual_currency(&list)
        {
            currency.set(usual);
        }
    });
    let net = text(input.as_ref().map(|i| amount_text(i.net_amount)));
    // Masraf fişi gibi %20 ile başlar.
    let vat_percent = RwSignal::new(
        input
            .as_ref()
            .map_or_else(|| "20".to_owned(), |i| format::percent(i.vat_percent)),
    );
    let vat_amount = text(input.as_ref().and_then(|i| i.vat_amount.map(amount_text)));
    let vat_deductible = RwSignal::new(input.as_ref().is_none_or(|i| i.vat_deductible));
    let frequency = RwSignal::new(input.as_ref().map_or(Frequency::Monthly, |i| i.frequency));
    // Kira, fatura gibi giderler çoğunlukla ayın başında: 1 ile başlar.
    let day = RwSignal::new(
        input
            .as_ref()
            .map_or_else(|| "1".to_owned(), |i| i.day_of_month.to_string()),
    );
    let starts_on = RwSignal::new(iso(input.as_ref().map_or_else(today, |i| i.starts_on)));
    let ends_on = text(input.as_ref().and_then(|i| i.ends_on.map(iso)));
    let active = RwSignal::new(input.as_ref().is_none_or(|i| i.is_active));
    let notes = text(input.as_ref().and_then(|i| i.notes.clone()));

    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        // Bütün hatalar bir seferde: her biri kendi alanının altında. Okunamayan KDV sıfır
        // sayılmaz, hata olur.
        let mut client = ClientErrors::default();
        let description_text = description.get_untracked().trim().to_owned();
        if description_text.is_empty() {
            client.add("description", "Açıklamayı yazın. Örnek: Dükkân kirası");
        }
        let category_id = category.get_untracked();
        if category_id.is_none() {
            client.add("category_id", "Kategoriyi seçin.");
        }
        let net_amount = client.decimal("net_amount", &net.get_untracked());
        if net_amount.is_none() {
            client.add("net_amount", "Tutarı yazın. Örnek: 1.234,56");
        }
        let percent = client
            .decimal("vat_percent", &vat_percent.get_untracked())
            .unwrap_or_default();
        let vat = client.decimal("vat_amount", &vat_amount.get_untracked());
        let start = parse_iso(&starts_on.get_untracked());
        if start.is_none() {
            client.add("starts_on", "Başlangıç gününü seçin.");
        }
        let day_of_month = day
            .get_untracked()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|d| (1..=31).contains(d));
        if day_of_month.is_none() {
            client.add("day_of_month", "Ayın gününü 1 ile 31 arasında yazın.");
        }
        let ends_text = ends_on.get_untracked();
        let ends = parse_iso(&ends_text);
        if ends.is_none() && !ends_text.trim().is_empty() {
            client.add("ends_on", "Bitiş gününü seçin ya da boş bırakın.");
        }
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
                    "Ödenecek kasa ya da banka hesabını seçin.",
                );
            }
            (None, chosen)
        };
        let (Some(category_id), Some(net_amount), Some(start), Some(day_of_month), true) = (
            category_id,
            net_amount,
            start,
            day_of_month,
            client.is_empty(),
        ) else {
            general.set(Some(fix_summary(client.0.len())));
            errors.set(client.0);
            return;
        };
        let request = RecurringExpenseInput {
            category_id,
            description: description_text,
            payee_id,
            money_account_id,
            currency: currency.get_untracked(),
            net_amount,
            vat_percent: percent,
            vat_amount: vat,
            vat_deductible: vat_deductible.get_untracked(),
            frequency: frequency.get_untracked(),
            day_of_month,
            starts_on: start,
            ends_on: ends,
            is_active: active.get_untracked(),
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        busy.set(true);
        general.set(None);
        errors.clear();
        spawn_local(async move {
            match save_template(id, &request).await {
                Ok(_) => {
                    toasts.show("Şablon kaydedildi.");
                    on_saved.run(());
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    // Alan hataları alanların altında; kutu kaç yerde olduğunu söyler.
                    let count = e.field_errors().len();
                    if count > 0 {
                        general.set(Some(fix_summary(count)));
                    }
                }
            }
            busy.set(false);
        });
    };

    let creating = current.is_none();
    let title = if creating {
        "Yeni şablon"
    } else {
        "Şablonu düzenle"
    };
    view! {
        <Panel title=title.to_owned() on_close>
            <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
                <div class="grid gap-4 sm:grid-cols-2">
                    <Field label="Açıklama" error=errors.get("description") class="sm:col-span-2">
                        <input type="text" class=INPUT bind:value=description aria-invalid=errors.invalid("description")
                            placeholder="Ör. Dükkân kirası" maxlength="150" />
                    </Field>
                    <Field label="Kategori" error=errors.get("category_id")>
                        <select class=INPUT aria-invalid=errors.invalid("category_id")
                            on:change=move |event| category.set(event_target_value(&event).parse().ok())>
                            <option value="">"Seçin"</option>
                            {move || {
                                categories
                                    .get()
                                    .and_then(Result::ok)
                                    .unwrap_or_default()
                                    .into_iter()
                                    .filter(|c| c.input.is_active || category.get_untracked() == Some(c.id))
                                    .map(|c| {
                                        let selected = category.get_untracked() == Some(c.id);
                                        view! { <option value=c.id.to_string() selected=selected>{c.input.name}</option> }
                                    })
                                    .collect_view()
                            }}
                        </select>
                    </Field>
                    <Field label="Ödeme" error=no_error()>
                        <select class=INPUT on:change=move |event| on_credit.set(event_target_value(&event) == "credit")>
                            <option value="cash" selected=move || !on_credit.get()>"Peşin (kasa/banka)"</option>
                            <option value="credit" selected=move || on_credit.get()>"Veresiye (tedarikçiye borç)"</option>
                        </select>
                    </Field>
                    <div on:change=move |_| currency_chosen.set(true)>
                        <CurrencySelect label="Para birimi" selected=currency />
                    </div>
                    <Show
                        when=move || on_credit.get()
                        fallback=move || view! {
                            <AccountSelect
                                label="Ödenecek hesap"
                                accounts=account_list
                                selected=account
                                filter=Callback::new(move |a: MoneyAccount| a.fields.currency == currency.get())
                                error=errors.get("money_account_id")
                            />
                        }
                    >
                        <PartyPicker label="Tedarikçi" role=PartyRole::Supplier selected=supplier error=errors.get("payee_id") />
                    </Show>
                    <Field label="Tutar (KDV hariç)" error=errors.get("net_amount") hint="Her dönem fişte düzeltilebilir">
                        <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums") bind:value=net
                            aria-invalid=errors.invalid("net_amount") placeholder="0,00" />
                    </Field>
                    <div class="grid grid-cols-2 gap-2">
                        <Field label="KDV %" error=errors.get("vat_percent")>
                            <input type="text" inputmode="decimal" class=format!("{INPUT} text-right") bind:value=vat_percent
                                aria-invalid=errors.invalid("vat_percent") />
                        </Field>
                        <Field label="KDV tutarı" error=errors.get("vat_amount") hint="Boşsa hesaplanır">
                            <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums") bind:value=vat_amount
                                aria-invalid=errors.invalid("vat_amount") />
                        </Field>
                    </div>
                    <Field label="Dönem" error=no_error()>
                        <select class=INPUT on:change=move |event| {
                            let value = event_target_value(&event);
                            if let Some(f) = Frequency::from_db(&value) {
                                frequency.set(f);
                            }
                        }>
                            {Frequency::ALL
                                .into_iter()
                                .map(|f| view! {
                                    <option value=f.as_str() selected=move || frequency.get() == f>{f.label()}</option>
                                })
                                .collect_view()}
                        </select>
                    </Field>
                    <Field label="Ayın kaçında" error=errors.get("day_of_month") hint="Ay kısaysa ayın son günü">
                        <input type="text" inputmode="numeric" class=format!("{INPUT} text-right tabular-nums") bind:value=day
                            aria-invalid=errors.invalid("day_of_month") />
                    </Field>
                    <Field label="Başlangıç" error=errors.get("starts_on") hint="Üç aylık ve yıllıkta dönemler bu aydan sayılır">
                        <input type="date" class=INPUT bind:value=starts_on aria-invalid=errors.invalid("starts_on") />
                    </Field>
                    <Field label="Bitiş" error=errors.get("ends_on") hint="Boşsa süresiz">
                        <input type="date" class=INPUT bind:value=ends_on aria-invalid=errors.invalid("ends_on") />
                    </Field>
                    <Field label="Not" error=errors.get("notes") class="sm:col-span-2">
                        <input type="text" class=INPUT bind:value=notes />
                    </Field>
                    <label class="flex items-center gap-2 text-sm">
                        <input
                            type="checkbox"
                            class="h-4 w-4 rounded border-slate-300"
                            prop:checked=move || !vat_deductible.get()
                            on:change=move |event| vat_deductible.set(!event_target_checked(&event))
                        />
                        "KDV indirilmez (gidere eklenir)"
                    </label>
                    <Show when=move || !creating>
                        <Checkbox
                            label="Aktif"
                            checked=active
                            hint="(pasif şablon hatırlatılmaz; eski fişleri durur)"
                        />
                    </Show>
                </div>
                <ErrorAlert message=general />
                <FormActions busy on_cancel=on_close />
            </form>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Dönemin fişi
// ---------------------------------------------------------------------------

/// Şablonun bir döneminin masraf fişini kesen bölüm: sayfanın içinde, şablonun satırının ya da
/// hatırlatma kartının altında açılır. Tutar, KDV, tarih ve belge no düzeltilebilir; "Fişi kes"
/// fişi kaydeder ve kesinleştirir.
#[component]
pub fn RunPanel(
    template_id: Uuid,
    /// Dönemin ilk günü.
    period: Date,
    on_done: Callback<Expense>,
    on_close: Callback<()>,
) -> impl IntoView {
    let loaded = LocalResource::new(move || template(template_id));
    view! {
        <Panel title="Masraf fişini kes".to_owned() on_close>
            {move || match loaded.get() {
                None => view! { <p class="px-5 py-4 text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(e)) => {
                    view! { <p role="alert" class="px-5 py-4 text-red-700">{e.message()}</p> }.into_any()
                }
                Some(Ok(t)) => view! { <RunForm template=t period on_done on_close /> }.into_any(),
            }}
        </Panel>
    }
}

#[component]
fn RunForm(
    template: RecurringExpense,
    period: Date,
    on_done: Callback<Expense>,
    on_close: Callback<()>,
) -> impl IntoView {
    let template_id = template.id;
    let input = template.input.clone();
    let code = input.currency;
    let schedule = dirhem_domain::reminders::Schedule {
        frequency: input.frequency,
        day_of_month: input.day_of_month,
        starts_on: input.starts_on,
        ends_on: input.ends_on,
    };
    let due = schedule.occurrence(period).map(|o| o.due);
    // Kayıt günü: giderin günü geçtiyse o gün, gelmediyse bugün.
    let default_date = due.map_or_else(today, |due| due.min(today()));
    let date = RwSignal::new(iso(default_date));
    let net = RwSignal::new(amount_text(input.net_amount));
    let vat_percent = RwSignal::new(format::percent(input.vat_percent));
    let vat_amount = RwSignal::new(input.vat_amount.map(amount_text).unwrap_or_default());
    let document_no = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let expense_id = Uuid::now_v7();
    let label = period_label(input.frequency, period);

    let computed_vat = move || {
        let net = amount(&net.get())?;
        let percent = amount(&vat_percent.get()).unwrap_or_default();
        Some(round2(net * percent / Decimal::ONE_HUNDRED))
    };
    let gross = move || {
        let net = amount(&net.get())?;
        Some(
            net + amount(&vat_amount.get())
                .or_else(computed_vat)
                .unwrap_or_default(),
        )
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
        let net_amount = client.decimal("net_amount", &net.get_untracked());
        if net_amount.is_none() {
            client.add("net_amount", "Tutarı yazın (örnek: 1.234,56).");
        }
        let percent = client
            .decimal("vat_percent", &vat_percent.get_untracked())
            .unwrap_or_default();
        let vat = client.decimal("vat_amount", &vat_amount.get_untracked());
        let (Some(expense_date), Some(net_amount), true) =
            (expense_date, net_amount, client.is_empty())
        else {
            general.set(None);
            errors.set(client.0);
            return;
        };
        let request = RecurringExpenseRun {
            expense_id,
            period,
            expense_date,
            net_amount,
            vat_percent: percent,
            vat_amount: vat,
            document_no: Some(document_no.get_untracked().trim().to_owned())
                .filter(|d| !d.is_empty()),
            notes: Some(notes.get_untracked().trim().to_owned()).filter(|n| !n.is_empty()),
        };
        busy.set(true);
        general.set(None);
        errors.clear();
        spawn_local(async move {
            match open_expense(template_id, &request).await {
                Ok(expense) => on_done.run(expense),
                Err(e) => show_save_error(&e, errors, general, None),
            }
            busy.set(false);
        });
    };
    let payment = payment_text(&template);
    view! {
        <form novalidate class="space-y-4 px-5 py-4" on:submit=submit>
            <div class="text-sm">
                <p class="text-base font-semibold">{format!("{} · {label}", input.description)}</p>
                <p class="text-slate-600">
                    {format!("{} · {payment}", template.category_name)}
                    {due.map(|d| format!(" · gider günü {}", format::date(d)))}
                </p>
            </div>
            <div class="grid gap-4 sm:grid-cols-2">
                <Field label="Tarih" error=errors.get("expense_date")>
                    <input type="date" class=INPUT bind:value=date />
                </Field>
                <Field label="Belge no" error=errors.get("document_no")>
                    <input type="text" class=INPUT bind:value=document_no />
                </Field>
                <Field label=if code == Currency::Try { "Tutar (KDV hariç, TL)" } else { "Tutar (KDV hariç)" } error=errors.get("net_amount")>
                    <input type="text" inputmode="decimal" class=format!("{INPUT} text-right tabular-nums") bind:value=net />
                </Field>
                <div class="grid grid-cols-2 gap-2">
                    <Field label="KDV %" error=errors.get("vat_percent")>
                        <input type="text" inputmode="decimal" class=format!("{INPUT} text-right") bind:value=vat_percent />
                    </Field>
                    <Field label="KDV tutarı" error=errors.get("vat_amount") hint="Boşsa hesaplanır">
                        <input
                            type="text"
                            inputmode="decimal"
                            class=format!("{INPUT} text-right tabular-nums")
                            bind:value=vat_amount
                            placeholder=move || computed_vat().map(|v| format::decimal(v, 2)).unwrap_or_default()
                        />
                    </Field>
                </div>
                <Field label="Not" error=errors.get("notes") class="sm:col-span-2">
                    <input type="text" class=INPUT bind:value=notes />
                </Field>
            </div>
            <p class="text-right text-sm font-semibold">
                {move || gross().map(|g| format!("Toplam: {}", money(g, code)))}
            </p>
            <p class="text-xs text-slate-500">
                "Fiş kesilince kesinleşir ve değiştirilemez; yanlışsa iptal edilip yeniden kesilir."
            </p>
            <ErrorAlert message=general />
            <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Kesiliyor…" } else { "Fişi kes" }}
                </button>
            </div>
        </form>
    }
}
