//! `report` komutu: dosyalardaki sorunlu satırlar ve özet (PLAN.md 14.10).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use rust_decimal::Decimal;

use crate::records::{Issue, Legacy, MovementKind, Sale, Severity};
use crate::text::fold;

/// Programın tanıdığı para birimleri ve başlangıç KDV oranları.
pub const CURRENCIES: [&str; 3] = ["TRY", "EUR", "USD"];
pub const VAT_RATES: [u32; 3] = [0, 5, 16];

/// `KM-2026-00235` → (2026, 235). Programda kesilmiş faturaların numarası.
pub fn program_number(invoice_no: &str) -> Option<(i32, i32)> {
    let mut parts = invoice_no.trim().split('-');
    let (prefix, year, number) = (parts.next()?, parts.next()?, parts.next()?);
    if prefix != "KM" || parts.next().is_some() || year.len() != 4 {
        return None;
    }
    Some((year.parse().ok()?, number.parse().ok()?))
}

/// Matbu numara sayıysa değeri.
pub fn form_number(text: &str) -> Option<i32> {
    text.trim().parse::<i32>().ok().filter(|n| *n > 0)
}

/// Bir faturanın test faturası olduğunu gösteren işaret: iptal nedeninde ya da müşteri
/// adında "test" / "deneme".
pub fn looks_like_test(sale: &Sale) -> bool {
    let words = |text: &str| {
        let text = fold(text);
        text.contains("test") || text.contains("deneme")
    };
    sale.cancel_reason.as_deref().is_some_and(words) || words(&sale.customer)
}

/// Temizlik listesi: dosyalardaki sorunlar, okuma sırasında atlanan satırlarla birlikte.
pub fn analyse(legacy: &Legacy) -> Vec<Issue> {
    let mut issues = legacy.issues.clone();
    let mut add = |file: &str, row: Option<u32>, severity, category, message: String| {
        issues.push(Issue {
            file: file.to_owned(),
            row,
            severity,
            category,
            message,
        });
    };
    let products_file = legacy.products_file.as_str();

    // Ürünler
    let mut codes: HashMap<String, Vec<u32>> = HashMap::new();
    let mut names: HashMap<String, Vec<(u32, String)>> = HashMap::new();
    for product in &legacy.products {
        let label = product_label(
            &product.name,
            product.brand.as_deref(),
            product.code.as_deref(),
        );
        // Aktarılmayan kalem için başka uyarı verilmez.
        if crate::import::is_bulk_stock(&product.name) {
            add(
                products_file,
                Some(product.row),
                Severity::Warning,
                "\"Toplu stok\" kalemi",
                format!("{label}: gerçek bir ürün değil; aktarılmaz"),
            );
            continue;
        }
        match &product.code {
            None => add(
                products_file,
                Some(product.row),
                Severity::Warning,
                "Kodsuz ürünler",
                format!("{label}: stok kodu yok; aktarımda kod üretilir"),
            ),
            Some(code) => codes.entry(fold(code)).or_default().push(product.row),
        }
        names
            .entry(fold(&product.name))
            .or_default()
            .push((product.row, label.clone()));
        if let Some(stock) = product.stock {
            if stock.is_sign_negative() && !stock.is_zero() {
                add(
                    products_file,
                    Some(product.row),
                    Severity::Warning,
                    "Eksi stoklu ürünler",
                    format!("{label}: stok {stock}"),
                );
            } else if !stock.fract().is_zero() {
                add(
                    products_file,
                    Some(product.row),
                    Severity::Warning,
                    "Ondalıklı stok",
                    format!("{label}: stok {stock}; stok adetle tutulur"),
                );
            }
        }
        match product.currency.as_deref() {
            Some(code) if CURRENCIES.contains(&code) => {}
            other => add(
                products_file,
                Some(product.row),
                Severity::Error,
                "Bilinmeyen para birimi",
                format!("{label}: para birimi {}", other.unwrap_or("boş")),
            ),
        }
        match product.vat_percent {
            Some(vat) if VAT_RATES.iter().any(|r| Decimal::from(*r) == vat) => {}
            other => add(
                products_file,
                Some(product.row),
                Severity::Error,
                "Bilinmeyen KDV oranı",
                format!(
                    "{label}: KDV {}",
                    other.map_or_else(|| "boş".to_owned(), |v| format!("%{v}"))
                ),
            ),
        }
    }
    for (_, rows) in codes.iter().filter(|(_, rows)| rows.len() > 1) {
        for row in rows {
            let product = legacy.products.iter().find(|p| p.row == *row);
            add(
                products_file,
                Some(*row),
                Severity::Error,
                "Tekrar eden stok kodları",
                format!(
                    "{}: aynı kod {} satırda",
                    product.map_or_else(String::new, |p| p.code.clone().unwrap_or_default()),
                    rows.len()
                ),
            );
        }
    }
    let mut duplicate_names: Vec<_> = names.values().filter(|rows| rows.len() > 1).collect();
    duplicate_names.sort();
    for rows in duplicate_names {
        for (row, label) in rows {
            add(
                products_file,
                Some(*row),
                Severity::Info,
                "Tekrar eden ürün adları",
                format!(
                    "{label} (aynı ad {} üründe; marka ve kodla ayrılır)",
                    rows.len()
                ),
            );
        }
    }

    // Müşteriler
    let customers_file = legacy.customers_file.as_str();
    let mut customer_names: HashMap<String, Vec<u32>> = HashMap::new();
    for customer in &legacy.customers {
        customer_names
            .entry(fold(&customer.name))
            .or_default()
            .push(customer.row);
        let missing: Vec<&str> = [
            ("telefon", customer.phone.is_none()),
            ("e-posta", customer.email.is_none()),
            ("vergi no", customer.tax_no.is_none()),
            ("adres", customer.address.is_none()),
        ]
        .into_iter()
        .filter_map(|(label, missing)| missing.then_some(label))
        .collect();
        if !missing.is_empty() {
            add(
                customers_file,
                Some(customer.row),
                Severity::Info,
                "Boş müşteri bilgileri",
                format!("{}: {} boş", customer.name, missing.join(", ")),
            );
        }
    }
    for rows in customer_names.values().filter(|rows| rows.len() > 1) {
        for row in rows {
            let name = legacy
                .customers
                .iter()
                .find(|c| c.row == *row)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            add(
                customers_file,
                Some(*row),
                Severity::Warning,
                "Tekrar eden müşteri adları",
                format!("{name}: aynı ad {} satırda; bir kez aktarılır", rows.len()),
            );
        }
    }

    // Faturalar
    let sales_file = legacy.sales_file.as_str();
    let mut active_forms: HashMap<i32, Vec<u32>> = HashMap::new();
    let mut invoice_numbers: HashMap<&str, Vec<u32>> = HashMap::new();
    for sale in &legacy.sales {
        invoice_numbers
            .entry(sale.invoice_no.as_str())
            .or_default()
            .push(sale.row);
        let label = &sale.invoice_no;
        if !customer_names.contains_key(&fold(&sale.customer)) {
            add(
                sales_file,
                Some(sale.row),
                Severity::Warning,
                "Faturadaki müşteri listede yok",
                format!("{label}: {}", sale.customer),
            );
        }
        if looks_like_test(sale) {
            add(
                sales_file,
                Some(sale.row),
                Severity::Info,
                "Test faturaları",
                format!(
                    "{label}: {}{}",
                    sale.customer,
                    sale.cancel_reason
                        .as_deref()
                        .map(|r| format!(" (iptal nedeni: {r})"))
                        .unwrap_or_default()
                ),
            );
        }
        if !CURRENCIES.contains(&sale.currency.as_str()) {
            add(
                sales_file,
                Some(sale.row),
                Severity::Error,
                "Bilinmeyen para birimi",
                format!("{label}: para birimi {}", sale.currency),
            );
        }
        let computed = sale.subtotal - sale.discount + sale.vat;
        if (computed - sale.total).abs() > Decimal::new(1, 2) {
            add(
                sales_file,
                Some(sale.row),
                Severity::Warning,
                "Toplamı tutmayan faturalar",
                format!(
                    "{label}: ara toplam − iskonto + KDV = {computed}, genel toplam {}",
                    sale.total
                ),
            );
        }
        if program_number(&sale.invoice_no).is_none() && !sale.invoice_no.starts_with("GEC-") {
            add(
                sales_file,
                Some(sale.row),
                Severity::Info,
                "Tanınmayan fatura numarası",
                format!("{label}: ne KM-yıl-sıra ne GEC-…"),
            );
        }
        match sale.form_no.as_deref() {
            None => add(
                sales_file,
                Some(sale.row),
                Severity::Warning,
                "Matbu numara sorunları",
                format!("{label}: matbu numara boş"),
            ),
            Some(text) => match form_number(text) {
                None => add(
                    sales_file,
                    Some(sale.row),
                    Severity::Warning,
                    "Matbu numara sorunları",
                    format!("{label}: matbu numara sayı değil ({text})"),
                ),
                Some(number) if !sale.cancelled => {
                    active_forms.entry(number).or_default().push(sale.row);
                }
                Some(_) => {}
            },
        }
    }
    let mut repeated: Vec<_> = active_forms
        .iter()
        .filter(|(_, rows)| rows.len() > 1)
        .collect();
    repeated.sort();
    for (number, rows) in repeated {
        add(
            sales_file,
            Some(rows[0]),
            Severity::Warning,
            "Matbu numara sorunları",
            format!(
                "matbu {number}: {} etkin faturada (satırlar {})",
                rows.len(),
                rows.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    for (number, rows) in invoice_numbers.iter().filter(|(_, rows)| rows.len() > 1) {
        add(
            sales_file,
            Some(rows[0]),
            Severity::Error,
            "Tekrar eden fatura numaraları",
            format!("{number}: {} satırda; ilki aktarılır", rows.len()),
        );
    }

    // Stok hareketleri
    let movements_file = legacy.movements_file.as_str();
    let product_codes: HashSet<String> = legacy
        .products
        .iter()
        .filter_map(|p| p.code.as_deref().map(fold))
        .collect();
    let product_names: HashSet<String> = legacy.products.iter().map(|p| fold(&p.name)).collect();
    let sale_numbers: HashSet<&str> = legacy.sales.iter().map(|s| s.invoice_no.as_str()).collect();
    for movement in &legacy.movements {
        let known = match &movement.code {
            Some(code) => product_codes.contains(&fold(code)),
            None => product_names.contains(&fold(&movement.product)),
        };
        if !known {
            add(
                movements_file,
                Some(movement.row),
                Severity::Warning,
                "Hareketteki ürün stok listesinde yok",
                format!(
                    "{} · {}",
                    movement.product,
                    movement.code.as_deref().unwrap_or("kodsuz")
                ),
            );
        }
        if !movement.quantity.fract().is_zero() {
            add(
                movements_file,
                Some(movement.row),
                Severity::Warning,
                "Ondalıklı miktar",
                format!("{}: {}", movement.product, movement.quantity),
            );
        }
        if movement.kind == MovementKind::Sale {
            match movement.invoice_ref.as_deref() {
                Some(number) if sale_numbers.contains(number) => {}
                Some(number) => add(
                    movements_file,
                    Some(movement.row),
                    Severity::Warning,
                    "Satış hareketinin faturası bulunamadı",
                    format!("{}: fatura {number} satışlarda yok", movement.product),
                ),
                None => add(
                    movements_file,
                    Some(movement.row),
                    Severity::Warning,
                    "Satış hareketinin faturası bulunamadı",
                    format!("{}: açıklamada fatura numarası yok", movement.product),
                ),
            }
        }
        if matches!(
            movement.kind,
            MovementKind::AdminFix | MovementKind::AdminDelete
        ) {
            add(
                movements_file,
                Some(movement.row),
                Severity::Info,
                "Yönetici düzeltme ve silmeleri",
                format!(
                    "{}: {} {}",
                    movement.kind.label(),
                    movement.product,
                    movement.quantity
                ),
            );
        }
        if let MovementKind::Other(kind) = &movement.kind {
            add(
                movements_file,
                Some(movement.row),
                Severity::Warning,
                "Tanınmayan hareket tipi",
                format!("{}: \"{kind}\"", movement.product),
            );
        }
    }
    issues
}

/// Ürünün her yerdeki adı: "ad · marka · kod".
pub fn product_label(name: &str, brand: Option<&str>, code: Option<&str>) -> String {
    [Some(name), brand, code]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Özet ve sorun listesi, ekrana basılacak metin.
pub fn render(legacy: &Legacy, issues: &[Issue]) -> String {
    let mut out = String::new();
    let count_by = |items: &mut dyn Iterator<Item = String>| {
        let mut map: BTreeMap<String, usize> = BTreeMap::new();
        for item in items {
            *map.entry(item).or_default() += 1;
        }
        map.into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let _ = writeln!(out, "== Özet");
    let _ = writeln!(
        out,
        "Müşteriler ({}): {} kayıt",
        legacy.customers_file,
        legacy.customers.len()
    );
    let _ = writeln!(
        out,
        "Ürünler ({}): {} kayıt; para birimi: {}",
        legacy.products_file,
        legacy.products.len(),
        count_by(
            &mut legacy
                .products
                .iter()
                .map(|p| p.currency.clone().unwrap_or_else(|| "boş".to_owned()))
        )
    );
    let active: Vec<&Sale> = legacy.sales.iter().filter(|s| !s.cancelled).collect();
    let _ = writeln!(
        out,
        "Faturalar ({}): {} kayıt; {} etkin, {} iptal; {} programda kesilmiş (KM), {} geçiş kaydı (GEC)",
        legacy.sales_file,
        legacy.sales.len(),
        active.len(),
        legacy.sales.len() - active.len(),
        legacy
            .sales
            .iter()
            .filter(|s| program_number(&s.invoice_no).is_some())
            .count(),
        legacy
            .sales
            .iter()
            .filter(|s| s.invoice_no.starts_with("GEC-"))
            .count(),
    );
    let mut totals: BTreeMap<&str, Decimal> = BTreeMap::new();
    for sale in &active {
        *totals.entry(sale.currency.as_str()).or_default() += sale.total;
    }
    let _ = writeln!(
        out,
        "  Etkin faturaların genel toplamı: {}",
        totals
            .iter()
            .map(|(currency, total)| format!(
                "{} {currency}",
                dirhem_domain::format::decimal(*total, 2)
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let (Some(first), Some(last)) = (
        legacy.sales.iter().map(|s| s.date).min(),
        legacy.sales.iter().map(|s| s.date).max(),
    ) {
        let _ = writeln!(
            out,
            "  Tarih aralığı: {} – {}",
            dirhem_domain::format::date(first),
            dirhem_domain::format::date(last)
        );
    }
    let mut by_year: BTreeMap<i32, i32> = BTreeMap::new();
    for (year, number) in legacy
        .sales
        .iter()
        .filter_map(|s| program_number(&s.invoice_no))
    {
        let last = by_year.entry(year).or_default();
        *last = (*last).max(number);
    }
    for (year, number) in &by_year {
        let _ = writeln!(
            out,
            "  Son program numarası {year}: KM-{year}-{number:05}; program KM-{year}-{:05} ile devam eder",
            number + 1
        );
    }
    if let Some(max) = legacy
        .sales
        .iter()
        .filter_map(|s| s.form_no.as_deref().and_then(form_number))
        .max()
    {
        let _ = writeln!(
            out,
            "  En büyük matbu numara: {max} (devralınacak numarayı onaylayın)"
        );
    }
    let _ = writeln!(
        out,
        "Stok hareketleri ({}): {} kayıt; {}",
        legacy.movements_file,
        legacy.movements.len(),
        count_by(&mut legacy.movements.iter().map(|m| m.kind.label().to_owned()))
    );
    let _ = writeln!(
        out,
        "Kalem fiyatı: dosyalarda yok; müşteri fiyatları boş başlar, kalemler fiyatsız arşivlenir."
    );

    let errors = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    let warnings = issues
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .count();
    let infos = issues.len() - errors - warnings;
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "== Sorunlar: {errors} hata, {warnings} uyarı, {infos} bilgi"
    );
    let mut categories: Vec<&'static str> = Vec::new();
    for issue in issues {
        if !categories.contains(&issue.category) {
            categories.push(issue.category);
        }
    }
    // Önce hatalar, sonra uyarılar, en son bilgiler.
    categories.sort_by_key(|category| {
        std::cmp::Reverse(
            issues
                .iter()
                .filter(|i| i.category == *category)
                .map(|i| i.severity)
                .max(),
        )
    });
    for category in categories {
        let items: Vec<&Issue> = issues.iter().filter(|i| i.category == category).collect();
        let _ = writeln!(out);
        let _ = writeln!(out, "-- {category} ({})", items.len());
        for issue in items {
            let mark = match issue.severity {
                Severity::Error => "HATA ",
                Severity::Warning => "uyarı",
                Severity::Info => "bilgi",
            };
            let row = issue
                .row
                .map_or_else(String::new, |r| format!(" satır {r}"));
            let _ = writeln!(out, "  [{mark}] {}{row}: {}", issue.file, issue.message);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_numbers_are_parsed() {
        assert_eq!(program_number("KM-2026-00235"), Some((2026, 235)));
        assert_eq!(program_number("GEC-20251017-0001"), None);
        assert_eq!(program_number("KM-26-1"), None);
        assert_eq!(form_number(" 412 "), Some(412));
        assert_eq!(form_number("A412"), None);
        assert_eq!(form_number("0"), None);
    }
}
