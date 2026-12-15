//! Alış faturaları (Faz 2 3.5): liste, taslak editörü, kesinleştirme, görünüm ve iptal.
//!
//! Yerel alış kesinleşince her kalem bir parti açar ve stoğa girer. İthalat dosyasına bağlı
//! fatura burada kesinleşmez: dosyanın "Mal geldi" adımı faturayı avansıyla birlikte kesinleştirir.
//!
//! Pencere (modal) yok: kesinleştirme onayı işlem düğmelerinin üstünde, iptal bölümü başlığın
//! altında açılır; taslak silme onay ister. Editör kaydedilmemiş değişikliği korur
//! (`ui::UnsavedGuard`).

use dirhem_api_types::{
    DocumentStatus, FieldError, ImportStatus, LastPurchasePrice, LegacyPurchase, Lookups,
    Permission, Product, ProductInput, ProductKind, PurchaseInvoice, PurchaseInvoiceInput,
    PurchaseInvoiceSummary, PurchaseLineInput,
};
use dirhem_domain::invoice::{self, Line, LineAmounts, Totals};
use dirhem_domain::{Currency, VatRate, format};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::Decimal;
use time::Date;
use uuid::Uuid;

use crate::api::{self, PartyRole};
use crate::api_buying;
use crate::buying_ui::{
    Attachments, PartyChoice, PartyPicker, document_badge, failure_text, fix_summary, iso,
    lot_no_text, parse_iso, query_param, today,
};
use crate::history::CardHistory;
use crate::money_ui::ReasonPanel;
use crate::sales_invoice::ProductPicker;
use crate::sales_list::payment_badge;
use crate::ui::{
    ACTION_BAR, BackLink, Badge, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, DateWarnings,
    EmptyState, ErrorAlert, Field, FilterField, FormErrors, INPUT, LEAD, LIST_CARD, LoadError,
    NOTE_BOX, PRIMARY_BUTTON, PageAction, PageActions, PageHeader, Panel, SECONDARY_BUTTON,
    TABLE_BOX, TD, TH, THEAD, Toasts, Tone, Unsaved, UnsavedGuard, can, sized_input,
};

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// Sunucunun bir seferde verdiği en çok alış.
const LIST_LIMIT: usize = 500;

/// Alışlar kart olarak dizilir (telefonda da bütün bilgiler görünür); kartın tamamı alışı açar.
#[component]
pub fn PurchaseList() -> impl IntoView {
    let search = RwSignal::new(String::new());
    let status = RwSignal::new(String::new());
    let invoices = LocalResource::new(move || {
        let (search, status) = (search.get(), status.get());
        async move { api_buying::purchase_invoices(search, status, None).await }
    });
    // Geçiş öncesi alışlar aynı aramayla; hepsi kesinleşmiş sayılır (taslağı ve iptali yok).
    let legacy = LocalResource::new(move || {
        let (search, status) = (search.get(), status.get());
        async move {
            if !(status.is_empty() || status == "posted") {
                return Ok(Vec::new());
            }
            api_buying::legacy_purchases(search).await
        }
    });
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/alis/yeni", Default::default()));
    // Arama ya da süzgeç listeyi daraltıyor mu (boş listenin metni buna göre değişir).
    let filtered = move || !search.with(|s| s.trim().is_empty()) || !status.with(String::is_empty);
    let clear = move |_| {
        search.set(String::new());
        status.set(String::new());
    };
    view! {
        <PageHeader
            title="Alış faturaları"
            lead="Tedarikçi faturaları. Alış kesinleşince her kalem bir parti olarak stoğa girer ve tedarikçiye borç yazılır."
            action="Yeni alış"
            show_action=true
            on_action=open_new
        />
        <IncomingLink />
        <div class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2">
            <input
                type="search"
                placeholder="Tedarikçi ya da fatura no"
                aria-label="Alışlarda ara"
                autocomplete="off"
                spellcheck="false"
                bind:value=search
                class=format!("{INPUT} max-w-xs")
            />
            <FilterField label="Durum">
                <select
                    class=sized_input("w-44")
                    prop:value=move || status.get()
                    on:change=move |event| status.set(event_target_value(&event))
                >
                    <option value="">"Tümü"</option>
                    <option value="draft">"Taslaklar"</option>
                    <option value="posted">"Kesinleşenler"</option>
                    <option value="cancelled">"İptaller"</option>
                </select>
            </FilterField>
        </div>
        {move || {
            let (list, old) = match (invoices.get(), legacy.get()) {
                (None, _) | (_, None) => {
                    return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any();
                }
                (Some(Err(error)), _) | (_, Some(Err(error))) => {
                    return view! { <LoadError message=error.message() /> }.into_any();
                }
                (Some(Ok(list)), Some(Ok(old))) => (list, old),
            };
            if list.is_empty() && old.is_empty() {
                return if filtered() {
                    view! {
                        <EmptyState text="Bu aramaya ve süzgece uyan alış yok.">
                            <button type="button" class=SECONDARY_BUTTON on:click=clear>
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState
                            text="Henüz alış faturası yok."
                            hint="\"Yeni alış\" ile tedarikçinin faturasını girin."
                        />
                    }
                        .into_any()
                };
            }
            let mut count = if list.len() >= LIST_LIMIT {
                format!("İlk {LIST_LIMIT} alış gösteriliyor; aramayı daraltın.")
            } else if list.is_empty() {
                String::new()
            } else {
                format!("{} alış", list.len())
            };
            if !old.is_empty() {
                if !count.is_empty() {
                    count.push_str(" · ");
                }
                count.push_str(&format!("eski programdan {} alış", old.len()));
            }
            view! {
                <ul class=CARD_LIST aria-label="Alış faturaları">
                    {list.into_iter().map(|invoice| view! { <InvoiceCard invoice /> }).collect_view()}
                    {old
                        .into_iter()
                        .map(|purchase| view! { <LegacyPurchaseCard purchase /> })
                        .collect_view()}
                </ul>
                <p class="mt-2 text-xs text-slate-500">{count}</p>
            }
                .into_any()
        }}
    }
}

/// Listedeki alış: solda tedarikçi, durum, fatura no ve tarihler; sağda tutar.
/// Gelen e-Faturalar sayfasının bağlantısı; Maliye hesabı yoksa çıkmaz.
#[component]
fn IncomingLink() -> impl IntoView {
    let alerts = LocalResource::new(api::e_invoice_alerts);
    move || {
        let found = alerts
            .get()
            .and_then(Result::ok)
            .filter(|found| found.incoming)?;
        let text = match found.incoming_waiting {
            0 => "Gelen e-Faturalar".to_owned(),
            count => format!("Gelen e-Faturalar ({count} kayıt bekliyor)"),
        };
        Some(view! {
            <p class="mt-3 text-sm">
                <A href="/gelen-faturalar" attr:class="font-medium text-sky-800 hover:underline">
                    {text}
                </A>
            </p>
        })
    }
}

#[component]
fn InvoiceCard(invoice: PurchaseInvoiceSummary) -> impl IntoView {
    let href = format!("/alis/{}", invoice.id);
    let cancelled = invoice.status == DocumentStatus::Cancelled;
    let number = if invoice.supplier_invoice_no.trim().is_empty() {
        "Fatura no girilmedi".to_owned()
    } else {
        format!("Fatura no {}", invoice.supplier_invoice_no)
    };
    let dates = format!(
        "{} · vade {}",
        format::date(invoice.invoice_date),
        format::date(invoice.due_date)
    );
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=href attr:class=CARD_LINK>{invoice.supplier_name}</A>
                {document_badge(invoice.status)}
                {payment_badge(invoice.open_amount, invoice.gross_amount, invoice.currency)}
                {invoice.import_file_id.map(|file| view! {
                    // Kartın bağlantısının üstünde kalır: dosyayı açar.
                    <A
                        href=format!("/ithalat/{file}")
                        attr:class="relative z-10 ml-2 text-xs font-medium text-sky-800 hover:underline"
                    >
                        "ithalat"
                    </A>
                })}
                <p class="mt-0.5 text-sm text-slate-700">{number}</p>
                <p class="mt-0.5 text-xs text-slate-500">{dates}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {format!("{} {}", format::decimal(invoice.gross_amount, 2), invoice.currency)}
                </p>
            </div>
        </li>
    }
}

/// Geçiş öncesi alış: salt okunur, kendi sayfası yok. Tedarikçi kartı eşlendiyse adı karta
/// gider.
#[component]
fn LegacyPurchaseCard(purchase: LegacyPurchase) -> impl IntoView {
    let number = match purchase.doc_no.as_deref().map(str::trim) {
        Some(no) if !no.is_empty() => format!("Fatura no {no}"),
        _ => "Fatura no yok".to_owned(),
    };
    let details = [
        Some(format::date(purchase.purchase_date)),
        (!purchase.vat_amount.is_zero()).then(|| {
            format!(
                "KDV hariç {} · KDV {}",
                format::decimal(purchase.net_amount, 2),
                format::decimal(purchase.vat_amount, 2)
            )
        }),
        purchase.description.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let name = purchase.supplier_name.clone();
    view! {
        <li class=LIST_CARD>
            <div class="min-w-0 flex-1 basis-64 break-words">
                {match purchase.supplier_id {
                    Some(id) => view! {
                        <A href=format!("/cariler/{id}") attr:class=CARD_LINK>{name}</A>
                    }
                        .into_any(),
                    None => view! { <span class="font-medium">{name}</span> }.into_any(),
                }}
                <Badge text="eski program" tone=Tone::Neutral />
                <p class="mt-0.5 text-sm text-slate-700">{number}</p>
                <p class="mt-0.5 text-xs text-slate-500">{details}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {format!("{} {}", format::decimal(purchase.gross_amount, 2), purchase.currency)}
                </p>
            </div>
        </li>
    }
}

// ---------------------------------------------------------------------------
// Sayfa
// ---------------------------------------------------------------------------

/// `/alis/yeni` ya da `/alis/{id}`. Adres yalnızca `/alis/` ile başlıyorsa okunur: sayfa
/// değişirken başka bir sayfanın kimliğini alış sanmamak için.
#[component]
pub fn PurchaseInvoicePage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/alis/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => match crate::sales_invoice::copy_source() {
            Some(id) => view! { <CopyLoader id /> }.into_any(),
            None => view! { <Editor initial=None /> }.into_any(),
        },
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <Loader id /> }.into_any(),
            Err(_) => view! { <p class="text-slate-600">"Alış bulunamadı."</p> }.into_any(),
        },
    }
}

/// "Aynısından yeni": kaynak alışı okur ve yeni alış formunu onunla doldurur.
#[component]
fn CopyLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<PurchaseInvoice, String>>);
    spawn_local(async move {
        state.set(Some(
            api_buying::purchase_invoice(id)
                .await
                .map_err(|e| e.message()),
        ));
    });
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href="/alis" label="Alışlar" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(invoice)) => view! { <Editor initial=None copy_of=invoice /> }.into_any(),
    }
}

#[component]
fn Loader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<PurchaseInvoice, String>>);
    spawn_local(async move {
        state.set(Some(
            api_buying::purchase_invoice(id)
                .await
                .map_err(|e| e.message()),
        ));
    });
    let replace = Callback::new(move |invoice: PurchaseInvoice| state.set(Some(Ok(invoice))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <BackLink href="/alis" label="Alışlar" />
            <LoadError message />
        }
        .into_any(),
        Some(Ok(invoice)) if invoice.status == DocumentStatus::Draft => {
            view! { <Editor initial=Some(invoice) on_posted=replace /> }.into_any()
        }
        Some(Ok(invoice)) => view! { <InvoiceView invoice on_changed=replace /> }.into_any(),
    }
}

// ---------------------------------------------------------------------------
// Satır
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct LineState {
    id: Uuid,
    product_id: Uuid,
    label: String,
    /// Ürün kartı (kutu içi adet, SKT takibi, KDV oranı); kayıtlı taslakta sonradan gelir.
    card: RwSignal<Option<Product>>,
    quantity: RwSignal<String>,
    unit_price: RwSignal<String>,
    vat: RwSignal<Decimal>,
    expiry: RwSignal<String>,
    lot_no: RwSignal<String>,
    /// Kalemin alan hataları ("quantity", "unit_price", "vat_percent", "expiry_date") ve
    /// sunucunun kalemin bütünü için verdiği hata ("line").
    errors: FormErrors,
    /// Ürünün son alış fiyatı (birim fiyatın altında öneri).
    last_price: RwSignal<Option<LastPurchasePrice>>,
    /// Programın son alıştan birim fiyat kutusuna yazdığı metin. Kutu hâlâ bunu taşıyorsa
    /// kullanıcı fiyata dokunmamıştır.
    suggested: RwSignal<Option<String>>,
}

fn label_of(product: &Product) -> String {
    let fields = &product.fields;
    match &fields.brand {
        Some(brand) => format!("{} · {} · {}", fields.name, brand, fields.code),
        None => format!("{} · {}", fields.name, fields.code),
    }
}

/// Ürünün karttaki KDV yüzdesi.
fn card_vat(product: &Product, lookups: Option<&Lookups>) -> Option<Decimal> {
    lookups?
        .tax_rates
        .iter()
        .find(|r| r.id == product.fields.tax_rate_id)
        .map(|r| r.percent.normalize())
}

/// Miktar: düz adet ("500"), çarpım ("5 × 100", "5x100") ya da kutu ("5 kutu" → kutu içi adetle).
fn parse_quantity(text: &str, per_box: Option<u32>) -> Option<u32> {
    let text = text.trim().to_lowercase();
    let number = |part: &str| -> Option<u32> {
        let cleaned = part
            .replace("kutu", "")
            .replace("adet", "")
            .trim()
            .to_owned();
        let value = format::parse_decimal(&cleaned).ok()?;
        value
            .fract()
            .is_zero()
            .then(|| u32::try_from(value).ok())
            .flatten()
    };
    for separator in ['×', 'x', '*'] {
        if let Some((boxes, each)) = text.split_once(separator) {
            return number(boxes)?.checked_mul(number(each)?);
        }
    }
    if text.contains("kutu") {
        return number(&text)?.checked_mul(per_box?);
    }
    number(&text)
}

impl LineState {
    fn new(product: &Product, vat: Decimal) -> Self {
        Self {
            id: Uuid::now_v7(),
            product_id: product.id,
            label: label_of(product),
            card: RwSignal::new(Some(product.clone())),
            quantity: RwSignal::new(String::new()),
            unit_price: RwSignal::new(String::new()),
            vat: RwSignal::new(vat),
            expiry: RwSignal::new(String::new()),
            lot_no: RwSignal::new(String::new()),
            errors: FormErrors::new(),
            last_price: RwSignal::new(None),
            suggested: RwSignal::new(None),
        }
    }

    fn from_saved(line: &dirhem_api_types::PurchaseLine) -> Self {
        let input = &line.input;
        let card = RwSignal::new(None);
        let product_id = input.product_id;
        spawn_local(async move {
            if let Ok(product) = api::product(product_id).await {
                card.set(Some(product));
            }
        });
        Self {
            id: input.id,
            product_id,
            label: format!("{} · {}", line.product_name, line.product_code),
            card,
            quantity: RwSignal::new(input.quantity.to_string()),
            unit_price: RwSignal::new(format::unit_price(input.unit_price)),
            vat: RwSignal::new(input.vat_percent.normalize()),
            expiry: RwSignal::new(input.expiry_date.map(iso).unwrap_or_default()),
            lot_no: RwSignal::new(input.lot_no.clone().unwrap_or_default()),
            errors: FormErrors::new(),
            last_price: RwSignal::new(None),
            suggested: RwSignal::new(None),
        }
    }

    fn per_box(&self) -> Option<u32> {
        self.card
            .with(|card| card.as_ref().and_then(|p| p.fields.units_per_box))
    }

    fn quantity_value(&self) -> Option<u32> {
        parse_quantity(&self.quantity.get(), self.per_box()).filter(|q| *q > 0)
    }

    /// Kalemin tutarları; sunucunun hesabıyla aynıdır. `include_vat`: birim fiyat KDV dahil.
    fn amounts(&self, currency: Currency, include_vat: bool) -> Option<LineAmounts> {
        let line = Line {
            quantity: self.quantity_value()?,
            unit_price: format::parse_decimal(&self.unit_price.get()).ok()?,
            discount_percent: Decimal::ZERO,
            vat_rate: VatRate::from_percent(self.vat.get()).ok()?,
        };
        if include_vat {
            line.amounts_vat_included(currency)
        } else {
            line.amounts(currency)
        }
        .ok()
    }

    /// Kalemi okur. Okunamayan her alanın hatası kendi kutusunun altına yazılır (ilk hatada
    /// durmaz); hata varsa kalemdeki hata sayısı döner. `invoice_date`: SKT bununla karşılaştırılır.
    fn read(&self, invoice_date: Option<Date>) -> Result<PurchaseLineInput, usize> {
        let mut client = ClientErrors::default();
        let quantity_text = self.quantity.get_untracked();
        let quantity = parse_quantity(&quantity_text, self.per_box()).filter(|q| *q > 0);
        if quantity_text.trim().is_empty() {
            client.add(
                "quantity",
                "Miktarı yazın. Örnek: 500, 5 × 100 ya da 5 kutu",
            );
        } else if quantity.is_none() {
            client.add(
                "quantity",
                "Miktar artı bir tam sayı olmalı. Örnek: 500, 5 × 100 ya da 5 kutu",
            );
        }
        let price_text = self.unit_price.get_untracked();
        if price_text.trim().is_empty() {
            client.add("unit_price", "Birim fiyatı yazın. Örnek: 3,10");
        }
        let unit_price = client.decimal("unit_price", &price_text);
        if unit_price.is_some_and(|price| price < Decimal::ZERO) {
            client.add("unit_price", "Birim fiyat eksi olamaz.");
        }
        if VatRate::from_percent(self.vat.get_untracked()).is_err() {
            client.add("vat_percent", "KDV oranını seçin.");
        }
        let expiry_text = self.expiry.get_untracked();
        let expiry_date = parse_iso(&expiry_text);
        let tracked = self
            .card
            .with_untracked(|c| c.as_ref().is_some_and(|p| p.fields.expiry_tracked));
        if !expiry_text.trim().is_empty() && expiry_date.is_none() {
            client.add("expiry_date", "SKT okunamadı.");
        } else if tracked && expiry_date.is_none() {
            client.add("expiry_date", "Bu üründe SKT takip ediliyor; SKT'yi yazın.");
        } else if let (Some(expiry), Some(date)) = (expiry_date, invoice_date)
            && expiry < date
        {
            client.add("expiry_date", "SKT fatura tarihinden önce olamaz.");
        }
        let count = client.0.len();
        self.errors.set(client.0);
        let (Some(quantity), Some(unit_price), 0) = (quantity, unit_price, count) else {
            return Err(count.max(1));
        };
        let lot_no = self.lot_no.get_untracked();
        Ok(PurchaseLineInput {
            id: self.id,
            product_id: self.product_id,
            quantity,
            unit_price,
            vat_percent: self.vat.get_untracked(),
            expiry_date,
            lot_no: (!lot_no.trim().is_empty()).then(|| lot_no.trim().to_owned()),
        })
    }

    /// Son alış fiyatını getirir (önce bu tedarikçiden). Birim fiyat boşsa ve para birimi
    /// faturanınkiyle aynıysa kutuya yazılır: faturanın biçiminde (`include_vat`: KDV dahil).
    fn load_last_price(
        &self,
        supplier_id: Option<Uuid>,
        currency: Currency,
        include_vat: Signal<bool>,
    ) {
        let (product_id, last_price, unit_price, suggested) = (
            self.product_id,
            self.last_price,
            self.unit_price,
            self.suggested,
        );
        spawn_local(async move {
            let Ok(found) = api_buying::last_purchase_price(product_id, supplier_id).await else {
                return;
            };
            // Kalem bu arada silinmiş olabilir: sinyalleri yoksa bir şey yapılmaz.
            if let Some(price) = &found
                && price.currency == currency
                && unit_price
                    .try_get_untracked()
                    .is_some_and(|text| text.trim().is_empty())
                && let Some(include_vat) = include_vat.try_get_untracked()
            {
                let text = format::unit_price(price.unit_price_as(include_vat));
                unit_price.try_set(text.clone());
                suggested.try_set(Some(text));
            }
            last_price.try_set(found);
        });
    }

    /// Birim fiyatların biçimi (KDV dahil ↔ hariç) değişince: programın son alıştan yazdığı,
    /// kullanıcının dokunmadığı fiyat yeni biçime çevrilir. Elle yazılan fiyat olduğu gibi kalır.
    fn follow_price_mode(&self, include_vat: bool) {
        let Some(price) = self.last_price.get_untracked() else {
            return;
        };
        let current = self.unit_price.get_untracked();
        if self.suggested.get_untracked().as_deref() == Some(current.as_str()) {
            let text = format::unit_price(price.unit_price_as(include_vat));
            self.unit_price.set(text.clone());
            self.suggested.set(Some(text));
        }
    }
}

// ---------------------------------------------------------------------------
// Editör
// ---------------------------------------------------------------------------

#[component]
fn Editor(
    initial: Option<PurchaseInvoice>,
    /// "Aynısından yeni": yeni alış bu alışın tedarikçisi, para birimi, notu ve kalemleriyle dolu
    /// açılır. Kimlik yenidir, tarih bugündür; tedarikçinin fatura numarası, son kullanma
    /// tarihleri ve parti numaraları boştur (yeni malın bilgileri başkadır).
    #[prop(optional)]
    copy_of: Option<PurchaseInvoice>,
    #[prop(optional)] on_posted: Option<Callback<PurchaseInvoice>>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_cards = can(Permission::CardWrite);
    let id = initial.as_ref().map_or_else(Uuid::now_v7, |i| i.id);
    let saved_once = RwSignal::new(initial.is_some());
    let is_copy = initial.is_none() && copy_of.is_some();
    // Alanların başlangıcı: kayıtlı taslak ya da kopyalanan alış.
    let source = initial.as_ref().or(copy_of.as_ref());
    let copied_from = copy_of.as_ref().filter(|_| is_copy).map(|i| {
        (
            i.id,
            format!("{} · {}", i.supplier_name, i.supplier_invoice_no),
        )
    });
    let supplier = RwSignal::new(source.map(|i| PartyChoice {
        id: i.supplier_id,
        name: i.supplier_name.clone(),
        term_days: None,
        currency: None,
    }));
    let supplier_no = RwSignal::new(
        initial
            .as_ref()
            .map(|i| i.supplier_invoice_no.clone())
            .unwrap_or_default(),
    );
    let invoice_date = RwSignal::new(iso(initial.as_ref().map_or_else(today, |i| i.invoice_date)));
    let due_date = RwSignal::new(
        initial
            .as_ref()
            .map(|i| iso(i.due_date))
            .unwrap_or_default(),
    );
    let received_on = RwSignal::new(
        initial
            .as_ref()
            .and_then(|i| i.received_on)
            .map(iso)
            .unwrap_or_default(),
    );
    let currency = RwSignal::new(source.map_or(Currency::Eur, |i| i.currency));
    let notes = RwSignal::new(source.and_then(|i| i.notes.clone()).unwrap_or_default());
    // İthalat dosyası: kayıtlı taslaktan ya da `?dosya=` adresinden.
    let import_file = RwSignal::new(
        initial
            .as_ref()
            .and_then(|i| i.import_file_id)
            .or_else(|| query_param("dosya").and_then(|v| v.parse().ok())),
    );
    let lines = RwSignal::new(
        source
            .map(|i| {
                i.lines
                    .iter()
                    .map(|line| {
                        let mut state = LineState::from_saved(line);
                        if is_copy {
                            // Kopyanın kalemi yeni kalemdir; yeni malın SKT'si ve partisi başkadır.
                            state.id = Uuid::now_v7();
                            state.expiry = RwSignal::new(String::new());
                            state.lot_no = RwSignal::new(String::new());
                        }
                        state
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    // Birim fiyatlar KDV dahil yazılıyor (tedarikçinin faturası öyle gösteriyorsa). İthalat
    // faturasında KDV yoktur: seçim görünmez ve sayılmaz.
    let prices_include_vat = RwSignal::new(source.is_some_and(|i| i.prices_include_vat));
    let include_vat =
        Signal::derive(move || prices_include_vat.get() && import_file.with(Option::is_none));
    Effect::new(move |previous: Option<bool>| {
        let include = include_vat.get();
        if previous.is_some_and(|before| before != include) {
            lines.with_untracked(|list| {
                for line in list {
                    line.follow_price_mode(include);
                }
            });
        }
        include
    });
    let general = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    let busy = RwSignal::new(false);
    let confirm_post = RwSignal::new(false);
    let post_error = RwSignal::new(None::<String>);
    let search_ref = NodeRef::<html::Input>::new();
    // Kaydedilmemiş değişiklik: alanlara yazılınca `UnsavedGuard`, kalem eklenip silinince ya da
    // tedarikçi seçilince burası işaretler; kaydedince temizlenir.
    let unsaved = expect_context::<Unsaved>();
    // Kopya henüz kaydedilmedi: sayfadan çıkılırsa kullanıcıya sorulur.
    if is_copy {
        unsaved.dirty.set(true);
    }
    // Kesinleştirme onayı kaydedilmiş taslağa göredir: taslak değişirse kapanır, yeniden istenir.
    Effect::new(move |_| {
        if unsaved.dirty.get() {
            confirm_post.set(false);
        }
    });
    let lookups = LocalResource::new(api::lookups);
    let files = LocalResource::new(|| async {
        api_buying::import_files(String::new(), String::new())
            .await
            .map(|list| {
                list.into_iter()
                    .filter(|f| matches!(f.status, ImportStatus::Open | ImportStatus::Paid))
                    .collect::<Vec<_>>()
            })
            .map_err(|e| e.message())
    });

    // Adresten gelen dosyanın tedarikçisi seçili gelir.
    if initial.is_none()
        && let Some(file) = import_file.get_untracked()
    {
        spawn_local(async move {
            if let Ok(found) = api_buying::import_file(file).await
                && supplier.get_untracked().is_none()
            {
                supplier.set(Some(PartyChoice {
                    id: found.supplier_id,
                    name: found.supplier_name,
                    term_days: None,
                    currency: None,
                }));
            }
        });
    }

    let field_error = move |name: &'static str| errors.get(name);
    // Dosya listesi yüklenemezse alan bunu söyler: "yalnızca yerel alış var" gibi görünmesin.
    let file_error = Signal::derive(move || {
        field_error("import_file_id").get().or_else(|| {
            files
                .get()
                .and_then(Result::err)
                .map(|message| format!("İthalat dosyaları yüklenemedi: {message}"))
        })
    });
    let totals = Memo::new(move |_| -> Option<Totals> {
        let (currency, include_vat) = (currency.get(), include_vat.get());
        let amounts: Vec<LineAmounts> = lines.with(|list| {
            list.iter()
                .filter_map(|l| l.amounts(currency, include_vat))
                .collect()
        });
        invoice::totals(currency, &amounts).ok()
    });

    let owner = Owner::current();
    // Ürünün sayfasından gelince (`?urun=`) ürün ilk kalem olarak hazır gelir. Kullanıcı henüz
    // bir şey yazmadığı için taslak kaydedilmemiş sayılmaz.
    if initial.is_none()
        && let Some(product_id) = query_param("urun").and_then(|v| v.parse::<Uuid>().ok())
    {
        let owner = owner.clone();
        spawn_local(async move {
            let (Ok(product), Ok(found)) = (api::product(product_id).await, api::lookups().await)
            else {
                return;
            };
            if product.fields.kind != ProductKind::Goods || !product.fields.is_active {
                return;
            }
            let vat = if import_file.get_untracked().is_some() {
                Decimal::ZERO
            } else {
                card_vat(&product, Some(&found)).unwrap_or_default()
            };
            let build = || LineState::new(&product, vat);
            let line = match &owner {
                Some(owner) => owner.with(build),
                None => build(),
            };
            if lines.with_untracked(Vec::is_empty) {
                line.load_last_price(
                    supplier.get_untracked().map(|s| s.id),
                    currency.get_untracked(),
                    include_vat,
                );
                lines.update(|list| list.push(line));
            }
        });
    }
    // Kalemin KDV'si ürün kartından gelir. İthalat dosyasına bağlı faturada %0 gelir: ithalatın
    // KDV'si gümrükte ödenir, tedarikçinin faturasında yoktur.
    let add_products = Callback::new(move |products: Vec<Product>| {
        let lookups = lookups.get_untracked().and_then(Result::ok);
        let imported = import_file.get_untracked().is_some();
        let build = || -> Vec<LineState> {
            products
                .iter()
                .map(|product| {
                    let vat = if imported {
                        Decimal::ZERO
                    } else {
                        card_vat(product, lookups.as_ref()).unwrap_or_default()
                    };
                    LineState::new(product, vat)
                })
                .collect()
        };
        let added = match &owner {
            Some(owner) => owner.with(build),
            None => build(),
        };
        let (supplier_id, invoice_currency) = (
            supplier.get_untracked().map(|s| s.id),
            currency.get_untracked(),
        );
        for line in &added {
            line.load_last_price(supplier_id, invoice_currency, include_vat);
        }
        lines.update(|list| list.extend(added));
        unsaved.dirty.set(true);
    });
    // Kayıtlı taslağın kalemlerinde de son alış fiyatı görünür (fiyat yazılı olduğu için
    // değişmez).
    lines.with_untracked(|list| {
        let supplier_id = supplier.get_untracked().map(|s| s.id);
        for line in list {
            line.load_last_price(supplier_id, currency.get_untracked(), include_vat);
        }
    });
    // İthalat dosyası seçilince kartın oranıyla duran kalemler %0'a iner; dosya kaldırılınca
    // %0'daki kalemler kartın oranına döner. Elle değiştirilen oran korunur.
    let import_changed = move |chosen: Option<Uuid>| {
        let before = import_file.get_untracked().is_some();
        import_file.set(chosen);
        if before == chosen.is_some() {
            return;
        }
        let rates = lookups.get_untracked().and_then(Result::ok);
        lines.with_untracked(|list| {
            for line in list {
                let card = line
                    .card
                    .with_untracked(|c| c.as_ref().and_then(|p| card_vat(p, rates.as_ref())));
                let current = line.vat.get_untracked();
                if chosen.is_some() && card == Some(current) {
                    line.vat.set(Decimal::ZERO);
                } else if chosen.is_none()
                    && current.is_zero()
                    && let Some(card) = card
                {
                    line.vat.set(card);
                }
            }
        });
    };
    let remove_line = Callback::new(move |line_id: Uuid| {
        lines.update(|list| list.retain(|l| l.id != line_id));
        unsaved.dirty.set(true);
    });

    // Formu okur. Okunamayan her alanın hatası kendi kutusunun altına yazılır; alttaki kutu kaç
    // yerde düzeltme gerektiğini söyler.
    let read_form = move || -> Option<PurchaseInvoiceInput> {
        general.set(None);
        let mut client = ClientErrors::default();
        let choice = supplier.get_untracked();
        if choice.is_none() {
            client.add("supplier_id", "Tedarikçi seçin.");
        }
        let number = supplier_no.get_untracked().trim().to_owned();
        if number.is_empty() {
            client.add(
                "supplier_invoice_no",
                "Tedarikçinin fatura numarasını yazın.",
            );
        }
        let date = parse_iso(&invoice_date.get_untracked());
        if date.is_none() {
            client.add("invoice_date", "Fatura tarihini yazın.");
        }
        let due = parse_iso(&due_date.get_untracked());
        if let (Some(due), Some(date)) = (due, date)
            && due < date
        {
            client.add("due_date", "Vade fatura tarihinden önce olamaz.");
        }
        let read: Vec<Result<PurchaseLineInput, usize>> =
            lines.with_untracked(|list| list.iter().map(|line| line.read(date)).collect());
        let line_problems: usize = read.iter().filter_map(|r| r.as_ref().err()).sum();
        let problems = client.0.len() + line_problems;
        errors.set(client.0);
        let (Some(choice), Some(date), 0) = (choice, date, problems) else {
            general.set(Some(fix_summary(problems.max(1))));
            return None;
        };
        let notes_text = notes.get_untracked();
        Some(PurchaseInvoiceInput {
            supplier_id: choice.id,
            supplier_invoice_no: number,
            invoice_date: date,
            due_date: due,
            received_on: parse_iso(&received_on.get_untracked()),
            currency: currency.get_untracked(),
            import_file_id: import_file.get_untracked(),
            notes: (!notes_text.trim().is_empty()).then(|| notes_text.trim().to_owned()),
            prices_include_vat: include_vat.get_untracked(),
            lines: read.into_iter().flatten().collect(),
        })
    };
    // Sunucunun bütün alan hataları: kalemlerinki kalemin altına, başlığınki alanının altına;
    // alanı ekranda olmayan hata ("lines") kutuda yazar.
    let show_error = move |error: api::ApiError| {
        const HEADER: [&str; 8] = [
            "supplier_id",
            "supplier_invoice_no",
            "currency",
            "invoice_date",
            "due_date",
            "received_on",
            "import_file_id",
            "notes",
        ];
        let mut header = Vec::new();
        let mut placed = 0;
        let mut other = Vec::new();
        for item in error.field_errors() {
            let index = item
                .field
                .strip_prefix("lines[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|n| n.parse::<usize>().ok());
            let line = index.and_then(|i| lines.with_untracked(|all| all.get(i).cloned()));
            if let Some(line) = line {
                line.errors.set(vec![FieldError {
                    field: "line".to_owned(),
                    message: item.message.clone(),
                }]);
                placed += 1;
            } else if HEADER.contains(&item.field.as_str()) {
                header.push(item.clone());
                placed += 1;
            } else {
                other.push(item.message.clone());
            }
        }
        errors.set(header);
        let mut text = if placed > 0 {
            fix_summary(placed)
        } else if other.is_empty() {
            error.message()
        } else {
            String::new()
        };
        for message in other {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&message);
        }
        general.set(Some(text));
    };
    // Taslağı kaydeder; başarıda kaydedilen faturayı döndürür.
    let save = move || async move {
        let input = read_form()?;
        busy.set(true);
        let result = api_buying::save_purchase_invoice(id, &input).await;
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
                            Some(&format!("/alis/{id}")),
                        );
                    }
                }
                due_date.set(iso(saved.due_date));
                unsaved.dirty.set(false);
                Some(saved)
            }
            Err(error) => {
                show_error(error);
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
    // "Kesinleştir…": önce taslak kaydedilir (hatalar burada çıkar), sonra onay bölümü açılır.
    let on_post = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            if save().await.is_some() {
                post_error.set(None);
                confirm_post.set(true);
            }
        });
    };
    let posted = {
        let navigate = navigate.clone();
        Callback::new(move |invoice: PurchaseInvoice| {
            confirm_post.set(false);
            toasts.show("Alış kesinleşti; partiler stoğa girdi.");
            match on_posted {
                Some(callback) => callback.run(invoice),
                // Yeni açılan taslakta adres elle değiştirildi; alışın sayfası yeniden yüklenir.
                None => navigate(
                    &format!("/alis/{}", invoice.id),
                    NavigateOptions {
                        replace: true,
                        ..Default::default()
                    },
                ),
            }
        })
    };
    let do_post = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        post_error.set(None);
        spawn_local(async move {
            match api_buying::post_purchase_invoice(id).await {
                Ok(invoice) => posted.run(invoice),
                Err(error) => post_error.set(Some(failure_text(&error))),
            }
            busy.set(false);
        });
    };
    let go_list = {
        let navigate = navigate.clone();
        Callback::new(move |()| navigate("/alis", Default::default()))
    };
    let delete = Callback::new(move |()| {
        unsaved.dirty.set(false);
        if !saved_once.get_untracked() {
            go_list.run(());
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api_buying::delete_purchase_invoice(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    go_list.run(());
                }
                Err(error) => general.set(Some(error.message())),
            }
            busy.set(false);
        });
    });
    // Onay bölümünde okunacak özet: tedarikçi, fatura no, kalem sayısı ve toplam.
    let post_summary = move || {
        let name = supplier.get().map(|s| s.name).unwrap_or_default();
        let number = supplier_no.get();
        let count = lines.with(Vec::len);
        let total = totals
            .get()
            .map(|t| {
                format!(
                    " · genel toplam {} {}",
                    format::decimal(t.gross.amount(), 2),
                    currency.get()
                )
            })
            .unwrap_or_default();
        format!(
            "{name} · fatura no {} · {count} kalem{total}",
            number.trim()
        )
    };

    view! {
        <UnsavedGuard>
        <BackLink href="/alis" label="Alışlar" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">
                {if initial.is_some() { "Alış faturası" } else { "Yeni alış" }}
                {document_badge(DocumentStatus::Draft)}
            </h1>
        </div>
        {copied_from.map(|(source_id, title)| view! {
            <p class=crate::sales_invoice::COPY_NOTE data-kopya="">
                <A href=format!("/alis/{source_id}") attr:class="font-medium text-sky-800 hover:underline">{title}</A>
                " alışının kopyası. Tedarikçi, kalemler ve fiyatlar aynıdır; tarih bugündür. Tedarikçinin fatura numarasını, son kullanma tarihlerini ve parti numaralarını yazın."
            </p>
        })}
        <p class=LEAD>
            "Tedarikçinin faturasını kalem kalem girin. Taslak stoğu ve hesapları etkilemez; kesinleşince her kalem bir parti olarak stoğa girer."
        </p>

        <section class="mt-4 grid gap-4 rounded-xl bg-white p-4 shadow-sm sm:grid-cols-2 lg:grid-cols-3">
            <PartyPicker
                label="Tedarikçi"
                role=PartyRole::Supplier
                selected=supplier
                error=field_error("supplier_id")
                on_pick=Callback::new(move |party: dirhem_api_types::Party| {
                    if let Some(c) = party.fields.default_currency {
                        currency.set(c);
                    }
                    due_date.set(String::new());
                    unsaved.dirty.set(true);
                    // Son alış fiyatı önce bu tedarikçiden gösterilir.
                    lines.with_untracked(|list| {
                        for line in list {
                            line.load_last_price(
                                Some(party.id),
                                currency.get_untracked(),
                                include_vat,
                            );
                        }
                    });
                })
            />
            <Field label="Tedarikçinin fatura no" error=field_error("supplier_invoice_no")>
                <input
                    type="text"
                    autocomplete="off"
                    bind:value=supplier_no
                    aria-invalid=errors.invalid("supplier_invoice_no")
                    class=INPUT
                />
            </Field>
            <Field label="Para birimi" error=field_error("currency")>
                <select
                    class=INPUT
                    on:change=move |event| {
                        if let Ok(c) = event_target_value(&event).parse() {
                            currency.set(c);
                        }
                    }
                >
                    {Currency::ALL
                        .into_iter()
                        .map(|c| view! { <option value=c.code() selected=move || currency.get() == c>{c.code()}</option> })
                        .collect_view()}
                </select>
            </Field>
            <Field label="Fatura tarihi" error=field_error("invoice_date")>
                <input
                    type="date"
                    bind:value=invoice_date
                    aria-invalid=errors.invalid("invoice_date")
                    class=INPUT
                />
            </Field>
            <DateWarnings date=invoice_date currency=currency class="order-last col-span-full" />
            <Field label="Vade" error=field_error("due_date") hint="Boşsa tedarikçinin vade günü">
                <input
                    type="date"
                    bind:value=due_date
                    aria-invalid=errors.invalid("due_date")
                    class=INPUT
                />
            </Field>
            <Field label="Malın geldiği gün" error=field_error("received_on") hint="Boşsa fatura tarihi">
                <input
                    type="date"
                    bind:value=received_on
                    aria-invalid=errors.invalid("received_on")
                    class=INPUT
                />
            </Field>
            <Field label="İthalat dosyası" error=file_error hint="Yurt dışı ya da Türkiye alımında">
                <select
                    class=INPUT
                    aria-invalid=errors.invalid("import_file_id")
                    on:change=move |event| import_changed(event_target_value(&event).parse().ok())
                >
                    <option value="" selected=move || import_file.with(Option::is_none)>"Yok (yerel alış)"</option>
                    {move || {
                        files
                            .get()
                            .and_then(Result::ok)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|file| {
                                let fid = file.id;
                                view! {
                                    <option value=fid.to_string() selected=move || import_file.get() == Some(fid)>
                                        {format!("{} · {}", file.file_no, file.supplier_name)}
                                    </option>
                                }
                            })
                            .collect_view()
                    }}
                </select>
            </Field>
            <Field label="Not" error=field_error("notes") class="sm:col-span-2">
                <input type="text" bind:value=notes class=INPUT />
            </Field>
        </section>

        <section class="mt-4 rounded-xl bg-white p-4 shadow-sm">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="font-semibold">"Kalemler"</h2>
                <Show when=move || import_file.with(Option::is_none)>
                    <label class="flex items-center gap-2 text-sm">
                        <span class="text-slate-600">"Birim fiyatlar"</span>
                        <select
                            class=sized_input("w-32")
                            aria-label="Birim fiyatlar"
                            on:change=move |event| {
                                prices_include_vat.set(event_target_value(&event) == "included");
                            }
                        >
                            <option value="excluded" selected=move || !prices_include_vat.get()>"KDV hariç"</option>
                            <option value="included" selected=move || prices_include_vat.get()>"KDV dahil"</option>
                        </select>
                    </label>
                </Show>
            </div>
            <Show when=move || include_vat.get()>
                <p class="mt-1 text-xs text-slate-500">
                    "KDV fiyatın içinden hesaplanır. Genel toplam faturadaki toplamla aynı olmalıdır."
                </p>
            </Show>
            <Show when=move || import_file.with(Option::is_some)>
                <p class="mt-1 text-xs text-slate-500">
                    "İthalat faturasında kalemlerin KDV'si %0 gelir: ithalatın KDV'si gümrükte ödenir, tedarikçinin faturasında yoktur."
                </p>
            </Show>
            <div class="mt-3 space-y-3">
                {move || {
                    lines
                        .get()
                        .into_iter()
                        .enumerate()
                        .map(|(index, line)| {
                            view! {
                                <LineRow
                                    index
                                    line
                                    lookups=Signal::derive(move || lookups.get().and_then(Result::ok))
                                    can_cards
                                    imported=Signal::derive(move || import_file.with(Option::is_some))
                                    include_vat
                                    on_remove=remove_line
                                />
                            }
                        })
                        .collect_view()
                }}
            </div>
            <div class="mt-3">
                <ProductPicker input_ref=search_ref disabled=false on_add=add_products />
            </div>
        </section>

        <div class="mt-4 flex justify-end">
            <div class="w-full max-w-sm rounded-xl bg-white p-4 text-sm shadow-sm">
                {move || match totals.get() {
                    None => view! { <p class="text-slate-500">"Toplam, kalemler okunabilince görünür."</p> }.into_any(),
                    Some(totals) => {
                        let currency = currency.get();
                        view! {
                            <dl class="space-y-1">
                                <div class="flex justify-between"><dt>"KDV hariç"</dt><dd class="tabular-nums">{format!("{} {currency}", format::decimal(totals.net.amount(), 2))}</dd></div>
                                {totals.vat_by_rate.iter().map(|(rate, vat)| view! {
                                    <div class="flex justify-between text-slate-600">
                                        <dt>{format!("KDV %{}", format::percent(rate.percent()))}</dt>
                                        <dd class="tabular-nums">{format!("{} {currency}", format::decimal(vat.amount(), 2))}</dd>
                                    </div>
                                }).collect_view()}
                                <div class="flex justify-between border-t border-slate-200 pt-1 font-semibold">
                                    <dt>"Genel toplam"</dt>
                                    <dd class="tabular-nums">{format!("{} {currency}", format::decimal(totals.gross.amount(), 2))}</dd>
                                </div>
                            </dl>
                        }.into_any()
                    }
                }}
            </div>
        </div>

        <div class="mt-4"><ErrorAlert message=general /></div>
        <Show when=move || import_file.with(Option::is_some)>
            <p class="mt-3 rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-900">
                "Bu fatura bir ithalat dosyasına bağlı: dosyanın \"Mal geldi\" adımıyla, avansı kapatılarak kesinleşir. "
                {move || import_file.get().map(|file| view! {
                    <A href=format!("/ithalat/{file}") attr:class="font-medium underline">"Dosyaya git"</A>
                })}
            </p>
        </Show>

        // Kesinleştirme onayı sayfanın içinde, işlem düğmelerinin hemen üstünde açılır.
        <Show when=move || confirm_post.get()>
            <div data-no-dirty>
                <Panel
                    title="Alışı kesinleştir".to_owned()
                    on_close=Callback::new(move |()| confirm_post.set(false))
                >
                    <div class="space-y-4 px-5 py-4 text-sm">
                        <p class="font-medium">{post_summary}</p>
                        <p class="text-slate-700">
                            "Kesinleşince her kalem bir parti olarak stoğa girer ve tedarikçiye borç \
                             yazılır. Kesinleşen alış değiştirilemez; yanlışsa iptal edilip yeniden \
                             girilir."
                        </p>
                        <ErrorAlert message=post_error />
                        <div class="flex justify-end gap-3 border-t border-slate-200 pt-4">
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| confirm_post.set(false)
                            >
                                "Vazgeç"
                            </button>
                            <button
                                type="button"
                                class=PRIMARY_BUTTON
                                disabled=move || busy.get()
                                on:click=do_post
                            >
                                {move || if busy.get() { "Kesinleşiyor…" } else { "Kesinleştir" }}
                            </button>
                        </div>
                    </div>
                </Panel>
            </div>
        </Show>

        <div class=ACTION_BAR>
            <ConfirmButton
                label="Taslağı sil"
                question="Bu taslak silinecek. Kesinleşmediği için stoğa ve hesaplara etkisi yok."
                confirm="Sil"
                danger=true
                on_confirm=delete
            />
            <button type="button" class=SECONDARY_BUTTON data-kaydet="" disabled=move || busy.get() on:click=on_save>
                {move || if busy.get() { "Kaydediliyor…" } else { "Taslağı kaydet" }}
            </button>
            // Onay bölümü açıkken kesinleştirme düğmesi oradadır. Dosyaya bağlı fatura
            // dosyanın "Mal geldi" adımıyla kesinleşir.
            <Show when=move || import_file.with(Option::is_none) && !confirm_post.get()>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get() || lines.with(Vec::is_empty)
                    on:click=on_post
                >
                    "Kesinleştir…"
                </button>
            </Show>
        </div>
        </UnsavedGuard>

        // Ekler ve geçmiş taslağın alanı değildir: korumanın dışında durur.
        <Show when=move || saved_once.get()>
            <div class="mt-4"><Attachments entity_type="purchase_invoice" entity_id=id /></div>
            <div class="mt-4"><CardHistory entity_type="purchase_invoice" entity_id=id /></div>
        </Show>
    }
}

#[component]
fn LineRow(
    index: usize,
    line: LineState,
    lookups: Signal<Option<Lookups>>,
    can_cards: Signal<bool>,
    /// Fatura ithalat dosyasına bağlı: KDV %0'dır, kartın oranıyla karşılaştırılmaz.
    imported: Signal<bool>,
    /// Birim fiyatlar KDV dahil yazılıyor.
    include_vat: Signal<bool>,
    on_remove: Callback<Uuid>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let line_id = line.id;
    let errors = line.errors;
    let quantity_error = errors.get("quantity");
    let price_error = errors.get("unit_price");
    let vat_error = errors.get("vat_percent");
    let expiry_error = errors.get("expiry_date");
    let line_error = errors.get("line");
    let has_error = move || {
        quantity_error.with(Option::is_some)
            || price_error.with(Option::is_some)
            || vat_error.with(Option::is_some)
            || expiry_error.with(Option::is_some)
            || line_error.with(Option::is_some)
    };
    let error_text = |error: Signal<Option<String>>| {
        move || {
            error
                .get()
                .map(|message| view! { <span class="block text-sm text-red-700">{message}</span> })
        }
    };
    // Son alış: "son alış 3,10 EUR · 27.11.2026 · ÖRNEK MEDİKAL". Fiyat faturanın biçimindedir;
    // KDV dahilse öyle yazar: "son alış 3,26 EUR KDV dahil · …".
    let last_price = line.last_price;
    let last_text = move || {
        let include_vat = include_vat.get();
        last_price.get().map(|price| {
            format!(
                "son alış {} {}{} · {} · {}",
                format::unit_price(price.unit_price_as(include_vat)),
                price.currency,
                if include_vat { " KDV dahil" } else { "" },
                format::date(price.invoice_date),
                price.supplier_name
            )
        })
    };
    let price_label = move || {
        if include_vat.get() {
            "Birim fiyat (KDV dahil)"
        } else {
            "Birim fiyat"
        }
    };
    let per_box = {
        let line = line.clone();
        move || line.per_box()
    };
    let converted = {
        let line = line.clone();
        move || {
            let text = line.quantity.get();
            let plain = text.trim().chars().all(|c| c.is_ascii_digit() || c == '.');
            match line.quantity_value() {
                Some(q) if !plain => Some(format!("= {q} adet")),
                _ => None,
            }
        }
    };
    // Karttaki oran girilenden farklıysa uyarı ve kartı güncelleme önerisi.
    let card_rate = {
        let line = line.clone();
        move || {
            line.card.with(|card| {
                card.as_ref()
                    .and_then(|p| card_vat(p, lookups.get().as_ref()))
            })
        }
    };
    let vat_differs = {
        let vat = line.vat;
        move || !imported.get() && card_rate().is_some_and(|rate| rate != vat.get())
    };
    let tracked = {
        let line = line.clone();
        move || {
            line.card
                .with(|c| c.as_ref().is_some_and(|p| p.fields.expiry_tracked))
        }
    };
    let update_card = {
        let line = line.clone();
        move |_| {
            let Some(product) = line.card.get_untracked() else {
                return;
            };
            let percent = line.vat.get_untracked();
            let Some(rate) = lookups.get_untracked().and_then(|l| {
                l.tax_rates
                    .into_iter()
                    .find(|r| r.percent.normalize() == percent)
            }) else {
                return;
            };
            let input = ProductInput {
                tax_rate_id: rate.id,
                ..product.fields.clone()
            };
            let card = line.card;
            spawn_local(async move {
                match api::save_product(product.id, &input).await {
                    Ok(saved) => {
                        toasts.show(format!(
                            "Ürün kartının KDV'si %{} oldu.",
                            format::percent(percent)
                        ));
                        card.set(Some(saved));
                    }
                    Err(error) => toasts.show(error.message()),
                }
            });
        }
    };
    let vat = line.vat;
    view! {
        <div class="rounded-lg border border-slate-200 p-3" class=("border-red-300", has_error)>
            <div class="flex items-start justify-between gap-2">
                <div class="font-medium">{format!("{}. {}", index + 1, line.label)}</div>
                <button type="button" class="text-sm text-red-700 hover:underline" on:click=move |_| on_remove.run(line_id)>
                    "Sil"
                </button>
            </div>
            <div class="mt-2 grid gap-3 sm:grid-cols-2 lg:grid-cols-5">
                <label class="block space-y-1">
                    <span class="text-xs text-slate-600">"Miktar (adet)"</span>
                    <input
                        type="text"
                        aria-label="Miktar"
                        autocomplete="off"
                        bind:value=line.quantity
                        aria-invalid=errors.invalid("quantity")
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                    <span class="block text-xs text-slate-500">
                        {move || {
                            converted.clone()().or_else(|| per_box.clone()().map(|n| format!("kutu içi {n}: \"5 kutu\" yazabilirsiniz")))
                        }}
                    </span>
                    {error_text(quantity_error)}
                </label>
                <label class="block space-y-1">
                    <span class="text-xs text-slate-600">{price_label}</span>
                    <input
                        type="text"
                        inputmode="decimal"
                        aria-label=price_label
                        autocomplete="off"
                        bind:value=line.unit_price
                        aria-invalid=errors.invalid("unit_price")
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                    {move || last_text().map(|text| view! { <span class="block text-xs text-slate-500">{text}</span> })}
                    {error_text(price_error)}
                </label>
                <label class="block space-y-1">
                    <span class="text-xs text-slate-600">"KDV"</span>
                    <select
                        aria-label="KDV"
                        aria-invalid=errors.invalid("vat_percent")
                        class=INPUT
                        on:change=move |event| {
                            if let Ok(value) = event_target_value(&event).parse::<Decimal>() {
                                vat.set(value.normalize());
                            }
                        }
                    >
                        {move || {
                            lookups
                                .get()
                                .map(|l| l.tax_rates)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|rate| {
                                    let percent = rate.percent.normalize();
                                    view! {
                                        <option value=percent.to_string() selected=move || vat.get() == percent>
                                            {format!("%{}", format::percent(percent))}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    {error_text(vat_error)}
                </label>
                <label class="block space-y-1">
                    <span class="text-xs text-slate-600">
                        {move || if tracked() { "SKT (zorunlu)" } else { "SKT" }}
                    </span>
                    <input
                        type="date"
                        aria-label="SKT"
                        bind:value=line.expiry
                        aria-invalid=errors.invalid("expiry_date")
                        class=INPUT
                    />
                    {error_text(expiry_error)}
                </label>
                <label class="block space-y-1">
                    <span class="text-xs text-slate-600">"Lot no"</span>
                    <input type="text" aria-label="Lot no" autocomplete="off" bind:value=line.lot_no class=INPUT />
                </label>
            </div>
            <Show when=vat_differs>
                <p class="mt-2 flex flex-wrap items-center gap-2 rounded bg-amber-50 px-2 py-1 text-xs text-amber-900">
                    {
                        move || format!(
                            "Ürün kartında KDV %{}; bu alışta farklı girildi.",
                            card_rate().map(format::percent).unwrap_or_default()
                        )
                    }
                    <Show when=move || can_cards.get()>
                        <button type="button" class="font-medium underline" on:click=update_card>
                            "Kartı güncelle"
                        </button>
                    </Show>
                </p>
            </Show>
            {move || line_error.get().map(|message| view! { <p class="mt-2 text-sm text-red-700">{message}</p> })}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Kesinleşmiş ve iptal görünüm
// ---------------------------------------------------------------------------

#[component]
fn InvoiceView(invoice: PurchaseInvoice, on_changed: Callback<PurchaseInvoice>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_cancel = can(Permission::InvoiceCancel);
    let cancelling = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let id = invoice.id;
    let currency = invoice.currency;
    let posted = invoice.status == DocumentStatus::Posted;
    let has_lines = !invoice.lines.is_empty();
    let open_amount = invoice.open_amount.filter(|_| posted);
    // Ödenmemiş kısmı olan alış: ödeme sayfası bu tedarikçiyi ve bu faturayı seçili açar.
    let pay_href = open_amount
        .filter(|open| *open > Decimal::ZERO)
        .map(|_| format!("/odemeler/yeni?cari={}&fatura={id}", invoice.supplier_id));
    let lead = match invoice.status {
        DocumentStatus::Cancelled => {
            "Bu alış iptal edildi: partileri stoktan çıktı, tedarikçiye yazılan borç geri alındı."
        }
        _ if pay_href.is_some() => {
            "Alış kesinleşti; değiştirilemez. Tedarikçiye ödediğinizde ödemeyi \"Ödeme gir\" ile girin. Alış yanlışsa iptal edip yeniden girin."
        }
        _ => "Alış kesinleşti; değiştirilemez. Alış yanlışsa iptal edip yeniden girin.",
    };
    let money = move |amount: Decimal| format!("{} {currency}", format::decimal(amount, 2));
    let cancel = Callback::new(move |reason: String| {
        busy.set(true);
        spawn_local(async move {
            match api_buying::cancel_purchase_invoice(id, reason).await {
                Ok(cancelled) => {
                    toasts.show("Alış iptal edildi; partiler stoktan çıktı.");
                    cancelling.set(false);
                    on_changed.run(cancelled);
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    // EUR alışta iki kur aynıdır: bir kez yazılır.
    let rates = match (invoice.rate_try, invoice.eur_rate_try) {
        (Some(rate), _) if currency == Currency::Eur => {
            format!("1 EUR = {} TL", format::decimal(rate, 4))
        }
        (Some(rate), Some(eur)) if currency != Currency::Try => format!(
            "1 {currency} = {} TL · 1 EUR = {} TL",
            format::decimal(rate, 4),
            format::decimal(eur, 4)
        ),
        _ => String::new(),
    };
    // Sağ üstteki işlemler: ödeme (açık tutarı olan alışta) ve iptal (izin varsa).
    let start_cancel = Callback::new(move |()| {
        error.set(None);
        cancelling.set(true);
    });
    let actions = Signal::derive(move || {
        let mut list = Vec::new();
        if let Some(href) = pay_href.clone() {
            list.push(PageAction::link("Ödeme gir", href));
        }
        // Aynı tedarikçiden aynı kalemlerle yeni alış: form dolu açılır. Eski program arşivindeki
        // alışın kalemi yoktur; onda çıkmaz.
        if has_lines {
            list.push(PageAction::link(
                "Aynısından yeni",
                format!("/alis/yeni?kopya={id}"),
            ));
        }
        if posted && can_cancel.get() {
            list.push(PageAction::run("İptal et", start_cancel).danger());
        }
        list
    });
    view! {
        <BackLink href="/alis" label="Alışlar" />
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {format!("Alış · {} · {}", invoice.supplier_name, invoice.supplier_invoice_no)}
                {document_badge(invoice.status)}
                {payment_badge(open_amount, invoice.gross_amount, currency)}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                <PageActions actions />
            </div>
        </div>
        <p class=LEAD>{lead}</p>
        // İptal bölümü sayfanın içinde, başlığın altında açılır.
        <Show when=move || cancelling.get()>
            <ReasonPanel
                title="Alış iptal edilsin mi?"
                explanation="İptal geri alınamaz: alış iptal olarak kalır, partileri stoktan çıkar ve tedarikçiye yazılan borç ters kayıtla geri alınır. Bu alışın partilerinden mal çıktıysa (satış, hediye, imha ya da sayım farkı) alış iptal edilemez; önce o çıkışları geri alın."
                action="Alışı iptal et"
                busy
                error
                on_confirm=cancel
                on_close=Callback::new(move |()| cancelling.set(false))
            />
        </Show>
        <section class="mt-4 grid gap-3 rounded-xl bg-white p-4 text-sm shadow-sm sm:grid-cols-2 lg:grid-cols-4">
            <div><span class="block text-xs text-slate-500">"Fatura tarihi"</span>{format::date(invoice.invoice_date)}</div>
            <div><span class="block text-xs text-slate-500">"Vade"</span>{format::date(invoice.due_date)}</div>
            <div><span class="block text-xs text-slate-500">"Mal geldi"</span>{invoice.received_on.map(format::date).unwrap_or_default()}</div>
            <div>
                <span class="block text-xs text-slate-500">"İthalat dosyası"</span>
                {match invoice.import_file_id {
                    Some(file) => view! { <A href=format!("/ithalat/{file}") attr:class="text-sky-800 hover:underline">"Dosyaya git"</A> }.into_any(),
                    None => "yerel alış".into_any(),
                }}
            </div>
            <div class="sm:col-span-2">
                <span class="block text-xs text-slate-500">"Tutar"</span>
                {money(invoice.gross_amount)}
                {invoice.gross_try.filter(|_| currency != Currency::Try).map(|t| format!(" · {} TL", format::decimal(t, 2)))}
                {invoice.gross_eur.filter(|_| currency != Currency::Eur).map(|e| format!(" · {} EUR", format::decimal(e, 2)))}
            </div>
            // Ödemeler faturaya eşlendikçe kalan azalır.
            {open_amount.map(|open| {
                let paid = invoice.gross_amount - open;
                view! {
                    <div>
                        <span class="block text-xs text-slate-500">"Ödenen"</span>
                        <span class="tabular-nums">{money(paid)}</span>
                    </div>
                    <div>
                        <span class="block text-xs text-slate-500">"Kalan"</span>
                        <span class="font-semibold tabular-nums" class=("text-amber-800", open > Decimal::ZERO)>
                            {money(open)}
                        </span>
                    </div>
                }
            })}
            <div class="sm:col-span-2 text-xs text-slate-500">{rates}</div>
            {invoice.incoming_code.map(|code| view! {
                <div class="sm:col-span-2">
                    <span class="block text-xs text-slate-500">"Kaynak"</span>
                    <A href=format!("/gelen-faturalar/{code}") attr:class="text-sky-800 hover:underline">
                        "Gelen e-Fatura"
                    </A>
                </div>
            })}
            {invoice.cancel_reason.clone().map(|text| view! {
                <div class="sm:col-span-4 rounded bg-slate-100 px-2 py-1">{format!("İptal nedeni: {text}")}</div>
            })}
        </section>
        <div class=TABLE_BOX>
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th scope="col" class=TH>"Ürün"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Miktar"</th>
                        <th scope="col" class=format!("{TH} text-right")>
                            {if invoice.prices_include_vat { "Birim fiyat (KDV dahil)" } else { "Birim fiyat" }}
                        </th>
                        <th scope="col" class=format!("{TH} hidden md:table-cell")>"SKT"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Parti maliyeti"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {invoice.lines.iter().map(|line| {
                        // Parti maliyeti listede iki basamakla; tam değeri partinin kaydındadır.
                        let cost = line.unit_cost.map(|c| format!("{} {currency}", format::decimal(c, 2))).unwrap_or_else(|| "—".to_owned());
                        view! {
                            <tr>
                                <td class=format!("{TD} min-w-32")>
                                    {format!("{} · {}", line.product_name, line.product_code)}
                                    {line.input.lot_no.as_deref().map(|n| view! { <span class="block text-xs text-slate-500">{lot_no_text(n)}</span> })}
                                </td>
                                <td class=format!("{TD} text-right tabular-nums")>{line.input.quantity}</td>
                                <td class=format!("{TD} text-right tabular-nums")>{format!("{} {currency}", format::unit_price(line.input.unit_price))}</td>
                                <td class=format!("{TD} hidden md:table-cell")>{line.input.expiry_date.map(format::date).unwrap_or_default()}</td>
                                <td class=format!("{TD} text-right tabular-nums")>{cost}</td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </div>
        <div class="mt-4"><Attachments entity_type="purchase_invoice" entity_id=id /></div>
        <div class="mt-4"><CardHistory entity_type="purchase_invoice" entity_id=id /></div>
    }
}
