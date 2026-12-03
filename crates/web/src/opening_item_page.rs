//! Açılış kalemi (`/acilis-kalemi/{id}`): geçiş gününde devralınan bir açık alacak ya da borç.
//! Cari sayfasındaki "Son işlemler"den, ekstreden ve tahsilat/ödeme sayfasından açılır. Kalem
//! burada kontrol edilir. Ayarları değiştirebilen kullanıcı belge bilgisini, para birimini ve
//! tutarı düzeltir ya da kalemi siler; ötekiler yalnız okur. Kaydedince carinin sayfası açılır:
//! düzeltmenin bakiyeye etkisi orada görünür.

use dirhem_api_types::{OpeningDirection, OpeningItemDetail, OpeningItemEdit, Permission};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use uuid::Uuid;

use crate::api_month;
use crate::history::CardHistory;
use crate::money_ui::{CurrencySelect, iso, money, parse_iso};
use crate::ui::{
    AccountantNote, ClientErrors, ConfirmButton, ErrorAlert, FormActions, FormErrors, LEAD,
    LoadError, TextField, Toasts, can, optional_text, show_save_error,
};

/// Metin bağlantısı.
const LINK: &str = "font-medium text-sky-800 hover:underline";

#[component]
pub fn OpeningItemPage() -> impl IntoView {
    let location = use_location();
    let id = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/acilis-kalemi/")
                .and_then(|rest| rest.trim_end_matches('/').parse::<Uuid>().ok())
        })
    });
    let item = LocalResource::new(move || {
        let id = id.get();
        async move {
            match id {
                Some(id) => api_month::opening_item(id).await.map(Some),
                None => Ok(None),
            }
        }
    });
    move || {
        match item.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(error)) => view! {
            <LoadError message=error.message() />
            <A href="/cariler" attr:class=format!("mt-2 inline-block text-sm {LINK}")>"← Cariler"</A>
        }
        .into_any(),
        Some(Ok(None)) => view! { <p class="text-slate-600">"Açılış kalemi bulunamadı."</p> }.into_any(),
        Some(Ok(Some(item))) => view! { <ItemView item /> }.into_any(),
    }
    }
}

/// "GEC-0042 · 510,40 TRY": bildirim ve onay sorusundaki ad.
fn label(doc_no: Option<&str>, amount: &str) -> String {
    match doc_no {
        Some(no) => format!("{no} · {amount}"),
        None => amount.to_owned(),
    }
}

#[component]
fn ItemView(item: OpeningItemDetail) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_edit = can(Permission::SettingsEdit);
    let id = item.id;
    let party_href = format!("/cariler/{}", item.party_id);
    let receivable = item.direction == OpeningDirection::Receivable;
    let paid = !item.payments.is_empty();

    let doc_no = RwSignal::new(item.doc_no.clone().unwrap_or_default());
    let doc_date = RwSignal::new(iso(item.doc_date));
    let due_date = RwSignal::new(iso(item.due_date));
    let currency = RwSignal::new(item.currency);
    let amount = RwSignal::new(format::decimal(item.amount, 2));
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let delete_error = RwSignal::new(None::<String>);
    let deleting = RwSignal::new(false);

    let to_party = {
        let navigate = navigate.clone();
        let href = party_href.clone();
        Callback::new(move |()| navigate(&href, Default::default()))
    };
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        let mut client = ClientErrors::default();
        let document = parse_iso(&doc_date.get_untracked());
        if document.is_none() {
            client.add("doc_date", "Belge tarihini seçin.");
        }
        let due = parse_iso(&due_date.get_untracked());
        if due.is_none() {
            client.add("due_date", "Vadeyi seçin.");
        }
        let value = client.decimal("amount", &amount.get_untracked());
        if value.is_none() {
            client.add("amount", "Tutarı yazın (örnek: 1.234,56).");
        }
        let (Some(document), Some(due), Some(value), true) =
            (document, due, value, client.is_empty())
        else {
            errors.set(client.0);
            return;
        };
        let input = OpeningItemEdit {
            doc_no: optional_text(&doc_no.get_untracked()),
            doc_date: document,
            due_date: due,
            currency: currency.get_untracked(),
            amount: value,
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api_month::edit_opening_item(id, &input).await {
                Ok(saved) => {
                    toasts.show(format!(
                        "Açılış kalemi kaydedildi: {}",
                        label(
                            saved.doc_no.as_deref(),
                            &money(saved.amount, saved.currency)
                        )
                    ));
                    to_party.run(());
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };

    let name = label(item.doc_no.as_deref(), &money(item.amount, item.currency));
    let question = format!(
        "\"{name}\" açılış kalemi silinsin mi? Carinin {} bu tutar kadar azalır. Silme geri \
         alınmaz.",
        if receivable {
            "bize borcu"
        } else {
            "hesabındaki borcumuz"
        }
    );
    let remove = Callback::new(move |()| {
        deleting.set(true);
        delete_error.set(None);
        let name = name.clone();
        spawn_local(async move {
            match api_month::delete_opening_item(id).await {
                Ok(()) => {
                    toasts.show(format!("Açılış kalemi silindi: {name}"));
                    to_party.run(());
                }
                Err(e) => {
                    delete_error.set(Some(e.message()));
                    deleting.set(false);
                }
            }
        });
    });

    let title = match &item.doc_no {
        Some(no) => format!("Açılış kalemi {no}"),
        None => "Açılış kalemi".to_owned(),
    };
    let lead = if receivable {
        "Geçiş gününde devralınan alacak: cari bu tutarı bize borçludur. Para birimi ya da tutar yanlışsa burada düzeltin."
    } else {
        "Geçiş gününde devralınan borç: biz bu tutarı cariye borçluyuz. Para birimi ya da tutar yanlışsa burada düzeltin."
    };
    let fact = |label: &'static str, value: AnyView| {
        view! {
            <div>
                <dt class="text-xs text-slate-500">{label}</dt>
                <dd class="break-words">{value}</dd>
            </div>
        }
    };
    let payments = item.payments.clone();
    let item_currency = item.currency;
    view! {
        <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">{title}</h1>
            <A href=party_href.clone() attr:class=format!("text-sm {LINK}")>
                {format!("← {}", item.party_name)}
            </A>
        </div>
        <p class=LEAD>{lead}</p>

        <section class="mt-4 max-w-3xl rounded-xl bg-white p-4 shadow-sm sm:p-5" aria-label="Kalemin özeti">
            <dl class="grid grid-cols-2 gap-4 text-sm sm:grid-cols-4">
                {fact(
                    "Cari",
                    view! { <A href=party_href.clone() attr:class=LINK>{item.party_name.clone()}</A> }.into_any(),
                )}
                {fact("Tür", (if receivable { "Alacağımız" } else { "Borcumuz" }).into_any())}
                {fact(
                    "Açık tutar",
                    view! { <span class="tabular-nums">{money(item.open_amount, item.currency)}</span> }.into_any(),
                )}
                {fact(
                    "Açılış günü",
                    item.opened_on.map_or_else(|| "—".to_owned(), format::date).into_any(),
                )}
            </dl>
            {(!payments.is_empty())
                .then(|| {
                    view! {
                        <div class="mt-4 border-t border-slate-100 pt-3 text-sm">
                            <h2 class="font-medium">"Bu kalemi kapatan kayıtlar"</h2>
                            <ul class="mt-1 space-y-1">
                                {payments
                                    .into_iter()
                                    .map(|payment| {
                                        let text = format!(
                                            "{} · {}",
                                            payment.payment_no.clone().unwrap_or_else(|| "Kayıt".to_owned()),
                                            format::date(payment.payment_date),
                                        );
                                        view! {
                                            <li class="flex flex-wrap justify-between gap-x-3">
                                                <A href=format!("/odeme/{}", payment.payment_id) attr:class=LINK>{text}</A>
                                                <span class="tabular-nums">{money(payment.settled_amount, item_currency)}</span>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </div>
                    }
                })}
        </section>

        <section class="mt-4 max-w-3xl rounded-xl bg-white shadow-sm" aria-label="Kalem bilgileri">
            <form novalidate class="space-y-4 px-4 py-4 sm:px-5" on:submit=submit>
                <fieldset class="grid gap-4 sm:grid-cols-2" disabled=move || !can_edit.get()>
                    <TextField label="Belge no" value=doc_no errors field="doc_no" max_length=50 class="sm:col-span-2" />
                    <TextField label="Belge tarihi" value=doc_date errors field="doc_date" input_type="date" />
                    <TextField label="Vade" value=due_date errors field="due_date" input_type="date" />
                    <div class="grid grid-cols-2 gap-2 sm:col-span-2 sm:max-w-md">
                        <CurrencySelect label="Para birimi" selected=currency disabled=paid />
                        <TextField
                            label="Tutar"
                            value=amount
                            errors
                            field="amount"
                            input_mode="decimal"
                            numeric=true
                            disabled=paid
                        />
                    </div>
                </fieldset>
                {paid
                    .then(|| {
                        view! {
                            <p class="text-sm text-slate-600">
                                "Bu kalem bir tahsilat ya da ödemeyle kapatılmış: para birimi ve tutar değişmez. Değiştirmek için önce o kaydın eşleştirmesini geri alın."
                            </p>
                        }
                    })}
                <AccountantNote text="Para birimi ya da tutar değişince fark, açılış günü tarihli bir fişle açılışın karşı hesabına (başlangıçta 500 Sermaye) yazılır. İlk açılış fişi değişmez." />
                <ErrorAlert message=general />
                <Show when=move || can_edit.get()>
                    <FormActions busy on_cancel=to_party />
                </Show>
            </form>
        </section>

        <div class="mt-4 max-w-3xl rounded-xl bg-white p-4 shadow-sm">
            <CardHistory entity_type="opening_item" entity_id=id />
        </div>

        <Show when=move || can_edit.get() && !paid>
            <div class="mt-4 max-w-3xl space-y-2">
                <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
                    <ConfirmButton
                        label="Kalemi sil"
                        question=question.clone()
                        confirm="Sil"
                        danger=true
                        disabled=deleting
                        on_confirm=remove
                    />
                    <span class="text-xs text-slate-500">
                        "Geçişten önce kapanmış ya da iki kez girilmiş kalem için."
                    </span>
                </div>
                <ErrorAlert message=delete_error />
            </div>
        </Show>
    }
}
