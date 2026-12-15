//! Satış faturası sayfası: taslak editörü, kesinleştirme ve kesinleşmiş/iptal fatura görünümü
//! (Faz 2 3.2–3.4).
//!
//! Taslak serbestçe düzenlenir; tutarlar `domain::invoice` ile tarayıcıda da hesaplanır (sunucu
//! aynı kodla yeniden hesaplar). Kesinleştirme sunucuda tek transaction'dır; buradaki pencere
//! yalnızca ön izlemeyi gösterir ve kullanıcıdan matbu numara onayını alır.

use std::collections::HashMap;
use std::str::FromStr;

use dirhem_api_types::{
    CancelSalesInvoice, CustomerPriceInput, DocumentStatus, EInvoiceInfo, EInvoiceOffer,
    EInvoiceStatus, Lookups, LotPick, LotStock, Party, PendingApproval, PendingReason, Permission,
    PostEInvoice, PostPreview, PostSalesInvoice, PriceSource, PriceSuggestion, Product,
    ProductStock, SalesInvoice, SalesInvoiceInput, SalesLineInput,
};
use dirhem_domain::invoice::{self, Line, LineAmounts, Totals};
use dirhem_domain::{Currency, Money, VatRate, format};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use rust_decimal::Decimal;
use time::{Date, Duration, Month};
use uuid::Uuid;

use crate::api::Fetch as _;
use crate::api::{self, PartyRole};
use crate::delivery_pages::InvoiceDelivery;
use crate::history::CardHistory;
use crate::party_search::PartySearch;
use crate::sales_list::{e_invoice_badge, payment_badge, status_badge};
use crate::ui::{
    ACTION_BAR, BackLink, Badge, Confirm, ConfirmButton, DANGER_BUTTON, DateWarnings, ErrorAlert,
    ErrorNote, Field, INPUT, LoadError, NOTE_BOX, PRIMARY_BUTTON, PageAction, PageActions, Panel,
    SECONDARY_BUTTON, TD, TH, THEAD, Toasts, Tone, Unsaved, UnsavedGuard, can, copy_text,
    sized_input,
};

// ---------------------------------------------------------------------------
// Tarih yardımcıları
// ---------------------------------------------------------------------------

/// Tarayıcının yerel saatine göre bugün.
pub(crate) fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8)
        .unwrap_or(Date::MIN)
}

/// `<input type="date">` değeri: `2026-11-24`.
pub(crate) fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

pub(crate) fn parse_iso(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Yeni belge adresindeki `?cari=<id>`: cari sayfasından açılan fatura ya da teklifte seçili
/// gelecek müşteri.
pub(crate) fn preset_customer() -> Option<Uuid> {
    use_query_map().with_untracked(|q| q.get("cari").and_then(|id| id.parse::<Uuid>().ok()))
}

/// "Aynısından yeni" ile açılan formun üstündeki bilgi kutusu.
pub(crate) const COPY_NOTE: &str =
    "mt-3 max-w-3xl rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-900";

/// Yeni belge adresindeki `?kopya=<id>`: "Aynısından yeni". Form o belgenin müşterisi (ya da
/// tedarikçisi), kalemleri ve fiyatlarıyla dolu açılır; kayıt kullanıcı kaydedince oluşur.
pub(crate) fn copy_source() -> Option<Uuid> {
    use_query_map().with_untracked(|q| q.get("kopya").and_then(|id| id.parse::<Uuid>().ok()))
}

// ---------------------------------------------------------------------------
// Sayfa
// ---------------------------------------------------------------------------

/// `/satis/yeni` ya da `/satis/{id}`. Adres yalnızca `/satis/` ile başlıyorsa okunur:
/// sayfa değişirken başka bir sayfanın kimliğini fatura sanmamak için.
#[component]
pub fn SalesInvoicePage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/satis/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => match copy_source() {
            Some(id) => view! { <CopyLoader id /> }.into_any(),
            None => view! { <Editor initial=None /> }.into_any(),
        },
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <Loader id /> }.into_any(),
            // Adres bir fatura kimliği değil (yarım kopyalanmış bağlantı).
            Err(_) => view! {
                <BackLink href="/satis" label="Satış faturaları" />
                <p class=NOTE_BOX>"Fatura bulunamadı. Adres eksik ya da yanlış."</p>
            }
            .into_any(),
        },
    }
}

/// "Aynısından yeni": kaynak faturayı okur ve yeni fatura formunu onunla doldurur.
#[component]
fn CopyLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<SalesInvoice, String>>);
    spawn_local(async move {
        state.set(Some(api::sales_invoice(id).await.map_err(|e| e.message())));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href="/satis" label="Satış faturaları" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(invoice)) => view! { <Editor initial=None copy_of=invoice /> }.into_any(),
    }
}

#[component]
fn Loader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<SalesInvoice, String>>);
    spawn_local(async move {
        state.set(Some(api::sales_invoice(id).await.map_err(|e| e.message())));
    });
    let replace = Callback::new(move |invoice: SalesInvoice| state.set(Some(Ok(invoice))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href="/satis" label="Satış faturaları" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(invoice)) if invoice.status == DocumentStatus::Draft => {
            match invoice.e_invoice.clone() {
                // Gönderim yarım kaldı: sonuç belli olana kadar taslak değiştirilemez.
                Some(info) => view! {
                    <BackLink href="/satis" label="Satış faturaları" />
                    <h1 class="text-xl font-semibold">"Taslak fatura"</h1>
                    <EInvoiceState id=invoice.id info on_changed=replace />
                }
                .into_any(),
                None => view! { <Editor initial=Some(invoice) on_posted=replace /> }.into_any(),
            }
        }
        Some(Ok(invoice)) => view! { <InvoiceView invoice on_changed=replace /> }.into_any(),
    }
}

// ---------------------------------------------------------------------------
// Editör durumu
// ---------------------------------------------------------------------------

/// Seçili müşteri ve karttan gelen varsayılanlar.
#[derive(Clone, PartialEq)]
pub(crate) struct CustomerChoice {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) discount: Decimal,
    pub(crate) term_days: Option<u32>,
}

impl CustomerChoice {
    pub(crate) fn from_party(party: &Party) -> Self {
        Self {
            id: party.id,
            name: party.fields.name.clone(),
            discount: party.fields.default_discount_percent,
            term_days: party.fields.payment_term_days,
        }
    }
}

/// Bir satırın düzenlenen alanları. Teklif editörü de kullanır (`quotes_page`).
#[derive(Clone)]
pub(crate) struct LineState {
    pub(crate) id: Uuid,
    pub(crate) product_id: Uuid,
    /// "ad · marka · kod"
    pub(crate) label: String,
    pub(crate) description: RwSignal<String>,
    pub(crate) quantity: RwSignal<String>,
    pub(crate) unit_price: RwSignal<String>,
    pub(crate) discount: RwSignal<String>,
    pub(crate) vat: RwSignal<Decimal>,
    pub(crate) suggestion: RwSignal<Option<PriceSuggestion>>,
    pub(crate) lots: RwSignal<Vec<LotPick>>,
    pub(crate) error: RwSignal<Option<String>>,
}

impl LineState {
    pub(crate) fn from_product(product: &Product, vat: Decimal, discount: Decimal) -> Self {
        let fields = &product.fields;
        let label = match &fields.brand {
            Some(brand) => format!("{} · {} · {}", fields.name, brand, fields.code),
            None => format!("{} · {}", fields.name, fields.code),
        };
        Self {
            id: Uuid::now_v7(),
            product_id: product.id,
            label,
            description: RwSignal::new(fields.name.clone()),
            quantity: RwSignal::new("1".to_owned()),
            unit_price: RwSignal::new(String::new()),
            discount: RwSignal::new(if discount.is_zero() {
                String::new()
            } else {
                format::percent(discount)
            }),
            vat: RwSignal::new(vat.normalize()),
            suggestion: RwSignal::new(None),
            lots: RwSignal::new(Vec::new()),
            error: RwSignal::new(None),
        }
    }

    pub(crate) fn from_saved(line: &dirhem_api_types::SalesLine) -> Self {
        let input = &line.input;
        Self {
            id: input.id,
            product_id: input.product_id,
            label: format!("{} · {}", input.description, line.product_code),
            description: RwSignal::new(input.description.clone()),
            quantity: RwSignal::new(input.quantity.to_string()),
            unit_price: RwSignal::new(format::unit_price(input.unit_price)),
            discount: RwSignal::new(if input.discount_percent.is_zero() {
                String::new()
            } else {
                format::percent(input.discount_percent)
            }),
            vat: RwSignal::new(input.vat_percent.normalize()),
            suggestion: RwSignal::new(None),
            lots: RwSignal::new(input.lots.clone()),
            error: RwSignal::new(None),
        }
    }

    /// Satırın tutarları; alanlardan biri okunamıyorsa `None`.
    pub(crate) fn amounts(&self, currency: Currency) -> Option<LineAmounts> {
        let quantity = whole(&self.quantity.get()).filter(|q| *q > 0)?;
        let unit_price = format::parse_decimal(&self.unit_price.get()).ok()?;
        let discount = optional_decimal(&self.discount.get())?;
        let vat_rate = VatRate::from_percent(self.vat.get()).ok()?;
        Line {
            quantity,
            unit_price,
            discount_percent: discount,
            vat_rate,
        }
        .amounts(currency)
        .ok()
    }

    /// API gövdesi; okunamayan alanın hatasını satıra yazar.
    pub(crate) fn read(&self) -> Option<SalesLineInput> {
        let fail = |message: &str| {
            self.error.set(Some(message.to_owned()));
            None
        };
        let Some(quantity) = whole(&self.quantity.get_untracked()).filter(|q| *q > 0) else {
            return fail("Miktar artı bir tam sayı olmalı.");
        };
        let unit_price = match format::parse_decimal(&self.unit_price.get_untracked()) {
            Ok(price) => price,
            Err(error) => return fail(&format!("Birim fiyat: {error}")),
        };
        let Some(discount_percent) = optional_decimal(&self.discount.get_untracked()) else {
            return fail("İskonto okunamadı. Örnek: 5 ya da 7,5");
        };
        let lots = self.lots.get_untracked();
        let picked: u32 = lots.iter().map(|p| p.quantity).sum();
        if !lots.is_empty() && picked != quantity {
            return fail(&format!(
                "Seçilen partilerin toplamı ({picked}) miktara ({quantity}) eşit değil; partileri yeniden seçin."
            ));
        }
        self.error.set(None);
        Some(SalesLineInput {
            id: self.id,
            product_id: self.product_id,
            description: self.description.get_untracked().trim().to_owned(),
            quantity,
            unit_price,
            discount_percent,
            vat_percent: self.vat.get_untracked(),
            lots,
        })
    }
}

/// Tam sayı (binlik noktalı da olabilir: `1.000`).
fn whole(text: &str) -> Option<u32> {
    let value = format::parse_decimal(text).ok()?;
    (value.fract().is_zero()).then(|| u32::try_from(value).ok())?
}

/// Boşsa sıfır.
fn optional_decimal(text: &str) -> Option<Decimal> {
    if text.trim().is_empty() {
        Some(Decimal::ZERO)
    } else {
        format::parse_decimal(text).ok()
    }
}

/// Fiyat önerisinin kaynağı, kısa.
fn source_text(suggestion: &PriceSuggestion) -> String {
    match suggestion.source {
        PriceSource::Agreed => "anlaşmalı fiyat".to_owned(),
        PriceSource::LastInvoice => match suggestion.invoice_date {
            Some(date) => format!("son fatura {}", format::date(date)),
            None => "son fatura".to_owned(),
        },
        PriceSource::ListPrice => "liste fiyatı".to_owned(),
    }
}

/// Anlaşmalı fiyat kaydedilemeyince satırda gösterilen metin: alan hatası varsa o ("Fiyat en
/// çok 4 ondalık basamak taşıyabilir."), yoksa genel cümle.
fn agreed_error_text(error: &api::ApiError) -> String {
    let detail = error
        .field_errors()
        .first()
        .map_or_else(|| error.message(), |field| field.message.clone());
    format!("Anlaşmalı fiyat kaydedilemedi: {detail}")
}

// ---------------------------------------------------------------------------
// Editör
// ---------------------------------------------------------------------------

#[component]
fn Editor(
    initial: Option<SalesInvoice>,
    /// "Aynısından yeni": yeni fatura bu faturanın müşterisi, para birimi, notu ve kalemleriyle
    /// dolu açılır. Kimlik yenidir, tarih bugündür, vade müşterinin vade gününden hesaplanır.
    #[prop(optional)]
    copy_of: Option<SalesInvoice>,
    #[prop(optional)] on_posted: Option<Callback<SalesInvoice>>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_pending = can(Permission::StockPendingSale);
    let can_cards = can(Permission::CardWrite);

    let id = initial.as_ref().map_or_else(Uuid::now_v7, |i| i.id);
    let saved_once = RwSignal::new(initial.is_some());
    let is_copy = initial.is_none() && copy_of.is_some();
    // Alanların başlangıcı: kayıtlı taslak ya da kopyalanan fatura.
    let source = initial.as_ref().or(copy_of.as_ref());
    let copied_from = copy_of.as_ref().filter(|_| is_copy).map(|i| {
        (
            i.id,
            i.invoice_no.clone().unwrap_or_else(|| "Taslak".to_owned()),
        )
    });
    let customer = RwSignal::new(source.map(|i| CustomerChoice {
        id: i.customer_id,
        name: i.customer_name.clone(),
        discount: Decimal::ZERO,
        term_days: None,
    }));
    let currency = RwSignal::new(source.map_or(Currency::Eur, |i| i.currency));
    let invoice_date = RwSignal::new(iso(initial.as_ref().map_or_else(today, |i| i.invoice_date)));
    // Boşsa vade müşterinin vade gününden hesaplanır.
    let due_date = RwSignal::new(
        initial
            .as_ref()
            .map(|i| iso(i.due_date))
            .unwrap_or_default(),
    );
    let notes = RwSignal::new(source.and_then(|i| i.notes.clone()).unwrap_or_default());
    let lines = RwSignal::new(
        source
            .map(|i| {
                i.lines
                    .iter()
                    .map(|line| {
                        let mut state = LineState::from_saved(line);
                        if is_copy {
                            // Kopyanın kalemi yeni kalemdir; parti seçimi eski stoğa göreydi.
                            state.id = Uuid::now_v7();
                            state.lots = RwSignal::new(Vec::new());
                        }
                        state
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    let replaces = initial.as_ref().and_then(|i| i.replaces_id);
    let from_quote = initial.as_ref().and_then(|i| i.quote.clone());
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let focus_line = RwSignal::new(None::<Uuid>);
    let preview = RwSignal::new(None::<PostPreview>);
    let search_ref = NodeRef::<html::Input>::new();
    // Kaydedilmemiş değişiklik: alanlara yazılınca `UnsavedGuard`, kalem eklenip silinince
    // burası işaretler; kaydedince temizlenir.
    let unsaved = expect_context::<Unsaved>();
    // Kopya henüz kaydedilmedi: sayfadan çıkılırsa kullanıcıya sorulur.
    if is_copy {
        unsaved.dirty.set(true);
    }
    // Kesme ön izlemesi kaydedilmiş taslağa göredir: taslak değişirse kapanır, yeniden istenir.
    Effect::new(move |_| {
        if unsaved.dirty.get() {
            preview.set(None);
        }
    });

    // Kayıtlı taslağın müşterisinin varsayılanları (iskonto, vade) karttan alınır.
    if let Some(choice) = customer.get_untracked() {
        spawn_local(async move {
            if let Ok(party) = api::party(choice.id).await {
                customer.set(Some(CustomerChoice::from_party(&party)));
            }
        });
    }

    let lookups = LocalResource::new(api::lookups);
    let settings = LocalResource::new(api::settings);
    // Matbu formun kalem sınırı. e-Fatura kesme açıksa taslak onunla sınırlanmaz.
    let printed_lines = move || {
        settings
            .get()
            .and_then(Result::ok)
            .map_or(15, |s| s.fields.invoice_max_lines as usize)
    };
    let max_lines = move || {
        if settings
            .get()
            .and_then(Result::ok)
            .is_some_and(|s| s.e_invoice)
        {
            dirhem_domain::e_invoice::MAX_LINES
        } else {
            printed_lines()
        }
    };
    let rate = LocalResource::new(move || {
        let (date, currency) = (invoice_date.get(), currency.get());
        async move {
            if currency == Currency::Try || parse_iso(&date).is_none() {
                None
            } else {
                Some(api::rate_for(date, currency).await)
            }
        }
    });

    let totals = Memo::new(move |_| -> Option<Totals> {
        let currency = currency.get();
        let amounts: Vec<LineAmounts> =
            lines.with(|list| list.iter().filter_map(|l| l.amounts(currency)).collect());
        invoice::totals(currency, &amounts).ok()
    });
    let line_count = move || lines.with(Vec::len);
    let too_many = move || line_count() > max_lines();
    // Sınıra iki kalem kala uyarı.
    let near_limit = move || !too_many() && line_count() > 0 && line_count() + 2 >= max_lines();
    let well_below = move || line_count() + 2 < max_lines();
    // Yalnız e-Fatura olarak kesilebilen taslak.
    let only_e_invoice = move || !too_many() && line_count() > printed_lines();

    // Ürünler eklenir: KDV ürünün oranı, iskonto müşterinin, fiyat öneriden.
    // Satırların sinyalleri editörün sahipliğinde oluşturulur: ekleme bir efektin içinden de
    // çağrılabilir (sonucu beklenen Enter) ve efektin sahipliğindeki sinyaller efekt yeniden
    // çalışınca atılır.
    let owner = Owner::current();
    let add_products = Callback::new(move |products: Vec<Product>| {
        let Some(choice) = customer.get_untracked() else {
            return;
        };
        let rates = lookups.get_untracked().and_then(Result::ok);
        let build = || -> Vec<LineState> {
            products
                .iter()
                .map(|product| {
                    let vat = rates
                        .as_ref()
                        .and_then(|l: &Lookups| {
                            l.tax_rates
                                .iter()
                                .find(|r| r.id == product.fields.tax_rate_id)
                        })
                        .map_or(Decimal::ZERO, |r| r.percent);
                    LineState::from_product(product, vat, choice.discount)
                })
                .collect()
        };
        let added: Vec<LineState> = match &owner {
            Some(owner) => owner.with(build),
            None => build(),
        };
        let invoice_currency = currency.get_untracked();
        for line in &added {
            let line = line.clone();
            spawn_local(async move {
                if let Ok(Some(suggestion)) =
                    api::price_suggestion(choice.id, line.product_id, invoice_currency).await
                {
                    if line.unit_price.get_untracked().trim().is_empty() {
                        line.unit_price
                            .set(format::unit_price(suggestion.unit_price));
                    }
                    line.suggestion.set(Some(suggestion));
                }
            });
        }
        if let Some(first) = added.first() {
            focus_line.set(Some(first.id));
        }
        lines.update(|list| list.extend(added));
        unsaved.dirty.set(true);
    });
    let remove_line = Callback::new(move |line_id: Uuid| {
        lines.update(|list| list.retain(|l| l.id != line_id));
        unsaved.dirty.set(true);
    });
    let focus_search = Callback::new(move |()| {
        if let Some(input) = search_ref.get_untracked() {
            let _ = input.focus();
        }
    });

    // Taslağı kaydeder; başarıda kaydedilen faturayı döndürür.
    let save = move || async move {
        general.set(None);
        let Some(choice) = customer.get_untracked() else {
            general.set(Some("Müşteri seçin.".to_owned()));
            return None;
        };
        let Some(date) = parse_iso(&invoice_date.get_untracked()) else {
            general.set(Some("Fatura tarihini seçin.".to_owned()));
            return None;
        };
        let due = due_date.get_untracked();
        let due = if due.trim().is_empty() {
            None
        } else {
            match parse_iso(&due) {
                Some(due) => Some(due),
                None => {
                    general.set(Some("Vade tarihi okunamadı.".to_owned()));
                    return None;
                }
            }
        };
        let list = lines.get_untracked();
        let read: Vec<Option<SalesLineInput>> = list.iter().map(LineState::read).collect();
        if read.iter().any(Option::is_none) {
            general.set(Some(
                "Bazı satırlarda düzeltilmesi gereken yerler var.".to_owned(),
            ));
            return None;
        }
        let input = SalesInvoiceInput {
            customer_id: choice.id,
            invoice_date: date,
            due_date: due,
            currency: currency.get_untracked(),
            notes: Some(notes.get_untracked()).filter(|n| !n.trim().is_empty()),
            lines: read.into_iter().flatten().collect(),
        };
        busy.set(true);
        let result = api::save_sales_invoice(id, &input).await;
        busy.set(false);
        match result {
            Ok(saved) => {
                if !saved_once.get_untracked() {
                    saved_once.set(true);
                    // Adres kalıcı olsun (yenileyince taslak açılsın) ama sayfa yeniden kurulmasın.
                    if let Ok(history) = window().history() {
                        let _ = history.replace_state_with_url(
                            &leptos::wasm_bindgen::JsValue::NULL,
                            "",
                            Some(&format!("/satis/{id}")),
                        );
                    }
                }
                due_date.set(iso(saved.due_date));
                unsaved.dirty.set(false);
                Some(saved)
            }
            Err(error) => {
                for field_error in error.field_errors() {
                    let index = field_error
                        .field
                        .strip_prefix("lines[")
                        .and_then(|rest| rest.strip_suffix(']'))
                        .and_then(|n| n.parse::<usize>().ok());
                    if let Some(line) = index.and_then(|i| list.get(i)) {
                        line.error.set(Some(field_error.message.clone()));
                    }
                }
                let detail = error
                    .field_errors()
                    .iter()
                    .filter(|e| !e.field.starts_with("lines["))
                    .map(|e| e.message.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                general.set(Some(if detail.is_empty() {
                    error.message()
                } else {
                    detail
                }));
                None
            }
        }
    };

    let on_save = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            if save().await.is_some() {
                toasts.show("Taslak kaydedildi.");
            }
        });
    };
    let on_post = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            if save().await.is_none() {
                return;
            }
            busy.set(true);
            match api::sales_preview(id).await {
                Ok(found) => preview.set(Some(found)),
                Err(error) => general.set(Some(error.message())),
            }
            busy.set(false);
        });
    };
    let go_list = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate("/satis", Default::default()))
    };
    let delete = Callback::new(move |()| {
        unsaved.dirty.set(false);
        if !saved_once.get_untracked() {
            go_list.run(());
            return;
        }
        spawn_local(async move {
            match api::delete_sales_invoice(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    go_list.run(());
                }
                Err(error) => general.set(Some(error.message())),
            }
        });
    });
    let posted = Callback::new(move |invoice: SalesInvoice| {
        preview.set(None);
        toasts.show(posted_text(&invoice));
        match on_posted {
            Some(callback) => callback.run(invoice),
            None => navigate(&format!("/satis/{}", invoice.id), Default::default()),
        }
    });

    let customer_picked = Callback::new(move |party: Party| {
        let choice = CustomerChoice::from_party(&party);
        // Para birimi karttan gelir; satır eklendiyse kullanıcının seçimi korunur.
        if lines.with_untracked(Vec::is_empty)
            && let Some(own) = party.fields.default_currency
        {
            currency.set(own);
        }
        due_date.set(String::new());
        customer.set(Some(choice));
        unsaved.dirty.set(true);
    });
    // Cari sayfasındaki bağlantı (`/satis/yeni?cari=<id>`) müşteriyi seçili açar. Kullanıcı
    // henüz bir şey yazmadığı için taslak değişmiş sayılmaz.
    if initial.is_none()
        && let Some(wanted) = preset_customer()
    {
        spawn_local(async move {
            if let Ok(party) = api::party(wanted).await
                && party.fields.is_customer
                && customer.with_untracked(Option::is_none)
            {
                if let Some(own) = party.fields.default_currency {
                    currency.set(own);
                }
                customer.set(Some(CustomerChoice::from_party(&party)));
            }
        });
    }

    let no_error = Signal::derive(|| None::<String>);
    // Vade boşsa müşterinin vade gününden hesaplanan tarih gösterilir.
    let due_hint = move || {
        if !due_date.with(|d| d.trim().is_empty()) {
            return None;
        }
        let date = parse_iso(&invoice_date.get())?;
        let term = customer.get()?.term_days.unwrap_or(0);
        Some(format!(
            "Boş: {} ({} gün vade)",
            format::date(date + Duration::days(i64::from(term))),
            term
        ))
    };

    view! {
        <UnsavedGuard>
        <BackLink href="/satis" label="Satış faturaları" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            // İlk kayıttan sonra yeni fatura da taslaktır (yenileyince de böyle görünür).
            // "Son açılanlar"da taslak müşterisiyle görünür (`page::RECORD_NAME_ATTR`).
            <h1
                class="text-xl font-semibold"
                data-kayit-adi=move || {
                    customer.with(|c| c.as_ref().map(|c| format!("Taslak fatura · {}", c.name)))
                }
            >
                {move || if saved_once.get() { "Taslak fatura" } else { "Yeni fatura" }}
                // "Taslak fatura" başlığı durumu zaten söyler; rozet yalnız yenide.
                {move || (!saved_once.get()).then(|| status_badge(DocumentStatus::Draft))}
            </h1>
        </div>
        {replaces.map(|old| view! {
            <p class="mt-2 text-sm text-slate-600">
                "Bu taslak, iptal edilen "
                <A href=format!("/satis/{old}") attr:class="text-sky-800 hover:underline">"faturanın"</A>
                " yerine düzeltilerek kesilecek."
            </p>
        })}
        {copied_from.map(|(source_id, number)| view! {
            <p class=COPY_NOTE data-kopya="">
                <A href=format!("/satis/{source_id}") attr:class="font-medium text-sky-800 hover:underline">{number}</A>
                " faturasının kopyası. Müşteri, kalemler ve fiyatlar aynıdır; tarih bugündür. Fiyatları ve adetleri denetleyin, sonra kaydedin."
            </p>
        })}
        {from_quote.map(|quote| view! {
            <p class="mt-2 text-sm text-slate-600">
                "Tekliften: "
                <A href=format!("/teklifler/{}", quote.id) attr:class="text-sky-800 hover:underline">{quote.quote_no}</A>
            </p>
        })}

        <section class="mt-4 grid gap-4 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-2 lg:grid-cols-4">
            <div class="sm:col-span-2">
                <CustomerPicker selected=customer on_pick=customer_picked />
            </div>
            <Field label="Fatura tarihi" error=no_error>
                <input type="date" bind:value=invoice_date class=INPUT />
            </Field>
            <Field label="Para birimi" error=no_error>
                <select
                    class=INPUT
                    on:change=move |event| {
                        if let Ok(code) = event_target_value(&event).parse() {
                            currency.set(code);
                        }
                    }
                >
                    {Currency::ALL
                        .into_iter()
                        .map(|code| {
                            view! {
                                <option value=code.code() selected=move || currency.get() == code>
                                    {code.code()}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Field>
            <Field label="Vade tarihi" error=no_error>
                <input type="date" bind:value=due_date class=INPUT />
                <span class="block text-xs text-slate-500">{due_hint}</span>
            </Field>
            <DateWarnings date=invoice_date currency=currency class="order-last col-span-full" />
            <Field label="Not" error=no_error class="sm:col-span-2 lg:col-span-3">
                <input type="text" bind:value=notes maxlength="1000" class=INPUT />
            </Field>
        </section>

        <section class="mt-4 rounded-xl bg-white p-4 shadow-sm">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Kalemler"</h2>
                <span
                    class="text-sm"
                    class=("text-slate-500", well_below)
                    class=("text-amber-700", near_limit)
                    class=("font-semibold", too_many)
                    class=("text-red-700", too_many)
                >
                    {move || format!("{} / {} kalem", line_count(), max_lines())}
                </span>
            </div>
            <Show when=too_many>
                <p role="alert" class="mt-2 rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                    {move || format!(
                        "{} en çok {} kalem sığar. Fazla kalemleri silip kalanını ikinci faturayla kesin.",
                        if max_lines() > printed_lines() { "Bir e-Fatura'ya" } else { "Matbu forma" },
                        max_lines()
                    )}
                </p>
            </Show>
            <Show when=only_e_invoice>
                <p class="mt-2 text-sm text-amber-800">
                    {move || format!(
                        "Matbu forma en çok {} kalem sığar. Bu fatura yalnız e-Fatura olarak kesilir.",
                        printed_lines()
                    )}
                </p>
            </Show>
            <Show when=near_limit>
                <p class="mt-2 text-sm text-amber-800">
                    {move || format!("Kalem sınırına yaklaşıldı ({}).", max_lines())}
                </p>
            </Show>

            <div class="mt-3 space-y-3">
                <For each=move || lines.get() key=|line| line.id let:line>
                    <LineRow
                        line
                        lines
                        currency
                        customer
                        lookups
                        focus_line
                        can_cards
                        on_remove=remove_line
                        on_next=focus_search
                    />
                </For>
                <Show when=move || lines.with(Vec::is_empty)>
                    <p class="text-sm text-slate-500">
                        {move || if customer.with(Option::is_none) {
                            "Önce müşteriyi seçin, sonra ürün ekleyin."
                        } else {
                            "Ürün arayın; birden fazlasını işaretleyip birlikte ekleyebilirsiniz."
                        }}
                    </p>
                </Show>
            </div>

            <div class="mt-4">
                <ProductPicker
                    input_ref=search_ref
                    disabled=Signal::derive(move || customer.with(Option::is_none))
                    on_add=add_products
                />
            </div>
        </section>

        <section class="mt-4 flex flex-wrap items-start justify-between gap-4">
            <div class="min-w-0 flex-1">
                <ErrorAlert message=general />
            </div>
            <TotalsBox totals currency rate />
        </section>

        // Kesme onayı sayfanın içinde, işlem düğmelerinin hemen üstünde açılır.
        {move || {
            preview
                .get()
                .map(|found| {
                    let labels: HashMap<Uuid, String> = lines
                        .get_untracked()
                        .iter()
                        .map(|l| (l.id, l.label.clone()))
                        .collect();
                    // Ön izleme kaydedilmiş taslağa göredir: kalemlerin KDV'si taslaktakiyle aynıdır.
                    let vat_free = lines.with_untracked(|list| VatFree::of(list));
                    view! {
                        // Buradaki alanlar (matbu no, onay kutusu) taslağı değiştirmez.
                        <div data-no-dirty>
                            <PostPanel
                                id
                                preview=found
                                labels
                                vat_free
                                fits_form=line_count() <= printed_lines()
                                can_pending
                                on_close=Callback::new(move |()| preview.set(None))
                                on_posted=posted
                            />
                        </div>
                    }
                })
        }}

        <div class=ACTION_BAR>
            <ConfirmButton
                label="Taslağı sil"
                question="Bu taslak silinecek. Kesilmemiş olduğu için stoğa ve hesaplara etkisi yok."
                confirm="Sil"
                danger=true
                on_confirm=delete
            />
            <button
                type="button"
                class=SECONDARY_BUTTON
                data-kaydet=""
                disabled=move || busy.get() || too_many()
                on:click=on_save
            >
                {move || if busy.get() { "Kaydediliyor…" } else { "Taslağı kaydet" }}
            </button>
            // Onay bölümü açıkken kesme düğmesi oradadır.
            <Show when=move || preview.with(Option::is_none)>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get() || too_many() || lines.with(Vec::is_empty)
                    on:click=on_post
                >
                    "Faturayı kes…"
                </button>
            </Show>
        </div>
        </UnsavedGuard>
    }
}

// ---------------------------------------------------------------------------
// Müşteri seçimi
// ---------------------------------------------------------------------------

/// Müşteri arama ve seçme (`PartySearch`). Seçimi çağıran `on_pick`te yazar.
#[component]
pub(crate) fn CustomerPicker(
    selected: RwSignal<Option<CustomerChoice>>,
    on_pick: Callback<Party>,
) -> impl IntoView {
    view! {
        <PartySearch
            label="Müşteri"
            role=PartyRole::Customer
            chosen=Signal::derive(move || selected.get().map(|c| c.name))
            on_pick
        />
    }
}

// ---------------------------------------------------------------------------
// Ürün seçimi
// ---------------------------------------------------------------------------

/// Ürünlerin satılabilir stoğu (`GET /api/v1/products/stock`); hizmetler sonuçta yoktur.
pub(crate) async fn product_stock(ids: &[Uuid]) -> Result<Vec<ProductStock>, api::ApiError> {
    let ids = ids
        .iter()
        .map(Uuid::to_string)
        .collect::<Vec<_>>()
        .join(",");
    api::read(
        gloo_net::http::Request::get("/api/v1/products/stock")
            .query([("ids", ids.as_str())])
            .fetch()
            .await?,
    )
    .await
}

/// Seçicideki stok bilgisi: "stok 120 adet", "stokta yok"; SKT'si geçmiş adet ayrıca.
fn stock_text(stock: &ProductStock) -> String {
    let mut text = if stock.available == 0 {
        "stokta yok".to_owned()
    } else {
        format!("stok {} adet", stock.available)
    };
    if stock.expired > 0 {
        text.push_str(&format!(" · {} adet SKT'si geçmiş", stock.expired));
    }
    text
}

/// Ürün arama ve ekleme. Sonuca basmak (ya da Enter) ürünü hemen ekler; birden çok ürün
/// kutuları işaretlenip "Seçilenleri ekle" ile birlikte eklenir. `single`: yalnız bir ürün
/// seçilir (üretilen ürün, stok girişi); kutu ve "Seçilenleri ekle" yoktur. Sonuçta satış
/// fiyatı ve satılabilir stok yazar; çağıran `hide_price` / `hide_stock` ile gizleyebilir.
/// Aranan ürün yoksa "Yeni ürün aç" ürün formunu yeni sekmede açar: yarım belge kaybolmaz.
#[component]
pub(crate) fn ProductPicker(
    input_ref: NodeRef<html::Input>,
    #[prop(into)] disabled: Signal<bool>,
    on_add: Callback<Vec<Product>>,
    #[prop(optional)] single: bool,
    #[prop(optional)] hide_stock: bool,
    #[prop(optional)] hide_price: bool,
) -> impl IntoView {
    let can_cards = can(Permission::CardWrite);
    let query = RwSignal::new(String::new());
    let chosen = RwSignal::new(Vec::<Product>::new());
    let highlighted = RwSignal::new(0_usize);
    // Sonuç, ait olduğu aramayla birlikte tutulur: hızlı yazıp Enter'a basınca önceki aramanın
    // sonucu eklenmesin, bu aramanınki gelince eklensin. Stok aynı istekte, sonuçlarla gelir.
    let results = LocalResource::new(move || {
        let text = query.get();
        async move {
            if text.trim().is_empty() {
                return (text, Vec::new(), HashMap::new());
            }
            let found = api::products(text.clone(), false).await.unwrap_or_default();
            let stock: HashMap<Uuid, ProductStock> = if hide_stock || found.is_empty() {
                HashMap::new()
            } else {
                let ids: Vec<Uuid> = found.iter().map(|p| p.id).collect();
                product_stock(&ids)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| (s.product_id, s))
                    .collect()
            };
            (text, found, stock)
        }
    });
    let list = move || results.get().map(|(_, found, _)| found).unwrap_or_default();
    let fresh = move || {
        results
            .get()
            .filter(|(text, ..)| query.with(|q| q == text))
            .map(|(_, found, _)| found)
    };
    // Bu arama bitti ve hiçbir şey bulamadı: aranan metin.
    let not_found = move || {
        fresh()
            .filter(Vec::is_empty)
            .and_then(|_| Some(query.get().trim().to_owned()).filter(|t| !t.is_empty()))
    };
    let enter_pending = RwSignal::new(false);
    let is_chosen = move |id: Uuid| chosen.with(|c| c.iter().any(|p| p.id == id));
    let toggle = move |product: Product| {
        chosen.update(|c| {
            if let Some(index) = c.iter().position(|p| p.id == product.id) {
                c.remove(index);
            } else {
                c.push(product);
            }
        })
    };
    let finish = move |picked: Vec<Product>| {
        if picked.is_empty() {
            return;
        }
        chosen.set(Vec::new());
        query.set(String::new());
        on_add.run(picked);
    };
    // Enter: işaretlenenler; hiçbiri işaretli değilse vurgulanan sonuç.
    let add = move |extra: Option<Product>| {
        let mut picked = chosen.get_untracked();
        if picked.is_empty()
            && let Some(product) = extra
        {
            picked.push(product);
        }
        finish(picked);
    };
    // Sonuca basmak: o ürün hemen eklenir; işaretlenenler varsa onlarla birlikte.
    let add_clicked = move |product: Product| {
        let mut picked = chosen.get_untracked();
        if !picked.iter().any(|p| p.id == product.id) {
            picked.push(product);
        }
        finish(picked);
    };
    Effect::new(move |_| {
        if enter_pending.get()
            && let Some(found) = fresh()
        {
            enter_pending.set(false);
            add(found.into_iter().next());
        }
    });

    view! {
        // Arama ve işaretleme belgeyi değiştirmez (`ui::UnsavedGuard`); eklenince editör işaretler.
        <div data-no-dirty class="rounded-lg border border-dashed border-slate-300 p-3">
            <div class="flex flex-wrap items-center gap-2">
                <input
                    type="search"
                    node_ref=input_ref
                    aria-label="Ürün ekle"
                    placeholder=if single { "Ürün seçin: ad ya da kod" } else { "Ürün ekle: ad ya da kod" }
                    autocomplete="off"
                    spellcheck="false"
                    disabled=move || disabled.get()
                    prop:value=move || query.get()
                    on:input=move |event| {
                        highlighted.set(0);
                        enter_pending.set(false);
                        query.set(event_target_value(&event));
                    }
                    on:keydown=move |event: ev::KeyboardEvent| {
                        let items = list();
                        match event.key().as_str() {
                            "ArrowDown" if !items.is_empty() => {
                                event.prevent_default();
                                highlighted.update(|i| *i = (*i + 1) % items.len());
                            }
                            "ArrowUp" if !items.is_empty() => {
                                event.prevent_default();
                                highlighted.update(|i| *i = (*i + items.len() - 1) % items.len());
                            }
                            "Enter" => {
                                event.prevent_default();
                                let current = items.get(highlighted.get_untracked()).cloned();
                                if event.shift_key() {
                                    if !single && let Some(product) = current {
                                        toggle(product);
                                    }
                                } else if fresh().is_none() && chosen.with_untracked(Vec::is_empty) {
                                    // Sonuç henüz gelmedi: gelince ilk ürün eklenir.
                                    enter_pending.set(true);
                                } else {
                                    add(current);
                                }
                            }
                            _ => {}
                        }
                    }
                    class=format!("{INPUT} min-w-0 flex-1")
                />
                <Show when=move || !single && chosen.with(|c| !c.is_empty())>
                    <button type="button" class=PRIMARY_BUTTON on:click=move |_| add(None)>
                        {move || format!("Seçilenleri ekle ({})", chosen.with(Vec::len))}
                    </button>
                </Show>
            </div>
            <Show when=move || !list().is_empty()>
                <p class="mt-1 text-xs text-slate-500">
                    {if single {
                        "Ürüne basın, ürün seçilir."
                    } else {
                        "Ürüne basın, ürün eklenir. Birden çok ürün için kutularını işaretleyin."
                    }}
                    <span class="hidden sm:inline">
                        {if single {
                            " Klavye: ↑ ↓ sonuçlarda gezer, Enter seçer."
                        } else {
                            " Klavye: ↑ ↓ sonuçlarda gezer, Enter ekler, Shift+Enter işaretler."
                        }}
                    </span>
                </p>
                <ul
                    role="listbox"
                    aria-label="Bulunan ürünler"
                    aria-multiselectable=(!single).then_some("true")
                    class="mt-2 max-h-72 divide-y divide-slate-100 overflow-y-auto rounded-lg border border-slate-200 text-sm"
                >
                    {move || {
                        let stock = results.get().map(|(.., stock)| stock).unwrap_or_default();
                        list()
                            .into_iter()
                            .enumerate()
                            .map(|(index, product)| {
                                let fields = &product.fields;
                                let label = match &fields.brand {
                                    Some(brand) => format!("{} · {} · {}", fields.name, brand, fields.code),
                                    None => format!("{} · {}", fields.name, fields.code),
                                };
                                // Liste fiyatı ürün kartındaki satış fiyatıdır; alış fiyatıyla
                                // karışmasın diye "satış" yazar.
                                let price = fields
                                    .list_price
                                    .filter(|_| !hide_price)
                                    .map(|p| format!("satış {} {}", format::unit_price(p), fields.default_currency));
                                let stock = stock.get(&product.id).cloned();
                                let empty = stock.as_ref().is_some_and(|s| s.available == 0);
                                let stock = stock.as_ref().map(stock_text);
                                let id = product.id;
                                let for_toggle = product.clone();
                                let for_click = product.clone();
                                view! {
                                    <li
                                        role="option"
                                        aria-selected=move || if is_chosen(id) { "true" } else { "false" }
                                        class="flex cursor-pointer items-center gap-3 px-3 py-2 hover:bg-slate-50"
                                        class=("bg-sky-50", move || highlighted.get() == index)
                                        on:click=move |_| add_clicked(for_click.clone())
                                    >
                                        {(!single).then(|| view! {
                                            // Kutu yalnızca işaretler; satırın geri kalanı ekler.
                                            <label
                                                class="-my-2 -ml-3 flex cursor-pointer items-center self-stretch py-2 pl-3 pr-1"
                                                on:click=|event| event.stop_propagation()
                                            >
                                                <input
                                                    type="checkbox"
                                                    tabindex="-1"
                                                    aria-label="İşaretle"
                                                    class="h-4 w-4 rounded border-slate-300"
                                                    prop:checked=move || is_chosen(id)
                                                    on:change=move |_| toggle(for_toggle.clone())
                                                />
                                            </label>
                                        })}
                                        <span class="min-w-0 flex-1 break-words">{label}</span>
                                        <span class="shrink-0 text-right text-xs tabular-nums text-slate-500">
                                            {price.map(|p| view! { <span class="block">{p}</span> })}
                                            {stock.map(|s| view! {
                                                <span class="block" class=("text-amber-700", empty)>{s}</span>
                                            })}
                                        </span>
                                    </li>
                                }
                            })
                            .collect_view()
                    }}
                </ul>
            </Show>
            {move || not_found().map(|text| view! {
                <div role="status" class="mt-2 rounded-lg border border-slate-200 px-3 py-2 text-sm">
                    <p>{format!("\"{text}\" bulunamadı.")}</p>
                    <Show when=move || can_cards.get()>
                        <a
                            href="/urunler/yeni"
                            target="_blank"
                            rel="noopener"
                            class="mt-1 inline-block font-medium text-sky-800 hover:underline"
                        >
                            "Yeni ürün aç"
                        </a>
                        <p class="mt-1 text-xs text-slate-500">
                            "Ürün formu yeni sekmede açılır; bu sayfa olduğu gibi kalır. Ürünü kaydedin, sonra burada yeniden arayın."
                        </p>
                    </Show>
                </div>
            })}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Satır
// ---------------------------------------------------------------------------

#[component]
#[allow(clippy::too_many_arguments)]
pub(crate) fn LineRow(
    line: LineState,
    lines: RwSignal<Vec<LineState>>,
    currency: RwSignal<Currency>,
    customer: RwSignal<Option<CustomerChoice>>,
    lookups: LocalResource<Result<Lookups, api::ApiError>>,
    focus_line: RwSignal<Option<Uuid>>,
    can_cards: Signal<bool>,
    on_remove: Callback<Uuid>,
    on_next: Callback<()>,
    /// Teklif satırı: parti seçimi yok (teklif stok düşürmez), açıklama teklife basılır.
    #[prop(optional)]
    for_quote: bool,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let unsaved = expect_context::<Unsaved>();
    let id = line.id;
    let description_ref = NodeRef::<html::Input>::new();
    let quantity_ref = NodeRef::<html::Input>::new();
    let price_ref = NodeRef::<html::Input>::new();
    let discount_ref = NodeRef::<html::Input>::new();
    let show_lots = RwSignal::new(false);
    let show_history = RwSignal::new(false);

    // Yeni eklenen satırın miktarına gidilir.
    Effect::new(move |_| {
        if focus_line.get() == Some(id)
            && let Some(input) = quantity_ref.get()
        {
            let _ = input.focus();
            input.select();
            focus_line.set(None);
        }
    });

    let position =
        move || lines.with(|list| list.iter().position(|l| l.id == id).map_or(0, |i| i + 1));
    let amounts = {
        let line = line.clone();
        Memo::new(move |_| line.amounts(currency.get()))
    };
    // Enter bir sonraki alana; son alanda ürün aramasına gider.
    let next = move |target: Option<NodeRef<html::Input>>| {
        move |event: ev::KeyboardEvent| {
            if event.key() != "Enter" {
                return;
            }
            event.prevent_default();
            match target.and_then(|t| t.get_untracked()) {
                Some(input) => {
                    let _ = input.focus();
                    input.select();
                }
                None => on_next.run(()),
            }
        }
    };
    // "Anlaşmalı yap": müşterinin bu üründe anlaşmalı fiyatı varsa üzerine yazmadan önce onay
    // penceresiyle sorulur (`agreed_change`); kaydetme hatası satırda görünür.
    let line_error = line.error;
    let line_suggestion = line.suggestion;
    let line_price = line.unit_price;
    let line_product = line.product_id;
    // Onay bekleyen değişiklik: müşteri, eski fiyatın metni, yeni fiyat ve para birimi.
    let agreed_change = RwSignal::new(None::<(Uuid, String, Decimal, Currency)>);
    let agreed_busy = RwSignal::new(false);
    // Satırdaki hata buradan mı: başarılı kayıt yalnızca kendi hatasını siler.
    let agreed_failed = RwSignal::new(false);
    let agreed_error = move |message: String| {
        line_error.set(Some(message));
        agreed_failed.set(true);
    };
    let mark_agreed = move |price: Decimal| {
        if agreed_failed.get_untracked() {
            line_error.set(None);
            agreed_failed.set(false);
        }
        line_suggestion.set(Some(PriceSuggestion {
            unit_price: price,
            source: PriceSource::Agreed,
            invoice_date: None,
            invoice_no: None,
        }));
    };
    let save_agreed = move |customer_id: Uuid, price: Decimal, price_currency: Currency| {
        agreed_busy.set(true);
        spawn_local(async move {
            let input = CustomerPriceInput {
                currency: price_currency,
                unit_price: price,
            };
            match api::save_customer_price(customer_id, line_product, &input).await {
                Ok(()) => {
                    mark_agreed(price);
                    toasts.show(format!(
                        "Anlaşmalı fiyat kaydedildi: {} {price_currency}",
                        format::unit_price(price)
                    ));
                }
                Err(error) => agreed_error(agreed_error_text(&error)),
            }
            agreed_busy.set(false);
        });
    };
    let make_agreed = move |_| {
        if agreed_busy.get_untracked() {
            return;
        }
        let Some(choice) = customer.get_untracked() else {
            return;
        };
        let Ok(price) = format::parse_decimal(&line_price.get_untracked()) else {
            agreed_error("Önce geçerli bir fiyat yazın.".to_owned());
            return;
        };
        let price_currency = currency.get_untracked();
        agreed_change.set(None);
        agreed_busy.set(true);
        spawn_local(async move {
            // Kayıtlı anlaşmalı fiyat sunucudan okunur: kayıtlı taslağın satırında öneri
            // yüklü değildir, başka para birimindeki anlaşmalı fiyat da öneride görünmez.
            let existing = match api::customer_prices(choice.id).await {
                Ok(list) => list.into_iter().find(|p| p.product_id == line_product),
                Err(error) => {
                    agreed_busy.set(false);
                    return agreed_error(agreed_error_text(&error));
                }
            };
            agreed_busy.set(false);
            match existing {
                Some(old) if old.unit_price == price && old.currency == price_currency => {
                    mark_agreed(price);
                    toasts.show(format!(
                        "Anlaşmalı fiyat zaten {} {price_currency}.",
                        format::unit_price(price)
                    ));
                }
                Some(old) => agreed_change.set(Some((
                    choice.id,
                    format!("{} {}", format::unit_price(old.unit_price), old.currency),
                    price,
                    price_currency,
                ))),
                None => save_agreed(choice.id, price, price_currency),
            }
        });
    };
    // Satılabilir stok (hizmette yok): miktarın altında yazar; miktar fazlaysa satır uyarır.
    let stock = {
        let product = line.product_id;
        LocalResource::new(move || async move {
            product_stock(&[product])
                .await
                .ok()
                .and_then(|list| list.into_iter().next())
        })
    };
    let short_by = {
        let quantity = line.quantity;
        move || -> Option<u32> {
            let available = stock.get().flatten()?.available;
            let wanted = whole(&quantity.get())?;
            (wanted > available).then(|| wanted - available)
        }
    };
    let picked_text = {
        let lots = line.lots;
        move || {
            lots.with(|picks| {
                if picks.is_empty() {
                    "SKT'si en yakın partiden".to_owned()
                } else {
                    format!("{} parti seçildi", picks.len())
                }
            })
        }
    };

    let LineState {
        label,
        description,
        quantity,
        unit_price,
        discount,
        vat,
        suggestion,
        error,
        product_id,
        ..
    } = line.clone();
    let small_button = "rounded px-2 py-1 text-xs font-medium text-sky-800 hover:bg-sky-50";

    view! {
        <div class="rounded-lg border border-slate-200 p-3" class=("border-red-300", move || error.with(Option::is_some))>
            <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                    <span class="mr-2 text-xs text-slate-500">{move || format!("{}.", position())}</span>
                    <span class="font-medium">{label.clone()}</span>
                </div>
                <div class="flex flex-wrap items-center gap-1">
                    <Show when=move || !for_quote>
                        <button type="button" class=small_button on:click=move |_| show_lots.set(true)>
                            "Parti"
                        </button>
                    </Show>
                    <button type="button" class=small_button on:click=move |_| show_history.set(true)>
                        "Fiyat geçmişi"
                    </button>
                    <Show when=move || can_cards.get()>
                        <button
                            type="button"
                            class=small_button
                            disabled=move || agreed_busy.get()
                            on:click=make_agreed
                        >
                            "Anlaşmalı yap"
                        </button>
                    </Show>
                    <button
                        type="button"
                        aria-label="Satırı sil"
                        class="rounded px-2 py-1 text-xs font-medium text-red-700 hover:bg-red-50"
                        on:click=move |_| on_remove.run(id)
                    >
                        "Sil"
                    </button>
                </div>
            </div>
            // Var olan anlaşmalı fiyatın üzerine yazmadan önce onay penceresiyle sorulur.
            {
                let label = label.clone();
                move || {
                    agreed_change
                        .get()
                        .map(|(customer_id, old, price, price_currency)| {
                            let question = format!(
                                "{label} için anlaşmalı fiyat {old}; {} {price_currency} olarak değiştirilsin mi? Sonraki faturalarda yeni fiyat önerilir.",
                                format::unit_price(price)
                            );
                            view! {
                                <Confirm
                                    question
                                    confirm="Fiyatı değiştir"
                                    busy=agreed_busy
                                    on_confirm=Callback::new(move |()| {
                                        agreed_change.set(None);
                                        save_agreed(customer_id, price, price_currency);
                                    })
                                    on_cancel=Callback::new(move |()| agreed_change.set(None))
                                />
                            }
                        })
                }
            }
            <div class="mt-2 grid grid-cols-2 gap-2 sm:grid-cols-6">
                <label class="col-span-2 block sm:col-span-6 lg:col-span-2">
                    <span class="text-xs text-slate-500">
                        {if for_quote { "Açıklama (teklife basılır)" } else { "Açıklama (faturaya basılır)" }}
                    </span>
                    <input
                        type="text"
                        node_ref=description_ref
                        maxlength="200"
                        bind:value=description
                        on:keydown=next(Some(quantity_ref))
                        class=INPUT
                    />
                </label>
                <label class="block">
                    <span class="text-xs text-slate-500">"Miktar (adet)"</span>
                    <input
                        type="text"
                        inputmode="numeric"
                        node_ref=quantity_ref
                        bind:value=quantity
                        on:keydown=next(Some(price_ref))
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                    {move || {
                        stock
                            .get()
                            .flatten()
                            .map(|found| {
                                let over = short_by().is_some();
                                view! {
                                    <span
                                        class="block text-xs"
                                        class=("text-slate-500", !over)
                                        class=("text-amber-700", over)
                                        class=("font-medium", over)
                                    >
                                        {if found.available == 0 {
                                            "stokta yok".to_owned()
                                        } else {
                                            format!("stok {} adet", found.available)
                                        }}
                                    </span>
                                }
                            })
                    }}
                </label>
                <label class="block">
                    <span class="text-xs text-slate-500">"Birim fiyat"</span>
                    <input
                        type="text"
                        inputmode="decimal"
                        node_ref=price_ref
                        bind:value=unit_price
                        on:keydown=next(Some(discount_ref))
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                    <span class="block text-xs text-slate-500">
                        {move || {
                            suggestion
                                .get()
                                .map(|s| format!("öneri {} · {}", format::unit_price(s.unit_price), source_text(&s)))
                        }}
                    </span>
                </label>
                <label class="block">
                    <span class="text-xs text-slate-500">"İskonto %"</span>
                    <input
                        type="text"
                        inputmode="decimal"
                        node_ref=discount_ref
                        placeholder="0"
                        bind:value=discount
                        on:keydown=next(None)
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                </label>
                <label class="block">
                    <span class="text-xs text-slate-500">"KDV"</span>
                    <select
                        class=INPUT
                        on:change=move |event| {
                            if let Ok(value) = Decimal::from_str(&event_target_value(&event)) {
                                vat.set(value);
                            }
                        }
                    >
                        {move || {
                            let mut rates: Vec<Decimal> = lookups
                                .get()
                                .and_then(Result::ok)
                                .map(|l| l.tax_rates.iter().map(|r| r.percent.normalize()).collect())
                                .unwrap_or_default();
                            let current = vat.get_untracked();
                            if !rates.contains(&current) {
                                rates.push(current);
                            }
                            rates
                                .into_iter()
                                .map(|rate| {
                                    view! {
                                        <option value=rate.to_string() selected=move || vat.get() == rate>
                                            {format!("%{}", format::percent(rate))}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                </label>
            </div>
            <div class="mt-2 flex flex-wrap items-center justify-between gap-2 text-sm">
                <span class="text-xs text-slate-500">{(!for_quote).then(|| view! { "Parti: " {picked_text} })}</span>
                <span class="tabular-nums">
                    {move || match amounts.get() {
                        Some(a) => format!(
                            "Tutar {} {}{}",
                            format::decimal(a.net.amount(), 2),
                            currency.get(),
                            if a.discount.is_zero() {
                                String::new()
                            } else {
                                format!(" (iskonto {})", format::decimal(a.discount.amount(), 2))
                            }
                        ),
                        None => "Tutar —".to_owned(),
                    }}
                </span>
            </div>
            {move || short_by().map(|short| view! {
                <p class="mt-1 text-xs text-amber-800">
                    {if for_quote {
                        format!("Stok yetmiyor, {short} adet eksik.")
                    } else {
                        format!("Stok yetmiyor, {short} adet eksik. Faturayı keserken eksik kısım için onay istenir.")
                    }}
                </p>
            })}
            {move || error.get().map(|message| view! { <p class="mt-1 text-sm text-red-700">{message}</p> })}

            // Satırın içinde açılan bölümler; ara alanları taslağı değiştirmez, "Uygula" ve
            // "Kullan" değiştirir.
            <Show when=move || show_lots.get()>
                <div data-no-dirty>
                    <LotPicker
                        product_id
                        label=label.clone()
                        quantity
                        lots=line.lots
                        on_close=Callback::new(move |()| show_lots.set(false))
                    />
                </div>
            </Show>
            <Show when=move || show_history.get()>
                {move || {
                    customer
                        .get()
                        .map(|choice| {
                            view! {
                                <PriceHistory
                                    customer_id=choice.id
                                    product_id
                                    currency=currency.get_untracked()
                                    on_pick=Callback::new(move |price: Decimal| {
                                        unit_price.set(format::unit_price(price));
                                        show_history.set(false);
                                        unsaved.dirty.set(true);
                                    })
                                    on_close=Callback::new(move |()| show_history.set(false))
                                />
                            }
                        })
                }}
            </Show>
        </div>
    }
}

// ---------------------------------------------------------------------------
// Parti seçimi ve fiyat geçmişi: satırın içinde açılan bölümler
// ---------------------------------------------------------------------------

#[component]
fn LotPicker(
    product_id: Uuid,
    label: String,
    quantity: RwSignal<String>,
    lots: RwSignal<Vec<LotPick>>,
    on_close: Callback<()>,
) -> impl IntoView {
    let available = LocalResource::new(move || api::product_lots(product_id));
    let unsaved = expect_context::<Unsaved>();
    // Parti başına yazılan miktar (metin).
    let entries = RwSignal::new(
        lots.get_untracked()
            .iter()
            .map(|p| (p.lot_id, p.quantity.to_string()))
            .collect::<HashMap<Uuid, String>>(),
    );
    let problem = RwSignal::new(None::<String>);
    let wanted = move || whole(&quantity.get()).unwrap_or(0);

    let apply = move |_| {
        let mut picks = Vec::new();
        for (lot_id, text) in entries.get_untracked() {
            if text.trim().is_empty() {
                continue;
            }
            match whole(&text) {
                Some(0) => {}
                Some(n) => picks.push(LotPick {
                    lot_id,
                    quantity: n,
                }),
                None => {
                    problem.set(Some("Miktarlar tam sayı olmalı.".to_owned()));
                    return;
                }
            }
        }
        let total: u32 = picks.iter().map(|p| p.quantity).sum();
        if !picks.is_empty() && total != wanted() {
            problem.set(Some(format!(
                "Seçilen toplam {total}; satır miktarı {}.",
                wanted()
            )));
            return;
        }
        lots.set(picks);
        unsaved.dirty.set(true);
        on_close.run(());
    };
    let fefo = move |_| {
        lots.set(Vec::new());
        unsaved.dirty.set(true);
        on_close.run(());
    };

    view! {
        <Panel title=format!("Parti seçimi: {label}") on_close>
            <div class="space-y-3 px-5 py-4">
                <p class="text-sm text-slate-600">
                    "Boş bırakırsanız, fatura kesilirken mal SKT'si en yakın partiden başlayarak düşülür. \
                     Başka bir parti istiyorsanız miktarları yazın; toplam satır miktarına eşit olmalı."
                </p>
                <table class="w-full text-left text-sm">
                    <thead class=THEAD>
                        <tr>
                            <th scope="col" class=TH>"SKT"</th>
                            <th scope="col" class=format!("{TH} hidden sm:table-cell")>"Giriş"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Eldeki"</th>
                            <th scope="col" class=format!("{TH} text-right")>"Bu satıra"</th>
                        </tr>
                    </thead>
                    <tbody class="divide-y divide-slate-100">
                        {move || match available.get() {
                            None => view! { <tr><td colspan="4" class=TD>"Yükleniyor…"</td></tr> }.into_any(),
                            Some(Err(error)) => {
                                view! { <tr><td colspan="4" class=TD><LoadError message=error.message() /></td></tr> }.into_any()
                            }
                            Some(Ok(list)) if list.is_empty() => {
                                view! { <tr><td colspan="4" class=TD>"Bu üründen stokta parti yok."</td></tr> }
                                    .into_any()
                            }
                            Some(Ok(list)) => list
                                .into_iter()
                                .map(|lot| view! { <LotChoice lot entries /> })
                                .collect_view()
                                .into_any(),
                        }}
                    </tbody>
                </table>
                <p class="text-sm">
                    {move || {
                        let total: u32 = entries.with(|e| e.values().filter_map(|t| whole(t)).sum());
                        format!("Seçilen: {total} / {}", wanted())
                    }}
                </p>
                <ErrorAlert message=problem />
                <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-3">
                    <button type="button" class=SECONDARY_BUTTON on:click=fefo>
                        "SKT'si en yakından düşülsün"
                    </button>
                    <button type="button" class=PRIMARY_BUTTON on:click=apply>"Uygula"</button>
                </div>
            </div>
        </Panel>
    }
}

#[component]
fn LotChoice(lot: LotStock, entries: RwSignal<HashMap<Uuid, String>>) -> impl IntoView {
    let id = lot.lot_id;
    let expired = lot.days_left.is_some_and(|d| d < 0);
    let expiry = lot.expiry_date.map_or_else(|| "—".to_owned(), format::date);
    view! {
        <tr class=("text-slate-500", expired)>
            <td class=TD>
                {expiry}
                {expired.then(|| view! { <Badge text="SKT geçti" tone=Tone::Warning /> })}
                {lot.lot_no.map(|no| view! { <span class="block text-xs text-slate-500">{format!("lot {no}")}</span> })}
            </td>
            <td class=format!("{TD} hidden sm:table-cell")>{format::date(lot.received_on)}</td>
            <td class=format!("{TD} text-right tabular-nums")>{lot.quantity}</td>
            <td class=format!("{TD} text-right")>
                <input
                    type="text"
                    inputmode="numeric"
                    aria-label="Bu partiden"
                    disabled=expired
                    prop:value=move || entries.with(|e| e.get(&id).cloned().unwrap_or_default())
                    on:input=move |event| {
                        let text = event_target_value(&event);
                        entries.update(|e| {
                            e.insert(id, text);
                        });
                    }
                    class=sized_input("w-20 text-right tabular-nums")
                />
            </td>
        </tr>
    }
}

#[component]
fn PriceHistory(
    customer_id: Uuid,
    product_id: Uuid,
    currency: Currency,
    on_pick: Callback<Decimal>,
    on_close: Callback<()>,
) -> impl IntoView {
    let rows = LocalResource::new(move || api::price_history(customer_id, product_id));
    view! {
        <Panel title="Bu müşteriye kesilen fiyatlar".to_owned() on_close>
            // Telefonda tarih faturanın numarasının altında, "Kullan" fiyatın altında yazar:
            // tablo ekrana sığar.
            <div class="overflow-x-auto px-3 py-4 sm:px-5">
                <table class="w-full text-left text-sm">
                    <thead class=THEAD>
                        <tr>
                            <th scope="col" class=format!("{CELL_TH} hidden sm:table-cell")>"Tarih"</th>
                            <th scope="col" class=CELL_TH>"Fatura"</th>
                            <th scope="col" class=format!("{CELL_TH} text-right")>"Miktar"</th>
                            <th scope="col" class=format!("{CELL_TH} text-right")>"Fiyat"</th>
                        </tr>
                    </thead>
                    <tbody class="divide-y divide-slate-100">
                        {move || match rows.get() {
                            None => view! { <tr><td colspan="4" class=TD>"Yükleniyor…"</td></tr> }.into_any(),
                            Some(Err(error)) => {
                                view! { <tr><td colspan="4" class=TD><LoadError message=error.message() /></td></tr> }.into_any()
                            }
                            Some(Ok(list)) if list.is_empty() => {
                                view! { <tr><td colspan="4" class=TD>"Bu ürün bu müşteriye henüz satılmamış."</td></tr> }
                                    .into_any()
                            }
                            Some(Ok(list)) => list
                                .into_iter()
                                .map(|row| {
                                    let same = row.currency == currency;
                                    let price = row.unit_price;
                                    // Eski programdan aktarılan fatura kendi arşiv sayfasında açılır.
                                    let href = if row.legacy {
                                        format!("/eski-faturalar/{}", row.invoice_id)
                                    } else {
                                        format!("/satis/{}", row.invoice_id)
                                    };
                                    let date = format::date(row.invoice_date);
                                    view! {
                                        <tr class="align-top">
                                            <td class=format!("{CELL} hidden sm:table-cell")>{date.clone()}</td>
                                            <td class=CELL>
                                                <A href attr:class="whitespace-nowrap text-sky-800 hover:underline">
                                                    {row.invoice_no}
                                                </A>
                                                <span class="block text-xs text-slate-500 sm:hidden">{date}</span>
                                                {row.legacy.then(|| view! {
                                                    <span class="block text-xs text-slate-500">"eski fatura"</span>
                                                })}
                                            </td>
                                            <td class=format!("{CELL} text-right tabular-nums")>{row.quantity}</td>
                                            <td class=format!("{CELL} whitespace-nowrap text-right tabular-nums")>
                                                {format!("{} {}", format::unit_price(row.unit_price), row.currency)}
                                                {(!row.discount_percent.is_zero()).then(|| view! {
                                                    <span class="block text-xs text-slate-500">
                                                        {format!("iskonto %{}", format::percent(row.discount_percent))}
                                                    </span>
                                                })}
                                                <Show when=move || same>
                                                    <button
                                                        type="button"
                                                        class="mt-0.5 block w-full text-right text-xs font-medium text-sky-800 hover:underline"
                                                        on:click=move |_| on_pick.run(price)
                                                    >
                                                        "Kullan"
                                                    </button>
                                                </Show>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()
                                .into_any(),
                        }}
                    </tbody>
                </table>
            </div>
        </Panel>
    }
}

// ---------------------------------------------------------------------------
// Toplamlar
// ---------------------------------------------------------------------------

#[component]
pub(crate) fn TotalsBox(
    totals: Memo<Option<Totals>>,
    currency: RwSignal<Currency>,
    rate: LocalResource<Option<Result<dirhem_api_types::RateForDate, api::ApiError>>>,
) -> impl IntoView {
    let row = |label: String, value: String| {
        view! {
            <div class="flex justify-between gap-6">
                <span class="text-slate-600">{label}</span>
                <span class="tabular-nums">{value}</span>
            </div>
        }
    };
    view! {
        <div class="w-full space-y-1 rounded-xl bg-white p-4 text-sm shadow-sm sm:w-80">
            {move || {
                let currency = currency.get();
                let Some(totals) = totals.get() else {
                    return view! { <p class="text-slate-500">"Toplam hesaplanamadı."</p> }.into_any();
                };
                let money = |m: Money| format!("{} {currency}", format::decimal(m.amount(), 2));
                let try_line = match rate.get().flatten() {
                    None => None,
                    Some(Ok(rate)) => {
                        let lira = Money::new(totals.gross.amount() * rate.rate, Currency::Try).ok();
                        lira.map(|lira| {
                            let note = format!(
                                "1 {currency} = {} TL · {}{}",
                                format::decimal(rate.rate, 4),
                                format::date(rate.rate_date),
                                if rate.stale { " · kur eski" } else { "" }
                            );
                            view! {
                                <div class="mt-2 border-t border-slate-200 pt-2 text-xs text-slate-600">
                                    <div class="flex justify-between gap-6">
                                        <span>"TL karşılığı"</span>
                                        <span class="tabular-nums">{format!("{} TL", format::decimal(lira.amount(), 2))}</span>
                                    </div>
                                    <span class:text-amber-700=rate.stale>{note}</span>
                                </div>
                            }
                            .into_any()
                        })
                    }
                    Some(Err(error)) => Some(
                        view! { <p class="mt-2 text-xs text-amber-800">{error.message()}</p> }.into_any(),
                    ),
                };
                view! {
                    {row("Ara toplam".to_owned(), money(totals.list))}
                    {(!totals.discount.is_zero()).then(|| row("İskonto".to_owned(), money(totals.discount)))}
                    {row("KDV hariç".to_owned(), money(totals.net))}
                    {totals
                        .vat_by_rate
                        .iter()
                        .map(|(rate, vat)| row(format!("KDV %{}", format::percent(rate.percent())), money(*vat)))
                        .collect_view()}
                    <div class="flex justify-between gap-6 border-t border-slate-200 pt-1 font-semibold">
                        <span>"Genel toplam"</span>
                        <span class="tabular-nums">{money(totals.gross)}</span>
                    </div>
                    {try_line}
                }
                    .into_any()
            }}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Kesinleştirme
// ---------------------------------------------------------------------------

const REASONS: [(PendingReason, &str); 4] = [
    (PendingReason::LoanExpected, "Ödünç mal gelecek"),
    (PendingReason::ToBeProduced, "Üretilecek"),
    (PendingReason::PurchaseNotEntered, "Alış henüz girilmedi"),
    (PendingReason::Other, "Diğer"),
];

/// Faturanın KDV'siz (%0) kalemleri. KDV'siz satış yanlışlıkla kesilmesin diye faturayı keserken
/// onay istenir (ürün kartında oran yanlış olabilir).
#[derive(Clone, Default, PartialEq)]
struct VatFree {
    /// KDV'siz kalemlerin adları ("ad · kod").
    lines: Vec<String>,
    /// Faturanın bütün kalemleri KDV'siz.
    whole_invoice: bool,
}

impl VatFree {
    fn of(lines: &[LineState]) -> Self {
        let free: Vec<String> = lines
            .iter()
            .filter(|line| line.vat.get_untracked().is_zero())
            .map(|line| line.label.clone())
            .collect();
        Self {
            whole_invoice: free.len() == lines.len(),
            lines: free,
        }
    }
}

/// Kesmeden sonraki bildirim.
fn posted_text(invoice: &SalesInvoice) -> String {
    let number = invoice.invoice_no.clone().unwrap_or_default();
    match invoice.e_invoice.as_ref().map(|info| info.status) {
        None => format!("Fatura kesildi: {number}"),
        Some(EInvoiceStatus::Accepted) => format!("e-Fatura kesildi: {number}"),
        Some(_) => format!("Fatura kesildi: {number}. Maliye'nin onayı bekleniyor."),
    }
}

#[component]
fn PostPanel(
    id: Uuid,
    preview: PostPreview,
    labels: HashMap<Uuid, String>,
    vat_free: VatFree,
    /// Kalemler matbu forma sığıyor mu.
    fits_form: bool,
    can_pending: Signal<bool>,
    on_close: Callback<()>,
    on_posted: Callback<SalesInvoice>,
) -> impl IntoView {
    let form_no = RwSignal::new(preview.suggested_form_no.to_string());
    let confirmed = RwSignal::new(false);
    let reasons = RwSignal::new(HashMap::<Uuid, PendingReason>::new());
    let problem = RwSignal::new(None::<String>);
    let form_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let shortages = preview.shortages.clone();
    let has_shortage = !shortages.is_empty();
    let has_vat_free = !vat_free.lines.is_empty();
    let vat_free_confirmed = RwSignal::new(false);
    let rate_problem = preview.rate_problem.clone();
    let rate_actions = preview.rate_actions.clone();
    // Matbu form mu, e-Fatura mı. Seçenek yalnız e-Fatura kesme açıksa vardır.
    let offer = preview.e_invoice.clone();
    let offer_problem = offer.as_ref().and_then(|offer| offer.problem.clone());
    let suggested = offer.as_ref().is_some_and(|offer| offer.suggested);
    let electronic =
        RwSignal::new(offer.is_some() && offer_problem.is_none() && (suggested || !fits_form));
    // "Faturayı kes" kapalıysa nedeni; düğmenin altında yazar.
    let blocked_reason = {
        let shortages = shortages.clone();
        let rate_blocked = rate_problem.is_some();
        let e_invoice_blocked = offer_problem.is_some();
        move || -> Option<&'static str> {
            if rate_blocked {
                return Some(
                    "Kur bulunmadan fatura kesilemez. Önce yukarıdaki kur sorununu giderin.",
                );
            }
            if electronic.get() {
                if e_invoice_blocked {
                    return Some("e-Fatura kesmek için yukarıdaki sorunu giderin.");
                }
            } else if !fits_form {
                return Some("Kalemler matbu forma sığmıyor. e-Fatura seçin ya da faturayı bölün.");
            }
            if !shortages.is_empty() {
                if !can_pending.get() {
                    return Some(
                        "Stok yetmiyor. Miktarı azaltın ya da faturayı yöneticiye kestirin.",
                    );
                }
                let missing = reasons.with(|r| {
                    shortages
                        .iter()
                        .filter(|s| !r.contains_key(&s.line_id))
                        .count()
                });
                match missing {
                    0 => {}
                    1 => return Some("Kesmek için eksik satırda neden seçin."),
                    _ => return Some("Kesmek için eksik satırların her birinde neden seçin."),
                }
            }
            if has_vat_free && !vat_free_confirmed.get() {
                return Some("Kesmek için KDV'siz satışı onaylayın.");
            }
            None
        }
    };
    let blocked = {
        let blocked_reason = blocked_reason.clone();
        move || blocked_reason().is_some()
    };

    let submit = {
        let blocked = blocked.clone();
        move |_| {
            if busy.get_untracked() || blocked() {
                return;
            }
            form_error.set(None);
            problem.set(None);
            let by_e_invoice = electronic.get_untracked();
            let number = whole(&form_no.get_untracked()).filter(|n| *n > 0);
            if !by_e_invoice && number.is_none() {
                form_error.set(Some("Matbu numarayı yazın.".to_owned()));
                return;
            }
            if !by_e_invoice && !confirmed.get_untracked() {
                form_error.set(Some(
                    "Yazıcıdaki formun numarasını kontrol edip onaylayın.".to_owned(),
                ));
                return;
            }
            let pending = reasons
                .get_untracked()
                .into_iter()
                .map(|(line_id, reason)| PendingApproval { line_id, reason })
                .collect();
            busy.set(true);
            spawn_local(async move {
                let result = match number.filter(|_| !by_e_invoice) {
                    Some(form_no) => {
                        api::post_sales_invoice(id, &PostSalesInvoice { form_no, pending }).await
                    }
                    None => {
                        let url = format!("/api/v1/sales-invoices/{id}/post-e-invoice");
                        api::post(&url, &PostEInvoice { pending }).await
                    }
                };
                match result {
                    Ok(invoice) => on_posted.run(invoice),
                    Err(error) => {
                        match error.field_errors().iter().find(|e| e.field == "form_no") {
                            Some(field) => form_error.set(Some(field.message.clone())),
                            None => problem.set(Some(error.message())),
                        }
                        busy.set(false);
                    }
                }
            });
        }
    };

    let rate_text = |rate: &dirhem_api_types::RateForDate, prefix: &str| {
        format!(
            "{prefix}: 1 {} = {} TL ({} bülteni, döviz {})",
            rate.currency,
            format::decimal(rate.rate, 4),
            format::date(rate.rate_date),
            match rate.kind {
                dirhem_api_types::RateKind::Buying => "alış",
                dirhem_api_types::RateKind::Selling => "satış",
            }
        )
    };
    let stale = preview.rate.as_ref().is_some_and(|r| r.stale)
        || preview.eur_rate.as_ref().is_some_and(|r| r.stale);

    view! {
        <Panel title="Faturayı kes".to_owned() on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p>
                    "Kesilecek numara: "
                    <span class="font-semibold">{preview.next_invoice_no.clone()}</span>
                </p>
                <div class="space-y-1 text-slate-700">
                    {preview.rate.as_ref().map(|r| view! { <p>{rate_text(r, "Fatura kuru")}</p> })}
                    {preview.eur_rate.as_ref().filter(|_| preview.rate.as_ref().is_none_or(|r| r.currency != Currency::Eur))
                        .map(|r| view! { <p>{rate_text(r, "Rapor kuru")}</p> })}
                    {stale.then(|| view! {
                        <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                            "Kur birkaç günden eski. Kurlar ekranından kontrol edin; fatura bu kurla kesilir ve sonradan değişmez."
                        </p>
                    })}
                    {rate_problem.clone().map(|text| view! {
                        <ErrorNote text actions=rate_actions.clone() />
                    })}
                </div>

                {has_shortage.then(|| {
                    let shortages = shortages.clone();
                    let labels = labels.clone();
                    view! {
                        <div class="space-y-2 rounded-lg bg-amber-50 p-3 text-amber-950">
                            <p class="font-medium">"Stok yetmiyor"</p>
                            {shortages
                                .into_iter()
                                .map(|shortage| {
                                    let line_id = shortage.line_id;
                                    let label = labels.get(&line_id).cloned().unwrap_or(shortage.product.clone());
                                    view! {
                                        <div class="flex flex-wrap items-center justify-between gap-2">
                                            <span>
                                                {format!(
                                                    "{label}: {} istendi, {} var; {} adet stoğu bekleyecek.",
                                                    shortage.requested,
                                                    shortage.available,
                                                    shortage.requested - shortage.available
                                                )}
                                            </span>
                                            <Show when=move || can_pending.get()>
                                                <select
                                                    aria-label="Bekleme nedeni"
                                                    class=sized_input("w-52")
                                                    on:change=move |event| {
                                                        let value = event_target_value(&event);
                                                        reasons.update(|r| {
                                                            match REASONS.iter().find(|(_, label)| *label == value) {
                                                                Some((reason, _)) => {
                                                                    r.insert(line_id, *reason);
                                                                }
                                                                None => {
                                                                    r.remove(&line_id);
                                                                }
                                                            }
                                                        });
                                                    }
                                                >
                                                    <option value="">"Neden seçin (onay)"</option>
                                                    {REASONS
                                                        .iter()
                                                        .map(|(_, label)| view! { <option value=*label>{*label}</option> })
                                                        .collect_view()}
                                                </select>
                                            </Show>
                                        </div>
                                    }
                                })
                                .collect_view()}
                            <Show
                                when=move || can_pending.get()
                                fallback=|| view! {
                                    <p>"Stokta olmayan mal yalnızca yönetici onayıyla satılabilir. Miktarı azaltın ya da yöneticiye kestirin."</p>
                                }
                            >
                                <p class="text-xs">
                                    "Neden seçerek eksik kısmı \"stoğu bekleyen satış\" olarak onaylarsınız; mal gelince eşlenir."
                                </p>
                            </Show>
                        </div>
                    }
                })}

                {has_vat_free.then(|| {
                    let VatFree { lines, whole_invoice } = vat_free.clone();
                    view! {
                        <div class="space-y-2 rounded-lg bg-amber-50 p-3 text-amber-950">
                            <p class="font-medium">"KDV'siz satış"</p>
                            {if whole_invoice {
                                view! { <p>"Bu fatura KDV'siz (%0) kesilecek."</p> }.into_any()
                            } else {
                                view! {
                                    <p>"Bu kalemler KDV'siz (%0) kesilecek:"</p>
                                    <ul class="list-disc pl-5">
                                        {lines.into_iter().map(|label| view! { <li>{label}</li> }).collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }}
                            <label class="flex items-start gap-2">
                                <input
                                    type="checkbox"
                                    class="mt-0.5 h-4 w-4 rounded border-slate-300"
                                    prop:checked=move || vat_free_confirmed.get()
                                    on:change=move |event| vat_free_confirmed.set(event_target_checked(&event))
                                />
                                <span>"KDV'siz satışı onaylıyorum."</span>
                            </label>
                        </div>
                    }
                })}

                {offer.map(|offer| view! { <FormChoice offer electronic /> })}
                <Show when=move || !electronic.get()>
                    <Field label="Matbu no" error=Signal::derive(move || form_error.get())>
                        <input
                            type="text"
                            inputmode="numeric"
                            bind:value=form_no
                            class=sized_input("w-40 text-right tabular-nums")
                        />
                    </Field>
                    <label class="flex items-start gap-2">
                        <input
                            type="checkbox"
                            class="mt-0.5 h-4 w-4 rounded border-slate-300"
                            prop:checked=move || confirmed.get()
                            on:change=move |event| confirmed.set(event_target_checked(&event))
                        />
                        <span>"Yazıcıdaki boş formun numarası bu. (Farklıysa kutuya formun üstündeki numarayı yazın.)"</span>
                    </label>
                </Show>
                <ErrorAlert message=problem />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>
                        "Vazgeç"
                    </button>
                    <button
                        type="button"
                        class=PRIMARY_BUTTON
                        disabled=move || busy.get() || blocked()
                        on:click=submit
                    >
                        {move || match (busy.get(), electronic.get()) {
                            (true, true) => "Maliye'ye gönderiliyor…",
                            (true, false) => "Kesiliyor…",
                            (false, true) => "e-Fatura kes",
                            (false, false) => "Faturayı kes",
                        }}
                    </button>
                </div>
                {move || blocked_reason().map(|reason| view! {
                    <p class="text-right text-sm text-amber-800">{reason}</p>
                })}
            </div>
        </Panel>
    }
}

/// Matbu form ile e-Fatura arasında seçim ve e-Fatura'nın bilgileri.
#[component]
fn FormChoice(offer: EInvoiceOffer, electronic: RwSignal<bool>) -> impl IntoView {
    let suggested = offer.suggested;
    let option = move |value: bool, text: &'static str| {
        view! {
            <label class="flex items-center gap-2">
                <input
                    type="radio"
                    name="fatura-turu"
                    class="h-4 w-4 border-slate-300"
                    prop:checked=move || electronic.get() == value
                    on:change=move |_| electronic.set(value)
                />
                <span>{text}</span>
            </label>
        }
    };
    let stamp = offer.stamp.as_ref().map(crate::e_invoice_page::stamp_text);
    view! {
        <fieldset class="space-y-2 rounded-lg border border-slate-200 p-3">
            <legend class="px-1 font-medium text-slate-700">"Fatura nereye kesilecek?"</legend>
            <div class="flex flex-wrap gap-x-6 gap-y-2">
                {option(false, "Matbu form")} {option(true, "e-Fatura")}
            </div>
            <Show when=move || suggested && !electronic.get()>
                <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                    "Bu müşteri e-Fatura kullanıyor. İki taraf da e-Fatura kullanıyorsa fatura e-Fatura olmalıdır."
                </p>
            </Show>
            <Show when=move || electronic.get()>
                <div class="space-y-2">
                    <p class="break-words">
                        <span class="text-slate-500">"e-Fatura no: "</span>
                        {offer.next_number.clone()}
                    </p>
                    {stamp.clone().map(|text| view! {
                        <p><span class="text-slate-500">"Pul: "</span>{text}</p>
                    })}
                    {offer.problem.clone().map(|text| view! {
                        <ErrorNote text actions=offer.actions.clone() />
                    })}
                    {offer.notes.iter().map(|text| view! {
                        <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">{text.clone()}</p>
                    }).collect_view()}
                </div>
            </Show>
        </fieldset>
    }
}

/// Maliye'nin cevabı beklenen ya da reddettiği faturanın kutusu. Kabul edilen faturada yoktur.
#[component]
fn EInvoiceState(
    id: Uuid,
    info: EInvoiceInfo,
    on_changed: Callback<SalesInvoice>,
) -> impl IntoView {
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let look = move |_| {
        problem.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::sales_invoice(id).await {
                Ok(invoice) => on_changed.run(invoice),
                Err(error) => problem.set(Some(error.message())),
            }
            busy.set(false);
        });
    };
    let reason = info.error.clone().unwrap_or_default();
    let (class, text, waits) = match info.status {
        EInvoiceStatus::Waiting | EInvoiceStatus::Sending => (
            "bg-amber-50 text-amber-950",
            format!(
                "Maliye'nin onayı bekleniyor. {reason} Dirhem kendisi yeniden soruyor. Onay gelince PDF açılır."
            ),
            true,
        ),
        EInvoiceStatus::Refused => (
            "bg-red-50 text-red-800",
            format!("{reason} Faturayı iptal edin, sonra düzelterek yeniden kesin."),
            false,
        ),
        EInvoiceStatus::Accepted if !reason.is_empty() => ("bg-red-50 text-red-800", reason, false),
        EInvoiceStatus::Accepted | EInvoiceStatus::Cancelled => return ().into_any(),
    };
    view! {
        <div role="status" class=format!("mt-4 space-y-2 rounded-lg px-3 py-2 text-sm {class}")>
            <p>{text}</p>
            {waits.then(|| view! {
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=look>
                    "Yeniden bak"
                </button>
            })}
            <ErrorAlert message=problem />
        </div>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Kesinleşmiş ve iptal fatura
// ---------------------------------------------------------------------------

/// Kalem tablosunun hücreleri: telefonda dar kenar boşluğu, "Tutar" sütunu ekrana sığsın.
const CELL_TH: &str = "px-2 py-2.5 font-semibold sm:px-4";
const CELL: &str = "px-2 py-2.5 sm:px-4";

#[component]
fn InvoiceView(invoice: SalesInvoice, on_changed: Callback<SalesInvoice>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_cancel = can(Permission::InvoiceCancel);
    let cancelling = RwSignal::new(false);
    let problem = RwSignal::new(None::<String>);
    let id = invoice.id;
    let status = invoice.status;
    let currency = invoice.currency;
    let number = invoice.invoice_no.clone().unwrap_or_default();
    let open_amount = invoice
        .open_amount
        .filter(|_| status == DocumentStatus::Posted);
    // Ödenmemiş kısmı olan kesilmiş fatura: tahsilat bu faturayı seçili açar.
    let collect_href = open_amount
        .filter(|open| *open > Decimal::ZERO)
        .map(|_| format!("/tahsilat/yeni?cari={}&fatura={id}", invoice.customer_id));

    let reissue = Callback::new(move |()| {
        let new_id = Uuid::now_v7();
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::reissue_sales_invoice(id, new_id).await {
                Ok(draft) => {
                    toasts.show("Kopya taslak olarak açıldı; düzeltip yeniden kesin.");
                    navigate(&format!("/satis/{}", draft.id), Default::default());
                }
                Err(error) => problem.set(Some(error.message())),
            }
        });
    });
    // Sağ üstteki işlemler. Kesilen fatura: yazdırma, tahsilat (açık tutar varsa), iptal (izin
    // varsa). İptal edilen fatura: düzelterek yeniden kesme.
    let start_cancel = Callback::new(move |()| cancelling.set(true));
    let e_invoice = invoice.e_invoice.clone();
    let e_status = e_invoice.as_ref().map(|info| info.status);
    let has_ubl = e_invoice.as_ref().is_some_and(|info| info.has_ubl);
    // Maliye'de de iptal edilecek faturanın son iptal günü.
    let cancel_until = e_invoice
        .as_ref()
        .filter(|info| info.status == EInvoiceStatus::Accepted)
        .map(|info| info.cancel_until);
    let actions = {
        let collect_href = collect_href.clone();
        Signal::derive(move || {
            let mut list = Vec::new();
            let accepted = e_status.is_none_or(|status| status == EInvoiceStatus::Accepted);
            if status == DocumentStatus::Posted && accepted {
                list.push(PageAction::external(
                    "Yazdır (PDF)",
                    format!("/api/v1/sales-invoices/{id}/pdf"),
                ));
            }
            if has_ubl {
                list.push(PageAction::external(
                    "Resmî dosya (XML)",
                    format!("/api/v1/sales-invoices/{id}/ubl"),
                ));
            }
            if let Some(href) = collect_href.clone() {
                list.push(PageAction::link("Tahsilat gir", href));
            }
            // Aynı müşteriye aynı kalemlerle yeni fatura: form dolu açılır. İptal edilen faturada
            // çıkmaz: onun yolu "Düzelterek yeniden kes"tir (yeni fatura eskisinin yerine geçer).
            if status == DocumentStatus::Posted {
                list.push(PageAction::link(
                    "Aynısından yeni",
                    format!("/satis/yeni?kopya={id}"),
                ));
            }
            if status == DocumentStatus::Posted && can_cancel.get() {
                list.push(PageAction::run("İptal et", start_cancel).danger());
            }
            if status == DocumentStatus::Cancelled {
                list.push(PageAction::run("Düzelterek yeniden kes", reissue));
            }
            list
        })
    };

    // KDV oranlara göre (kalemlerden).
    let mut vat_by_rate: Vec<(Decimal, Decimal)> = Vec::new();
    for line in &invoice.lines {
        let rate = line.input.vat_percent.normalize();
        match vat_by_rate.iter_mut().find(|(r, _)| *r == rate) {
            Some((_, total)) => *total += line.vat_amount,
            None => vat_by_rate.push((rate, line.vat_amount)),
        }
    }
    vat_by_rate.sort_by_key(|a| a.0);
    let money = move |amount: Decimal| format!("{} {currency}", format::decimal(amount, 2));
    let number_for_cancel = number.clone();

    view! {
        <BackLink href="/satis" label="Satış faturaları" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {if number.is_empty() { "Fatura".to_owned() } else { number.clone() }}
                {status_badge(status)}
                {e_status.and_then(e_invoice_badge)}
                {payment_badge(open_amount, invoice.gross_amount, currency)}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                <PageActions actions />
            </div>
        </div>
        // İptal bölümü sayfanın içinde, başlığın altında açılır.
        <Show when=move || cancelling.get()>
            <CancelPanel
                id
                number=number_for_cancel.clone()
                until=cancel_until
                on_close=Callback::new(move |()| cancelling.set(false))
                on_cancelled=Callback::new(move |invoice: SalesInvoice| {
                    cancelling.set(false);
                    toasts.show("Fatura iptal edildi; stok aynı partilere döndü.");
                    on_changed.run(invoice);
                })
            />
        </Show>
        <ErrorAlert message=problem />
        {e_invoice
            .clone()
            .filter(|_| status == DocumentStatus::Posted)
            .map(|info| view! { <EInvoiceState id info on_changed /> })}
        <InvoiceDelivery invoice=invoice.clone() />

        <section class="mt-4 grid gap-x-6 gap-y-2 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-3">
            <p>
                <span class="text-slate-500">"Müşteri: "</span>
                <A href=format!("/cariler/{}", invoice.customer_id) attr:class="font-medium text-sky-800 hover:underline">
                    {invoice.customer_name.clone()}
                </A>
            </p>
            {match e_invoice {
                Some(info) => view! { <EInvoiceFacts info /> }.into_any(),
                None => view! {
                    <p>
                        <span class="text-slate-500">"Matbu no: "</span>
                        {invoice.form_no.map(|n| n.to_string()).unwrap_or_else(|| "—".to_owned())}
                    </p>
                }.into_any(),
            }}
            <p><span class="text-slate-500">"Fatura tarihi: "</span>{format::date(invoice.invoice_date)}</p>
            <p><span class="text-slate-500">"Vade: "</span>{format::date(invoice.due_date)}</p>
            {invoice.rate_try.filter(|_| currency != Currency::Try).map(|rate| view! {
                <p><span class="text-slate-500">"Kur: "</span>{format!("1 {currency} = {} TL", format::decimal(rate, 4))}</p>
            })}
            {invoice.eur_rate_try.filter(|_| currency != Currency::Eur).map(|rate| view! {
                <p><span class="text-slate-500">"Rapor kuru: "</span>{format!("1 EUR = {} TL", format::decimal(rate, 4))}</p>
            })}
            {invoice.notes.clone().map(|notes| view! {
                <p class="sm:col-span-2 lg:col-span-3"><span class="text-slate-500">"Not: "</span>{notes}</p>
            })}
            {invoice.cancel_reason.clone().map(|reason| view! {
                <p class="text-red-800 sm:col-span-2 lg:col-span-3">
                    <span class="font-medium">"İptal nedeni: "</span>{reason}
                </p>
            })}
            {invoice.replaces_id.map(|old| view! {
                <p class="sm:col-span-2 lg:col-span-3">
                    "Bu fatura, iptal edilen "
                    <A href=format!("/satis/{old}") attr:class="text-sky-800 hover:underline">"faturanın"</A>
                    " yerine kesildi."
                </p>
            })}
            {invoice.quote.clone().map(|quote| view! {
                <p>
                    <span class="text-slate-500">"Tekliften: "</span>
                    <A href=format!("/teklifler/{}", quote.id) attr:class="text-sky-800 hover:underline">{quote.quote_no}</A>
                </p>
            })}
        </section>

        <div class="mt-4 overflow-x-auto rounded-xl bg-white shadow-sm">
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th scope="col" class=CELL_TH>"Kalem"</th>
                        <th scope="col" class=format!("{CELL_TH} text-right")>"Miktar"</th>
                        <th scope="col" class=format!("{CELL_TH} text-right")>"Birim fiyat"</th>
                        <th scope="col" class=format!("{CELL_TH} hidden text-right sm:table-cell")>"İsk."</th>
                        <th scope="col" class=format!("{CELL_TH} hidden text-right sm:table-cell")>"KDV"</th>
                        <th scope="col" class=format!("{CELL_TH} text-right")>"Tutar"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {invoice
                        .lines
                        .iter()
                        .map(|line| {
                            let lots = line
                                .issued
                                .iter()
                                .map(|lot| {
                                    format!(
                                        "{} × {}",
                                        lot.expiry_date.map_or_else(|| "SKT yok".to_owned(), |d| format!("SKT {}", format::date(d))),
                                        lot.quantity
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            view! {
                                <tr class="align-top">
                                    <td class=format!("{CELL} break-words")>
                                        <span class="font-medium">{line.input.description.clone()}</span>
                                        <span class="ml-1 font-mono text-xs text-slate-500">{line.product_code.clone()}</span>
                                        {(!lots.is_empty()).then(|| view! {
                                            <span class="block text-xs text-slate-500">{format!("Parti: {lots}")}</span>
                                        })}
                                        {(line.pending_quantity > 0).then(|| view! {
                                            <Badge text="stoğu bekliyor" tone=Tone::Warning />
                                            <span class="text-xs text-amber-800">{format!(" {} adet", line.pending_quantity)}</span>
                                        })}
                                    </td>
                                    <td class=format!("{CELL} text-right tabular-nums")>{line.input.quantity}</td>
                                    <td class=format!("{CELL} text-right tabular-nums")>{format::unit_price(line.input.unit_price)}</td>
                                    <td class=format!("{CELL} hidden text-right tabular-nums sm:table-cell")>
                                        {if line.input.discount_percent.is_zero() { String::new() } else { format!("%{}", format::percent(line.input.discount_percent)) }}
                                    </td>
                                    <td class=format!("{CELL} hidden text-right tabular-nums sm:table-cell")>
                                        {format!("%{}", format::percent(line.input.vat_percent))}
                                    </td>
                                    <td class=format!("{CELL} text-right tabular-nums")>{format::decimal(line.net_amount, 2)}</td>
                                </tr>
                            }
                        })
                        .collect_view()}
                </tbody>
            </table>
        </div>

        <div class="mt-4 flex justify-end">
            <div class="w-full space-y-1 rounded-xl bg-white p-4 text-sm shadow-sm sm:w-80">
                <div class="flex justify-between"><span class="text-slate-600">"KDV hariç"</span><span class="tabular-nums">{money(invoice.net_amount)}</span></div>
                {vat_by_rate
                    .into_iter()
                    .filter(|(_, amount)| !amount.is_zero())
                    .map(|(rate, amount)| view! {
                        <div class="flex justify-between">
                            <span class="text-slate-600">{format!("KDV %{}", format::percent(rate))}</span>
                            <span class="tabular-nums">{money(amount)}</span>
                        </div>
                    })
                    .collect_view()}
                <div class="flex justify-between border-t border-slate-200 pt-1 font-semibold">
                    <span>"Genel toplam"</span><span class="tabular-nums">{money(invoice.gross_amount)}</span>
                </div>
                {invoice.gross_try.filter(|_| currency != Currency::Try).map(|amount| view! {
                    <div class="flex justify-between text-xs text-slate-600">
                        <span>"TL karşılığı"</span><span class="tabular-nums">{format!("{} TL", format::decimal(amount, 2))}</span>
                    </div>
                })}
                {invoice.gross_eur.filter(|_| currency != Currency::Eur).map(|amount| view! {
                    <div class="flex justify-between text-xs text-slate-600">
                        <span>"EUR karşılığı"</span><span class="tabular-nums">{format!("{} EUR", format::decimal(amount, 2))}</span>
                    </div>
                })}
                // Tahsilatlar faturaya eşlendikçe kalan azalır.
                {open_amount.map(|open| {
                    let collected = invoice.gross_amount - open;
                    view! {
                        <div class="mt-1 space-y-1 border-t border-slate-200 pt-1">
                            {(!collected.is_zero()).then(|| view! {
                                <div class="flex justify-between">
                                    <span class="text-slate-600">"Tahsil edilen"</span>
                                    <span class="tabular-nums">{money(collected)}</span>
                                </div>
                            })}
                            <div class="flex justify-between font-semibold" class=("text-amber-800", open > Decimal::ZERO)>
                                <span>"Kalan"</span><span class="tabular-nums">{money(open)}</span>
                            </div>
                        </div>
                    }
                })}
            </div>
        </div>

        <div class="mt-4">
            <CardHistory entity_type="sales_invoice" entity_id=id />
        </div>

    }
}

/// Kesilmiş e-Fatura'nın numarası, durumu, son iptal günü ve doğrulama bağlantısı.
#[component]
fn EInvoiceFacts(info: EInvoiceInfo) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let accepted = info.status == EInvoiceStatus::Accepted;
    let url = info.verify_url.clone();
    let copy = move |_| {
        toasts.show(if copy_text(&url) {
            "Doğrulama bağlantısı kopyalandı."
        } else {
            "Bağlantı kopyalanamadı. \"Doğrulama sayfası\"nı açıp adresini kopyalayın."
        });
    };
    view! {
        <p class="break-words sm:col-span-2 lg:col-span-2">
            <span class="text-slate-500">"e-Fatura no: "</span>
            {info.number.clone()}
        </p>
        <p><span class="text-slate-500">"Maliye'deki durumu: "</span>{info.status.label()}</p>
        {accepted.then(|| view! {
            <p>
                <span class="text-slate-500">"Son iptal günü: "</span>
                {format::date(info.cancel_until)}
            </p>
            <p class="flex flex-wrap gap-x-4 gap-y-1 sm:col-span-2 lg:col-span-1">
                <a
                    href=info.verify_url.clone()
                    target="_blank"
                    rel="noopener"
                    class="font-medium text-sky-800 hover:underline"
                >
                    "Doğrulama sayfası"
                </a>
                <button type="button" class="font-medium text-sky-800 hover:underline" on:click=copy>
                    "Bağlantıyı kopyala"
                </button>
            </p>
        })}
    }
}

#[component]
fn CancelPanel(
    id: Uuid,
    number: String,
    /// e-Fatura'nın Maliye'de son iptal günü.
    until: Option<Date>,
    on_close: Callback<()>,
    on_cancelled: Callback<SalesInvoice>,
) -> impl IntoView {
    let reason = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        let text = reason.get_untracked().trim().to_owned();
        if text.is_empty() {
            problem.set(Some("İptal nedenini yazın.".to_owned()));
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::cancel_sales_invoice(id, &CancelSalesInvoice { reason: text }).await {
                Ok(invoice) => on_cancelled.run(invoice),
                Err(error) => {
                    problem.set(Some(error.message()));
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <Panel title=format!("{number} iptal edilsin mi?") on_close>
            <div class="space-y-4 px-5 py-4 text-sm">
                <p class="text-slate-700">
                    "İptal geri alınamaz: fatura iptal olarak kalır, mal aynı partilere döner, \
                     kaydı ters kayıtla kapatılır. Gerekirse ardından \"Düzelterek yeniden kes\" \
                     ile kopyasını açabilirsiniz."
                </p>
                {until.map(|until| view! {
                    <p class="text-slate-700">
                        {format!(
                            "Dirhem bu e-Fatura'yı Maliye'de de iptal eder. Son iptal günü {}.",
                            format::date(until)
                        )}
                    </p>
                })}
                <label class="block space-y-1">
                    <span class="font-medium text-slate-700">"İptal nedeni"</span>
                    <textarea rows="2" bind:value=reason class=INPUT></textarea>
                </label>
                <ErrorAlert message=problem />
                <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                    <button type="button" class=SECONDARY_BUTTON on:click=move |_| on_close.run(())>"Vazgeç"</button>
                    <button
                        type="button"
                        disabled=move || busy.get()
                        class=DANGER_BUTTON
                        on:click=submit
                    >
                        "Faturayı iptal et"
                    </button>
                </div>
            </div>
        </Panel>
    }
}
