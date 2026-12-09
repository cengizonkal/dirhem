//! Kurulum sihirbazı (`/kurulum`): yeni kurulan Dirhem'i firmaya göre ayarlar.
//!
//! Adımlar: firma bilgileri, logo, kurallar (kur, KDV, SKT, kalem sınırı), fatura numarası,
//! kasa ve banka. Her adım kendi "Kaydet ve devam"ıyla kaydedilir; yarıda bırakılan kurulum
//! kaldığı yerden sürer. Adım adreste durur (`?adim=3`): sayfa yenilenince aynı adım açılır.
//! İlk yönetici açılınca sihirbaz kendiliğinden açılır (`login::FirstAdmin`); sonra Firma
//! ayarlarından ve ana sayfadaki "Kuruluş adımları"ndan açılır.

use dirhem_api_types::{
    CompanySettings, DEFAULT_INVOICE_PREFIX, FormStartInput, MoneyAccount, MoneyAccountInput,
    MoneyAccountKind, Settings,
};
use dirhem_domain::Currency;
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use uuid::Uuid;

use crate::app::Session;
use crate::company_ui::{LogoField, RateFields, suggest_prefix};
use crate::money_ui::{fix_summary, today};
use crate::ui::{
    ACTION_BAR, Checkbox, ClientErrors, ErrorAlert, Field, FormErrors, INPUT, LEAD, LoadError,
    NOTE_BOX, PRIMARY_BUTTON, SECONDARY_BUTTON, TextField, Toasts, optional_text,
};
use crate::{api, api_month};

const ADDRESS: &str = "/kurulum";
const CARD: &str = "mt-4 max-w-3xl space-y-4 rounded-xl bg-white p-5 shadow-sm";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Company,
    Logo,
    Rules,
    Numbers,
    Money,
    Done,
}

const STAGES: [Stage; 6] = [
    Stage::Company,
    Stage::Logo,
    Stage::Rules,
    Stage::Numbers,
    Stage::Money,
    Stage::Done,
];

impl Stage {
    fn number(self) -> usize {
        STAGES.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    fn from_number(text: &str) -> Option<Self> {
        let n: usize = text.parse().ok()?;
        STAGES.get(n.checked_sub(1)?).copied()
    }

    /// Adım çubuğundaki kısa ad.
    fn short(self) -> &'static str {
        match self {
            Stage::Company => "Firma",
            Stage::Logo => "Logo",
            Stage::Rules => "Kurallar",
            Stage::Numbers => "Fatura no",
            Stage::Money => "Kasa, banka",
            Stage::Done => "Bitti",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Stage::Company => "Firma bilgileri",
            Stage::Logo => "Logo",
            Stage::Rules => "Kur, KDV ve uyarılar",
            Stage::Numbers => "Fatura numarası",
            Stage::Money => "Kasa ve banka hesapları",
            Stage::Done => "Kurulum tamam",
        }
    }

    fn next(self) -> Self {
        STAGES.get(self.number()).copied().unwrap_or(Stage::Done)
    }

    fn previous(self) -> Option<Self> {
        STAGES.get(self.number().checked_sub(2)?).copied()
    }
}

#[component]
pub fn SetupPage() -> impl IntoView {
    let settings = LocalResource::new(api::settings);
    view! {
        <h1 class="text-xl font-semibold">"Kurulum"</h1>
        <p class=LEAD>
            "Dirhem'i firmanıza göre ayarlayın. Her adımı bitirince \"Kaydet ve devam\"a basın. \
             Sonra her şeyi \"Firma ayarları\" sayfasından değiştirebilirsiniz."
        </p>
        {move || match settings.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                view! { <LoadError message=format!("Ayarlar yüklenemedi: {}", error.message()) /> }.into_any()
            }
            Some(Ok(current)) => view! { <Wizard current /> }.into_any(),
        }}
    }
}

#[component]
fn Wizard(current: Settings) -> impl IntoView {
    let query = use_query_map();
    let navigate = use_navigate();
    // Sunucunun son kaydettiği ayarlar: her adım bunun üstüne kendi alanlarını yazar.
    let saved = RwSignal::new(current);
    let accounts = LocalResource::new(|| api::money_accounts(false));

    let stage = Memo::new(move |_| {
        query.with(|q| {
            q.get_str("adim")
                .and_then(Stage::from_number)
                .unwrap_or(Stage::Company)
        })
    });
    let go = Callback::new(move |next: Stage| {
        navigate(
            &format!("{ADDRESS}?adim={}", next.number()),
            Default::default(),
        );
        window().scroll_to_with_x_and_y(0.0, 0.0);
    });
    let has_accounts = move || {
        accounts
            .get()
            .and_then(Result::ok)
            .is_some_and(|list| list.iter().any(|a| a.fields.is_active))
    };
    let done = Signal::derive(move || {
        let settings = saved.get();
        STAGES.map(|stage| match stage {
            Stage::Company | Stage::Rules | Stage::Numbers => settings.configured,
            Stage::Logo => settings.has_logo,
            Stage::Money => has_accounts(),
            Stage::Done => false,
        })
    });

    view! {
        <Stepper current=stage done go />
        <h2 class="mt-4 text-lg font-semibold">
            {move || {
                let stage = stage.get();
                format!("Adım {}/{}: {}", stage.number(), STAGES.len(), stage.title())
            }}
        </h2>
        {move || match stage.get() {
            Stage::Company => view! { <CompanyStep saved go /> }.into_any(),
            Stage::Logo => view! { <LogoStep saved go /> }.into_any(),
            Stage::Rules => view! { <RulesStep saved go /> }.into_any(),
            Stage::Numbers => view! { <NumbersStep saved go /> }.into_any(),
            Stage::Money => view! { <MoneyStep accounts go /> }.into_any(),
            Stage::Done => view! { <DoneStep saved /> }.into_any(),
        }}
    }
}

/// Adımların listesi: yapılan adımda ✓, içinde bulunulan adım koyu. Her adıma basılabilir.
#[component]
fn Stepper(current: Memo<Stage>, done: Signal<[bool; 6]>, go: Callback<Stage>) -> impl IntoView {
    view! {
        <nav aria-label="Kurulum adımları" class="mt-4 max-w-3xl">
            <ol class="grid grid-cols-6 gap-1">
                {STAGES
                    .into_iter()
                    .enumerate()
                    .map(|(index, stage)| {
                        let here = move || current.get() == stage;
                        let finished = move || done.get()[index] && !here();
                        let waiting = move || !done.get()[index] && !here();
                        view! {
                            <li>
                                <button
                                    type="button"
                                    class="flex w-full flex-col items-center gap-1 rounded-lg px-0.5 py-1.5 text-center hover:bg-slate-100"
                                    aria-current=move || here().then_some("step")
                                    on:click=move |_| go.run(stage)
                                >
                                    <span
                                        aria-hidden="true"
                                        class="inline-flex h-7 w-7 items-center justify-center rounded-full text-xs font-semibold"
                                        class=("bg-sky-700", here)
                                        class=("text-white", here)
                                        class=("bg-emerald-100", finished)
                                        class=("text-emerald-800", finished)
                                        class=("bg-slate-200", waiting)
                                        class=("text-slate-700", waiting)
                                    >
                                        {move || if finished() { "✓".to_owned() } else { stage.number().to_string() }}
                                    </span>
                                    <span class="sr-only text-xs leading-tight sm:not-sr-only" class=("font-semibold", here)>
                                        {format!("{}. {}", stage.number(), stage.short())}
                                        <span class="sr-only">{move || if finished() { " (yapıldı)" } else { "" }}</span>
                                    </span>
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ol>
        </nav>
    }
}

/// Adımın alt çubuğu: "Geri" ve adımın ileri düğmesi. Telefonda ekranın altında durur.
#[component]
fn StepActions(
    stage: Stage,
    go: Callback<Stage>,
    busy: RwSignal<bool>,
    /// İleri düğmesinin metni.
    label: &'static str,
    /// `true`: düğme formu gönderir; `false`: yalnız sonraki adıma geçer.
    #[prop(optional)]
    submit: bool,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <div class=format!("{ACTION_BAR} max-w-3xl")>
            {stage.previous().map(|previous| view! {
                <button type="button" class=SECONDARY_BUTTON on:click=move |_| go.run(previous)>
                    "← Geri"
                </button>
            })}
            <button
                type=if submit { "submit" } else { "button" }
                class=PRIMARY_BUTTON
                disabled=move || busy.get() || disabled.get()
                on:click=move |_| {
                    if !submit {
                        go.run(stage.next());
                    }
                }
            >
                {move || if busy.get() { "Kaydediliyor…" } else { label }}
            </button>
        </div>
    }
}

/// Ayarların bir kısmını kaydeder: sunucunun son ayarları `edit` ile değişir ve gönderilir.
/// Kaydedilince sonraki adım açılır.
fn save_settings(
    saved: RwSignal<Settings>,
    edit: impl FnOnce(&mut CompanySettings),
    form: StepForm,
    after: impl FnOnce() + 'static,
) {
    let mut input = saved.get_untracked().fields;
    edit(&mut input);
    form.errors.clear();
    form.general.set(None);
    form.busy.set(true);
    let session = expect_context::<Session>();
    spawn_local(async move {
        match api::save_settings(&input).await {
            Ok(settings) => {
                saved.set(settings);
                session.refresh_branding();
                after();
            }
            Err(error) => form.fail(&error),
        }
        form.busy.set(false);
    });
}

/// Bir adımın formunun durumu: alan hataları, genel hata, meşgul.
#[derive(Clone, Copy)]
struct StepForm {
    errors: FormErrors,
    general: RwSignal<Option<String>>,
    busy: RwSignal<bool>,
}

impl StepForm {
    fn new() -> Self {
        Self {
            errors: FormErrors::new(),
            general: RwSignal::new(None),
            busy: RwSignal::new(false),
        }
    }

    fn fail(self, error: &api::ApiError) {
        self.errors.set(error.field_errors().to_vec());
        let count = error.field_errors().len();
        self.general.set(Some(if count > 0 {
            fix_summary(count)
        } else {
            error.message()
        }));
    }

    /// İstemcide bulunan hatalar: gönderilmez.
    fn reject(self, client: ClientErrors) {
        self.general.set(Some(fix_summary(client.0.len())));
        self.errors.set(client.0);
    }
}

/// 1. adım: unvan, kısa ad, vergi bilgileri, iletişim.
#[component]
fn CompanyStep(saved: RwSignal<Settings>, go: Callback<Stage>) -> impl IntoView {
    let fields = saved.get_untracked().fields;
    let text = |value: Option<String>| RwSignal::new(value.unwrap_or_default());
    let legal_name = RwSignal::new(fields.legal_name);
    let short_name = text(fields.short_name);
    let tax_office = text(fields.tax_office);
    let tax_no = text(fields.tax_no);
    let phone = text(fields.phone);
    let email = text(fields.email);
    let address = text(fields.address);
    let form = StepForm::new();
    let errors = form.errors;

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        if legal_name.get_untracked().trim().is_empty() {
            let mut client = ClientErrors::default();
            client.add("legal_name", "Unvanı yazın.");
            return form.reject(client);
        }
        save_settings(
            saved,
            |input| {
                input.legal_name = legal_name.get_untracked().trim().to_owned();
                input.short_name = optional_text(&short_name.get_untracked());
                input.tax_office = optional_text(&tax_office.get_untracked());
                input.tax_no = optional_text(&tax_no.get_untracked());
                input.phone = optional_text(&phone.get_untracked());
                input.email = optional_text(&email.get_untracked());
                input.address = optional_text(&address.get_untracked());
            },
            form,
            move || go.run(Stage::Logo),
        );
    };

    view! {
        <form on:submit=submit novalidate>
            <section class=CARD aria-label="Firma bilgileri">
                <p class="text-sm text-slate-600">
                    "Bu bilgiler teklif, ekstre ve fatura suretinin başında yazar."
                </p>
                <TextField
                    label="Unvan"
                    value=legal_name
                    errors
                    field="legal_name"
                    max_length=200
                    autocomplete="organization"
                    hint="Firmanın resmî adı. Örnek: Örnek Medikal Ticaret Ltd."
                />
                <TextField
                    label="Kısa ad"
                    value=short_name
                    errors
                    field="short_name"
                    max_length=40
                    hint="Menüde ve giriş ekranında yazar. Boş bırakırsanız unvan yazar."
                />
                <div class="grid gap-4 sm:grid-cols-2">
                    <TextField label="Vergi dairesi" value=tax_office errors field="tax_office" />
                    <TextField label="Vergi numarası" value=tax_no errors field="tax_no" />
                    <TextField
                        label="Telefon"
                        value=phone
                        errors
                        field="phone"
                        input_type="tel"
                        autocomplete="tel"
                    />
                    <TextField
                        label="E-posta"
                        value=email
                        errors
                        field="email"
                        input_type="email"
                        autocomplete="email"
                    />
                </div>
                <Field label="Adres" error=errors.get("address")>
                    <textarea
                        rows="3"
                        bind:value=address
                        aria-invalid=errors.invalid("address")
                        class=INPUT
                    ></textarea>
                </Field>
                <ErrorAlert message=form.general />
            </section>
            <StepActions stage=Stage::Company go busy=form.busy label="Kaydet ve devam →" submit=true />
        </form>
    }
}

/// 2. adım: logo. Seçilen logo hemen yüklenir; logo yoksa adım geçilir.
#[component]
fn LogoStep(saved: RwSignal<Settings>, go: Callback<Stage>) -> impl IntoView {
    let has_logo = RwSignal::new(saved.get_untracked().has_logo);
    Effect::new(move |_| {
        let has = has_logo.get();
        saved.update(|s| s.has_logo = has);
    });
    let busy = RwSignal::new(false);
    view! {
        <section class=CARD aria-label="Logo">
            <p class="text-sm text-slate-600">
                "Logonuz yoksa bu adımı geçin. Çıktılarda Dirhem'in logosu görünür."
            </p>
            <LogoField has_logo editable=true />
        </section>
        <StepActions stage=Stage::Logo go busy label="Devam →" />
    }
}

/// 3. adım: kur kuralı, ithalat KDV'si, kalem sınırı, SKT uyarıları.
#[component]
fn RulesStep(saved: RwSignal<Settings>, go: Callback<Stage>) -> impl IntoView {
    let fields = saved.get_untracked().fields;
    let rate_kind = RwSignal::new(fields.rate_kind);
    let rate_date_rule = RwSignal::new(fields.rate_date_rule);
    let import_vat_deductible = RwSignal::new(fields.import_vat_deductible);
    let invoice_max_lines = RwSignal::new(fields.invoice_max_lines.to_string());
    let expiry_warn_days = RwSignal::new(
        fields
            .expiry_warn_days
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    );
    let form = StepForm::new();
    let errors = form.errors;
    let configured = move || saved.with(|s| s.configured);

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut client = ClientErrors::default();
        let mut days = Vec::new();
        for part in expiry_warn_days
            .get_untracked()
            .split([',', ' '])
            .filter(|p| !p.is_empty())
        {
            match client.whole("expiry_warn_days", part) {
                Some(n) => days.push(n),
                None => break,
            }
        }
        let max_lines = client.whole("invoice_max_lines", &invoice_max_lines.get_untracked());
        if max_lines.is_none() {
            client.add("invoice_max_lines", "Kalem sınırını yazın.");
        }
        if !client.is_empty() {
            return form.reject(client);
        }
        save_settings(
            saved,
            |input| {
                input.rate_kind = rate_kind.get_untracked();
                input.rate_date_rule = rate_date_rule.get_untracked();
                input.import_vat_deductible = import_vat_deductible.get_untracked();
                input.invoice_max_lines = max_lines.unwrap_or_default();
                input.expiry_warn_days = days;
            },
            form,
            move || go.run(Stage::Numbers),
        );
    };

    view! {
        <form on:submit=submit novalidate>
            <NeedsCompany saved go />
            <section class=CARD aria-label="Kur, KDV ve uyarılar">
                <p class="text-sm text-slate-600">
                    "Bu kuralları mali müşavirinize sorun. Emin değilseniz, öneriyle devam edin."
                </p>
                <h3 class="font-medium">"Kur"</h3>
                <p class="text-sm text-slate-600">
                    "Dirhem kurları her gün KKTC Merkez Bankası'ndan alır. Kesilmiş belgenin kuru sonradan değişmez."
                </p>
                <RateFields rate_kind rate_date_rule errors />
                <h3 class="font-medium">"KDV"</h3>
                <Checkbox
                    label="İthalatta ödenen KDV indirilir"
                    checked=import_vat_deductible
                    hint="(işaretli değilse KDV malın maliyetine girer)"
                />
                <h3 class="font-medium">"Fatura ve stok"</h3>
                <div class="grid gap-4 sm:grid-cols-2">
                    <TextField
                        label="Faturada en çok kalem"
                        value=invoice_max_lines
                        errors
                        field="invoice_max_lines"
                        input_mode="numeric"
                        numeric=true
                        hint="Matbu forma sığan satır sayısı. Formunuzdaki satırları sayın."
                    />
                    <TextField
                        label="SKT uyarı eşikleri (gün)"
                        value=expiry_warn_days
                        errors
                        field="expiry_warn_days"
                        hint="Son kullanma tarihine kaç gün kala uyarılsın. Örnek: 180, 90"
                    />
                </div>
                <ErrorAlert message=form.general />
            </section>
            <StepActions
                stage=Stage::Rules
                go
                busy=form.busy
                label="Kaydet ve devam →"
                submit=true
                disabled=Signal::derive(move || !configured())
            />
        </form>
    }
}

/// Firma bilgileri kaydedilmeden ayar kaydedilmez (unvan zorunlu): 1. adıma yollar.
#[component]
fn NeedsCompany(saved: RwSignal<Settings>, go: Callback<Stage>) -> impl IntoView {
    view! {
        <Show when=move || !saved.with(|s| s.configured)>
            <p class="mt-4 max-w-3xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                "Önce firma bilgilerini kaydedin. "
                <button type="button" class="font-medium underline" on:click=move |_| go.run(Stage::Company)>
                    "1. adıma dönün"
                </button>
            </p>
        </Show>
    }
}

/// 4. adım: satış faturası öneki ve ilk boş matbu formun numarası.
#[component]
fn NumbersStep(saved: RwSignal<Settings>, go: Callback<Stage>) -> impl IntoView {
    let current = saved.get_untracked();
    let locked = current.invoice_prefix_locked;
    // Önek hiç seçilmediyse (varsayılan ve bu yıl fatura yok) unvandan önerilir.
    let initial = if !locked && current.fields.invoice_prefix == DEFAULT_INVOICE_PREFIX {
        suggest_prefix(&current.fields.legal_name)
    } else {
        current.fields.invoice_prefix.clone()
    };
    let prefix = RwSignal::new(initial);
    let form_start = RwSignal::new(String::new());
    let forms = LocalResource::new(api_month::form_numbers);
    let form = StepForm::new();
    let errors = form.errors;
    let configured = move || saved.with(|s| s.configured);
    let year = today().year();

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut client = ClientErrors::default();
        let start = client.whole("start_no", &form_start.get_untracked());
        if start == Some(0) {
            client.add("start_no", "Matbu numara 1 ya da daha büyük olmalı.");
        }
        if !client.is_empty() {
            return form.reject(client);
        }
        let prefix_text = prefix.get_untracked().trim().to_uppercase();
        save_settings(
            saved,
            move |input| input.invoice_prefix = prefix_text,
            form,
            move || match start {
                // Önek kaydedildi; ilk matbu numara ayrı yazılır.
                Some(start_no) => {
                    form.busy.set(true);
                    spawn_local(async move {
                        match api_month::set_form_start(&FormStartInput { start_no }).await {
                            Ok(_) => go.run(Stage::Money),
                            Err(error) => form.fail(&error),
                        }
                        form.busy.set(false);
                    });
                }
                None => go.run(Stage::Money),
            },
        );
    };

    view! {
        <form on:submit=submit novalidate>
            <NeedsCompany saved go />
            <section class=CARD aria-label="Fatura numarası">
                <p class="text-sm text-slate-600">
                    "Dirhem her satış faturasına bir numara verir: önek, yıl ve sıra. Matbu formun \
                     üstündeki numara ayrıdır: \"Matbu no\"."
                </p>
                <div class="grid gap-4 sm:grid-cols-2">
                    <TextField
                        label="Fatura öneki"
                        value=prefix
                        errors
                        field="invoice_prefix"
                        max_length=6
                        disabled=Signal::derive(move || locked)
                        hint="Büyük harf ya da rakam, en çok 6 karakter. Örnek: firmanın baş harfleri."
                    />
                    <p class="self-center text-sm">
                        <span class="text-slate-600">"İlk fatura: "</span>
                        <span class="font-medium tabular-nums">
                            {move || format!("{}-{year}-00001", prefix.get().trim().to_uppercase())}
                        </span>
                    </p>
                </div>
                <Show when=move || locked>
                    <p class="text-sm text-slate-600">"Bu yıl fatura kesildi: önek yıl içinde değişmez."</p>
                </Show>
                <TextField
                    label="İlk boş matbu formun numarası"
                    value=form_start
                    errors
                    field="start_no"
                    input_mode="numeric"
                    numeric=true
                    class="sm:max-w-xs"
                    hint="Elinizdeki formların en küçük numarası. Boş bırakırsanız Dirhem 1'den önerir."
                />
                {move || forms.get().and_then(Result::ok).map(|report| view! {
                    <p class="text-sm text-slate-600">
                        {format!("Sıradaki matbu no şu an {}.", report.next_form_no)}
                    </p>
                })}
                <p class="text-sm text-slate-600">
                    "Eski programınızda bu yıl fatura kestiyseniz, son numarayı "
                    <A href="/acilis" attr:class="font-medium text-sky-800 hover:underline">"Açılış"</A>
                    " sayfasında devralın. Dirhem numarayı oradan sürdürür."
                </p>
                <ErrorAlert message=form.general />
            </section>
            <StepActions
                stage=Stage::Numbers
                go
                busy=form.busy
                label="Kaydet ve devam →"
                submit=true
                disabled=Signal::derive(move || !configured())
            />
        </form>
    }
}

/// Yeni banka hesabının satırı.
#[derive(Clone, Copy)]
struct BankRow {
    key: usize,
    name: RwSignal<String>,
    currency: RwSignal<Currency>,
    iban: RwSignal<String>,
}

impl BankRow {
    fn new(key: usize) -> Self {
        Self {
            key,
            name: RwSignal::new(String::new()),
            currency: RwSignal::new(Currency::Try),
            iban: RwSignal::new(String::new()),
        }
    }
}

/// Paranın adı: hesap adında "TL", ötekilerde kodu.
fn currency_label(currency: Currency) -> &'static str {
    match currency {
        Currency::Try => "TL",
        other => other.code(),
    }
}

/// 5. adım: kasa ve banka hesapları. Hesap yoksa kasalar işaretle, bankalar satırla açılır.
#[component]
fn MoneyStep(
    accounts: LocalResource<Result<Vec<MoneyAccount>, api::ApiError>>,
    go: Callback<Stage>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Kasalar: TL kasa işaretli başlar (maaş TL hesaptan ödenir).
    let cash = Currency::ALL.map(|currency| (currency, RwSignal::new(currency == Currency::Try)));
    let banks = RwSignal::new(vec![BankRow::new(0)]);
    let next_key = StoredValue::new(1_usize);
    let form = StepForm::new();

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut inputs: Vec<MoneyAccountInput> = cash
            .iter()
            .filter(|(_, checked)| checked.get_untracked())
            .map(|(currency, _)| MoneyAccountInput {
                kind: MoneyAccountKind::Cash,
                name: format!("Kasa {}", currency_label(*currency)),
                currency: *currency,
                iban: None,
                is_active: true,
            })
            .collect();
        for row in banks.get_untracked() {
            let name = row.name.get_untracked().trim().to_owned();
            let iban = optional_text(&row.iban.get_untracked());
            if name.is_empty() && iban.is_none() {
                continue;
            }
            if name.is_empty() {
                form.general.set(Some(
                    "IBAN'ı yazılan banka hesabının adını da yazın.".to_owned(),
                ));
                return;
            }
            inputs.push(MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name,
                currency: row.currency.get_untracked(),
                iban: iban.map(|iban| iban.replace(' ', "").to_uppercase()),
                is_active: true,
            });
        }
        if inputs.is_empty() {
            return go.run(Stage::Done);
        }
        form.general.set(None);
        form.busy.set(true);
        spawn_local(async move {
            let mut opened = 0;
            for input in &inputs {
                match api::save_money_account(Uuid::now_v7(), input).await {
                    Ok(_) => opened += 1,
                    Err(error) => {
                        let reasons = error
                            .field_errors()
                            .iter()
                            .map(|e| e.message.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        form.general.set(Some(format!(
                            "\"{}\" açılamadı: {}",
                            input.name,
                            if reasons.is_empty() {
                                error.message()
                            } else {
                                reasons
                            }
                        )));
                        break;
                    }
                }
            }
            accounts.refetch();
            form.busy.set(false);
            if opened > 0 {
                toasts.show(format!("{opened} hesap açıldı."));
            }
            if opened == inputs.len() {
                go.run(Stage::Done);
            }
        });
    };

    let existing = move || {
        accounts.get().and_then(Result::ok).map(|list| {
            list.into_iter()
                .filter(|a| a.fields.is_active)
                .collect::<Vec<_>>()
        })
    };

    view! {
        {move || match existing() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            // Hesap açılmış: liste ve kasa-banka sayfasına bağlantı.
            Some(list) if !list.is_empty() => view! {
                <section class=CARD aria-label="Kasa ve banka hesapları">
                    <p class="text-sm text-slate-600">
                        "Tahsilat, ödeme ve masraf bu hesaplardan yapılır. Yeni hesabı \"Kasa ve banka\" \
                         sayfasından açın."
                    </p>
                    <ul class="divide-y divide-slate-100 text-sm">
                        {list.into_iter().map(|account| view! {
                            <li class="flex justify-between gap-3 py-2">
                                <span class="font-medium">{account.fields.name}</span>
                                <span class="text-slate-600">{account.fields.currency.code()}</span>
                            </li>
                        }).collect_view()}
                    </ul>
                    <A href="/kasa-banka/yeni" attr:class="inline-block text-sm font-medium text-sky-800 hover:underline">
                        "Yeni hesap açın"
                    </A>
                </section>
                <StepActions stage=Stage::Money go busy=form.busy label="Devam →" />
            }
            .into_any(),
            Some(_) => view! {
                <form on:submit=submit novalidate>
                    <section class=CARD aria-label="Kasa ve banka hesapları">
                        <p class="text-sm text-slate-600">
                            "Tahsilat, ödeme ve masraf bu hesaplardan yapılır. Personelin maaşı TL \
                             hesaptan ödenir."
                        </p>
                        <h3 class="font-medium">"Kasalar"</h3>
                        <div class="flex flex-wrap gap-x-6 gap-y-2">
                            {cash.into_iter().map(|(currency, checked)| {
                                let label: &'static str = match currency {
                                    Currency::Try => "TL kasa",
                                    Currency::Eur => "EUR kasa",
                                    Currency::Usd => "USD kasa",
                                };
                                view! { <Checkbox label checked /> }
                            }).collect_view()}
                        </div>
                        <h3 class="font-medium">"Banka hesapları"</h3>
                        <div class="space-y-3">
                            <For each=move || banks.get() key=|row| row.key let:row>
                                <div class="grid gap-3 rounded-lg border border-slate-200 p-3 sm:grid-cols-[1fr_8rem]">
                                    <label class="block space-y-1">
                                        <span class="text-sm font-medium text-slate-700">"Hesabın adı"</span>
                                        <input
                                            type="text"
                                            placeholder="İş Bankası TL"
                                            bind:value=row.name
                                            class=INPUT
                                        />
                                    </label>
                                    <label class="block space-y-1">
                                        <span class="text-sm font-medium text-slate-700">"Para birimi"</span>
                                        <select
                                            class=INPUT
                                            on:change=move |event| {
                                                let code = event_target_value(&event);
                                                if let Some(currency) = Currency::ALL.into_iter().find(|c| c.code() == code) {
                                                    row.currency.set(currency);
                                                }
                                            }
                                        >
                                            {Currency::ALL.into_iter().map(|currency| view! {
                                                <option
                                                    value=currency.code()
                                                    selected=move || row.currency.get() == currency
                                                >
                                                    {currency.code()}
                                                </option>
                                            }).collect_view()}
                                        </select>
                                    </label>
                                    <label class="block space-y-1 sm:col-span-2">
                                        <span class="text-sm font-medium text-slate-700">"IBAN"</span>
                                        <input
                                            type="text"
                                            placeholder="TR00 0000 0000 0000 0000 0000 00"
                                            spellcheck="false"
                                            bind:value=row.iban
                                            class=INPUT
                                        />
                                    </label>
                                    <div class="sm:col-span-2">
                                        <button
                                            type="button"
                                            class="text-sm font-medium text-slate-600 hover:underline"
                                            on:click=move |_| banks.update(|rows| rows.retain(|r| r.key != row.key))
                                        >
                                            "Satırı kaldır"
                                        </button>
                                    </div>
                                </div>
                            </For>
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| {
                                    let key = next_key.get_value();
                                    next_key.set_value(key + 1);
                                    banks.update(|rows| rows.push(BankRow::new(key)));
                                }
                            >
                                "Banka hesabı ekle"
                            </button>
                        </div>
                        <p class="text-xs text-slate-500">
                            "Boş satır açılmaz. Hesabın türü ve para birimi sonradan değişmez."
                        </p>
                        <ErrorAlert message=form.general />
                    </section>
                    <StepActions stage=Stage::Money go busy=form.busy label="Hesapları aç ve devam →" submit=true />
                </form>
            }
            .into_any(),
        }}
    }
}

/// 6. adım: kurulumun özeti ve sonraki işler.
#[component]
fn DoneStep(saved: RwSignal<Settings>) -> impl IntoView {
    let next: [(&str, &str, &str); 5] = [
        (
            "Açılış",
            "/acilis",
            "Geçiş günündeki kasa ve banka bakiyelerini, ödenmemiş faturaları ve stoğu yazın.",
        ),
        (
            "Kullanıcılar",
            "/kullanicilar",
            "Ofiste Dirhem'i kullanacak herkese kendi kullanıcısını açın.",
        ),
        ("Ürünler", "/urunler", "Sattığınız ürünleri ekleyin."),
        (
            "Cariler",
            "/cariler",
            "Müşterileri ve tedarikçileri ekleyin.",
        ),
        (
            "Baskı denemesi",
            "/baski-denemesi",
            "Örnek faturayı boş matbu formun üstüne basıp yerleri kontrol edin.",
        ),
    ];
    view! {
        <section class=CARD aria-label="Kurulum tamam">
            <p class="text-sm">
                {move || {
                    let settings = saved.get();
                    if settings.configured {
                        format!(
                            "{} için temel ayarlar kaydedildi. Fatura numaraları {}-{}-00001 biçimindedir.",
                            settings.fields.legal_name,
                            settings.fields.invoice_prefix,
                            today().year(),
                        )
                    } else {
                        "Firma bilgileri kaydedilmedi. Önce 1. adımı bitirin.".to_owned()
                    }
                }}
            </p>
            <h3 class="font-medium">"Sonraki işler"</h3>
            <ol class="list-decimal space-y-2 pl-5 text-sm">
                {next.into_iter().map(|(title, href, detail)| view! {
                    <li>
                        <A href=href attr:class="font-medium text-sky-800 hover:underline">{title}</A>
                        <span class="text-slate-600">{format!(": {detail}")}</span>
                    </li>
                }).collect_view()}
            </ol>
            <p class="text-sm text-slate-600">
                "Ana sayfadaki \"Kuruluş adımları\" kartı kalan işleri gösterir."
            </p>
        </section>
        <div class=format!("{ACTION_BAR} max-w-3xl")>
            <A href="/" attr:class=PRIMARY_BUTTON>"Ana sayfaya git"</A>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_are_numbered_from_one_and_follow_each_other() {
        for (index, stage) in STAGES.into_iter().enumerate() {
            assert_eq!(stage.number(), index + 1);
            assert_eq!(Stage::from_number(&(index + 1).to_string()), Some(stage));
        }
        assert_eq!(Stage::from_number("0"), None);
        assert_eq!(Stage::from_number("7"), None);
        assert_eq!(Stage::Company.previous(), None);
        assert_eq!(Stage::Logo.previous(), Some(Stage::Company));
        assert_eq!(Stage::Money.next(), Stage::Done);
        assert_eq!(Stage::Done.next(), Stage::Done);
    }
}
