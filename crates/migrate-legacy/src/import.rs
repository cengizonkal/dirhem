//! `import` komutu: önce plan (veritabanına dokunmaz, testlenir), sonra planın tek
//! transaction'da yazılması.
//!
//! Tekrar çalıştırmak güvenlidir: veritabanında zaten olan ürün (aynı kod; kodsuz üründe aynı
//! ad ve marka), müşteri (aynı ad) ve arşiv faturası (aynı numara) atlanır.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use rust_decimal::{Decimal, RoundingStrategy};
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::records::{Legacy, MovementKind, Severity};
use crate::report::{CURRENCIES, form_number, product_label, program_number};
use crate::text::fold;

/// Veritabanında aktarımdan önce var olanlar.
#[derive(Debug, Default, Clone)]
pub struct Existing {
    pub products: Vec<ExistingProduct>,
    /// Cariler: kimlik ve unvan.
    pub parties: Vec<(Uuid, String)>,
    pub legacy_numbers: HashSet<String>,
    /// KDV oranları: kimlik ve yüzde.
    pub tax_rates: Vec<(Uuid, Decimal)>,
    /// `document_series` satış faturası sayaçları: yıl → son numara.
    pub series: HashMap<i32, i32>,
}

#[derive(Debug, Clone)]
pub struct ExistingProduct {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub brand: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProduct {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub brand: Option<String>,
    pub tax_rate_id: Uuid,
    pub currency: String,
    pub list_price: Option<Decimal>,
    pub reorder_level: Option<i32>,
    /// Kod dosyada yoktu, üretildi.
    pub generated_code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCustomer {
    pub id: Uuid,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub tax_no: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvoice {
    pub id: Uuid,
    pub legacy_no: String,
    pub form_no: Option<i32>,
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub date: Date,
    pub currency: String,
    pub net: Decimal,
    pub vat: Decimal,
    pub gross: Decimal,
    pub cancelled: bool,
    pub cancel_reason: Option<String>,
    pub lines: Vec<NewLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    pub id: Uuid,
    pub product_id: Option<Uuid>,
    pub product_name: String,
    pub quantity: i32,
    pub vat_percent: Option<Decimal>,
}

/// Aktarım günlüğünün bir satırı (`legacy_import_log`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub file: String,
    pub row: Option<u32>,
    pub severity: Severity,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub products: Vec<NewProduct>,
    pub customers: Vec<NewCustomer>,
    pub invoices: Vec<NewInvoice>,
    /// Satış faturası sayacının yeni değerleri: (yıl, son numara).
    pub series: Vec<(i32, i32)>,
    /// Dosyadaki en büyük matbu numara; devralınacak numarayı kullanıcı onaylar.
    pub max_form_no: Option<i32>,
    pub log: Vec<LogEntry>,
}

/// Arşiv faturasının bir kalemi: satış hareketlerinden ürün başına toplanır.
struct ArchiveLine {
    product_id: Option<Uuid>,
    product_name: String,
    quantity: Decimal,
}

/// Aktarılmayan kalem: gerçek bir ürün değil.
pub(crate) fn is_bulk_stock(name: &str) -> bool {
    fold(name).contains("toplu stok")
}

pub fn plan(legacy: &Legacy, existing: &Existing) -> Plan {
    let mut plan = Plan::default();
    let mut log = |file: &str, row: Option<u32>, severity, message: String| {
        plan.log.push(LogEntry {
            file: file.to_owned(),
            row,
            severity,
            message,
        });
    };

    // --- Ürünler -------------------------------------------------------------
    let file = legacy.products_file.as_str();
    let mut used_codes: HashSet<String> = existing.products.iter().map(|p| fold(&p.code)).collect();
    for product in &legacy.products {
        if let Some(code) = &product.code {
            used_codes.insert(fold(code));
        }
    }
    let existing_by_key: HashMap<(String, String), Uuid> = existing
        .products
        .iter()
        .map(|p| {
            (
                (fold(&p.name), fold(p.brand.as_deref().unwrap_or(""))),
                p.id,
            )
        })
        .collect();
    let existing_by_code: HashMap<String, Uuid> = existing
        .products
        .iter()
        .map(|p| (fold(&p.code), p.id))
        .collect();
    // Hareketlerin ürünü bulması için: dosyadaki kod → kimlik, ad → kimlikler.
    let mut by_code: HashMap<String, Uuid> = HashMap::new();
    let mut by_name: HashMap<String, Vec<Uuid>> = HashMap::new();
    let mut vat_by_id: HashMap<Uuid, Decimal> = HashMap::new();
    let mut file_codes: HashSet<String> = HashSet::new();
    let mut generated = 0_u32;
    let mut next_code = |used: &mut HashSet<String>| loop {
        generated += 1;
        let code = format!("ESK-{generated:04}");
        if used.insert(fold(&code)) {
            break code;
        }
    };
    let mut new_products = Vec::new();
    for product in &legacy.products {
        let label = product_label(
            &product.name,
            product.brand.as_deref(),
            product.code.as_deref(),
        );
        let row = Some(product.row);
        if is_bulk_stock(&product.name) {
            log(
                file,
                row,
                Severity::Warning,
                format!("{label}: \"toplu stok\" kalemi aktarılmadı"),
            );
            continue;
        }
        let key = (
            fold(&product.name),
            fold(product.brand.as_deref().unwrap_or("")),
        );
        // Zaten var mı?
        let already = match &product.code {
            Some(code) => existing_by_code.get(&fold(code)).copied(),
            None => existing_by_key.get(&key).copied(),
        };
        if let Some(id) = already {
            if let Some(code) = &product.code {
                by_code.insert(fold(code), id);
            }
            by_name.entry(key.0.clone()).or_default().push(id);
            if let Some(vat) = product.vat_percent {
                vat_by_id.insert(id, vat);
            }
            log(
                file,
                row,
                Severity::Info,
                format!("{label}: zaten var, atlandı"),
            );
            continue;
        }
        let Some(currency) = product
            .currency
            .clone()
            .filter(|c| CURRENCIES.contains(&c.as_str()))
        else {
            log(
                file,
                row,
                Severity::Error,
                format!("{label}: para birimi tanınmıyor; aktarılmadı"),
            );
            continue;
        };
        let Some((tax_rate_id, vat)) = product.vat_percent.and_then(|vat| {
            existing
                .tax_rates
                .iter()
                .find(|(_, percent)| *percent == vat)
                .map(|(id, _)| (*id, vat))
        }) else {
            log(
                file,
                row,
                Severity::Error,
                format!("{label}: KDV oranı tanınmıyor; aktarılmadı"),
            );
            continue;
        };
        let (code, generated_code) = match &product.code {
            Some(code) if file_codes.insert(fold(code)) => (code.clone(), false),
            Some(code) => {
                let new = next_code(&mut used_codes);
                log(
                    file,
                    row,
                    Severity::Warning,
                    format!("{label}: stok kodu {code} başka satırda da var; {new} verildi"),
                );
                (new, true)
            }
            None => {
                let new = next_code(&mut used_codes);
                log(
                    file,
                    row,
                    Severity::Warning,
                    format!("{label}: stok kodu yoktu; {new} verildi"),
                );
                (new, true)
            }
        };
        let id = Uuid::now_v7();
        if let Some(original) = &product.code {
            by_code.entry(fold(original)).or_insert(id);
        }
        by_name.entry(key.0).or_default().push(id);
        vat_by_id.insert(id, vat);
        let list_price = product
            .sale_price
            .filter(|price| *price > Decimal::ZERO)
            .map(|price| price.round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero));
        let reorder_level = product
            .min_stock
            .filter(|n| *n > Decimal::ZERO)
            .and_then(|n| i32::try_from(n.round()).ok());
        log(
            file,
            row,
            Severity::Info,
            format!("{label}: eklenecek ({code})"),
        );
        new_products.push(NewProduct {
            id,
            code,
            name: product.name.clone(),
            brand: product.brand.clone(),
            tax_rate_id,
            currency,
            list_price,
            reorder_level,
            generated_code,
        });
    }

    // --- Müşteriler ----------------------------------------------------------
    let file = legacy.customers_file.as_str();
    let mut parties: HashMap<String, Uuid> = existing
        .parties
        .iter()
        .map(|(id, name)| (fold(name), *id))
        .collect();
    let mut new_customers = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    for customer in &legacy.customers {
        let key = fold(&customer.name);
        let row = Some(customer.row);
        if !seen_names.insert(key.clone()) {
            log(
                file,
                row,
                Severity::Warning,
                format!("{}: aynı ad başka satırda; atlandı", customer.name),
            );
            continue;
        }
        if parties.contains_key(&key) {
            log(
                file,
                row,
                Severity::Info,
                format!("{}: zaten var, atlandı", customer.name),
            );
            continue;
        }
        let id = Uuid::now_v7();
        parties.insert(key, id);
        log(
            file,
            row,
            Severity::Info,
            format!("{}: eklenecek", customer.name),
        );
        new_customers.push(NewCustomer {
            id,
            name: customer.name.clone(),
            phone: customer.phone.clone(),
            email: customer.email.clone(),
            tax_no: customer.tax_no.clone(),
            address: customer.address.clone(),
        });
    }

    // --- Arşiv faturaları ----------------------------------------------------
    let file = legacy.sales_file.as_str();
    // Faturanın kalemleri: satış hareketlerinden, ürün başına toplam miktar.
    let mut sale_lines: HashMap<&str, BTreeMap<String, ArchiveLine>> = HashMap::new();
    for movement in legacy
        .movements
        .iter()
        .filter(|m| m.kind == MovementKind::Sale)
    {
        let Some(number) = movement.invoice_ref.as_deref() else {
            continue;
        };
        let product_id = match &movement.code {
            Some(code) => by_code.get(&fold(code)).copied(),
            None => match by_name.get(&fold(&movement.product)).map(Vec::as_slice) {
                Some([only]) => Some(*only),
                _ => None,
            },
        };
        let key = product_id.map_or_else(|| fold(&movement.product), |id| id.to_string());
        let entry = sale_lines
            .entry(number)
            .or_default()
            .entry(key)
            .or_insert_with(|| ArchiveLine {
                product_id,
                product_name: movement.product.clone(),
                quantity: Decimal::ZERO,
            });
        // Satış hareketi eksi miktardır.
        entry.quantity -= movement.quantity;
    }
    let mut seen_numbers: HashSet<&str> = HashSet::new();
    let mut new_invoices = Vec::new();
    for sale in &legacy.sales {
        let row = Some(sale.row);
        let number = sale.invoice_no.as_str();
        if !seen_numbers.insert(number) {
            log(
                file,
                row,
                Severity::Warning,
                format!("{number}: numara tekrar ediyor; atlandı"),
            );
            continue;
        }
        if existing.legacy_numbers.contains(number) {
            log(
                file,
                row,
                Severity::Info,
                format!("{number}: zaten arşivde, atlandı"),
            );
            continue;
        }
        if !CURRENCIES.contains(&sale.currency.as_str()) {
            log(
                file,
                row,
                Severity::Error,
                format!(
                    "{number}: para birimi {} tanınmıyor; aktarılmadı",
                    sale.currency
                ),
            );
            continue;
        }
        let form_no = sale.form_no.as_deref().and_then(form_number);
        if sale.form_no.is_some() && form_no.is_none() {
            log(
                file,
                row,
                Severity::Warning,
                format!(
                    "{number}: matbu numara sayı değil ({}); boş bırakıldı",
                    sale.form_no.as_deref().unwrap_or_default()
                ),
            );
        }
        let customer_id = parties.get(&fold(&sale.customer)).copied();
        if customer_id.is_none() {
            log(
                file,
                row,
                Severity::Warning,
                format!(
                    "{number}: müşteri \"{}\" eşlenemedi; yalnızca adı yazıldı",
                    sale.customer
                ),
            );
        }
        let mut lines = Vec::new();
        for ArchiveLine {
            product_id,
            product_name,
            quantity,
        } in sale_lines.get(number).into_iter().flat_map(|m| m.values())
        {
            let whole = quantity.round();
            if whole != *quantity {
                log(
                    file,
                    row,
                    Severity::Warning,
                    format!("{number}: {product_name} miktarı {quantity}; {whole} yazıldı"),
                );
            }
            let Ok(count) = i32::try_from(whole) else {
                continue;
            };
            if count <= 0 {
                log(
                    file,
                    row,
                    Severity::Warning,
                    format!("{number}: {product_name} için miktar {count}; kalem yazılmadı"),
                );
                continue;
            }
            if product_id.is_none() {
                log(
                    file,
                    row,
                    Severity::Warning,
                    format!("{number}: {product_name} ürünü eşlenemedi; yalnızca adı yazıldı"),
                );
            }
            lines.push(NewLine {
                id: Uuid::now_v7(),
                product_id: *product_id,
                product_name: product_name.clone(),
                quantity: count,
                vat_percent: product_id.and_then(|id| vat_by_id.get(&id).copied()),
            });
        }
        log(
            file,
            row,
            Severity::Info,
            format!(
                "{number}: arşive eklenecek ({} kalem{})",
                lines.len(),
                if lines.is_empty() {
                    "; kalem bilgisi yok"
                } else {
                    ""
                }
            ),
        );
        new_invoices.push(NewInvoice {
            id: Uuid::now_v7(),
            legacy_no: number.to_owned(),
            form_no,
            customer_id,
            customer_name: sale.customer.clone(),
            date: sale.date,
            currency: sale.currency.clone(),
            net: sale.subtotal - sale.discount,
            vat: sale.vat,
            gross: sale.total,
            cancelled: sale.cancelled,
            cancel_reason: sale.cancel_reason.clone(),
            lines,
        });
    }

    // --- Numaralar -----------------------------------------------------------
    let mut by_year: BTreeMap<i32, i32> = BTreeMap::new();
    for (year, number) in legacy
        .sales
        .iter()
        .filter_map(|s| program_number(&s.invoice_no))
    {
        let last = by_year.entry(year).or_default();
        *last = (*last).max(number);
    }
    for (year, number) in by_year {
        let current = existing.series.get(&year).copied().unwrap_or(0);
        if number > current {
            plan.series.push((year, number));
        }
    }
    plan.max_form_no = legacy
        .sales
        .iter()
        .filter_map(|s| s.form_no.as_deref().and_then(form_number))
        .max();
    plan.products = new_products;
    plan.customers = new_customers;
    plan.invoices = new_invoices;
    plan
}

/// Kuru çalıştırmanın ekrana basılacak özeti.
pub fn summary(plan: &Plan) -> String {
    let mut out = String::new();
    let generated = plan.products.iter().filter(|p| p.generated_code).count();
    let lines: usize = plan.invoices.iter().map(|i| i.lines.len()).sum();
    let unmatched_lines = plan
        .invoices
        .iter()
        .flat_map(|i| &i.lines)
        .filter(|l| l.product_id.is_none())
        .count();
    let unmatched_customers = plan
        .invoices
        .iter()
        .filter(|i| i.customer_id.is_none())
        .count();
    let _ = writeln!(
        out,
        "Ürün: {} eklenecek ({generated} ürüne kod üretilecek)",
        plan.products.len()
    );
    let _ = writeln!(out, "Müşteri: {} eklenecek", plan.customers.len());
    let _ = writeln!(
        out,
        "Arşiv faturası: {} eklenecek ({} iptal); {lines} kalem (fiyatsız); müşterisi eşlenemeyen {unmatched_customers} fatura, ürünü eşlenemeyen {unmatched_lines} kalem",
        plan.invoices.len(),
        plan.invoices.iter().filter(|i| i.cancelled).count()
    );
    let _ = writeln!(
        out,
        "Müşteri fiyatları: dosyalarda kalem fiyatı yok; bu adım atlandı"
    );
    for (year, number) in &plan.series {
        let _ = writeln!(
            out,
            "Numara serisi: KM-{year} son numara {number}; program KM-{year}-{:05} ile devam eder",
            number + 1
        );
    }
    if let Some(max) = plan.max_form_no {
        let _ = writeln!(
            out,
            "En büyük matbu numara: {max}. Sıradaki matbu numarayı yazıcıdaki formla karşılaştırıp onaylayın."
        );
    }
    let count = |severity| plan.log.iter().filter(|l| l.severity == severity).count();
    let _ = writeln!(
        out,
        "Aktarım günlüğü: {} satır ({} hata, {} uyarı, {} bilgi)",
        plan.log.len(),
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Info)
    );
    for entry in plan.log.iter().filter(|l| l.severity != Severity::Info) {
        let row = entry
            .row
            .map_or_else(String::new, |r| format!(" satır {r}"));
        let mark = if entry.severity == Severity::Error {
            "HATA "
        } else {
            "uyarı"
        };
        let _ = writeln!(out, "  [{mark}] {}{row}: {}", entry.file, entry.message);
    }
    out
}

/// Veritabanının bugünkü durumu.
pub async fn load_existing(connection: &mut PgConnection) -> Result<Existing, sqlx::Error> {
    let products: Vec<(Uuid, String, String, Option<String>)> =
        sqlx::query_as("SELECT id, code, name, brand FROM products")
            .fetch_all(&mut *connection)
            .await?;
    let parties: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM parties")
        .fetch_all(&mut *connection)
        .await?;
    let legacy_numbers: Vec<String> = sqlx::query_scalar("SELECT legacy_no FROM legacy_invoices")
        .fetch_all(&mut *connection)
        .await?;
    let tax_rates: Vec<(Uuid, Decimal)> =
        sqlx::query_as("SELECT id, percent FROM tax_rates WHERE is_active")
            .fetch_all(&mut *connection)
            .await?;
    let series: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT year, last_number FROM document_series WHERE doc_type = 'sales_invoice'",
    )
    .fetch_all(&mut *connection)
    .await?;
    Ok(Existing {
        products: products
            .into_iter()
            .map(|(id, code, name, brand)| ExistingProduct {
                id,
                code,
                name,
                brand,
            })
            .collect(),
        parties,
        legacy_numbers: legacy_numbers.into_iter().collect(),
        tax_rates: tax_rates
            .into_iter()
            .map(|(id, percent)| (id, percent.normalize()))
            .collect(),
        series: series.into_iter().collect(),
    })
}

/// Aktarımı yapacak kullanıcı: kullanıcı adıyla, etkin olmalı.
pub async fn find_user(
    connection: &mut PgConnection,
    username: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM users WHERE lower(username) = lower($1) AND is_active")
        .bind(username.trim())
        .fetch_optional(connection)
        .await
}

/// Planı yazar. Çağıran tarafın transaction'ı içinde çalışır; hata olursa hiçbir şey kalmaz.
///
/// Denetim izi: eklenen her ürün ve müşteri için kartın geçmişinde görünen bir `import`
/// satırı, ayrıca aktarımın tamamı için bir özet satırı.
pub async fn apply(
    connection: &mut PgConnection,
    plan: &Plan,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    for product in &plan.products {
        sqlx::query(
            "INSERT INTO products (id, code, name, brand, kind, tax_rate_id, default_currency,
                                   list_price, expiry_tracked, reorder_level, created_by)
             VALUES ($1, $2, $3, $4, 'goods', $5, $6, $7, true, $8, $9)",
        )
        .bind(product.id)
        .bind(&product.code)
        .bind(&product.name)
        .bind(&product.brand)
        .bind(product.tax_rate_id)
        .bind(&product.currency)
        .bind(product.list_price)
        .bind(product.reorder_level)
        .bind(user_id)
        .execute(&mut *connection)
        .await?;
        audit(
            connection,
            user_id,
            "product",
            Some(product.id),
            &format!(
                "Ürün eski programdan aktarıldı: {}",
                product_label(&product.name, product.brand.as_deref(), Some(&product.code))
            ),
        )
        .await?;
    }
    for customer in &plan.customers {
        sqlx::query(
            "INSERT INTO parties (id, name, is_customer, phone, email, tax_no, address, created_by)
             VALUES ($1, $2, true, $3, $4, $5, $6, $7)",
        )
        .bind(customer.id)
        .bind(&customer.name)
        .bind(&customer.phone)
        .bind(&customer.email)
        .bind(&customer.tax_no)
        .bind(&customer.address)
        .bind(user_id)
        .execute(&mut *connection)
        .await?;
        audit(
            connection,
            user_id,
            "party",
            Some(customer.id),
            &format!("Cari eski programdan aktarıldı: {}", customer.name),
        )
        .await?;
    }
    for invoice in &plan.invoices {
        sqlx::query(
            "INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id, customer_name,
                                          invoice_date, currency, net_amount, vat_amount,
                                          gross_amount, is_cancelled, cancel_reason)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(invoice.id)
        .bind(&invoice.legacy_no)
        .bind(invoice.form_no)
        .bind(invoice.customer_id)
        .bind(&invoice.customer_name)
        .bind(invoice.date)
        .bind(&invoice.currency)
        .bind(invoice.net)
        .bind(invoice.vat)
        .bind(invoice.gross)
        .bind(invoice.cancelled)
        .bind(&invoice.cancel_reason)
        .execute(&mut *connection)
        .await?;
        for line in &invoice.lines {
            sqlx::query(
                "INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name,
                                                   quantity, unit_price, vat_percent)
                 VALUES ($1, $2, $3, $4, $5, NULL, $6)",
            )
            .bind(line.id)
            .bind(invoice.id)
            .bind(line.product_id)
            .bind(&line.product_name)
            .bind(line.quantity)
            .bind(line.vat_percent)
            .execute(&mut *connection)
            .await?;
        }
    }
    for (year, number) in &plan.series {
        sqlx::query(
            "INSERT INTO document_series (doc_type, year, prefix, last_number)
             VALUES ('sales_invoice', $1, 'KM', $2)
             ON CONFLICT (doc_type, year) DO UPDATE
                SET last_number = GREATEST(document_series.last_number, EXCLUDED.last_number)",
        )
        .bind(year)
        .bind(number)
        .execute(&mut *connection)
        .await?;
    }
    for entry in &plan.log {
        sqlx::query(
            "INSERT INTO legacy_import_log (source_file, source_row, severity, message)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(&entry.file)
        .bind(entry.row.map(|r| r as i32))
        .bind(entry.severity.as_str())
        .bind(&entry.message)
        .execute(&mut *connection)
        .await?;
    }
    audit(
        connection,
        user_id,
        "legacy_import",
        None,
        &format!(
            "Eski programdan aktarım: {} ürün, {} müşteri, {} arşiv faturası",
            plan.products.len(),
            plan.customers.len(),
            plan.invoices.len()
        ),
    )
    .await
}

async fn audit(
    connection: &mut PgConnection,
    user_id: Uuid,
    entity_type: &str,
    entity_id: Option<Uuid>,
    summary: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log (user_id, action, entity_type, entity_id, summary)
         VALUES ($1, 'import', $2, $3, $4)",
    )
    .bind(user_id)
    .bind(entity_type)
    .bind(entity_id)
    .bind(summary)
    .execute(connection)
    .await?;
    Ok(())
}
