//! e-Fatura ayarları (`/e-fatura`): Maliye hesabı, satıcı bilgisi, şube, pul, kesmenin
//! açılması ve deneme faturası (`server/src/e_invoice`).

use dirhem_api_types::{
    EInvoiceAccount, EInvoiceAccountInput, EInvoiceBranch, EInvoiceCode, EInvoiceEnabled,
    EInvoiceEnvironment, EInvoiceSellerInput, EInvoiceSettings, EInvoiceStamp, EInvoiceTrial,
    EInvoiceTrialInput, SalesInvoiceSummary,
};
use dirhem_domain::format;
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;
use uuid::Uuid;

use crate::api::{self, ApiError, Fetch as _, get, post, put, read};
use crate::ui::{
    BackLink, Badge, ConfirmButton, EmptyState, ErrorAlert, Field, FormErrors, INPUT, LoadError,
    PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON, TextField, Toasts, Tone, optional_text,
    show_save_error,
};

const CARD: &str = "mt-4 max-w-3xl space-y-4 rounded-xl bg-white p-4 shadow-sm";
const LINK: &str = "font-medium text-sky-800 hover:underline";

fn account_url(environment: EInvoiceEnvironment, rest: &str) -> String {
    format!("/api/v1/e-invoice/accounts/{}{rest}", environment.as_str())
}

#[component]
pub fn EInvoicePage() -> impl IntoView {
    let settings = RwSignal::new(None::<Result<EInvoiceSettings, String>>);
    let load = Callback::new(move |()| {
        spawn_local(async move {
            let found = get::<EInvoiceSettings>("/api/v1/e-invoice/settings")
                .await
                .map_err(|error| error.message());
            settings.set(Some(found));
        });
    });
    load.run(());
    let saved = Callback::new(move |fresh: EInvoiceSettings| settings.set(Some(Ok(fresh))));
    view! {
        <BackLink href="/ayarlar" label="Firma ayarları" />
        <PageHeader
            title="e-Fatura"
            lead="Satış faturasını matbu form yerine Maliye'nin e-Fatura sistemine kesebilirsiniz. Bunun için Maliye'nin verdiği hesabı buraya yazın."
        />
        {move || match settings.get() {
            None => view! { <p class="mt-4 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(message)) => view! { <div class="mt-4 max-w-3xl"><LoadError message /></div> }.into_any(),
            Some(Ok(found)) => {
                let ready = found.test.as_ref().is_some_and(|account| account.missing.is_empty());
                view! {
                    <AccountCard
                        environment=EInvoiceEnvironment::Production
                        account=found.production.clone()
                        on_saved=saved
                    />
                    <AccountCard
                        environment=EInvoiceEnvironment::Test
                        account=found.test.clone()
                        on_saved=saved
                    />
                    {ready.then(|| view! { <Trials /> })}
                }
                    .into_any()
            }
        }}
    }
}

/// Bir ortamın hesabı.
#[component]
fn AccountCard(
    environment: EInvoiceEnvironment,
    account: Option<EInvoiceAccount>,
    on_saved: Callback<EInvoiceSettings>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let production = environment == EInvoiceEnvironment::Production;
    let known = account.is_some();
    let username = RwSignal::new(
        account
            .as_ref()
            .map(|account| account.username.clone())
            .unwrap_or_default(),
    );
    let password = RwSignal::new(String::new());
    let errors = FormErrors::new();
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    // Her işlem güncel ayarları döndürür; bölüm onlarla yeniden çizilir.
    let finish = move |result: Result<EInvoiceSettings, ApiError>, done: &'static str| {
        busy.set(false);
        match result {
            Ok(fresh) => {
                toasts.show(done);
                on_saved.run(fresh);
            }
            Err(error) => show_save_error(&error, errors, problem, None),
        }
    };
    let begin = move || {
        errors.clear();
        problem.set(None);
        busy.set(true);
    };
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        begin();
        let input = EInvoiceAccountInput {
            username: username.get_untracked(),
            password: optional_text(&password.get_untracked()),
        };
        spawn_local(async move {
            let result = put(&account_url(environment, ""), &input).await;
            finish(result, "Hesap kaydedildi. Şimdi bağlantıyı deneyin.");
        });
    };
    let check = move |_| {
        begin();
        spawn_local(async move {
            let result = post(&account_url(environment, "/check"), &()).await;
            finish(result, "Maliye'ye bağlanıldı; bilgiler güncellendi.");
        });
    };
    let remove = Callback::new(move |()| {
        begin();
        spawn_local(async move {
            let result = async {
                read(
                    Request::delete(&account_url(environment, ""))
                        .fetch()
                        .await?,
                )
                .await
            }
            .await;
            finish(result, "Hesap silindi.");
        });
    });
    let title_id = format!("hesap-{}", environment.as_str());
    let heading_id = title_id.clone();

    view! {
        <section class=CARD aria-labelledby=title_id>
            <div>
                <h2 id=heading_id class="font-semibold">
                    {if production { "Gerçek ortam" } else { "Test ortamı" }}
                    {account.as_ref().filter(|account| account.enabled).map(|_| view! {
                        <Badge text="kesme açık" tone=Tone::Info />
                    })}
                </h2>
                <p class="mt-1 text-sm text-slate-600">
                    {if production {
                        "Bu hesapla kesilen fatura resmîdir."
                    } else {
                        "Deneme faturası içindir. Stok, cari hesap ve fatura numaraları değişmez."
                    }}
                </p>
            </div>
            <form class="grid items-start gap-4 sm:grid-cols-[1fr_1fr_auto]" on:submit=save>
                <TextField label="Kullanıcı adı" value=username errors field="username" />
                <TextField
                    label="Parola"
                    value=password
                    errors
                    field="password"
                    input_type="password"
                    autocomplete="new-password"
                    hint=if known {
                        "Parola kayıtlı. Değiştirmek için yenisini yazın."
                    } else {
                        "Parola şifreli saklanır ve bir daha gösterilmez."
                    }
                />
                <button
                    type="submit"
                    class=format!("{} sm:mt-6", if known { SECONDARY_BUTTON } else { PRIMARY_BUTTON })
                    disabled=move || busy.get()
                >
                    "Hesabı kaydet"
                </button>
            </form>
            {account.map(|account| {
                let checked = account.checked_at.clone();
                view! {
                    <div class="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-slate-200 pt-4 text-sm">
                        <button
                            type="button"
                            class=if checked.is_some() { SECONDARY_BUTTON } else { PRIMARY_BUTTON }
                            disabled=move || busy.get()
                            on:click=check
                        >
                            {move || if busy.get() { "Bekleyin…" } else { "Bağlantıyı dene" }}
                        </button>
                        <span class="text-slate-600">
                            {checked.map_or_else(
                                || "Bağlantı henüz denenmedi.".to_owned(),
                                |at| format!("Maliye'den son okuma: {at}"),
                            )}
                        </span>
                    </div>
                    <AccountDetails environment account on_saved />
                    <div class="border-t border-slate-200 pt-3">
                        <ConfirmButton
                            label="Hesabı sil"
                            question="Kayıtlı kullanıcı adı ve parola silinecek. Kesilmiş e-Faturalar kalır; yeni e-Fatura kesemez ve eskileri iptal edemezsiniz."
                            confirm="Hesabı sil"
                            danger=true
                            on_confirm=remove
                        />
                    </div>
                }
            })}
            <ErrorAlert message=problem />
        </section>
    }
}

/// Maliye'den okunan bilgiler ve seçimler; bağlantı denendikten sonra görünür.
#[component]
fn AccountDetails(
    environment: EInvoiceEnvironment,
    account: EInvoiceAccount,
    on_saved: Callback<EInvoiceSettings>,
) -> impl IntoView {
    if account.checked_at.is_none() {
        return ().into_any();
    }
    let toasts = expect_context::<Toasts>();
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let opening = RwSignal::new(false);
    let choose = Callback::new(move |input: EInvoiceSellerInput| {
        problem.set(None);
        busy.set(true);
        spawn_local(async move {
            match put(&account_url(environment, "/seller"), &input).await {
                Ok(fresh) => {
                    toasts.show("Seçim kaydedildi.");
                    on_saved.run(fresh);
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    let enable = move |enabled: bool| {
        problem.set(None);
        busy.set(true);
        spawn_local(async move {
            match put("/api/v1/e-invoice/enabled", &EInvoiceEnabled { enabled }).await {
                Ok(fresh) => {
                    toasts.show(if enabled {
                        "e-Fatura kesme açıldı. \"Faturayı kes\" bölümünde e-Fatura seçeneği çıkar."
                    } else {
                        "e-Fatura kesme kapatıldı. Faturalar yalnız matbu forma kesilir."
                    });
                    on_saved.run(fresh);
                }
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    };
    let codes = |rows: &[EInvoiceCode]| -> Vec<(String, String)> {
        rows.iter()
            .map(|row| (row.code.clone(), format!("{} ({})", row.name, row.code)))
            .collect()
    };
    let taxpayers: Vec<(String, String)> = account
        .taxpayers
        .iter()
        .map(|row| (row.vkn.clone(), format!("{} · {}", row.title, row.vkn)))
        .collect();
    let branches: Vec<(String, String)> = account
        .branches
        .iter()
        .map(|row| {
            (
                row.code.clone(),
                format!("{} · {}, {}", row.code, row.address, row.city),
            )
        })
        .collect();
    let seller = account.title.clone().map(|title| {
        [
            Some(title),
            account.vkn.clone().map(|vkn| format!("VKN {vkn}")),
            account
                .document_no
                .clone()
                .map(|no| format!("belge no {no}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    });
    let production = environment == EInvoiceEnvironment::Production;
    let enabled = account.enabled;
    let missing = account.missing.clone();
    let complete = missing.is_empty();

    view! {
        <div class="space-y-4 border-t border-slate-200 pt-4 text-sm">
            {seller.map(|text| view! {
                <p><span class="text-slate-500">"Satıcı: "</span>{text}</p>
            })}
            {account.stamp.as_ref().map(|stamp| view! {
                <p><span class="text-slate-500">"Pul: "</span>{stamp_text(stamp)}</p>
            })}
            <div class="grid items-start gap-4 sm:grid-cols-2">
                {(taxpayers.len() > 1).then(|| view! {
                    <Choice
                        label="Fatura kesilecek mükellef"
                        options=taxpayers
                        selected=account.vkn.clone()
                        busy
                        on_pick=Callback::new(move |vkn| choose.run(EInvoiceSellerInput {
                            vkn: Some(vkn),
                            ..EInvoiceSellerInput::default()
                        }))
                    />
                })}
                {account.vkn.is_some().then(|| view! {
                    <div class="space-y-2">
                        <Choice
                            label="Şube"
                            options=branches
                            selected=account.branch.as_ref().map(|branch| branch.code.clone())
                            busy
                            hint="Yalnız Dirhem'in kullandığı bir şube seçin. Maliye'nin sitesinden elle kestiğiniz faturalar başka şubede olsun."
                            on_pick=Callback::new(move |code| choose.run(EInvoiceSellerInput {
                                branch: Some(code),
                                ..EInvoiceSellerInput::default()
                            }))
                        />
                        <Show when=move || !opening.get()>
                            <button type="button" class=LINK on:click=move |_| opening.set(true)>
                                "Yeni şube aç"
                            </button>
                        </Show>
                    </div>
                })}
                <Choice
                    label="KDV kodu"
                    options=codes(&account.tax_codes)
                    selected=account.tax_code.clone()
                    busy
                    on_pick=Callback::new(move |code| choose.run(EInvoiceSellerInput {
                        tax_code: Some(code),
                        ..EInvoiceSellerInput::default()
                    }))
                />
                <Choice
                    label="Adedin birim kodu"
                    options=codes(&account.unit_codes)
                    selected=account.unit_code.clone()
                    busy
                    on_pick=Callback::new(move |code| choose.run(EInvoiceSellerInput {
                        unit_code: Some(code),
                        ..EInvoiceSellerInput::default()
                    }))
                />
            </div>
            <Show when=move || opening.get()>
                <BranchForm environment on_saved on_close=Callback::new(move |()| opening.set(false)) />
            </Show>
            {(!complete).then(|| view! {
                <div class="rounded-lg bg-amber-50 p-3 text-amber-950">
                    <p class="font-medium">"Hesap henüz hazır değil"</p>
                    <ul class="mt-1 list-disc pl-5">
                        {missing.iter().map(|text| view! { <li>{text.clone()}</li> }).collect_view()}
                    </ul>
                </div>
            })}
            {(production && complete).then(|| view! {
                <div class="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg bg-slate-50 p-3">
                    <p class="min-w-0 flex-1 basis-64">
                        {if enabled {
                            "e-Fatura kesme açık. Kullanıcı her faturada matbu form ya da e-Fatura seçer."
                        } else {
                            "Hesap hazır. Kesmeyi açınca \"Faturayı kes\" bölümünde e-Fatura seçeneği çıkar."
                        }}
                    </p>
                    <button
                        type="button"
                        class=if enabled { SECONDARY_BUTTON } else { PRIMARY_BUTTON }
                        disabled=move || busy.get()
                        on:click=move |_| enable(!enabled)
                    >
                        {if enabled { "e-Fatura kesmeyi kapat" } else { "e-Fatura kesmeyi aç" }}
                    </button>
                </div>
            })}
            <ErrorAlert message=problem />
        </div>
    }
    .into_any()
}

/// "100,00 TL · fatura başına 2,50 TL · 40 fatura yeter · 15.12.2026 14:05"
pub fn stamp_text(stamp: &EInvoiceStamp) -> String {
    if stamp.exempt {
        return "Pul muafiyeti var; fatura için pul harcanmaz.".to_owned();
    }
    let mut parts = vec![format!("{} TL kaldı", format::decimal(stamp.balance, 2))];
    if let Some(fee) = stamp.fee {
        parts.push(format!("fatura başına {} TL", format::decimal(fee, 2)));
    }
    if let Some(left) = stamp.invoices_left() {
        parts.push(format!("{left} faturaya yeter"));
    }
    parts.join(" · ")
}

/// Seçilince hemen kaydedilen açılır liste.
#[component]
fn Choice(
    label: &'static str,
    options: Vec<(String, String)>,
    selected: Option<String>,
    busy: RwSignal<bool>,
    #[prop(optional)] hint: Option<&'static str>,
    on_pick: Callback<String>,
) -> impl IntoView {
    let empty = selected.is_none();
    view! {
        <Field label error=Signal::derive(|| None::<String>) hint>
            <select
                class=INPUT
                disabled=move || busy.get()
                on:change=move |event| {
                    let code = event_target_value(&event);
                    if !code.is_empty() {
                        on_pick.run(code);
                    }
                }
            >
                {empty.then(|| view! { <option value="" selected=true>"Seçin"</option> })}
                {options
                    .into_iter()
                    .map(|(code, text)| {
                        let on = selected.as_deref() == Some(code.as_str());
                        view! { <option value=code selected=on>{text}</option> }
                    })
                    .collect_view()}
            </select>
        </Field>
    }
}

/// Maliye'de yeni şube açma.
#[component]
fn BranchForm(
    environment: EInvoiceEnvironment,
    on_saved: Callback<EInvoiceSettings>,
    on_close: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let code = RwSignal::new("DIRHEM".to_owned());
    let city = RwSignal::new(String::new());
    let address = RwSignal::new(String::new());
    let phone = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let errors = FormErrors::new();
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        errors.clear();
        problem.set(None);
        busy.set(true);
        let input = EInvoiceBranch {
            code: code.get_untracked(),
            city: city.get_untracked(),
            address: address.get_untracked(),
            address2: None,
            phone: optional_text(&phone.get_untracked()),
            email: optional_text(&email.get_untracked()),
        };
        spawn_local(async move {
            match post(&account_url(environment, "/branches"), &input).await {
                Ok(fresh) => {
                    toasts.show("Şube Maliye'de açıldı ve seçildi.");
                    on_saved.run(fresh);
                }
                Err(error) => {
                    show_save_error(&error, errors, problem, None);
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <form class="space-y-4 rounded-lg border border-slate-200 p-3" on:submit=save>
            <h3 class="font-semibold">"Yeni şube"</h3>
            <p class="text-slate-600">
                "Şube Maliye'nin sisteminde açılır. Adres faturada satıcı adresi olarak yazar."
            </p>
            <div class="grid gap-4 sm:grid-cols-2">
                <TextField
                    label="Şube kodu"
                    value=code
                    errors
                    field="code"
                    max_length=9
                    hint="Büyük harf (A–Z) ve rakam. Fatura numarasında yazar."
                />
                <TextField label="Şehir" value=city errors field="city" />
                <TextField label="Adres" value=address errors field="address" class="sm:col-span-2" />
                <TextField label="Telefon" value=phone errors field="phone" input_type="tel" />
                <TextField label="E-posta" value=email errors field="email" input_type="email" />
            </div>
            <ErrorAlert message=problem />
            <div class="flex justify-end gap-3">
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                    "Vazgeç"
                </button>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Açılıyor…" } else { "Şubeyi aç" }}
                </button>
            </div>
        </form>
    }
}

/// Deneme faturaları: seçilen satış faturasının kopyası test ortamına gider.
#[component]
fn Trials() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let trials = LocalResource::new(|| get::<Vec<EInvoiceTrial>>("/api/v1/e-invoice/trials"));
    let invoices = LocalResource::new(|| get::<Vec<SalesInvoiceSummary>>("/api/v1/sales-invoices"));
    let chosen = RwSignal::new(None::<Uuid>);
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let send = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(invoice_id) = chosen.get_untracked() else {
            problem.set(Some("Kopyası gönderilecek faturayı seçin.".to_owned()));
            return;
        };
        problem.set(None);
        busy.set(true);
        spawn_local(async move {
            let sent = post::<_, EInvoiceTrial>(
                "/api/v1/e-invoice/trials",
                &EInvoiceTrialInput { invoice_id },
            )
            .await;
            match sent {
                Ok(trial) if trial.accepted => toasts.show("Maliye deneme faturasını kabul etti."),
                // Nedeni listede, denemenin altında yazar.
                Ok(_) => toasts.show("Deneme faturası kabul edilmedi."),
                Err(error) => problem.set(Some(error.message())),
            }
            trials.refetch();
            busy.set(false);
        });
    };
    view! {
        <section class=CARD aria-labelledby="deneme-baslik">
            <div>
                <h2 id="deneme-baslik" class="font-semibold">"Deneme faturası"</h2>
                <p class="mt-1 text-sm text-slate-600">
                    "Seçtiğiniz faturanın kopyası bugünün tarihiyle test ortamına gider. Faturanın kendisi değişmez."
                </p>
            </div>
            <form class="flex flex-wrap items-end gap-3" on:submit=send>
                <Field
                    label="Fatura"
                    error=Signal::derive(|| None::<String>)
                    class="min-w-0 flex-1 basis-64"
                >
                    <select
                        class=INPUT
                        on:change=move |event| chosen.set(event_target_value(&event).parse().ok())
                    >
                        <option value="">"Seçin"</option>
                        {move || invoices.get().and_then(Result::ok).map(|list| {
                            list.into_iter()
                                .take(50)
                                .map(|invoice| view! {
                                    <option value=invoice.id.to_string()>{invoice_text(&invoice)}</option>
                                })
                                .collect_view()
                        })}
                    </select>
                </Field>
                <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                    {move || if busy.get() { "Gönderiliyor…" } else { "Deneme faturası gönder" }}
                </button>
            </form>
            <ErrorAlert message=problem />
            {move || match trials.get() {
                None => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) if list.is_empty() => view! {
                    <EmptyState text="Deneme faturası gönderilmedi." />
                }.into_any(),
                Some(Ok(list)) => view! {
                    <ul class="divide-y divide-slate-200 text-sm">
                        {list.into_iter().map(|trial| view! { <TrialRow trial /> }).collect_view()}
                    </ul>
                }.into_any(),
            }}
        </section>
    }
}

fn invoice_text(invoice: &SalesInvoiceSummary) -> String {
    format!(
        "{} · {} · {} {}",
        invoice
            .invoice_no
            .clone()
            .unwrap_or_else(|| "Taslak".to_owned()),
        invoice.customer_name,
        format::decimal(invoice.gross_amount, 2),
        invoice.currency
    )
}

#[component]
fn TrialRow(trial: EInvoiceTrial) -> impl IntoView {
    let pdf = format!("/api/v1/e-invoice/trials/{}/pdf", trial.code);
    view! {
        <li class="space-y-1 py-3">
            <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
                <span class="min-w-0 break-words font-medium">
                    {trial.number.clone()}
                    {if trial.accepted {
                        view! { <Badge text="kabul edildi" tone=Tone::Info /> }
                    } else {
                        view! { <Badge text="kabul edilmedi" tone=Tone::Warning /> }
                    }}
                </span>
                {trial.accepted.then(|| view! {
                    <span class="flex gap-4">
                        <a href=pdf target="_blank" rel="noopener" class=LINK>"PDF"</a>
                        <a href=trial.verify_url.clone() target="_blank" rel="noopener" class=LINK>
                            "Doğrulama sayfası"
                        </a>
                    </span>
                })}
            </div>
            <p class="text-slate-600">
                {format!(
                    "{} · {} · {} {}",
                    trial.sent_at,
                    trial.customer_name,
                    format::decimal(trial.gross_amount, 2),
                    trial.currency
                )}
            </p>
            {trial.error.clone().map(|text| view! { <p class="text-red-800">{text}</p> })}
        </li>
    }
}

/// Ana sayfadaki e-Fatura uyarıları: ilgi isteyen ve gelen faturalar, azalan pul.
#[component]
pub fn EInvoiceAlertBox() -> impl IntoView {
    let alerts = LocalResource::new(api::e_invoice_alerts);
    move || {
        let found = alerts.get().and_then(Result::ok)?;
        if found.invoices.is_empty()
            && found.stamp.is_none()
            && found.incoming_waiting == 0
            && found.incoming_cancelled.is_empty()
        {
            return None;
        }
        let urgent = !found.incoming_cancelled.is_empty()
            || found.invoices.iter().any(|alert| alert.needs_action);
        Some(view! {
            <section
                aria-label="e-Fatura uyarıları"
                class=format!(
                    "mt-3 max-w-5xl space-y-1 rounded-lg px-3 py-2 text-sm {}",
                    if urgent { "bg-red-50 text-red-800" } else { "bg-amber-50 text-amber-900" }
                )
            >
                {found.stamp.map(|text| view! { <p>{text}</p> })}
                {(found.incoming_waiting > 0).then(|| view! {
                    <p>
                        <a href="/gelen-faturalar" class="font-medium underline">
                            {format!("{} gelen e-Fatura", found.incoming_waiting)}
                        </a>
                        " kayıt bekliyor."
                    </p>
                })}
                {found
                    .incoming_cancelled
                    .into_iter()
                    .map(|alert| view! {
                        <p>
                            <a href=format!("/gelen-faturalar/{}", alert.code) class="font-medium underline">
                                {format!("{} · {}", alert.number, alert.seller_title)}
                            </a>
                            ": tedarikçi bu faturayı Maliye'de iptal etti. Dirhem'deki kaydı da iptal edin."
                        </p>
                    })
                    .collect_view()}
                {found
                    .invoices
                    .into_iter()
                    .map(|alert| view! {
                        <p>
                            <a href=format!("/satis/{}", alert.invoice_id) class="font-medium underline">
                                {format!("{} · {}", alert.number, alert.customer_name)}
                            </a>
                            ": "
                            {alert.text}
                        </p>
                    })
                    .collect_view()}
            </section>
        })
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn the_stamp_line_says_how_many_invoices_are_left() {
        let mut stamp = EInvoiceStamp {
            balance: dec!(100),
            fee: Some(dec!(2.5)),
            exempt: false,
            read_at: "15.12.2026 14:05".to_owned(),
        };
        assert_eq!(
            stamp_text(&stamp),
            "100,00 TL kaldı · fatura başına 2,50 TL · 40 faturaya yeter"
        );
        stamp.exempt = true;
        assert!(stamp_text(&stamp).contains("muafiyeti"));
    }
}
