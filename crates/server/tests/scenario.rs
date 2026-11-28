//! "Bir ay" senaryosu (Faz 2 bölüm 5): veriyi `one_month` kurar (gün gün tablo orada); burada
//! kâr, KDV, cari bakiyeler ve parti stokları elle hesaplanan değerlerle karşılaştırılır.

mod common;
mod one_month;

use dirhem_api_types::VatReport;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use uuid::Uuid;

use one_month::OneMonth;

async fn totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id
          GROUP BY a.code HAVING sum(l.debit_try - l.credit_try) <> 0 ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_month_of_work_adds_up(db: PgPool) {
    let OneMonth { admin, k1, k2, .. } = one_month::build(&db).await;
    // --- Sonuçlar ---
    assert_eq!(
        totals(&db).await,
        [
            // Banka: 240.000 − 48.000 + 50.000 (1.000 × 50) + 45.390 (890 × 51)
            ("102.01".to_owned(), dec!(287390)),
            // K1 ilk fatura kapandı, ikinci 168 EUR × 50 açık; K2 3.480 TL açık.
            ("120".to_owned(), dec!(11880)),
            // Mal: 81.600 + 50.000 + 5.000 − 66.200 − 9.600 − 1.200
            ("153".to_owned(), dec!(59600)),
            ("197".to_owned(), dec!(1200)),
            // Gümrükçüye 5.000 TL borç.
            ("320".to_owned(), dec!(-5000)),
            // KDV: 4.500 + 400 + 480
            ("391".to_owned(), dec!(-5380)),
            // Açılış: 81.600 + 240.000
            ("500".to_owned(), dec!(-321600)),
            // Satış: 90.000 + 8.000 + 3.000
            ("600".to_owned(), dec!(-101000)),
            // Satılan malın maliyeti: 59.000 + 4.800 + 2.400
            ("621".to_owned(), dec!(66200)),
            // Kur farkı: avans 2.000 + çek 890
            ("646".to_owned(), dec!(-2890)),
            ("689".to_owned(), dec!(9600)),
        ]
    );
    // EUR kârı: gelir 1.800 + 160 + 60, maliyet 1.220 + 100 + 50.
    let (revenue_eur, cogs_eur): (Decimal, Decimal) = sqlx::query_as(
        "SELECT sum(CASE WHEN a.code = '600' THEN l.amount_eur * sign(l.credit_try - l.debit_try) ELSE 0 END),
                sum(CASE WHEN a.code = '621' THEN l.amount_eur * sign(l.debit_try - l.credit_try) ELSE 0 END)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((revenue_eur, cogs_eur), (dec!(2020), dec!(1370)));

    // Cari bakiyeler para birimi bazında.
    let balances: Vec<(Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT party_id, currency, balance FROM party_balances
          WHERE account_id = (SELECT account_id FROM posting_rules WHERE rule_key = 'sales.receivable')
            AND balance <> 0 ORDER BY currency",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        balances,
        [
            (k1, "EUR".to_owned(), dec!(168)),
            (k2, "TRY".to_owned(), dec!(3480))
        ]
    );

    // KDV dökümü yevmiyeyle aynı.
    let vat: VatReport = admin
        .get("/api/v1/reports/vat?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    assert_eq!(vat.output_total_try, dec!(5380));
    assert_eq!(vat.payable_try, dec!(5380));

    // Parti stokları.
    let stock: Vec<(String, i32)> = sqlx::query_as(
        "SELECT p.code, sum(b.quantity)::int FROM lots l JOIN lot_balances b ON b.lot_id = l.id
           JOIN products p ON p.id = l.product_id GROUP BY p.code ORDER BY p.code",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        stock,
        [
            ("A".to_owned(), 8),
            ("B".to_owned(), 13),
            ("C".to_owned(), 0)
        ]
    );
}
