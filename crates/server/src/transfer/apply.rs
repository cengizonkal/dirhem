//! Dosyanın yazılması: kartlar, geçmiş faturalar ve numara devri. Açılışlar `opening`ta.
//!
//! Ön izleme aynı işi bir transaction içinde yapar ve geri alır: rapor, yazılacak olanın tam
//! kendisidir. Yalnız hatasız dosya yazılır ([`super::validate`]).
//!
//! Kural: dosyadaki dolu hücre Dirhem'deki değeri değiştirir, boş hücre silmez. Var olan kartta
//! değişen her alan `changes` listesine yazılır. Carinin rolleri (müşteri, tedarikçi, personel)
//! yalnız eklenir, kaldırılmaz.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;

use dirhem_api_types::{
    CurrentUser, MoneyAccountInput, MoneyAccountKind, RateDateRule, RateKind, TransferSection,
};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use super::cells::Percent;
use super::model::{
    Employee, FixedAsset, MoneyKind, Party, PastInvoiceLine, Product, ProductKind, SheetRow,
    SupplierOrigin, Transfer,
};
use super::problems::{At, Problems};
use crate::error::ApiError;
use crate::old_program::fold;
use crate::{audit, input, money_accounts, settings};

/// Değişen alanların en çok bu kadarı rapora yazılır.
const MAX_CHANGES: usize = 300;

/// Aktarımın durumu: yazılanların sayıları ve dosyadaki kodların Dirhem'deki kimlikleri.
pub struct Apply<'a> {
    pub(super) db: &'a sqlx::PgPool,
    pub(super) user: &'a CurrentUser,
    pub(super) file: &'a Transfer,
    pub problems: &'a mut Problems,
    pub sections: Vec<TransferSection>,
    pub changes: Vec<String>,
    changes_left_out: usize,
    /// Ürün koduyla.
    pub products: HashMap<String, Uuid>,
    /// Dosyadaki cari kodu (`fold`) ve unvanıyla; sonra Dirhem'deki unvanla.
    party_codes: HashMap<String, Uuid>,
    party_names: HashMap<String, Uuid>,
    known_party_names: HashMap<String, Uuid>,
    /// Personel kodu ve adıyla.
    employees: HashMap<String, Uuid>,
    /// Kasa ve banka hesapları, `fold` edilmiş adla.
    pub money_accounts: HashMap<String, (Uuid, Currency)>,
    pub next_invoice_no: Option<String>,
    pub next_form_no: Option<i32>,
    /// Kontrol sayfasındaki toplamların karşılaştırması (`opening`).
    pub controls: Vec<dirhem_api_types::TransferControl>,
    /// Firma ayarlarındaki kur türü ve günü.
    rate_rule: (RateKind, RateDateRule),
    /// Dönem kilidi: bu gün ve öncesine kayıt yazılmaz.
    pub(super) period_lock: Option<Date>,
}

pub(super) fn section(title: &str) -> TransferSection {
    TransferSection {
        title: title.to_owned(),
        added: 0,
        updated: 0,
        unchanged: 0,
        skipped: 0,
    }
}

pub(super) fn number(value: Decimal) -> String {
    let value = value.normalize();
    format::decimal(value, value.scale())
}

fn yes_no(value: bool) -> String {
    if value { "evet" } else { "hayır" }.to_owned()
}

/// Kartın değişen alanları.
#[derive(Default)]
struct Diff(Vec<String>);

impl Diff {
    /// Dosyada değer varsa ve Dirhem'dekinden farklıysa yazar.
    fn set<T: PartialEq + Clone>(
        &mut self,
        label: &str,
        old: &mut Option<T>,
        new: Option<&T>,
        show: impl Fn(&T) -> String,
    ) {
        let Some(new) = new else { return };
        if old.as_ref() == Some(new) {
            return;
        }
        let before = old.as_ref().map_or_else(|| "boş".to_owned(), &show);
        self.0.push(format!("{label} {before} → {}", show(new)));
        *old = Some(new.clone());
    }

    fn set_plain<T: PartialEq + Clone + Display>(
        &mut self,
        label: &str,
        old: &mut T,
        new: Option<&T>,
    ) {
        let Some(new) = new else { return };
        if old == new {
            return;
        }
        self.0.push(format!("{label} {old} → {new}"));
        *old = new.clone();
    }

    fn text(&mut self, label: &str, old: &mut Option<String>, new: Option<&String>) {
        let new = new
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        self.set(label, old, new.as_ref(), Clone::clone);
    }

    fn changed(&self) -> bool {
        !self.0.is_empty()
    }
}

fn origin_code(origin: SupplierOrigin) -> &'static str {
    match origin {
        SupplierOrigin::Abroad => "abroad",
        SupplierOrigin::Turkey => "turkey",
        SupplierOrigin::Trnc => "trnc",
    }
}

#[derive(sqlx::FromRow)]
struct ProductRow {
    id: Uuid,
    name: String,
    brand: Option<String>,
    kind: String,
    category: Option<String>,
    vat: Decimal,
    default_currency: String,
    list_price: Option<Decimal>,
    expiry_tracked: bool,
    units_per_box: Option<i32>,
    reorder_level: Option<i32>,
    is_active: bool,
}

#[derive(sqlx::FromRow)]
struct PartyRow {
    id: Uuid,
    name: String,
    is_customer: bool,
    is_supplier: bool,
    tax_office: Option<String>,
    tax_no: Option<String>,
    address: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    default_currency: Option<String>,
    payment_term_days: Option<i32>,
    default_discount_percent: Decimal,
    supplier_origin: Option<String>,
    iban: Option<String>,
    swift: Option<String>,
    notes: Option<String>,
}

const PARTY_COLUMNS: &str = "id, name, is_customer, is_supplier, tax_office, tax_no, \
                             address, phone, email, default_currency, payment_term_days, \
                             default_discount_percent, supplier_origin, iban, swift, notes";

impl<'a> Apply<'a> {
    pub fn new(
        db: &'a sqlx::PgPool,
        user: &'a CurrentUser,
        file: &'a Transfer,
        problems: &'a mut Problems,
    ) -> Self {
        Self {
            db,
            user,
            file,
            problems,
            sections: Vec::new(),
            changes: Vec::new(),
            changes_left_out: 0,
            products: HashMap::new(),
            party_codes: HashMap::new(),
            party_names: HashMap::new(),
            known_party_names: HashMap::new(),
            employees: HashMap::new(),
            money_accounts: HashMap::new(),
            next_invoice_no: None,
            next_form_no: None,
            controls: Vec::new(),
            rate_rule: (RateKind::Buying, RateDateRule::SameDay),
            period_lock: None,
        }
    }

    /// Kartlar, geçmiş faturalar ve numara devri.
    pub async fn cards(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let loaded = settings::load(self.db).await?;
        self.period_lock = loaded.period_lock_date;
        let fields = loaded.fields;
        self.rate_rule = (fields.rate_kind, fields.rate_date_rule);
        self.rates(tx).await?;
        self.products(tx).await?;
        self.parties(tx).await?;
        self.employees(tx).await?;
        self.money_accounts(tx).await?;
        self.fixed_assets(tx).await?;
        self.customer_prices(tx).await?;
        self.past_invoices(tx).await?;
        self.series(tx).await?;
        Ok(())
    }

    /// Değişikliklerin listesinin sonuna, sığmayanların sayısı.
    pub fn finish_changes(&mut self) {
        if self.changes_left_out > 0 {
            self.changes
                .push(format!("… ve {} değişiklik daha.", self.changes_left_out));
        }
    }

    fn record_changes(&mut self, card: &str, diff: &Diff) {
        if diff.0.is_empty() {
            return;
        }
        if self.changes.len() >= MAX_CHANGES {
            self.changes_left_out += 1;
            return;
        }
        self.changes.push(format!("{card}: {}", diff.0.join(", ")));
    }

    async fn audit(
        &self,
        tx: &mut PgConnection,
        action: &'static str,
        entity_type: &'static str,
        entity_id: Uuid,
        summary: String,
    ) -> Result<(), ApiError> {
        audit::record(
            tx,
            self.user,
            audit::Entry {
                action,
                entity_type,
                entity_id: Some(entity_id),
                summary,
                changes: None,
            },
        )
        .await?;
        Ok(())
    }

    /// Cari kodu ya da unvanı → Dirhem'deki cari.
    pub fn party(&self, text: &str) -> Option<Uuid> {
        let key = fold(text);
        self.party_codes
            .get(&key)
            .or_else(|| self.party_names.get(&key))
            .or_else(|| self.known_party_names.get(&key))
            .copied()
    }

    /// Personel kodu ya da adı → Dirhem'deki personel.
    pub fn employee(&self, text: &str) -> Option<Uuid> {
        self.employees
            .get(&fold(text))
            .copied()
            .or_else(|| self.known_party_names.get(&fold(text)).copied())
    }

    // -------------------------------------------------------------------------
    // Ürünler
    // -------------------------------------------------------------------------

    async fn products(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let codes: Vec<(String, Uuid)> = sqlx::query_as("SELECT code, id FROM products")
            .fetch_all(&mut *tx)
            .await?;
        let mut exact: HashMap<String, Uuid> = HashMap::new();
        let mut folded: HashMap<String, Uuid> = HashMap::new();
        for (code, id) in codes {
            folded.entry(fold(&code)).or_insert(id);
            exact.insert(code, id);
        }
        let rates: Vec<(Uuid, Decimal)> =
            sqlx::query_as("SELECT id, percent FROM tax_rates WHERE is_active")
                .fetch_all(&mut *tx)
                .await?;
        let rate_id = |vat: Percent| rates.iter().find(|(_, p)| *p == vat.0).map(|(id, _)| *id);
        let mut section = section("Ürünler");
        let file = self.file;
        for product in &file.products {
            let Some(tax_rate_id) = rate_id(product.vat) else {
                // Denetim KDV oranını bilir; buraya gelmez.
                section.skipped += 1;
                continue;
            };
            let found = exact
                .get(&product.code)
                .or_else(|| folded.get(&fold(&product.code)))
                .copied();
            let id = match found {
                Some(id) => {
                    if self.update_product(tx, id, product, &rates).await? {
                        section.updated += 1;
                    } else {
                        section.unchanged += 1;
                    }
                    id
                }
                None => {
                    let id = self.insert_product(tx, product, tax_rate_id).await?;
                    exact.insert(product.code.clone(), id);
                    section.added += 1;
                    id
                }
            };
            self.products.insert(product.code.clone(), id);
        }
        // Dosyada olmayan ama Dirhem'de olan ürünler de kodla bulunur (Stok, fiyatlar).
        for (code, id) in exact {
            self.products.entry(code).or_insert(id);
        }
        self.sections.push(section);
        Ok(())
    }

    async fn insert_product(
        &mut self,
        tx: &mut PgConnection,
        product: &Product,
        tax_rate_id: Uuid,
    ) -> Result<Uuid, ApiError> {
        let service = product.kind == Some(ProductKind::Service);
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO products (id, code, name, brand, kind, category, tax_rate_id,
                                   default_currency, list_price, expiry_tracked, units_per_box,
                                   reorder_level, is_active, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        )
        .bind(id)
        .bind(product.code.trim())
        .bind(product.name.trim())
        .bind(input::optional(product.brand.clone()))
        .bind(if service { "service" } else { "goods" })
        .bind(input::optional(product.category.clone()))
        .bind(tax_rate_id)
        .bind(product.currency.code())
        .bind(product.list_price.map(|price| price.0))
        .bind(!service && product.expiry_tracked.unwrap_or(true))
        .bind(
            product
                .units_per_box
                .filter(|n| *n > 0)
                .and_then(|n| i32::try_from(n).ok()),
        )
        .bind(product.reorder_level.and_then(|n| i32::try_from(n).ok()))
        .bind(product.active.unwrap_or(true))
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        self.audit(
            tx,
            "create",
            "product",
            id,
            format!(
                "Ürün aktarım dosyasından eklendi: {} · {}",
                product.name, product.code
            ),
        )
        .await?;
        Ok(id)
    }

    async fn update_product(
        &mut self,
        tx: &mut PgConnection,
        id: Uuid,
        product: &Product,
        rates: &[(Uuid, Decimal)],
    ) -> Result<bool, ApiError> {
        let mut row: ProductRow = sqlx::query_as(
            "SELECT p.id, p.name, p.brand, p.kind, p.category, t.percent AS vat,
                    p.default_currency, p.list_price, p.expiry_tracked, p.units_per_box,
                    p.reorder_level, p.is_active
               FROM products p JOIN tax_rates t ON t.id = p.tax_rate_id
              WHERE p.id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut diff = Diff::default();
        diff.set_plain("ad", &mut row.name, Some(&product.name.trim().to_owned()));
        diff.text("marka", &mut row.brand, product.brand.as_ref());
        diff.text("kategori", &mut row.category, product.category.as_ref());
        let kind = product.kind.map(|kind| match kind {
            ProductKind::Goods => "mal".to_owned(),
            ProductKind::Service => "hizmet".to_owned(),
        });
        let mut old_kind = if row.kind == "service" {
            "hizmet"
        } else {
            "mal"
        }
        .to_owned();
        diff.set_plain("tür", &mut old_kind, kind.as_ref());
        row.kind = if old_kind == "hizmet" {
            "service"
        } else {
            "goods"
        }
        .to_owned();
        let mut vat = row.vat.normalize();
        diff.set_plain("KDV %", &mut vat, Some(&product.vat.0.normalize()));
        let mut currency = row.default_currency.clone();
        diff.set_plain(
            "para birimi",
            &mut currency,
            Some(&product.currency.code().to_owned()),
        );
        row.default_currency = currency;
        diff.set(
            "liste fiyatı",
            &mut row.list_price,
            product.list_price.map(|p| p.0).as_ref(),
            |v| number(*v),
        );
        let mut tracked = row.expiry_tracked;
        if row.kind == "service" {
            tracked = false;
        } else if let Some(wanted) = product.expiry_tracked
            && wanted != tracked
        {
            diff.0.push(format!(
                "SKT takibi {} → {}",
                yes_no(tracked),
                yes_no(wanted)
            ));
            tracked = wanted;
        }
        row.expiry_tracked = tracked;
        let per_box = product
            .units_per_box
            .filter(|n| *n > 0)
            .and_then(|n| i32::try_from(n).ok());
        diff.set(
            "kutu içi adet",
            &mut row.units_per_box,
            per_box.as_ref(),
            ToString::to_string,
        );
        let reorder = product.reorder_level.and_then(|n| i32::try_from(n).ok());
        diff.set(
            "kritik stok",
            &mut row.reorder_level,
            reorder.as_ref(),
            ToString::to_string,
        );
        if let Some(active) = product.active
            && active != row.is_active
        {
            diff.0.push(format!(
                "aktif {} → {}",
                yes_no(row.is_active),
                yes_no(active)
            ));
            row.is_active = active;
        }
        if !diff.changed() {
            return Ok(false);
        }
        let tax_rate_id = rates
            .iter()
            .find(|(_, percent)| *percent == vat)
            .map(|(id, _)| *id)
            .ok_or_else(|| ApiError::internal("KDV oranı bulunamadı"))?;
        sqlx::query(
            "UPDATE products SET name = $2, brand = $3, kind = $4, category = $5, tax_rate_id = $6,
                    default_currency = $7, list_price = $8, expiry_tracked = $9,
                    units_per_box = $10, reorder_level = $11, is_active = $12
              WHERE id = $1",
        )
        .bind(row.id)
        .bind(&row.name)
        .bind(&row.brand)
        .bind(&row.kind)
        .bind(&row.category)
        .bind(tax_rate_id)
        .bind(&row.default_currency)
        .bind(row.list_price)
        .bind(row.expiry_tracked)
        .bind(row.units_per_box)
        .bind(row.reorder_level)
        .bind(row.is_active)
        .execute(&mut *tx)
        .await?;
        let card = format!("Ürün {}", product.code);
        self.audit(
            tx,
            "update",
            "product",
            id,
            format!("{card} aktarım dosyasıyla değişti: {}", diff.0.join(", ")),
        )
        .await?;
        self.record_changes(&card, &diff);
        Ok(true)
    }

    // -------------------------------------------------------------------------
    // Cariler ve personel
    // -------------------------------------------------------------------------

    async fn load_party_names(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let rows: Vec<(String, Uuid)> =
            sqlx::query_as("SELECT name, id FROM parties ORDER BY created_at, id")
                .fetch_all(&mut *tx)
                .await?;
        self.known_party_names.clear();
        for (name, id) in rows {
            self.known_party_names.entry(fold(&name)).or_insert(id);
        }
        Ok(())
    }

    pub(super) async fn link_of(
        &self,
        tx: &mut PgConnection,
        kind: &str,
        key: &str,
    ) -> Result<Option<Uuid>, ApiError> {
        Ok(
            sqlx::query_scalar("SELECT target_id FROM import_links WHERE kind = $1 AND key = $2")
                .bind(kind)
                .bind(key)
                .fetch_optional(&mut *tx)
                .await?,
        )
    }

    pub async fn link(
        tx: &mut PgConnection,
        kind: &str,
        key: &str,
        target: Uuid,
    ) -> Result<(), ApiError> {
        sqlx::query(
            "INSERT INTO import_links (kind, key, target_id) VALUES ($1, $2, $3)
             ON CONFLICT (kind, key) DO UPDATE SET target_id = EXCLUDED.target_id",
        )
        .bind(kind)
        .bind(key)
        .bind(target)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    /// Kodun bağlı olduğu kart (silinmemişse), yoksa aynı adlı kart.
    async fn find_party(
        &self,
        tx: &mut PgConnection,
        kind: &str,
        code: Option<&str>,
        name: &str,
    ) -> Result<Option<Uuid>, ApiError> {
        if let Some(code) = code.map(fold).filter(|code| !code.is_empty())
            && let Some(id) = self.link_of(tx, kind, &code).await?
        {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1)")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
            if exists {
                return Ok(Some(id));
            }
        }
        Ok(self.known_party_names.get(&fold(name)).copied())
    }

    async fn parties(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        self.load_party_names(tx).await?;
        let mut section = section("Cariler");
        let file = self.file;
        for party in &file.parties {
            let found = self
                .find_party(tx, "party", party.code.as_deref(), &party.name)
                .await?;
            let id = match found {
                Some(id) => {
                    if self.update_party(tx, id, party).await? {
                        section.updated += 1;
                    } else {
                        section.unchanged += 1;
                    }
                    id
                }
                None => {
                    let id = self.insert_party(tx, party).await?;
                    section.added += 1;
                    id
                }
            };
            if let Some(code) = party
                .code
                .as_deref()
                .map(fold)
                .filter(|code| !code.is_empty())
            {
                Self::link(tx, "party", &code, id).await?;
                self.party_codes.insert(code, id);
            }
            self.party_names.insert(fold(&party.name), id);
            self.known_party_names
                .entry(fold(&party.name))
                .or_insert(id);
        }
        self.sections.push(section);
        Ok(())
    }

    fn valid_iban(
        &mut self,
        sheet: &'static str,
        row: u32,
        iban: Option<&String>,
    ) -> Option<String> {
        let compact = input::compact_upper(iban.cloned())?;
        if dirhem_domain::checks::is_valid_iban(&compact) {
            Some(compact)
        } else {
            self.problems.warning(
                At::cell(sheet, row, "IBAN").with_value(&compact),
                "IBAN geçerli değil. Kart IBAN'sız yazıldı.",
            );
            None
        }
    }

    async fn insert_party(
        &mut self,
        tx: &mut PgConnection,
        party: &Party,
    ) -> Result<Uuid, ApiError> {
        let customer = party.customer.unwrap_or(false);
        let supplier = party.supplier.unwrap_or(false);
        let iban = self.valid_iban(Party::TITLE, party.row, party.iban.as_ref());
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO parties (id, name, is_customer, is_supplier, is_employee, tax_office,
                                  tax_no, address, phone, email, default_currency,
                                  payment_term_days, default_discount_percent, supplier_origin,
                                  iban, swift, notes, created_by)
             VALUES ($1, $2, $3, $4, false, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
                     $16, $17)",
        )
        .bind(id)
        .bind(party.name.trim())
        .bind(customer)
        .bind(supplier)
        .bind(input::optional(party.tax_office.clone()))
        .bind(input::optional(party.tax_no.clone()))
        .bind(input::optional(party.address.clone()))
        .bind(input::optional(party.phone.clone()))
        .bind(input::optional(party.email.clone()))
        .bind(party.currency.map(Currency::code))
        .bind(party.term_days.and_then(|days| i32::try_from(days).ok()))
        .bind(if customer {
            party.discount.map_or(Decimal::ZERO, |d| d.0)
        } else {
            Decimal::ZERO
        })
        .bind(party.origin.filter(|_| supplier).map(origin_code))
        .bind(iban)
        .bind(input::compact_upper(party.swift.clone()))
        .bind(input::optional(party.note.clone()))
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        self.audit(
            tx,
            "create",
            "party",
            id,
            format!("Cari aktarım dosyasından eklendi: {}", party.name),
        )
        .await?;
        Ok(id)
    }

    async fn update_party(
        &mut self,
        tx: &mut PgConnection,
        id: Uuid,
        party: &Party,
    ) -> Result<bool, ApiError> {
        let mut row: PartyRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {PARTY_COLUMNS} FROM parties WHERE id = $1"
        )))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut diff = Diff::default();
        diff.set_plain("unvan", &mut row.name, Some(&party.name.trim().to_owned()));
        if party.customer == Some(true) && !row.is_customer {
            diff.0.push("müşteri olarak işaretlendi".to_owned());
            row.is_customer = true;
        }
        if party.supplier == Some(true) && !row.is_supplier {
            diff.0.push("tedarikçi olarak işaretlendi".to_owned());
            row.is_supplier = true;
        }
        diff.text(
            "vergi dairesi",
            &mut row.tax_office,
            party.tax_office.as_ref(),
        );
        diff.text("vergi no", &mut row.tax_no, party.tax_no.as_ref());
        diff.text("adres", &mut row.address, party.address.as_ref());
        diff.text("telefon", &mut row.phone, party.phone.as_ref());
        diff.text("e-posta", &mut row.email, party.email.as_ref());
        let currency = party.currency.map(|c| c.code().to_owned());
        diff.set(
            "para birimi",
            &mut row.default_currency,
            currency.as_ref(),
            Clone::clone,
        );
        let term = party.term_days.and_then(|days| i32::try_from(days).ok());
        diff.set(
            "vade",
            &mut row.payment_term_days,
            term.as_ref(),
            ToString::to_string,
        );
        if row.is_customer
            && let Some(discount) = party.discount
            && discount.0.normalize() != row.default_discount_percent.normalize()
        {
            diff.0.push(format!(
                "iskonto % {} → {}",
                number(row.default_discount_percent),
                number(discount.0)
            ));
            row.default_discount_percent = discount.0;
        }
        if row.is_supplier {
            let origin = party.origin.map(|o| origin_code(o).to_owned());
            diff.set(
                "tedarikçi yeri",
                &mut row.supplier_origin,
                origin.as_ref(),
                Clone::clone,
            );
        }
        if party.iban.is_some() {
            let iban = self.valid_iban(Party::TITLE, party.row, party.iban.as_ref());
            diff.set("IBAN", &mut row.iban, iban.as_ref(), Clone::clone);
        }
        let swift = input::compact_upper(party.swift.clone());
        diff.set("SWIFT", &mut row.swift, swift.as_ref(), Clone::clone);
        diff.text("not", &mut row.notes, party.note.as_ref());
        if !diff.changed() {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE parties SET name = $2, is_customer = $3, is_supplier = $4, tax_office = $5,
                    tax_no = $6, address = $7, phone = $8, email = $9, default_currency = $10,
                    payment_term_days = $11, default_discount_percent = $12,
                    supplier_origin = $13, iban = $14, swift = $15, notes = $16
              WHERE id = $1",
        )
        .bind(row.id)
        .bind(&row.name)
        .bind(row.is_customer)
        .bind(row.is_supplier)
        .bind(&row.tax_office)
        .bind(&row.tax_no)
        .bind(&row.address)
        .bind(&row.phone)
        .bind(&row.email)
        .bind(&row.default_currency)
        .bind(row.payment_term_days)
        .bind(row.default_discount_percent)
        .bind(&row.supplier_origin)
        .bind(&row.iban)
        .bind(&row.swift)
        .bind(&row.notes)
        .execute(&mut *tx)
        .await?;
        let card = format!("Cari {}", party.name);
        self.audit(
            tx,
            "update",
            "party",
            id,
            format!("{card} aktarım dosyasıyla değişti: {}", diff.0.join(", ")),
        )
        .await?;
        self.record_changes(&card, &diff);
        Ok(true)
    }

    /// Açık kalem, çek ya da müşteri fiyatı için carinin rolünü ekler (yoksa).
    pub async fn ensure_role(
        &mut self,
        tx: &mut PgConnection,
        id: Uuid,
        customer: bool,
    ) -> Result<(), ApiError> {
        let column = if customer {
            "is_customer"
        } else {
            "is_supplier"
        };
        let changed = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE parties SET {column} = true WHERE id = $1 AND NOT {column}"
        )))
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed > 0 {
            let name: String = sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            let role = if customer { "müşteri" } else { "tedarikçi" };
            self.record_changes(
                &format!("Cari {name}"),
                &Diff(vec![format!("{role} olarak işaretlendi")]),
            );
        }
        Ok(())
    }

    async fn employees(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut section = section("Personel");
        let file = self.file;
        for employee in &file.employees {
            let found = self
                .find_party(tx, "employee", employee.code.as_deref(), &employee.name)
                .await?;
            let id = match found {
                Some(id) => {
                    if self.update_employee(tx, id, employee).await? {
                        section.updated += 1;
                    } else {
                        section.unchanged += 1;
                    }
                    id
                }
                None => {
                    let id = Uuid::now_v7();
                    sqlx::query(
                        "INSERT INTO parties (id, name, is_employee, created_by)
                         VALUES ($1, $2, true, $3)",
                    )
                    .bind(id)
                    .bind(employee.name.trim())
                    .bind(self.user.id)
                    .execute(&mut *tx)
                    .await?;
                    self.upsert_employee_details(tx, id, employee).await?;
                    self.audit(
                        tx,
                        "create",
                        "party",
                        id,
                        format!("Personel aktarım dosyasından eklendi: {}", employee.name),
                    )
                    .await?;
                    section.added += 1;
                    id
                }
            };
            if let Some(code) = employee
                .code
                .as_deref()
                .map(fold)
                .filter(|code| !code.is_empty())
            {
                Self::link(tx, "employee", &code, id).await?;
                self.employees.insert(code, id);
            }
            self.employees.insert(fold(&employee.name), id);
            self.known_party_names
                .entry(fold(&employee.name))
                .or_insert(id);
        }
        self.sections.push(section);
        Ok(())
    }

    async fn upsert_employee_details(
        &self,
        tx: &mut PgConnection,
        id: Uuid,
        employee: &Employee,
    ) -> Result<(), ApiError> {
        sqlx::query(
            "INSERT INTO employee_details (party_id, national_id, job_title, hired_on, net_salary,
                                           salary_currency)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (party_id) DO UPDATE
                SET national_id = coalesce(EXCLUDED.national_id, employee_details.national_id),
                    job_title = coalesce(EXCLUDED.job_title, employee_details.job_title),
                    hired_on = coalesce(EXCLUDED.hired_on, employee_details.hired_on),
                    net_salary = EXCLUDED.net_salary,
                    salary_currency = EXCLUDED.salary_currency",
        )
        .bind(id)
        .bind(input::optional(employee.national_id.clone()))
        .bind(input::optional(employee.title.clone()))
        .bind(employee.hired_on)
        .bind(employee.net_salary.0)
        .bind(employee.salary_currency.unwrap_or(Currency::Try).code())
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    async fn update_employee(
        &mut self,
        tx: &mut PgConnection,
        id: Uuid,
        employee: &Employee,
    ) -> Result<bool, ApiError> {
        let current: Option<EmployeeRow> = sqlx::query_as(
            "SELECT p.is_employee, p.name, d.national_id, d.job_title, d.hired_on, d.net_salary,
                        d.salary_currency
                   FROM parties p LEFT JOIN employee_details d ON d.party_id = p.id
                  WHERE p.id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((
            is_employee,
            mut name,
            mut national_id,
            mut title,
            mut hired_on,
            mut salary,
            mut currency,
        )) = current
        else {
            return Ok(false);
        };
        let mut diff = Diff::default();
        if !is_employee {
            diff.0.push("personel olarak işaretlendi".to_owned());
        }
        diff.set_plain("ad", &mut name, Some(&employee.name.trim().to_owned()));
        diff.text("kimlik no", &mut national_id, employee.national_id.as_ref());
        diff.text("görev", &mut title, employee.title.as_ref());
        diff.set(
            "işe giriş",
            &mut hired_on,
            employee.hired_on.as_ref(),
            |d| format::date(*d),
        );
        diff.set(
            "net maaş",
            &mut salary,
            Some(&employee.net_salary.0),
            |v| number(*v),
        );
        let wanted = employee
            .salary_currency
            .unwrap_or(Currency::Try)
            .code()
            .to_owned();
        diff.set(
            "maaş para birimi",
            &mut currency,
            Some(&wanted),
            Clone::clone,
        );
        if !diff.changed() {
            return Ok(false);
        }
        sqlx::query("UPDATE parties SET name = $2, is_employee = true WHERE id = $1")
            .bind(id)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
        self.upsert_employee_details(tx, id, employee).await?;
        let card = format!("Personel {}", employee.name);
        self.audit(
            tx,
            "update",
            "party",
            id,
            format!("{card} aktarım dosyasıyla değişti: {}", diff.0.join(", ")),
        )
        .await?;
        self.record_changes(&card, &diff);
        Ok(true)
    }

    // -------------------------------------------------------------------------
    // Kasa ve banka hesapları
    // -------------------------------------------------------------------------

    async fn money_accounts(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let rows: Vec<(Uuid, String, String, String, Option<String>)> =
            sqlx::query_as("SELECT id, name, kind, currency, iban FROM money_accounts")
                .fetch_all(&mut *tx)
                .await?;
        let mut existing: HashMap<String, (Uuid, String, Option<String>)> = HashMap::new();
        for (id, name, kind, currency, iban) in rows {
            if let Ok(currency) = currency.parse::<Currency>() {
                self.money_accounts.insert(fold(&name), (id, currency));
            }
            existing.insert(fold(&name), (id, kind, iban));
        }
        let mut section = section("Kasa ve banka hesapları");
        let file = self.file;
        for account in &file.money_accounts {
            let key = fold(&account.name);
            let kind = match account.kind {
                MoneyKind::Cash => MoneyAccountKind::Cash,
                MoneyKind::Bank => MoneyAccountKind::Bank,
            };
            let iban = match kind {
                MoneyAccountKind::Bank => {
                    let compact = input::compact_upper(account.iban.clone());
                    match compact {
                        Some(iban) if dirhem_domain::checks::is_valid_iban(&iban) => Some(iban),
                        Some(iban) => {
                            self.problems.warning(
                                At::cell(super::model::MoneyAccount::TITLE, account.row, "IBAN")
                                    .with_value(&iban),
                                "IBAN geçerli değil. Hesap IBAN'sız yazıldı.",
                            );
                            None
                        }
                        None => None,
                    }
                }
                MoneyAccountKind::Cash => None,
            };
            if let Some((id, old_kind, old_iban)) = existing.get(&key).cloned() {
                let wanted_kind = if kind == MoneyAccountKind::Bank {
                    "bank"
                } else {
                    "cash"
                };
                if old_kind != wanted_kind {
                    self.problems.warning(
                        At::cell(super::model::MoneyAccount::TITLE, account.row, "Tür"),
                        "Dirhem'deki hesabın türü başka. Hesabın türü değişmez.",
                    );
                }
                if iban.is_some() && iban != old_iban {
                    sqlx::query("UPDATE money_accounts SET iban = $2 WHERE id = $1")
                        .bind(id)
                        .bind(&iban)
                        .execute(&mut *tx)
                        .await?;
                    let diff = Diff(vec![format!(
                        "IBAN {} → {}",
                        old_iban.as_deref().unwrap_or("boş"),
                        iban.as_deref().unwrap_or("boş")
                    )]);
                    self.record_changes(&format!("Hesap {}", account.name), &diff);
                    section.updated += 1;
                } else {
                    section.unchanged += 1;
                }
                continue;
            }
            let input = MoneyAccountInput {
                kind,
                name: account.name.trim().to_owned(),
                currency: account.currency,
                iban: iban.clone(),
                is_active: true,
            };
            let (ledger_id, code) = money_accounts::open_ledger_account(tx, &input).await?;
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO money_accounts (id, kind, name, currency, account_id, iban, is_active)
                 VALUES ($1, $2, $3, $4, $5, $6, true)",
            )
            .bind(id)
            .bind(if kind == MoneyAccountKind::Bank {
                "bank"
            } else {
                "cash"
            })
            .bind(&input.name)
            .bind(account.currency.code())
            .bind(ledger_id)
            .bind(&iban)
            .execute(&mut *tx)
            .await?;
            self.audit(
                tx,
                "create",
                "money_account",
                id,
                format!("Hesap aktarım dosyasından açıldı: {} ({code})", input.name),
            )
            .await?;
            existing.insert(key.clone(), (id, String::new(), iban));
            self.money_accounts.insert(key, (id, account.currency));
            section.added += 1;
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Demirbaşlar
    // -------------------------------------------------------------------------

    /// Dosyadaki kurlar: Dirhem'de o günün kuru yoksa yazılır (iki kur türüne de).
    async fn rates(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut section = section("Kurlar");
        let file = self.file;
        for rate in &file.rates {
            let added = sqlx::query(
                "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source, entered_by)
                 SELECT $1, $2, kind, $3, 'manual', $4
                   FROM unnest(ARRAY['buying', 'selling']) kind
                 ON CONFLICT (rate_date, currency, rate_kind) DO NOTHING",
            )
            .bind(rate.date)
            .bind(rate.currency.code())
            .bind(rate.rate.0)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if added > 0 {
                section.added += 1;
            } else {
                section.unchanged += 1;
            }
        }
        if !file.rates.is_empty() {
            self.sections.push(section);
        }
        Ok(())
    }

    /// Belgenin tarihindeki kur (firmanın kur türü ve günüyle); yoksa `None`. Aktarımın
    /// transaction'ında okunur: dosyadan yazılan kurlar da görünür.
    pub async fn rate(
        &self,
        tx: &mut PgConnection,
        date: Date,
        currency: Currency,
    ) -> Result<Option<Decimal>, ApiError> {
        if currency == Currency::Try {
            return Ok(Some(Decimal::ONE));
        }
        let (kind, rule) = self.rate_rule;
        let latest = dirhem_domain::rates::latest_rate_date(date, rule);
        Ok(sqlx::query_scalar(
            "SELECT rate FROM exchange_rates
              WHERE currency = $1 AND rate_kind = $2 AND rate_date <= $3
              ORDER BY rate_date DESC LIMIT 1",
        )
        .bind(currency.code())
        .bind(kind.as_str())
        .bind(latest)
        .fetch_optional(&mut *tx)
        .await?
        .map(|rate: Decimal| rate.normalize()))
    }

    fn asset_notes(&self, asset: &FixedAsset, supplier_found: bool) -> Option<String> {
        let mut notes = Vec::new();
        if let Some(serial) = &asset.serial {
            notes.push(format!("seri no {serial}"));
        }
        if let Some(location) = &asset.location {
            notes.push(format!("yer: {location}"));
        }
        if !supplier_found && let Some(supplier) = &asset.supplier {
            notes.push(format!("satıcı: {supplier}"));
        }
        if let Some(note) = &asset.note {
            notes.push(note.clone());
        }
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    async fn fixed_assets(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let rows: Vec<(Uuid, String, Date)> =
            sqlx::query_as("SELECT id, name, acquired_on FROM fixed_assets")
                .fetch_all(&mut *tx)
                .await?;
        let by_name: HashMap<(String, Date), Uuid> = rows
            .into_iter()
            .map(|(id, name, date)| ((fold(&name), date), id))
            .collect();
        let mut section = section("Demirbaşlar");
        let file = self.file;
        for asset in &file.fixed_assets {
            let code = asset
                .code
                .as_deref()
                .map(fold)
                .filter(|code| !code.is_empty());
            let mut found = None;
            if let Some(code) = &code
                && let Some(id) = self.link_of(tx, "fixed_asset", code).await?
            {
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM fixed_assets WHERE id = $1)")
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?;
                found = exists.then_some(id);
            }
            let found = found.or_else(|| {
                by_name
                    .get(&(fold(&asset.name), asset.acquired_on))
                    .copied()
            });
            let supplier_id = asset.supplier.as_deref().and_then(|text| self.party(text));
            let notes = self.asset_notes(asset, supplier_id.is_some());
            let (Some(rate), Some(eur)) = (
                self.rate(tx, asset.acquired_on, asset.currency).await?,
                self.rate(tx, asset.acquired_on, Currency::Eur).await?,
            ) else {
                self.problems.warning(
                    At::cell(FixedAsset::TITLE, asset.row, "Alış tarihi"),
                    format!(
                        "{} tarihi için kur yok. Demirbaş yazılmadı. O günün kurunu Kurlar \
                         sayfasına yazın ve dosyayı yeniden seçin.",
                        format::date(asset.acquired_on)
                    ),
                );
                section.skipped += 1;
                continue;
            };
            let cost = asset.cost.0;
            let cost_try = (cost * rate).round_dp(2);
            let cost_eur = (cost_try / eur).round_dp(2);
            let id = match found {
                Some(id) => {
                    let current: (
                        String,
                        String,
                        Decimal,
                        Option<String>,
                        Option<Uuid>,
                        Option<String>,
                    ) = sqlx::query_as(
                        "SELECT name, currency, cost, document_no, supplier_id, notes
                               FROM fixed_assets WHERE id = $1",
                    )
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
                    let (
                        mut name,
                        mut currency,
                        mut old_cost,
                        mut doc_no,
                        mut supplier,
                        mut old_notes,
                    ) = current;
                    let mut diff = Diff::default();
                    diff.set_plain("ad", &mut name, Some(&asset.name.trim().to_owned()));
                    diff.set_plain(
                        "para birimi",
                        &mut currency,
                        Some(&asset.currency.code().to_owned()),
                    );
                    let mut shown = old_cost.normalize();
                    diff.set_plain("bedel", &mut shown, Some(&cost.normalize()));
                    old_cost = shown;
                    diff.text("belge no", &mut doc_no, asset.doc_no.as_ref());
                    if supplier_id.is_some() && supplier != supplier_id {
                        diff.0.push("tedarikçi değişti".to_owned());
                        supplier = supplier_id;
                    }
                    diff.text("not", &mut old_notes, notes.as_ref());
                    if diff.changed() {
                        sqlx::query(
                            "UPDATE fixed_assets SET name = $2, currency = $3, cost = $4,
                                    cost_try = $5, cost_eur = $6, document_no = $7,
                                    supplier_id = $8, notes = $9
                              WHERE id = $1",
                        )
                        .bind(id)
                        .bind(&name)
                        .bind(&currency)
                        .bind(old_cost)
                        .bind(cost_try)
                        .bind(cost_eur)
                        .bind(&doc_no)
                        .bind(supplier)
                        .bind(&old_notes)
                        .execute(&mut *tx)
                        .await?;
                        self.record_changes(&format!("Demirbaş {}", asset.name), &diff);
                        section.updated += 1;
                    } else {
                        section.unchanged += 1;
                    }
                    id
                }
                None => {
                    let id = Uuid::now_v7();
                    sqlx::query(
                        "INSERT INTO fixed_assets (id, name, acquired_on, supplier_id, document_no,
                                                   currency, cost, cost_try, cost_eur, notes,
                                                   created_by)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
                    )
                    .bind(id)
                    .bind(asset.name.trim())
                    .bind(asset.acquired_on)
                    .bind(supplier_id)
                    .bind(input::optional(asset.doc_no.clone()))
                    .bind(asset.currency.code())
                    .bind(cost)
                    .bind(cost_try)
                    .bind(cost_eur)
                    .bind(&notes)
                    .bind(self.user.id)
                    .execute(&mut *tx)
                    .await?;
                    self.audit(
                        tx,
                        "create",
                        "fixed_asset",
                        id,
                        format!(
                            "Demirbaş aktarım dosyasından eklendi: {}, {} {}",
                            asset.name,
                            format::decimal(cost, 2),
                            asset.currency.code()
                        ),
                    )
                    .await?;
                    section.added += 1;
                    id
                }
            };
            if let Some(code) = code {
                Self::link(tx, "fixed_asset", &code, id).await?;
            }
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Müşteri fiyatları
    // -------------------------------------------------------------------------

    async fn customer_prices(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut section = section("Müşteri fiyatları");
        let file = self.file;
        for price in &file.customer_prices {
            let (Some(customer), Some(product)) = (
                self.party(&price.party),
                self.products.get(&price.product).copied(),
            ) else {
                section.skipped += 1;
                continue;
            };
            self.ensure_role(tx, customer, true).await?;
            let old: Option<(String, Decimal)> = sqlx::query_as(
                "SELECT currency, unit_price FROM customer_prices
                  WHERE customer_id = $1 AND product_id = $2",
            )
            .bind(customer)
            .bind(product)
            .fetch_optional(&mut *tx)
            .await?;
            let same = old.as_ref().is_some_and(|(currency, unit)| {
                currency == price.currency.code() && unit.normalize() == price.price.0.normalize()
            });
            if same {
                section.unchanged += 1;
                continue;
            }
            sqlx::query(
                "INSERT INTO customer_prices (customer_id, product_id, currency, unit_price, updated_by)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (customer_id, product_id) DO UPDATE
                    SET currency = EXCLUDED.currency, unit_price = EXCLUDED.unit_price,
                        updated_at = now(), updated_by = EXCLUDED.updated_by",
            )
            .bind(customer)
            .bind(product)
            .bind(price.currency.code())
            .bind(price.price.0)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            match old {
                Some((currency, unit)) => {
                    let diff = Diff(vec![format!(
                        "fiyat {} {currency} → {} {}",
                        number(unit),
                        number(price.price.0),
                        price.currency.code()
                    )]);
                    self.record_changes(&format!("{} · {}", price.party, price.product), &diff);
                    section.updated += 1;
                }
                None => section.added += 1,
            }
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Geçmiş faturalar
    // -------------------------------------------------------------------------

    async fn past_invoices(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut lines_of: HashMap<&str, Vec<&PastInvoiceLine>> = HashMap::new();
        let file = self.file;
        for line in &file.past_lines {
            lines_of.entry(line.doc_no.as_str()).or_default().push(line);
        }
        let names: HashMap<String, Uuid> = self
            .file
            .products
            .iter()
            .filter_map(|product| Some((fold(&product.name), *self.products.get(&product.code)?)))
            .collect();
        let mut section = section("Geçmiş faturalar");
        let file = self.file;
        for invoice in &file.past_invoices {
            let customer_id = self.party(&invoice.party);
            let customer_name = match customer_id {
                Some(id) => {
                    sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?
                }
                None => invoice.party.trim().to_owned(),
            };
            let form_no = invoice.form_no.and_then(|n| i32::try_from(n).ok());
            let gross = invoice.gross.map_or(invoice.net.0 + invoice.vat.0, |g| g.0);
            let cancelled = invoice.cancelled.unwrap_or(false);
            let reason = input::optional(invoice.cancel_reason.clone()).filter(|_| cancelled);
            let new_lines: Vec<LineRow> = lines_of
                .get(invoice.doc_no.as_str())
                .into_iter()
                .flatten()
                .map(|line| LineRow {
                    product_id: line
                        .product
                        .as_ref()
                        .and_then(|code| self.products.get(code).copied())
                        .or_else(|| names.get(&fold(&line.product_name)).copied()),
                    name: line.product_name.trim().to_owned(),
                    quantity: line.quantity,
                    unit_price: line.unit_price.map(|p| p.0.normalize()),
                    vat_percent: line.vat.map(|v| v.0.normalize()),
                    unit_cost: line.unit_cost.map(|c| c.0.normalize()),
                })
                .collect();
            let existing: Option<InvoiceRow> = sqlx::query_as(
                "SELECT id, form_no, customer_id, net_amount, vat_amount, gross_amount,
                            is_cancelled, cancel_reason
                       FROM legacy_invoices WHERE legacy_no = $1",
            )
            .bind(invoice.doc_no.trim())
            .fetch_optional(&mut *tx)
            .await?;
            match existing {
                Some((
                    id,
                    old_form,
                    old_customer,
                    old_net,
                    old_vat,
                    old_gross,
                    old_cancelled,
                    old_reason,
                )) => {
                    let old_lines: Vec<LineRow> = sqlx::query_as(
                        "SELECT product_id, product_name AS name, quantity, unit_price, vat_percent,
                                unit_cost
                           FROM legacy_invoice_lines WHERE invoice_id = $1 ORDER BY id",
                    )
                    .bind(id)
                    .fetch_all(&mut *tx)
                    .await?;
                    let replace_lines =
                        !new_lines.is_empty() && !same_lines(&old_lines, &new_lines);
                    let header_changed = old_form != form_no
                        || (customer_id.is_some() && old_customer != customer_id)
                        || old_net != Some(invoice.net.0)
                        || old_vat != Some(invoice.vat.0)
                        || old_gross != gross
                        || old_cancelled != cancelled
                        || old_reason != reason;
                    if !header_changed && !replace_lines {
                        section.unchanged += 1;
                        continue;
                    }
                    if header_changed {
                        sqlx::query(
                            "UPDATE legacy_invoices
                                SET form_no = $2, customer_id = coalesce($3, customer_id),
                                    customer_name = CASE WHEN $3 IS NULL THEN customer_name ELSE $4 END,
                                    invoice_date = $5, currency = $6, net_amount = $7,
                                    vat_amount = $8, gross_amount = $9, is_cancelled = $10,
                                    cancel_reason = $11
                              WHERE id = $1",
                        )
                        .bind(id)
                        .bind(form_no)
                        .bind(customer_id)
                        .bind(&customer_name)
                        .bind(invoice.date)
                        .bind(invoice.currency.code())
                        .bind(invoice.net.0)
                        .bind(invoice.vat.0)
                        .bind(gross)
                        .bind(cancelled)
                        .bind(&reason)
                        .execute(&mut *tx)
                        .await?;
                        let mut diff = Diff::default();
                        // KDV düzeltmesinde toplam aynı kalır; değişen KDV hariç tutardır.
                        if old_net != Some(invoice.net.0) {
                            diff.0.push(format!(
                                "KDV hariç {} → {} {}",
                                old_net.map_or_else(|| "boş".to_owned(), number),
                                number(invoice.net.0),
                                invoice.currency.code()
                            ));
                        }
                        if old_gross != gross {
                            diff.0.push(format!(
                                "toplam {} → {} {}",
                                number(old_gross),
                                number(gross),
                                invoice.currency.code()
                            ));
                        }
                        if old_cancelled != cancelled {
                            diff.0.push(
                                if cancelled {
                                    "iptal edildi"
                                } else {
                                    "iptali kalktı"
                                }
                                .to_owned(),
                            );
                        }
                        if old_form != form_no {
                            diff.0.push("matbu no değişti".to_owned());
                        }
                        self.record_changes(&format!("Geçmiş fatura {}", invoice.doc_no), &diff);
                    }
                    if replace_lines {
                        sqlx::query("DELETE FROM legacy_invoice_lines WHERE invoice_id = $1")
                            .bind(id)
                            .execute(&mut *tx)
                            .await?;
                        insert_lines(tx, id, &new_lines).await?;
                        if !header_changed {
                            self.record_changes(
                                &format!("Geçmiş fatura {}", invoice.doc_no),
                                &Diff(vec!["kalemler yenilendi".to_owned()]),
                            );
                        }
                    }
                    section.updated += 1;
                }
                None => {
                    let id = Uuid::now_v7();
                    sqlx::query(
                        "INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id,
                                                      customer_name, invoice_date, currency,
                                                      net_amount, vat_amount, gross_amount,
                                                      is_cancelled, cancel_reason)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
                    )
                    .bind(id)
                    .bind(invoice.doc_no.trim())
                    .bind(form_no)
                    .bind(customer_id)
                    .bind(&customer_name)
                    .bind(invoice.date)
                    .bind(invoice.currency.code())
                    .bind(invoice.net.0)
                    .bind(invoice.vat.0)
                    .bind(gross)
                    .bind(cancelled)
                    .bind(&reason)
                    .execute(&mut *tx)
                    .await?;
                    insert_lines(tx, id, &new_lines).await?;
                    section.added += 1;
                }
            }
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Numara devri
    // -------------------------------------------------------------------------

    async fn series(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let file = self.file;
        let info = &file.info;
        if let Some(last) = info.last_invoice_no.and_then(|n| i32::try_from(n).ok()) {
            let year = info
                .transition_day
                .unwrap_or_else(|| time::OffsetDateTime::now_utc().date())
                .year();
            let prefix = crate::settings::invoice_prefix(&mut *tx).await?;
            let next: i32 = sqlx::query_scalar(
                "INSERT INTO document_series (doc_type, year, prefix, last_number)
                 VALUES ('sales_invoice', $1, $3, $2)
                 ON CONFLICT (doc_type, year) DO UPDATE
                    SET last_number = greatest(document_series.last_number, EXCLUDED.last_number)
                 RETURNING last_number + 1",
            )
            .bind(year)
            .bind(last)
            .bind(&prefix)
            .fetch_one(&mut *tx)
            .await?;
            self.next_invoice_no = Some(format!("{prefix}-{year}-{next:05}"));
        }
        if let Some(last) = info.last_form_no.and_then(|n| i32::try_from(n).ok()) {
            let start: i32 = sqlx::query_scalar(
                "INSERT INTO form_start (id, start_no, set_by) VALUES (1, $1, $2)
                 ON CONFLICT (id) DO UPDATE
                    SET start_no = greatest(form_start.start_no, EXCLUDED.start_no),
                        set_at = CASE WHEN EXCLUDED.start_no > form_start.start_no
                                      THEN now() ELSE form_start.set_at END,
                        set_by = CASE WHEN EXCLUDED.start_no > form_start.start_no
                                      THEN EXCLUDED.set_by ELSE form_start.set_by END
                 RETURNING start_no",
            )
            .bind(last + 1)
            .bind(self.user.id)
            .fetch_one(&mut *tx)
            .await?;
            let used: Option<i32> = sqlx::query_scalar(
                "SELECT max(n) FROM (SELECT max(form_no) AS n FROM legacy_invoices
                                     UNION ALL SELECT max(form_no) FROM sales_invoices) t",
            )
            .fetch_one(&mut *tx)
            .await?;
            self.next_form_no = Some(start.max(used.map_or(0, |n| n + 1)));
        }
        Ok(())
    }
}

/// Personelin kartı ve ayrıntıları: personel mi, ad, kimlik no, görev, işe giriş, net maaş,
/// maaşın para birimi.
type EmployeeRow = (
    bool,
    String,
    Option<String>,
    Option<String>,
    Option<Date>,
    Option<Decimal>,
    Option<String>,
);

/// Arşivdeki fatura: kimlik, matbu no, cari, KDV hariç, KDV, toplam, iptal, iptal nedeni.
type InvoiceRow = (
    Uuid,
    Option<i32>,
    Option<Uuid>,
    Option<Decimal>,
    Option<Decimal>,
    Decimal,
    bool,
    Option<String>,
);

#[derive(Debug, Clone, PartialEq, Eq, Hash, sqlx::FromRow)]
struct LineRow {
    product_id: Option<Uuid>,
    name: String,
    quantity: i32,
    unit_price: Option<Decimal>,
    vat_percent: Option<Decimal>,
    unit_cost: Option<Decimal>,
}

fn same_lines(old: &[LineRow], new: &[LineRow]) -> bool {
    let normal = |lines: &[LineRow]| -> HashSet<LineRow> {
        lines
            .iter()
            .map(|line| LineRow {
                unit_price: line.unit_price.map(|v| v.normalize()),
                vat_percent: line.vat_percent.map(|v| v.normalize()),
                unit_cost: line.unit_cost.map(|v| v.normalize()),
                ..line.clone()
            })
            .collect()
    };
    old.len() == new.len() && normal(old) == normal(new)
}

async fn insert_lines(
    connection: &mut PgConnection,
    invoice_id: Uuid,
    lines: &[LineRow],
) -> Result<(), ApiError> {
    for line in lines {
        sqlx::query(
            "INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name, quantity,
                                               unit_price, vat_percent, unit_cost)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(Uuid::now_v7())
        .bind(invoice_id)
        .bind(line.product_id)
        .bind(&line.name)
        .bind(line.quantity)
        .bind(line.unit_price)
        .bind(line.vat_percent)
        .bind(line.unit_cost)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}
