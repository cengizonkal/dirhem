//! Değişiklik geçmişi (PLAN.md 6.11): kartın altındaki geçmiş ve genel akış sayfası.

use dirhem_api_types::{AuditEntry, FieldChange, Lookups, Permission};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos::task::spawn_local;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use crate::api::{self, AuditQuery};
use crate::ui::{EmptyState, INPUT, LEAD, LoadError, NOTE_BOX, SECONDARY_BUTTON};

/// Kayıt türlerinin ekrandaki adı.
const ENTITY_TYPES: &[(&str, &str)] = &[
    ("sales_invoice", "Satış faturası"),
    ("quote", "Teklif / proforma"),
    ("purchase_invoice", "Alış faturası"),
    ("import_file", "İthalat dosyası"),
    ("import_cost", "İthalat masrafı"),
    ("stock_count", "Sayım"),
    ("stock_issue", "Hediye / imha"),
    ("production", "Üretim"),
    ("product", "Ürün"),
    ("party", "Cari"),
    ("customer_price", "Anlaşmalı fiyat"),
    ("money_account", "Kasa/banka"),
    ("payment", "Tahsilat / ödeme"),
    ("payment_allocation", "Eşleştirme"),
    ("cheque", "Çek"),
    ("money_transfer", "Virman / bozdurma"),
    ("owner_movement", "Sahip hareketi"),
    ("expense", "Masraf fişi"),
    ("expense_category", "Gider kategorisi"),
    ("recurring_expense", "Tekrarlayan gider"),
    ("fixed_asset", "Demirbaş"),
    ("loan", "Kredi"),
    ("weekly_report", "Haftalık özet"),
    ("employee", "Personel"),
    ("payroll_accrual", "Yazılan maaş"),
    ("salary_payment", "Maaş ödemesi"),
    ("exchange_rate", "Kur"),
    ("fx_revaluation", "Kur değerlemesi"),
    ("year_end_closing", "Yıl sonu kapanışı"),
    ("period_end_settings", "Değerlenen hesap grupları"),
    ("settings", "Firma ayarları"),
    ("system_update", "Güncelleme"),
    ("user", "Kullanıcı"),
    ("role", "Rol"),
];

/// İşlemlerin ekrandaki adı.
const ACTIONS: &[(&str, &str)] = &[
    ("create", "Ekleme"),
    ("update", "Değişiklik"),
    ("post", "Fatura kesme"),
    ("cancel", "İptal"),
    ("delete", "Silme"),
    ("password_reset", "Parola sıfırlama"),
    ("receive", "Mal girişi"),
    ("close", "Kapanış"),
    ("attach", "Belge eki"),
    ("match", "Eşleme"),
    ("unmatch", "Eşleme geri alma"),
    ("collect", "Çek tahsili"),
    ("endorse", "Çek cirosu"),
    ("bounce", "Karşılıksız"),
    ("return", "Çek iadesi"),
    ("send", "Teklif gönderme"),
    ("accept", "Teklif kabulü"),
    ("reject", "Teklif reddi"),
    ("invoice", "Faturaya dönüştürme"),
    ("deliver", "Teslim"),
    ("undeliver", "Teslim geri alma"),
    ("revalue", "Kur değerlemesi"),
    ("disburse", "Kredi kullandırımı"),
    ("repay", "Kredi ödemesi"),
    ("erase", "Bütün verileri silme"),
];

/// API alan adlarının Türkçe etiketleri, kayıt türüne göre.
fn field_label(entity_type: &str, field: &str) -> String {
    let label = match (entity_type, field) {
        (_, "is_active") => "Aktif",
        (_, "default_currency") => "Para birimi",
        (_, "iban") => "IBAN",
        ("product", "code") => "Stok kodu",
        ("product", "name") => "Ürün adı",
        ("product", "brand") => "Marka",
        ("product", "kind") => "Tür",
        ("product", "category") => "Kategori",
        ("product", "tax_rate_id") => "KDV oranı",
        ("product", "list_price") => "Liste fiyatı",
        ("product", "expiry_tracked") => "SKT takibi",
        ("product", "units_per_box") => "Kutu içi adet",
        ("product", "reorder_level") => "Kritik stok",
        ("party", "name") => "Unvan",
        ("party", "is_customer") => "Müşteri",
        ("party", "is_supplier") => "Tedarikçi",
        ("party", "tax_office") => "Vergi dairesi",
        ("party", "tax_no") => "Vergi no",
        ("party", "address") => "Adres",
        ("party", "phone") => "Telefon",
        ("party", "email") => "E-posta",
        ("party", "payment_term_days") => "Vade (gün)",
        ("party", "default_discount_percent") => "İskonto",
        ("party", "credit_limits") => "Risk limiti",
        ("party", "supplier_origin") => "Tedarikçi yeri",
        ("party", "supplier_payment_terms") => "Ödeme koşulu",
        ("party", "swift") => "SWIFT",
        ("party", "notes") => "Notlar",
        ("money_account", "kind") => "Tür",
        ("money_account", "name") => "Ad",
        ("money_account", "currency") => "Para birimi",
        ("user", "username") => "Kullanıcı adı",
        ("user", "display_name") => "Görünen ad",
        ("user", "role") => "Rol",
        ("role", "name") => "Ad",
        ("sales_invoice", "customer") => "Müşteri",
        ("sales_invoice", "invoice_date") => "Fatura tarihi",
        ("sales_invoice", "currency") => "Para birimi",
        ("sales_invoice", "lines") => "Kalem sayısı",
        ("sales_invoice", "gross") => "Toplam",
        ("quote", "kind") => "Tür",
        ("quote", "customer") => "Müşteri",
        ("quote", "quote_date") => "Teklif tarihi",
        ("quote", "valid_until") => "Geçerlilik",
        ("quote", "currency") => "Para birimi",
        ("quote", "lines") => "Kalem sayısı",
        ("quote", "gross") => "Toplam",
        ("purchase_invoice", "supplier") => "Tedarikçi",
        ("purchase_invoice", "supplier_invoice_no") => "Fatura no",
        ("purchase_invoice", "invoice_date") => "Fatura tarihi",
        ("purchase_invoice", "currency") => "Para birimi",
        ("purchase_invoice", "unit_prices") => "Birim fiyatlar",
        ("purchase_invoice", "lines") => "Kalem sayısı",
        ("purchase_invoice", "gross") => "Toplam",
        ("import_file", "supplier_id") => "Tedarikçi",
        ("import_file", "opened_on") => "Açılış tarihi",
        ("import_file", "allocation_basis") => "Masraf dağıtımı",
        ("import_file", "notes") => "Not",
        ("customer_price", "currency") => "Para birimi",
        ("customer_price", "unit_price") => "Fiyat",
        ("role", "permissions") => "İzinler",
        ("payment", "party") => "Cari",
        ("payment", "date") => "Tarih",
        ("payment", "currency") => "Para birimi",
        ("payment", "amount") => "Tutar",
        ("payment", "allocations") => "Eşleştirme sayısı",
        ("salary_payment", "employee") => "Personel",
        ("salary_payment", "account") => "Hesap",
        ("employee", "name") => "Ad soyad",
        ("employee", "national_id") => "T.C. kimlik no",
        ("employee", "phone") => "Telefon",
        ("employee", "hired_on") => "İşe giriş",
        ("employee", "job_title") => "Görev",
        ("employee", "net_salary") => "Net maaş",
        ("expense_category", "name") => "Ad",
        ("expense_category", "account_id") => "Gider hesabı",
        ("expense_category", "personnel_cost") => "Personel maliyetine sayılır",
        ("period_end_settings", "account_groups") => "Hesap grupları",
        ("recurring_expense", "description") => "Açıklama",
        ("recurring_expense", "category_id") => "Kategori",
        ("recurring_expense", "payee_id") => "Tedarikçi",
        ("recurring_expense", "money_account_id") => "Kasa/banka",
        ("recurring_expense", "currency") => "Para birimi",
        ("recurring_expense", "net_amount") => "Tutar (KDV hariç)",
        ("recurring_expense", "vat_percent") => "KDV %",
        ("recurring_expense", "vat_amount") => "KDV tutarı",
        ("recurring_expense", "vat_deductible") => "KDV indirilir",
        ("recurring_expense", "frequency") => "Dönem",
        ("recurring_expense", "day_of_month") => "Ayın günü",
        ("recurring_expense", "starts_on") => "Başlangıç",
        ("recurring_expense", "ends_on") => "Bitiş",
        ("recurring_expense", "notes") => "Not",
        ("settings", "receivable_days_before") => "Alacak hatırlatması (vadeye kaç gün kala)",
        ("settings", "overdue_repeat_days") => "Vadesi geçince kaç günde bir",
        ("settings", "cheque_days_before") => "Çek hatırlatması (vadeye kaç gün kala)",
        ("settings", "recurring_days_before") => "Tekrarlayan gider (kaç gün önce)",
        ("loan", "name") => "Kredinin adı",
        ("loan", "reference") => "Kredi no",
        ("loan", "lender_name") => "Banka",
        ("loan", "party") => "Cari",
        ("loan", "money_account") => "Kullandırım hesabı",
        ("loan", "currency") => "Para birimi",
        ("loan", "principal") => "Kredi tutarı",
        ("loan", "disbursement_fee") => "Kullandırım masrafı",
        ("loan", "interest_rate") => "Yıllık faiz %",
        ("loan", "disbursed_on") => "Kullandırım tarihi",
        ("loan", "notes") => "Not",
        ("fixed_asset", "name") => "Ad",
        ("fixed_asset", "acquired_on") => "Alış tarihi",
        ("fixed_asset", "supplier") => "Tedarikçi",
        ("fixed_asset", "document_no") => "Belge no",
        ("fixed_asset", "expense") => "Masraf fişi",
        ("fixed_asset", "currency") => "Para birimi",
        ("fixed_asset", "cost") => "Bedel",
        ("fixed_asset", "disposed_on") => "Elden çıkarma",
        ("fixed_asset", "notes") => "Not",
        _ => return field.to_owned(),
    };
    label.to_owned()
}

/// Kayıtta saklanan sabit seçeneklerin okunur karşılığı.
fn choice_text(text: &str) -> Option<&'static str> {
    Some(match text {
        "goods" => "mal",
        "service" => "hizmet",
        "abroad" => "yurt dışı",
        "turkey" => "Türkiye",
        "trnc" => "KKTC",
        "prepaid" => "ön ödemeli",
        "deferred" => "vadeli",
        "quote" => "teklif",
        "cash" => "kasa",
        "bank" => "banka",
        "monthly" => "aylık",
        "quarterly" => "üç aylık",
        "yearly" => "yıllık",
        _ => return None,
    })
}

/// Bir alan değerinin okunur metni.
fn value_text(field: &str, value: &Value, lookups: Option<&Lookups>) -> String {
    match value {
        Value::Null => "—".to_owned(),
        Value::Bool(true) => "evet".to_owned(),
        Value::Bool(false) => "hayır".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => match field {
            "list_price" => text
                .parse::<Decimal>()
                .map(format::unit_price)
                .unwrap_or_else(|_| text.clone()),
            "default_discount_percent" => text
                .parse::<Decimal>()
                .map(|p| format!("%{}", format::percent(p)))
                .unwrap_or_else(|_| text.clone()),
            "tax_rate_id" => lookups
                .and_then(|l| l.tax_rates.iter().find(|r| r.id.to_string() == *text))
                .map(|rate| format!("%{}", format::percent(rate.percent)))
                .unwrap_or_else(|| "başka bir oran".to_owned()),
            "permissions" => Permission::ALL
                .into_iter()
                .find(|p| p.as_str() == text)
                .map_or_else(|| text.clone(), |p| p.label().to_owned()),
            _ => choice_text(text).map_or_else(|| text.clone(), str::to_owned),
        },
        Value::Array(items) if items.is_empty() => "—".to_owned(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                // Risk limiti: {"currency": "EUR", "amount": "10000"}
                Value::Object(map) if map.contains_key("currency") => {
                    let amount = map
                        .get("amount")
                        .and_then(Value::as_str)
                        .and_then(|a| a.parse::<Decimal>().ok())
                        .map(|a| format::decimal(a, 2))
                        .unwrap_or_default();
                    let currency = map.get("currency").and_then(Value::as_str).unwrap_or("");
                    format!("{amount} {currency}")
                }
                other => value_text(field, other, lookups),
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(_) => value.to_string(),
    }
}

/// Kaydın kendi sayfasındaki adresi; sayfası olmayan kayıtta `None`.
fn entity_link(entity_type: &str, id: Option<Uuid>) -> Option<String> {
    let id = id?;
    Some(match entity_type {
        "product" => format!("/urunler/{id}"),
        "party" => format!("/cariler/{id}"),
        "money_account" => format!("/kasa-banka/{id}"),
        "sales_invoice" => format!("/satis/{id}"),
        "quote" => format!("/teklifler/{id}"),
        "purchase_invoice" => format!("/alis/{id}"),
        "import_file" => format!("/ithalat/{id}"),
        "stock_count" => format!("/sayim/{id}"),
        "stock_issue" => "/stok-cikis".to_owned(),
        "production" => format!("/uretim/{id}"),
        "fixed_asset" => format!("/demirbaslar/{id}"),
        "payment" => format!("/odeme/{id}"),
        "cheque" => "/cekler".to_owned(),
        "money_transfer" | "owner_movement" => "/kasa-banka".to_owned(),
        "expense" => format!("/giderler/{id}"),
        "expense_category" => "/giderler".to_owned(),
        "loan" => format!("/krediler/{id}"),
        "recurring_expense" => "/giderler?sekme=tekrarlayan".to_owned(),
        "employee" => format!("/personel/{id}"),
        "payroll_accrual" | "salary_payment" => "/personel".to_owned(),
        "legacy_invoice" => format!("/eski-faturalar/{id}"),
        "opening_item" => format!("/acilis-kalemi/{id}"),
        // Anlaşmalı fiyatın kaydı müşterinin kimliğidir.
        "customer_price" => format!("/cariler/{id}"),
        "user" => format!("/kullanicilar/{id}"),
        "role" => "/roller".to_owned(),
        _ => return None,
    })
}

/// Geçmişin bir satırı.
#[component]
fn EntryView(
    entry: AuditEntry,
    #[prop(optional)] lookups: Option<Lookups>,
    /// Kayda bağlantı gösterilsin mi (genel akışta evet, kartın kendi geçmişinde hayır).
    #[prop(optional)]
    link: bool,
) -> impl IntoView {
    let href = link
        .then(|| entity_link(&entry.entity_type, entry.entity_id))
        .flatten();
    let who = entry.user.clone().unwrap_or_else(|| "Sistem".to_owned());
    let changes: Vec<(String, String, String)> = entry
        .changes
        .iter()
        .map(|FieldChange { field, old, new }| {
            (
                field_label(&entry.entity_type, field),
                value_text(field, old, lookups.as_ref()),
                value_text(field, new, lookups.as_ref()),
            )
        })
        .collect();
    let summary = entry.summary.clone();
    view! {
        <li class="py-2.5">
            <div class="text-xs text-slate-500">{format!("{} · {who}", entry.at)}</div>
            <div class="text-sm">
                {match href {
                    Some(href) => {
                        view! {
                            <a href=href class="text-sky-800 hover:underline">
                                {summary}
                            </a>
                        }
                            .into_any()
                    }
                    None => view! { <span>{summary}</span> }.into_any(),
                }}
            </div>
            {entry
                .reason
                .clone()
                .map(|reason| {
                    view! { <div class="text-xs text-slate-600">{format!("Neden: {reason}")}</div> }
                })}
            <ul class="mt-0.5 space-y-0.5">
                {changes
                    .into_iter()
                    .map(|(label, old, new)| {
                        view! {
                            <li class="text-xs text-slate-600">
                                <span class="font-medium text-slate-700">{label}</span>
                                ": "
                                <span class="line-through decoration-slate-400">{old}</span>
                                " → "
                                <span>{new}</span>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        </li>
    }
}

/// Kartın ya da belgenin altındaki açılır-kapanır geçmiş. Açılınca yüklenir.
#[component]
pub fn CardHistory(
    entity_type: &'static str,
    entity_id: Uuid,
    #[prop(optional)] lookups: Option<Lookups>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let lookups = StoredValue::new(lookups.unwrap_or_else(empty_lookups));
    let page = LocalResource::new(move || {
        let open = open.get();
        async move {
            if !open {
                return None;
            }
            let query = AuditQuery {
                entity_type: Some(entity_type.to_owned()),
                entity_id: Some(entity_id),
                limit: Some(100),
                ..AuditQuery::default()
            };
            Some(api::audit(&query).await)
        }
    });

    view! {
        <div class="rounded-lg border border-slate-200">
            <button
                type="button"
                class="flex w-full items-center justify-between px-3 py-2 text-left text-sm font-medium text-slate-700 hover:bg-slate-50"
                aria-expanded=move || if open.get() { "true" } else { "false" }
                on:click=move |_| open.update(|o| *o = !*o)
            >
                "Geçmiş"
                <span class="text-xs text-slate-500">
                    {move || if open.get() { "gizle" } else { "kim, ne zaman değiştirdi" }}
                </span>
            </button>
            <Show when=move || open.get()>
                <div class="max-h-64 overflow-y-auto border-t border-slate-200 px-3">
                    {move || {
                        let lookups = lookups.get_value();
                        match page.get().flatten() {
                            None => {
                                view! { <p class="py-2.5 text-sm text-slate-500">"Yükleniyor…"</p> }
                                    .into_any()
                            }
                            Some(Err(error)) => {
                                view! {
                                    <p role="alert" class="py-2.5 text-sm text-red-700">
                                        {format!("Geçmiş yüklenemedi: {}", error.message())}
                                    </p>
                                }
                                    .into_any()
                            }
                            Some(Ok(page)) if page.entries.is_empty() => {
                                view! {
                                    <p class="py-2.5 text-sm text-slate-500">
                                        "Bu kayıtta henüz değişiklik yok."
                                    </p>
                                }
                                    .into_any()
                            }
                            Some(Ok(page)) => {
                                view! {
                                    <ul class="divide-y divide-slate-100">
                                        {page
                                            .entries
                                            .into_iter()
                                            .map(|entry| {
                                                view! {
                                                    <EntryView entry lookups=lookups.clone() />
                                                }
                                            })
                                            .collect_view()}
                                    </ul>
                                }
                                    .into_any()
                            }
                        }
                    }}
                </div>
            </Show>
        </div>
    }
}

fn empty_lookups() -> Lookups {
    Lookups {
        tax_rates: Vec::new(),
        currencies: Vec::new(),
    }
}

/// Genel akış durumu.
#[derive(Clone, PartialEq)]
enum Load {
    Loading,
    Ready,
    Failed(String),
}

/// Değişiklik geçmişi sayfası: bütün kullanıcıların işlemleri, süzgeçlerle.
#[component]
pub fn AuditFeed() -> impl IntoView {
    let users = LocalResource::new(api::users);
    let lookups = LocalResource::new(api::lookups);
    let user = RwSignal::new(String::new());
    let entity_type = RwSignal::new(String::new());
    let action = RwSignal::new(String::new());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());

    let filters = Memo::new(move |_| AuditQuery {
        user_id: user.with(|u| u.parse().ok()),
        entity_type: Some(entity_type.get()).filter(|t| !t.is_empty()),
        action: Some(action.get()).filter(|a| !a.is_empty()),
        from: Some(from.get()).filter(|d| !d.is_empty()),
        to: Some(to.get()).filter(|d| !d.is_empty()),
        limit: Some(50),
        ..AuditQuery::default()
    });
    let entries = RwSignal::new(Vec::<AuditEntry>::new());
    let next_before = RwSignal::new(None::<i64>);
    let state = RwSignal::new(Load::Loading);
    // Süzgeç hızlı değişirse geç gelen eski cevap yeni listeyi ezmesin.
    let generation = StoredValue::new(0_u32);

    let load = move |before: Option<i64>| {
        let current = generation.get_value().wrapping_add(1);
        generation.set_value(current);
        let mut query = filters.get_untracked();
        query.before = before;
        state.set(Load::Loading);
        spawn_local(async move {
            let result = api::audit(&query).await;
            if generation.get_value() != current {
                return;
            }
            match result {
                Ok(page) => {
                    if before.is_none() {
                        entries.set(page.entries);
                    } else {
                        entries.update(|list| list.extend(page.entries));
                    }
                    next_before.set(page.next_before);
                    state.set(Load::Ready);
                }
                Err(error) => state.set(Load::Failed(error.message())),
            }
        });
    };
    Effect::new(move |_| {
        filters.track();
        load(None);
    });

    let select =
        move |label: &'static str, value: RwSignal<String>, options: Vec<(String, String)>| {
            view! {
                <label class="block space-y-1">
                    <span class="text-sm font-medium text-slate-700">{label}</span>
                    <select
                        class=INPUT
                        prop:value=move || value.get()
                        on:change=move |event| value.set(event_target_value(&event))
                    >
                        <option value="" selected=move || value.with(String::is_empty)>
                            "Tümü"
                        </option>
                        {options
                            .into_iter()
                            .map(|(key, text)| {
                                let selected = {
                                    let key = key.clone();
                                    move || value.with(|v| *v == key)
                                };
                                view! {
                                    <option value=key selected=selected>
                                        {text}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </label>
            }
        };
    let owned = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    };
    // Süzgeçlerden biri listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || {
        [user, entity_type, action, from, to]
            .iter()
            .any(|value| !value.with(String::is_empty))
    };
    let clear = move |_| {
        for value in [user, entity_type, action, from, to] {
            value.set(String::new());
        }
    };

    view! {
        <h1 class="text-xl font-semibold">"Değişiklik geçmişi"</h1>
        <p class=LEAD>
            "Kim, ne zaman, neyi değiştirdi. Kayıtlar silinemez ve değiştirilemez."
        </p>

        <div class="mt-4 grid gap-3 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-2 lg:grid-cols-5">
            {move || {
                let options = users
                    .get()
                    .and_then(Result::ok)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|u| (u.id.to_string(), u.display_name))
                    .collect();
                select("Kullanıcı", user, options)
            }}
            {select("Kayıt türü", entity_type, owned(ENTITY_TYPES))}
            {select("İşlem", action, owned(ACTIONS))}
            <label class="block space-y-1">
                <span class="text-sm font-medium text-slate-700">"Başlangıç"</span>
                <input type="date" bind:value=from class=INPUT />
            </label>
            <label class="block space-y-1">
                <span class="text-sm font-medium text-slate-700">"Bitiş"</span>
                <input type="date" bind:value=to class=INPUT />
            </label>
        </div>

        {move || {
            let lookups = lookups.get().and_then(Result::ok);
            let list = entries.get();
            if list.is_empty() {
                // Yüklenemeyen liste boş liste gibi görünmez.
                return match state.get() {
                    Load::Loading => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                    Load::Failed(message) => {
                        view! { <LoadError message=format!("Geçmiş yüklenemedi: {message}") /> }
                            .into_any()
                    }
                    Load::Ready if filtered() => {
                        view! {
                            <EmptyState text="Bu süzgeçlere uyan kayıt yok.">
                                <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                    "Süzgeci temizle"
                                </button>
                            </EmptyState>
                        }
                            .into_any()
                    }
                    Load::Ready => {
                        view! {
                            <EmptyState
                                text="Henüz kayıt yok."
                                hint="Programda yapılan her ekleme, değişiklik ve iptal burada listelenir."
                            />
                        }
                            .into_any()
                    }
                };
            }
            view! {
                <div class="mt-4 rounded-xl bg-white px-4 shadow-sm">
                    <ul class="divide-y divide-slate-100" aria-label="Değişiklikler">
                        {list
                            .into_iter()
                            .map(|entry| {
                                view! {
                                    <EntryView
                                        entry
                                        lookups=lookups.clone().unwrap_or_else(empty_lookups)
                                        link=true
                                    />
                                }
                            })
                            .collect_view()}
                    </ul>
                </div>
            }
                .into_any()
        }}
        {move || match state.get() {
            Load::Failed(message) if !entries.with(Vec::is_empty) => {
                view! { <LoadError message=format!("Daha eski kayıtlar yüklenemedi: {message}") /> }
                    .into_any()
            }
            _ => ().into_any(),
        }}
        <Show when=move || next_before.with(Option::is_some)>
            <div class="mt-3 flex justify-center">
                <button
                    type="button"
                    class=SECONDARY_BUTTON
                    disabled=move || state.get() == Load::Loading
                    on:click=move |_| load(next_before.get_untracked())
                >
                    "Daha eski kayıtlar"
                </button>
            </div>
        </Show>
    }
}
