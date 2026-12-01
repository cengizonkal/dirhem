//! Demirbaş listesi (PLAN.md 6.9; Faz 3 3.6): ad, alış tarihi, tedarikçi, belge, bedel,
//! masraf fişi bağlantısı, elden çıkarma, belge eki ve değişiklik geçmişi. Muhasebe kaydı ve
//! amortisman yoktur. `/demirbaslar` kart listesi; `/demirbaslar/yeni` yeni kart
//! (`?fis=<masraf fişi>` ile fişteki bilgiler dolu gelir); `/demirbaslar/{id}` demirbaşın kartı
//! (form, belge ekleri, geçmiş).

use dirhem_api_types::{FixedAsset, FixedAssetExpense, FixedAssetInput, Permission};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::api::PartyRole;
use crate::api_ops;
use crate::buying_ui::query_param;
use crate::history::CardHistory;
use crate::money_ui::{
    Attachments, CurrencySelect, PartyChoice, PartyPicker, iso, money, parse_iso, today,
};
use crate::ui::{
    AccountantNote, Badge, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, EmptyState,
    ErrorAlert, Field, FormActions, FormErrors, Guard, INPUT, LEAD, LIST_CARD, LoadError, NOTE_BOX,
    PageHeader, TextField, Toasts, can, show_save_error,
};

/// Listenin adresi; kartın sayfasından dönüş buraya.
const LIST: &str = "/demirbaslar";

/// Metin bağlantısı.
const LINK: &str = "text-sky-800 hover:underline";

#[component]
pub fn FixedAssetsPage() -> impl IntoView {
    let can_write = can(Permission::CardWrite);
    let assets = LocalResource::new(api_ops::fixed_assets);
    let expenses = LocalResource::new(api_ops::fixed_asset_expenses);
    let navigate = use_navigate();
    view! {
        <PageHeader
            title="Demirbaşlar"
            action="Yeni demirbaş"
            show_action=can_write
            on_action=Callback::new(move |()| navigate("/demirbaslar/yeni", Default::default()))
        />
        <p class=LEAD>
            "Demirbaş gider değil, işletmenin malıdır. Alımını "
            <A href="/giderler" attr:class=LINK>"Giderler"</A>
            " sayfasında \"Demirbaş alımı\" kategorisiyle girin; burada kartını açıp fişe bağlayın. Amortisman hesaplanmaz, mali müşavirde kalır."
        </p>
        <AccountantNote text="\"Demirbaş alımı\" kategorisi 255 Demirbaşlar hesabına bağlıdır: alım gidere değil duran varlığa yazılır. Demirbaş kartı ayrıca muhasebe kaydı oluşturmaz; amortisman kaydı yoktur." />
        // Kartı açılmamış demirbaş alımı fişleri.
        {move || {
            let waiting: Vec<FixedAssetExpense> = expenses
                .get()
                .and_then(Result::ok)
                .unwrap_or_default()
                .into_iter()
                .filter(|e| e.asset_category && e.linked_assets == 0)
                .collect();
            (!waiting.is_empty())
                .then(|| {
                    view! {
                        <section
                            role="status"
                            class="mt-3 max-w-5xl rounded-lg bg-amber-50 px-4 py-3 text-sm text-amber-900"
                        >
                            <p class="font-medium">"Demirbaş listesine eklenmemiş demirbaş alımları:"</p>
                            <ul class="mt-1 space-y-1">
                                {waiting
                                    .into_iter()
                                    .map(|expense| {
                                        let label = format!(
                                            "{} · {} · {}",
                                            format::date(expense.expense_date),
                                            expense.description,
                                            money(expense.asset_amount, expense.currency),
                                        );
                                        let href = format!("/demirbaslar/yeni?fis={}", expense.expense_id);
                                        view! {
                                            <li class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
                                                <span class="min-w-0 break-words">{label}</span>
                                                <Show when=move || can_write.get()>
                                                    <A href=href.clone() attr:class="font-medium underline">
                                                        "Listeye ekle"
                                                    </A>
                                                </Show>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </section>
                    }
                })
        }}
        {move || {
            let list = match assets.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                let hint = if can_write.get() {
                    "Alımı Giderler'de \"Demirbaş alımı\" kategorisiyle girince burada \"Listeye ekle\" çıkar; fişi olmayan eski bir demirbaş için \"Yeni demirbaş\"a basın."
                } else {
                    "Kart açmak için rolünüzde \"Kart ekleme ve değiştirme\" izni gerekir."
                };
                return view! { <EmptyState text="Henüz demirbaş yok." hint=hint /> }.into_any();
            }
            let in_hand: Vec<&FixedAsset> = list
                .iter()
                .filter(|a| a.input.disposed_on.is_none())
                .collect();
            let total: Decimal = in_hand.iter().map(|a| a.cost_eur).sum();
            let summary = format!(
                "Elde {} demirbaş · alış bedeli toplamı {} (alış günü kuruyla)",
                in_hand.len(),
                money(total, Currency::Eur),
            );
            view! {
                <ul class=CARD_LIST aria-label="Demirbaşlar">
                    {list.into_iter().map(|asset| view! { <AssetCard asset /> }).collect_view()}
                </ul>
                <p class="mt-2 text-sm text-slate-600">{summary}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki demirbaş: solda ad, alış bilgisi ve masraf fişi; sağda bedel.
#[component]
fn AssetCard(asset: FixedAsset) -> impl IntoView {
    let disposed = asset.input.disposed_on;
    let currency = asset.input.currency;
    let details = [
        Some(format!("alış {}", format::date(asset.input.acquired_on))),
        asset.supplier_name.clone(),
        asset
            .input
            .document_no
            .clone()
            .map(|no| format!("belge no {no}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let expense_label = asset.expense_label.clone().unwrap_or_default();
    view! {
        <li class=LIST_CARD>
            <div class="min-w-0 flex-1 basis-64 break-words" class=("opacity-60", disposed.is_some())>
                <A href=format!("/demirbaslar/{}", asset.id) attr:class=CARD_LINK>
                    {asset.input.name.clone()}
                </A>
                {disposed.map(|_| view! { <Badge text="elden çıktı" /> })}
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
                {disposed
                    .map(|day| {
                        view! {
                            <p class="text-xs text-slate-500">
                                {format!("Elden çıkarma: {}", format::date(day))}
                            </p>
                        }
                    })}
                {asset
                    .input
                    .expense_id
                    .map(|expense| {
                        view! {
                            <p class="mt-0.5 text-xs text-slate-500">
                                "Masraf fişi: "
                                // Bağlantı, kartı açan bağlantının üstünde.
                                <A href=format!("/giderler/{expense}") attr:class=format!("relative z-10 {LINK}")>
                                    {expense_label}
                                </A>
                            </p>
                        }
                    })}
            </div>
            <div class="ml-auto text-right" class=("opacity-60", disposed.is_some())>
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {money(asset.input.cost, currency)}
                </p>
                {(currency != Currency::Eur)
                    .then(|| {
                        view! {
                            <p class="whitespace-nowrap text-xs tabular-nums text-slate-500">
                                {money(asset.cost_eur, Currency::Eur)}
                            </p>
                        }
                    })}
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Demirbaşın sayfası
// ---------------------------------------------------------------------------

/// `/demirbaslar/yeni` ya da `/demirbaslar/{id}`. Adres yalnızca `/demirbaslar/` ile başlıyorsa
/// okunur: sayfa değişirken başka bir sayfanın kimliğini demirbaş sanmamak için.
#[component]
pub fn FixedAssetPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/demirbaslar/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! {
            <Guard permission=Permission::CardWrite>
                <NewAsset />
            </Guard>
        }
        .into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <AssetLoader id /> }.into_any(),
            Err(_) => view! {
                <p class="text-slate-600">"Demirbaş bulunamadı."</p>
                <BackLink />
            }
            .into_any(),
        },
    }
}

/// Listeye dönüş bağlantısı (bulunamayan ya da yüklenemeyen kartın altında).
#[component]
fn BackLink() -> impl IntoView {
    view! {
        <A href=LIST attr:class=format!("mt-2 inline-block text-sm {LINK}")>"← Demirbaşlar"</A>
    }
}

/// Sayfa başlığı ve sağında listeye dönüş.
#[component]
fn PageTitle(title: String, #[prop(optional)] disposed: bool) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {title}
                {disposed.then(|| view! { <Badge text="elden çıktı" /> })}
            </h1>
            <A href=LIST attr:class=format!("text-sm {LINK}")>"← Demirbaşlar"</A>
        </div>
    }
}

/// Yeni demirbaş kartı. `?fis=<masraf fişi>` ile gelindiyse alanlar fişten dolar. Kaydedince
/// kartın sayfası açılır (belge eki oradan eklenir).
#[component]
fn NewAsset() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let from_expense = query_param("fis").and_then(|id| id.parse::<Uuid>().ok());
    let back = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate(LIST, Default::default()))
    };
    let saved = Callback::new(move |asset: FixedAsset| {
        toasts.show(format!("Demirbaş eklendi: {}", asset.input.name));
        // Geri tuşu boş forma değil listeye dönsün.
        let options = NavigateOptions {
            replace: true,
            ..Default::default()
        };
        navigate(&format!("/demirbaslar/{}", asset.id), options);
    });
    view! {
        <PageTitle title="Yeni demirbaş".to_owned() />
        <p class=LEAD>
            "Alım masraf fişiyle girildiyse fişi seçin: boş alanlar fişten dolar. Faturası ya da garanti belgesi, kaydedilen kartın sayfasından eklenir."
        </p>
        <section class="mt-4 max-w-3xl rounded-xl bg-white shadow-sm">
            <AssetForm asset=None from_expense on_saved=saved on_cancel=back />
        </section>
    }
}

#[component]
fn AssetLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<FixedAsset, String>>);
    spawn_local(async move {
        state.set(Some(
            api_ops::fixed_asset(id).await.map_err(|e| e.message()),
        ));
    });
    let replace = Callback::new(move |asset: FixedAsset| state.set(Some(Ok(asset))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <BackLink />
        }
        .into_any(),
        Some(Ok(asset)) => view! { <AssetView asset on_changed=replace /> }.into_any(),
    }
}

/// Demirbaşın kartı: form (izni olan değiştirir), alış günü kuruyla karşılığı, belge ekleri ve
/// geçmiş.
#[component]
fn AssetView(asset: FixedAsset, on_changed: Callback<FixedAsset>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let id = asset.id;
    let saved = Callback::new(move |asset: FixedAsset| {
        toasts.show(format!("Demirbaş kaydedildi: {}", asset.input.name));
        on_changed.run(asset);
    });
    let to_list = navigate.clone();
    let back = Callback::new(move |()| navigate(LIST, Default::default()));
    // Kartı silmek: iki kez girilen ya da yanlış açılan kart için. Elden çıkan demirbaşın kartı
    // kalır, tarihi yazılır.
    let can_write = can(Permission::CardWrite);
    let deleting = RwSignal::new(false);
    let delete_error = RwSignal::new(None::<String>);
    let label = format!(
        "{} · {} · {}",
        asset.input.name,
        format::date(asset.input.acquired_on),
        money(asset.input.cost, asset.input.currency)
    );
    let question = format!(
        "\"{label}\" kartı silinsin mi? Silme geri alınmaz. Demirbaş elden çıktıysa kartı \
         silmeyin, elden çıkarma tarihini yazın."
    );
    let remove = Callback::new(move |()| {
        deleting.set(true);
        delete_error.set(None);
        let to_list = to_list.clone();
        let label = label.clone();
        spawn_local(async move {
            match api_ops::delete_fixed_asset(id).await {
                Ok(()) => {
                    toasts.show(format!("Demirbaş kartı silindi: {label}"));
                    to_list(LIST, Default::default());
                }
                Err(e) => {
                    delete_error.set(Some(e.message()));
                    deleting.set(false);
                }
            }
        });
    });
    let converted = format!(
        "Alış günü kuruyla: {} · {}",
        money(asset.cost_try, Currency::Try),
        money(asset.cost_eur, Currency::Eur),
    );
    let created_by = format!("Kartı açan: {}", asset.created_by);
    view! {
        <PageTitle title=asset.input.name.clone() disposed=asset.input.disposed_on.is_some() />
        <p class="mt-1 text-sm text-slate-600">{converted}</p>
        <p class="text-xs text-slate-500">{created_by}</p>
        <section class="mt-4 max-w-3xl rounded-xl bg-white shadow-sm" aria-label="Kart bilgileri">
            <AssetForm asset=Some(asset) from_expense=None on_saved=saved on_cancel=back />
        </section>
        <div class="mt-4 max-w-3xl space-y-3 rounded-xl bg-white p-4 shadow-sm">
            <Attachments entity_type="fixed_asset" entity_id=id />
            <CardHistory entity_type="fixed_asset" entity_id=id />
        </div>
        <Show when=move || can_write.get()>
            <div class="mt-4 max-w-3xl space-y-2">
                <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
                    <ConfirmButton
                        label="Kartı sil"
                        question=question.clone()
                        confirm="Sil"
                        danger=true
                        disabled=deleting
                        on_confirm=remove
                    />
                    <span class="text-xs text-slate-500">
                        "İki kez girilen ya da yanlış açılan kart için."
                    </span>
                </div>
                <ErrorAlert message=delete_error />
            </div>
        </Show>
    }
}

/// Demirbaş kartı formu. `asset` yoksa yeni karttır; `from_expense` verilirse alanlar o masraf
/// fişinden dolar. Kart yazma izni olmayan alanları yalnızca okur.
#[component]
fn AssetForm(
    asset: Option<FixedAsset>,
    from_expense: Option<Uuid>,
    on_saved: Callback<FixedAsset>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let can_write = can(Permission::CardWrite);
    // Yeni kartın kimliği form açılırken bir kez üretilir: tekrar gönderim ikinci kayıt açmaz.
    let id = asset.as_ref().map_or_else(Uuid::now_v7, |a| a.id);
    let start = asset.as_ref().map(|a| a.input.clone());
    let text = |value: Option<String>| RwSignal::new(value.unwrap_or_default());
    let name = text(start.as_ref().map(|f| f.name.clone()));
    let acquired_on = RwSignal::new(iso(start.as_ref().map_or_else(today, |f| f.acquired_on)));
    let supplier = RwSignal::new(asset.as_ref().and_then(|a| {
        Some(PartyChoice {
            id: a.input.supplier_id?,
            name: a.supplier_name.clone()?,
            currency: None,
        })
    }));
    let document_no = text(start.as_ref().and_then(|f| f.document_no.clone()));
    let expense_id = RwSignal::new(start.as_ref().and_then(|f| f.expense_id));
    let currency = RwSignal::new(start.as_ref().map_or(Currency::Try, |f| f.currency));
    let cost = text(start.as_ref().map(|f| format::decimal(f.cost, 2)));
    let disposed_on = text(start.as_ref().and_then(|f| f.disposed_on.map(iso)));
    let notes = text(start.as_ref().and_then(|f| f.notes.clone()));
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let expenses = LocalResource::new(api_ops::fixed_asset_expenses);

    // Masraf fişinden boş alanları doldurur.
    let fill_from = move |expense: &FixedAssetExpense| {
        expense_id.set(Some(expense.expense_id));
        if name.get_untracked().trim().is_empty() {
            name.set(expense.description.clone());
        }
        acquired_on.set(iso(expense.expense_date));
        if let (Some(id), Some(payee)) = (expense.payee_id, expense.payee_name.clone()) {
            supplier.set(Some(PartyChoice {
                id,
                name: payee,
                currency: None,
            }));
        }
        if let Some(no) = &expense.document_no {
            document_no.set(no.clone());
        }
        currency.set(expense.currency);
        cost.set(format::decimal(expense.asset_amount, 2));
    };
    // "Listeye ekle" ile gelindiyse fişler yüklenince alanlar bir kez dolar.
    if let Some(wanted) = from_expense {
        let filled = StoredValue::new(false);
        Effect::new(move || {
            let Some(Ok(list)) = expenses.get() else {
                return;
            };
            if filled.get_value() {
                return;
            }
            filled.set_value(true);
            match list.iter().find(|e| e.expense_id == wanted) {
                Some(expense) => fill_from(expense),
                None => general.set(Some(
                    "Masraf fişi bulunamadı ya da iptal edilmiş; alanları elle doldurun."
                        .to_owned(),
                )),
            }
        });
    }

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        let mut client = ClientErrors::default();
        let date = parse_iso(&acquired_on.get_untracked());
        if date.is_none() {
            client.add("acquired_on", "Alış tarihini seçin.");
        }
        let value = client.decimal("cost", &cost.get_untracked());
        if value.is_none() {
            client.add("cost", "Bedeli yazın (örnek: 1.234,56).");
        }
        let (Some(date), Some(value), true) = (date, value, client.is_empty()) else {
            errors.set(client.0);
            return;
        };
        let text = |signal: RwSignal<String>| {
            Some(signal.get_untracked().trim().to_owned()).filter(|t| !t.is_empty())
        };
        let input = FixedAssetInput {
            name: name.get_untracked().trim().to_owned(),
            acquired_on: date,
            supplier_id: supplier.get_untracked().map(|s| s.id),
            document_no: text(document_no),
            expense_id: expense_id.get_untracked(),
            currency: currency.get_untracked(),
            cost: value,
            disposed_on: parse_iso(&disposed_on.get_untracked()),
            notes: text(notes),
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api_ops::save_fixed_asset(id, &input).await {
                Ok(asset) => {
                    busy.set(false);
                    on_saved.run(asset);
                }
                Err(e) => {
                    show_save_error(&e, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <form novalidate class="space-y-4 px-4 py-4 sm:px-5" on:submit=submit>
            <fieldset class="grid gap-4 sm:grid-cols-2" disabled=move || !can_write.get()>
                <TextField
                    label="Ad"
                    value=name
                    errors
                    field="name"
                    max_length=200
                    class="sm:col-span-2"
                />
                <Field
                    label="Masraf fişi"
                    error=errors.get("expense_id")
                    class="sm:col-span-2"
                    hint="Alım masraf fişiyle girildiyse seçin; boş alanlar fişten dolar."
                >
                    <select
                        class=INPUT
                        aria-invalid=errors.invalid("expense_id")
                        on:change=move |event| {
                            let value = event_target_value(&event);
                            match value.parse::<Uuid>() {
                                Ok(chosen) => {
                                    let list = expenses.get_untracked().and_then(Result::ok).unwrap_or_default();
                                    if let Some(expense) = list.iter().find(|e| e.expense_id == chosen) {
                                        fill_from(expense);
                                    }
                                }
                                Err(_) => expense_id.set(None),
                            }
                        }
                    >
                        <option value="" selected=move || expense_id.get().is_none()>"Bağlı değil"</option>
                        {move || {
                            let list = expenses.get().and_then(Result::ok).unwrap_or_default();
                            let option = move |e: FixedAssetExpense| {
                                let value = e.expense_id;
                                let label = format!(
                                    "{} · {} · {}{}",
                                    format::date(e.expense_date),
                                    e.description,
                                    money(e.asset_amount, e.currency),
                                    if e.linked_assets > 0 { " · kartı var" } else { "" },
                                );
                                view! {
                                    <option value=value.to_string() selected=move || expense_id.get() == Some(value)>
                                        {label}
                                    </option>
                                }
                            };
                            let (assets, others): (Vec<_>, Vec<_>) = list
                                .into_iter()
                                .partition(|e| e.asset_category);
                            view! {
                                <optgroup label="Demirbaş alımı fişleri">
                                    {assets.into_iter().map(option).collect_view()}
                                </optgroup>
                                <optgroup label="Diğer masraf fişleri">
                                    {others.into_iter().map(option).collect_view()}
                                </optgroup>
                            }
                        }}
                    </select>
                </Field>
                <TextField
                    label="Alış tarihi"
                    value=acquired_on
                    errors
                    field="acquired_on"
                    input_type="date"
                />
                <PartyPicker
                    label="Tedarikçi"
                    role=PartyRole::Supplier
                    selected=supplier
                    error=errors.get("supplier_id")
                />
                <TextField label="Belge no" value=document_no errors field="document_no" max_length=50 />
                <div class="grid grid-cols-2 gap-2">
                    <CurrencySelect label="Para birimi" selected=currency />
                    <TextField
                        label="Bedel"
                        value=cost
                        errors
                        field="cost"
                        input_mode="decimal"
                        numeric=true
                    />
                </div>
                <TextField
                    label="Elden çıkarma tarihi"
                    value=disposed_on
                    errors
                    field="disposed_on"
                    input_type="date"
                    hint="Satıldı ya da hurdaya ayrıldıysa"
                />
                <TextField label="Not" value=notes errors field="notes" max_length=1000 />
            </fieldset>
            <ErrorAlert message=general />
            <Show when=move || can_write.get()>
                <FormActions busy on_cancel />
            </Show>
        </form>
    }
}
