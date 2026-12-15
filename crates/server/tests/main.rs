//! Sunucunun API testleri: tek test ikilisi. Her dosya bir modüldür; ortak yardımcılar
//! `common` ve `one_month` modüllerindedir.
//!
//! Dosya başına ayrı ikili her biri yüzlerce MB tutuyordu (sunucunun tamamı her birine
//! bağlanıyor); 47 ikili ~17 GB demekti. Bu yüzden `Cargo.toml`'da `autotests = false`.
//! Yeni test dosyası buraya `mod` olarak yazılır; yazılmazsa aşağıdaki test uyarır.
//!
//! Tek dosyanın testleri: `cargo test --test sunucu payments::`

mod common;
mod one_month;

mod api;
mod attachments;
mod audit;
mod auth;
mod backup;
mod cash;
mod delivery;
mod e_invoice;
mod erase;
mod expenses;
mod failures;
mod fixed_assets;
mod imports;
mod incoming;
mod legacy;
mod loans;
mod money_accounts;
mod month_end;
mod old_program;
mod onboarding;
mod opening;
mod parties;
mod payments;
mod payroll;
mod print;
mod production;
mod products;
mod purchases;
mod quotes;
mod rates;
mod recurring_expenses;
mod reminders;
mod reports;
mod reports_accounting;
mod reports_cash;
mod reports_profit;
mod reports_sales;
mod reports_stock;
mod revaluation;
mod sales;
mod scenario;
mod schema;
mod settings;
mod stock;
mod stock_ops;
mod transfer;
mod update;
mod users;
mod weekly;
mod year_end;

/// `tests/` altındaki her `.rs` dosyası burada modül olmalıdır: `autotests = false` olduğu için
/// yazılmayan dosyanın testleri sessizce koşmaz.
#[test]
fn every_test_file_is_a_module() {
    let main = include_str!("main.rs");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut missing: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .filter_map(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
        .filter(|name| name != "main" && !main.contains(&format!("\nmod {name};\n")))
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "tests/main.rs'te modül olarak yazılmayan dosyalar: {missing:?}"
    );
}
