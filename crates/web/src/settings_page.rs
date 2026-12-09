//! Firma ayarları: unvan ve vergi bilgileri, kur kuralı, uyarı eşikleri, vade hatırlatmalarının
//! kuralı (`reminders_page::RuleFields`). Tek "Kaydet" bütün bölümleri kaydeder; telefonda
//! ekranın altında durur. Kaydedilmemiş değişiklik varken sayfadan çıkılırsa sorulur.

use dirhem_api_types::{CompanySettings, Permission, Settings};
use dirhem_domain::format;
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api;
use crate::company_ui::{LogoField, RateFields};
use crate::money_ui::fix_summary;
use crate::ui::{
    ACTION_BAR, Checkbox, ClientErrors, ErrorAlert, Field, FormErrors, INPUT, LEAD, LoadError,
    NOTE_BOX, PRIMARY_BUTTON, TextField, Toasts, Unsaved, UnsavedGuard, can, optional_text,
    show_save_error,
};

#[component]
pub fn SettingsPage() -> impl IntoView {
    let settings = LocalResource::new(api::settings);
    view! {
        <h1 class="text-xl font-semibold">"Firma ayarları"</h1>
        <p class=LEAD>
            "Firmanın bilgileri ve Dirhem'in genel kuralları: kur, uyarı eşikleri, fatura kalem sınırı ve \
             vade hatırlatmaları. Alttaki tek \"Kaydet\" düğmesi bütün bölümleri kaydeder; kaydetmeden \
             çıkarsanız Dirhem sorar."
        </p>
        <Show when=move || can(Permission::SettingsEdit).get()>
            <p class="mt-1 text-sm">
                <A href="/kurulum" attr:class="font-medium text-sky-800 hover:underline">
                    "Kurulum sihirbazı"
                </A>
                <span class="text-slate-600">": ayarları adım adım yapın."</span>
            </p>
        </Show>
        {move || match settings.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                view! { <LoadError message=format!("Ayarlar yüklenemedi: {}", error.message()) /> }.into_any()
            }
            Some(Ok(current)) => view! { <SettingsForm current /> }.into_any(),
        }}
    }
}

#[component]
fn SettingsForm(current: Settings) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let unsaved = expect_context::<Unsaved>();
    let editable = can(Permission::SettingsEdit);
    let fields = current.fields;
    let text = |value: Option<String>| RwSignal::new(value.unwrap_or_default());

    let legal_name = RwSignal::new(fields.legal_name);
    let short_name = text(fields.short_name);
    let tax_office = text(fields.tax_office);
    let tax_no = text(fields.tax_no);
    let address = text(fields.address);
    let phone = text(fields.phone);
    let email = text(fields.email);
    let invoice_prefix = RwSignal::new(fields.invoice_prefix);
    let prefix_locked = current.invoice_prefix_locked;
    let has_logo = RwSignal::new(current.has_logo);
    let session = expect_context::<crate::app::Session>();
    let rate_kind = RwSignal::new(fields.rate_kind);
    let rate_date_rule = RwSignal::new(fields.rate_date_rule);
    let expiry_warn_days = RwSignal::new(
        fields
            .expiry_warn_days
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    );
    let invoice_max_lines = RwSignal::new(fields.invoice_max_lines.to_string());
    let import_vat_deductible = RwSignal::new(fields.import_vat_deductible);
    let reminder_rules = crate::reminders_page::RuleFields::new(&fields.reminders);
    let configured = RwSignal::new(current.configured);

    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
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
        if max_lines.is_none() && !client.0.iter().any(|e| e.field == "invoice_max_lines") {
            client.add("invoice_max_lines", "Kalem sınırını yazın.");
        }
        let reminders = reminder_rules.read(&mut client);
        if !client.is_empty() {
            general.set(Some(fix_summary(client.0.len())));
            return errors.set(client.0);
        }
        let input = CompanySettings {
            legal_name: legal_name.get_untracked().trim().to_owned(),
            short_name: optional_text(&short_name.get_untracked()),
            tax_office: optional_text(&tax_office.get_untracked()),
            tax_no: optional_text(&tax_no.get_untracked()),
            address: optional_text(&address.get_untracked()),
            phone: optional_text(&phone.get_untracked()),
            email: optional_text(&email.get_untracked()),
            invoice_prefix: invoice_prefix.get_untracked().trim().to_uppercase(),
            rate_kind: rate_kind.get_untracked(),
            rate_date_rule: rate_date_rule.get_untracked(),
            expiry_warn_days: days,
            invoice_max_lines: max_lines.unwrap_or_default(),
            import_vat_deductible: import_vat_deductible.get_untracked(),
            reminders,
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api::save_settings(&input).await {
                Ok(saved) => {
                    unsaved.dirty.set(false);
                    configured.set(true);
                    invoice_prefix.set(saved.fields.invoice_prefix.clone());
                    session.refresh_branding();
                    expiry_warn_days.set(
                        saved
                            .fields
                            .expiry_warn_days
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                    toasts.show("Firma ayarları kaydedildi.");
                }
                Err(error) => {
                    show_save_error(&error, errors, general, None);
                    let count = error.field_errors().len();
                    if count > 0 {
                        general.set(Some(fix_summary(count)));
                    }
                }
            }
            busy.set(false);
        });
    };

    let readonly = Signal::derive(move || !editable.get());
    view! {
        <Show when=move || !configured.get()>
            <p class="mt-3 max-w-3xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                "Firma bilgileri henüz girilmedi. Faturada ve raporlarda unvanın görünmesi için doldurun."
            </p>
        </Show>
        // Salt okunur durumun nedeni: alanlar kapalı, "Kaydet" yok.
        <Show when=move || readonly.get()>
            <p class="mt-3 max-w-3xl rounded-lg bg-slate-100 px-3 py-2 text-sm text-slate-700">
                "Ayarları yalnızca görebilirsiniz: değiştirmek için rolünüzde \"Firma ayarları\" izni \
                 gerekir. Yöneticinize sorun."
            </p>
        </Show>
        <UnsavedGuard>
        <form on:submit=submit novalidate class="mt-4 max-w-3xl space-y-6">
            <fieldset disabled=move || readonly.get() class="space-y-6">
                <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                    <h2 class="font-semibold">"Firma"</h2>
                    <TextField
                        label="Unvan"
                        value=legal_name
                        errors
                        field="legal_name"
                        max_length=200
                        hint="Firmanın resmî adı: teklif, ekstre ve fatura çıktılarının başlığında yazar."
                    />
                    <TextField
                        label="Kısa ad"
                        value=short_name
                        errors
                        field="short_name"
                        max_length=40
                        hint="Menüde, giriş ekranında ve sekme başlığında yazar. Boşsa unvan yazar."
                    />
                    <div class="grid gap-4 sm:grid-cols-3">
                        <TextField
                            label="Vergi dairesi"
                            value=tax_office
                            errors
                            field="tax_office"
                            hint="Çıktıların başlığında yazar."
                        />
                        <TextField
                            label="Vergi numarası"
                            value=tax_no
                            errors
                            field="tax_no"
                            hint="Çıktıların başlığında yazar."
                        />
                        <TextField
                            label="Telefon"
                            value=phone
                            errors
                            field="phone"
                            input_type="tel"
                            hint="Çıktıların başlığında yazar."
                        />
                    </div>
                    <Field
                        label="Adres"
                        error=errors.get("address")
                        hint="Çıktıların başlığında, unvanın altında yazar."
                    >
                        <textarea
                            rows="3"
                            bind:value=address
                            aria-invalid=errors.invalid("address")
                            class=INPUT
                        ></textarea>
                    </Field>
                    <TextField
                        label="E-posta"
                        value=email
                        errors
                        field="email"
                        input_type="email"
                        hint="Teklif ve ekstre çıktılarının başlığında, telefonun yanında yazar."
                    />
                </section>

                <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                    <h2 class="font-semibold">"Logo"</h2>
                    // Logo "Kaydet"i beklemez: seçilince yüklenir.
                    <LogoField has_logo editable />
                </section>

                <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                    <h2 class="font-semibold">"Fatura numarası"</h2>
                    <div class="grid gap-4 sm:grid-cols-2">
                        <TextField
                            label="Fatura öneki"
                            value=invoice_prefix
                            errors
                            field="invoice_prefix"
                            max_length=6
                            disabled=Signal::derive(move || prefix_locked)
                            hint="Büyük harf ya da rakam, en çok 6 karakter."
                        />
                        <p class="self-center text-sm text-slate-600">
                            {move || format!(
                                "Fatura numarası: {}-{}-00001",
                                invoice_prefix.get().trim().to_uppercase(),
                                crate::money_ui::today().year(),
                            )}
                        </p>
                    </div>
                    <Show when=move || prefix_locked>
                        <p class="text-sm text-slate-600">
                            "Bu yıl fatura kesildi: önek yıl içinde değişmez."
                        </p>
                    </Show>
                </section>

                <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                    <h2 class="font-semibold">"Kur"</h2>
                    <p class="text-sm text-slate-600">
                        "Kurlar her gün KKTC Merkez Bankası'ndan alınır. Hangi kurun ve hangi günün kurunun kullanılacağını \
                         mali müşavirinize sorun; kesilmiş belgelerin kuru sonradan değişmez."
                    </p>
                    <RateFields rate_kind rate_date_rule errors />
                </section>

                <section class="space-y-4 rounded-xl bg-white p-5 shadow-sm">
                    <h2 class="font-semibold">"Uyarılar ve fatura"</h2>
                    <div class="grid gap-4 sm:grid-cols-2">
                        <TextField
                            label="SKT uyarı eşikleri (gün)"
                            value=expiry_warn_days
                            errors
                            field="expiry_warn_days"
                            hint="Virgülle ayırın. Örnek: 180, 90 (6 ay ve 3 ay kala)"
                        />
                        <TextField
                            label="Faturada en çok kalem"
                            value=invoice_max_lines
                            errors
                            field="invoice_max_lines"
                            input_mode="numeric"
                            numeric=true
                            hint="Matbu forma sığan satır sayısı; fatura bundan uzun olamaz."
                        />
                    </div>
                    <Checkbox
                        label="İthalatta ödenen KDV indirilir"
                        checked=import_vat_deductible
                        hint="(mali müşavire sorun; işaretli değilse KDV malın maliyetine girer)"
                    />
                    <p class="text-sm text-slate-600">
                        "Dönem kilidi: "
                        {match current.period_lock_date {
                            Some(date) => format!("{} ve öncesine kayıt atılamaz.", format::date(date)),
                            None => "yok.".to_owned(),
                        }}
                        " Buradan değişmez; "
                        <A href="/kdv" attr:class="font-medium text-sky-800 hover:underline">
                            "KDV ve dönem kilidi"
                        </A>
                        " sayfasından değiştirilir."
                    </p>
                </section>

                {reminder_rules.view(errors)}
            </fieldset>

            <ErrorAlert message=general />
            // Telefonda düğme ekranın altında durur: uzun sayfanın sonuna inmek gerekmez.
            <Show when=move || editable.get()>
                <div class=ACTION_BAR>
                    <button type="submit" class=PRIMARY_BUTTON disabled=move || busy.get()>
                        {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet" }}
                    </button>
                </div>
            </Show>
        </form>
        </UnsavedGuard>
    }
}
