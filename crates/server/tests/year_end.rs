//! Yıl sonu kapanışı (Faz 5 3.5): "bir ay" senaryosu yıl sonuna ve yeni yılın ilk ayına uzatılır.
//!
//! Kurlar: Kasım `one_month`'taki gibi (30 Kasım 51), Aralık 52, Ocak 2027 53.
//!
//! | Gün | İş | Beklenen |
//! |---|---|---|
//! | 30.11 | Kur değerlemesi (51) | 646 A 13.168, 656 B 100; ters kaydı 01.12 |
//! | 31.12 | Kur değerlemesi (52): banka 5.890 EUR, K1 168 EUR, gümrükçü −100 EUR | 102.01 +18.890, 120 +336, 320 −200: 646 A 19.226, 656 B 200; ters kaydı 01.01 |
//! | 31.12 | Kapanış: 600 101.000, 646 22.116 gelir; 621 66.200, 656 200, 689 9.600 gider | 690 üzerinden 590'a 47.116 kâr |
//! | 05.01 | K1 168 EUR öder (53); fatura 50 kuruyla 8.400 TL | 646 A 504 (değerlemesiz durumla aynı) |
//! | 06.01 | K2'ye 1 B × 1.500 TL + %16 | KM-2027-00001; 600 1.500, 391 240, 621 1.200 |
//!
//! Devir (31.12 akşamı, kapanış sonrası): 102.01 306.280, 120 12.216 (K1 8.736 + K2 3.480),
//! 153 59.600, 197 1.200, 320 −5.200, 391 −5.380, 500 −321.600, 590 −47.116.

use crate::common;
use crate::one_month;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{Client, Reply};
use dirhem_api_types::*;
use dirhem_domain::Currency;
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use rust_decimal::{Decimal, dec};
use serde::Serialize;
use sqlx::PgPool;
use time::{Date, Month};
use tower::ServiceExt;
use uuid::Uuid;

use one_month::{OneMonth, day};

fn date(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

fn ok<T: serde::de::DeserializeOwned>(reply: Reply) -> T {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Test ortamının sunucusu: yıl bitmeden kapanış (deneme) yalnızca orada yapılabilir. Aynı
/// oturum, test ortamının çerez adıyla.
struct TestEnv {
    db: PgPool,
    cookie: String,
}

impl TestEnv {
    fn of(db: &PgPool, client: &Client) -> Self {
        let (_, token) = client.cookie().split_once('=').unwrap();
        Self {
            db: db.clone(),
            cookie: format!("dirhem_test_session={token}"),
        }
    }

    async fn send(&self, request: axum::http::request::Builder, body: Body) -> Reply {
        let response = app(AppState::new(self.db.clone()).with_environment(Environment::Test))
            .oneshot(
                request
                    .header(header::COOKIE, &self.cookie)
                    .body(body)
                    .unwrap(),
            )
            .await
            .unwrap();
        Reply {
            status: response.status(),
            headers: response.headers().clone(),
            body: response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        }
    }

    async fn get(&self, uri: &str) -> Reply {
        self.send(Request::get(uri), Body::empty()).await
    }

    async fn post<T: Serialize>(&self, uri: &str, body: &T) -> Reply {
        let request = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
        self.send(request, Body::from(serde_json::to_vec(body).unwrap()))
            .await
    }
}

async fn balance_on(db: &PgPool, code: &str, on: Date) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(l.debit_try - l.credit_try), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE a.code = $1 AND e.entry_date <= $2",
    )
    .bind(code)
    .bind(on)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn rates(db: &PgPool, from: &str, to: &str, rate: Decimal) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', $3, 'tcmb' FROM generate_series($1::date, $2::date, '1 day') d",
    )
    .bind(from)
    .bind(to)
    .bind(rate)
    .execute(db)
    .await
    .unwrap();
}

fn number(cell: &Cell) -> Decimal {
    cell.number().unwrap_or_default()
}

fn row<'a>(table: &'a ReportTable, code: &str) -> Option<&'a Row> {
    table.rows.iter().find(|r| r.cells[0].label() == Some(code))
}

/// Mizan satırının devri ve bakiyesi: borç artı, alacak eksi.
fn mizan(table: &ReportTable, code: &str) -> (Decimal, Decimal) {
    let r = row(table, code).unwrap_or_else(|| panic!("{code} satırı yok: {:#?}", table.rows));
    (
        number(&r.cells[2]) - number(&r.cells[3]),
        number(&r.cells[6]) - number(&r.cells[7]),
    )
}

async fn trial_balance(client: &Client, from: &str, to: &str) -> ReportTable {
    ok(client
        .get(&format!(
            "/api/v1/reports/trial-balance?from={from}&to={to}"
        ))
        .await)
}

async fn pay_in(admin: &Client, party: Uuid, bank: Uuid, on: Date, invoice: Uuid) {
    let id = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{id}"),
            &PaymentInput {
                direction: PaymentDirection::In,
                party_id: party,
                payment_date: on,
                method: PaymentMethod::Transfer,
                money_account_id: Some(bank),
                cheque: None,
                currency: Currency::Eur,
                amount: dec!(168),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: vec![AllocationInput {
                    id: None,
                    document_id: invoice,
                    settled_amount: dec!(168),
                }],
            },
        )
        .await);
    let _: Payment = ok(admin
        .post(
            &format!("/api/v1/payments/{id}/post"),
            &serde_json::json!({}),
        )
        .await);
}

/// K2'ye 1 B × 1.500 TL + %16 satar; kesilen faturayı (ya da reddi) döndürür.
async fn sell_b(admin: &Client, k2: Uuid, b: Uuid, on: Date) -> Reply {
    let id = Uuid::now_v7();
    let draft = admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: k2,
                invoice_date: on,
                due_date: None,
                currency: Currency::Try,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: b,
                    description: "B".to_owned(),
                    quantity: 1,
                    unit_price: dec!(1500),
                    discount_percent: Decimal::ZERO,
                    vat_percent: dec!(16),
                    lots: Vec::new(),
                }],
            },
        )
        .await;
    if !draft.status.is_success() {
        return draft;
    }
    let preview: PostPreview = ok(admin
        .get(&format!("/api/v1/sales-invoices/{id}/preview"))
        .await);
    admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no: preview.suggested_form_no,
                pending: Vec::new(),
            },
        )
        .await
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_year_of_work_closes_and_the_next_year_carries_on(db: PgPool) {
    let OneMonth {
        admin,
        k1,
        k2,
        broker,
        b,
        bank,
        ..
    } = one_month::build(&db).await;
    sqlx::query("INSERT INTO company_settings (legal_name) VALUES ('Deneme Firma')")
        .execute(&db)
        .await
        .unwrap();
    rates(&db, "2026-12-01", "2026-12-31", dec!(52)).await;
    rates(&db, "2027-01-01", "2027-01-31", dec!(53)).await;
    let year_end = date(2026, Month::December, 31);
    let new_year = date(2027, Month::January, 1);

    // --- Kur değerlemeleri: 30 Kasım ve 31 Aralık ---
    let _: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    let december: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: year_end },
        )
        .await);
    assert_eq!(
        (december.gain_try, december.loss_try),
        (dec!(19226), dec!(200))
    );
    assert_eq!(december.reversal_date, new_year);

    // --- Kapanış önizlemesi ---
    // Canlı ortamda bitmemiş yıl kapatılmaz (bu yıl her zaman bitmemiştir).
    let this_year: i32 = sqlx::query_scalar("SELECT extract(year FROM current_date)::int")
        .fetch_one(&db)
        .await
        .unwrap();
    let live: YearEndPreview = ok(admin
        .get(&format!("/api/v1/period-end/year-end?year={this_year}"))
        .await);
    assert!(
        live.problems.iter().any(|p| p.contains("henüz bitmedi")),
        "{:?}",
        live.problems
    );
    let refused = admin
        .post(
            "/api/v1/period-end/year-end",
            &YearEndInput { year: this_year },
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);

    let test_env = TestEnv::of(&db, &admin);
    // Sıra: 2027'den önce 2026 kapanır; kaydı olmayan yıl kapatılmaz.
    let later: YearEndPreview = ok(test_env.get("/api/v1/period-end/year-end?year=2027").await);
    assert!(
        later
            .problems
            .contains(&"Önce 2026 yılı kapatılmalı.".to_owned()),
        "{:?}",
        later.problems
    );
    // Kaydı olmayan yıl: sorun değil bilgidir (sorunlar listesine girmez, sayfa kırmızı
    // göstermez); yine de kapatılamaz.
    let empty: YearEndPreview = ok(test_env.get("/api/v1/period-end/year-end?year=2025").await);
    assert_eq!(
        empty.nothing_to_do.as_deref(),
        Some("2025 yılında kayıt yok; kapatılacak bir şey yok.")
    );
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    let refused = test_env
        .post("/api/v1/period-end/year-end", &YearEndInput { year: 2025 })
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        String::from_utf8_lossy(&refused.body).contains("kapatılacak bir şey yok"),
        "{}",
        String::from_utf8_lossy(&refused.body)
    );

    let preview: YearEndPreview = ok(test_env.get("/api/v1/period-end/year-end?year=2026").await);
    assert!(preview.problems.is_empty(), "{:?}", preview.problems);
    assert_eq!(preview.nothing_to_do, None);
    assert_eq!(
        (preview.closing_date, preview.opening_date),
        (year_end, new_year)
    );
    let closed_accounts: Vec<(String, Decimal)> = preview
        .accounts
        .iter()
        .map(|a| (a.code.clone(), a.balance_try))
        .collect();
    assert_eq!(
        closed_accounts,
        [
            ("600".to_owned(), dec!(-101000)),
            ("621".to_owned(), dec!(66200)),
            // 2.890 + 13.168 − 13.168 + 19.226
            ("646".to_owned(), dec!(-22116)),
            // 100 − 100 + 200
            ("656".to_owned(), dec!(200)),
            ("689".to_owned(), dec!(9600)),
        ]
    );
    assert_eq!(
        (preview.income_try, preview.expense_try, preview.net_try),
        (dec!(123116), dec!(76000), dec!(47116))
    );
    assert_eq!(preview.result_account, "590 Dönem Net Kârı");
    // Yeni yılın ilk günü kâr geçmiş yıllara devreder.
    assert_eq!(
        preview.carry_forward,
        ["590 Dönem Net Kârı → 570 Geçmiş Yıllar Kârları: 47.116,00 TL"]
    );
    // Devreden bakiyeler cari, para birimi ve döviz tutarıyla; 590 kapanış sonrası hâliyle.
    let carried = |code: &str, party: Option<Uuid>| {
        preview
            .carried
            .iter()
            .find(|c| c.code == code && c.party_id == party)
            .map(|c| (c.currency, c.balance, c.balance_try))
            .unwrap_or_else(|| panic!("{code} devri yok: {:#?}", preview.carried))
    };
    assert_eq!(
        carried("102.01", None),
        (Currency::Eur, dec!(5890), dec!(306280))
    );
    assert_eq!(
        carried("120", Some(k1)),
        (Currency::Eur, dec!(168), dec!(8736))
    );
    assert_eq!(
        carried("120", Some(k2)),
        (Currency::Try, dec!(3480), dec!(3480))
    );
    assert_eq!(
        carried("320", Some(broker)),
        (Currency::Eur, dec!(-100), dec!(-5200))
    );
    assert_eq!(
        carried("590", None),
        (Currency::Try, dec!(-47116), dec!(-47116))
    );
    assert!(preview.carried.iter().all(|c| !c.code.starts_with('6')));
    let carried_total: Decimal = preview.carried.iter().map(|c| c.balance_try).sum();
    assert_eq!(carried_total, Decimal::ZERO);

    // Çalışan kapanışı yapamaz.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let employee_env = TestEnv::of(&db, &employee);
    assert_eq!(
        employee_env
            .post("/api/v1/period-end/year-end", &YearEndInput { year: 2026 })
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // --- Kapanış ---
    let closed: YearEndPreview = ok(test_env
        .post("/api/v1/period-end/year-end", &YearEndInput { year: 2026 })
        .await);
    let record = closed.closed.expect("kapanış kaydı");
    assert_eq!(
        (record.income_try, record.expense_try, record.net_try),
        (dec!(123116), dec!(76000), dec!(47116))
    );
    assert_eq!(record.created_by, "ali");
    // Kapanmış yılın önizlemesi kapatılan hesapları ve aynı devri gösterir.
    assert_eq!(closed.accounts.len(), 5);
    assert_eq!(closed.carried, preview.carried);
    assert_eq!(
        test_env
            .post("/api/v1/period-end/year-end", &YearEndInput { year: 2026 })
            .await
            .status,
        StatusCode::CONFLICT
    );

    // Gelir ve gider sıfır; kâr 590'da; 690 ve 692 sıfır.
    for code in ["600", "621", "646", "656", "689", "690", "692"] {
        assert_eq!(
            balance_on(&db, code, year_end).await,
            Decimal::ZERO,
            "{code}"
        );
    }
    assert_eq!(balance_on(&db, "590", year_end).await, dec!(-47116));
    // 01.01.2027: 590 → 570 (590 yalnız dönemin kârıdır).
    let new_year = date(2027, Month::January, 1);
    assert_eq!(balance_on(&db, "590", new_year).await, Decimal::ZERO);
    assert_eq!(balance_on(&db, "570", new_year).await, dec!(-47116));
    let carry: Vec<(Date, String)> = sqlx::query_as(
        "SELECT entry_date, description FROM journal_entries WHERE source_type = 'year_end_carry'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        carry,
        [(
            new_year,
            "2026 yılının sonucu geçmiş yıllar hesabına".to_owned()
        )]
    );
    assert_eq!(closed.carry_forward, preview.carry_forward);
    let entries: Vec<(Date, String)> = sqlx::query_as(
        "SELECT entry_date, description FROM journal_entries
          WHERE source_type = 'year_end_close' ORDER BY entry_no",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        entries,
        [
            (
                year_end,
                "2026 yıl sonu: gelir ve gider hesaplarının kapanışı".to_owned()
            ),
            (
                year_end,
                "2026 yıl sonu: dönem kârı 692 Dönem Net Kârı veya Zararı hesabına".to_owned()
            ),
            (
                year_end,
                "2026 yıl sonu: dönem net kârı 590 Dönem Net Kârı hesabına".to_owned()
            ),
        ]
    );

    // Yıl kilitlendi; yeni yılın serisi kapanan yılın önekiyle 1'den.
    let settings: Settings = ok(admin.get("/api/v1/settings").await);
    assert_eq!(settings.period_lock_date, Some(year_end));
    let series: Option<(String, i32)> = sqlx::query_as(
        "SELECT prefix, last_number FROM document_series
          WHERE doc_type = 'sales_invoice' AND year = 2027",
    )
    .fetch_optional(&db)
    .await
    .unwrap();
    assert_eq!(series, Some(("KM".to_owned(), 0)));

    // --- Kapanan yıla kayıt atılamaz ---
    let late = sell_b(&admin, k2, b, date(2026, Month::December, 20)).await;
    assert_eq!(
        late.status,
        StatusCode::CONFLICT,
        "{}",
        String::from_utf8_lossy(&late.body)
    );
    for lock in [Some(date(2026, Month::December, 30)), None] {
        let reply = admin
            .put(
                "/api/v1/settings/period-lock",
                &PeriodLock { lock_date: lock },
            )
            .await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{lock:?}");
    }
    // Kilit elle kaldırılsa da veritabanı kapanan yıla kayıt almaz.
    sqlx::query("UPDATE company_settings SET period_lock_date = NULL")
        .execute(&db)
        .await
        .unwrap();
    let mut tx = db.begin().await.unwrap();
    let refused = sqlx::query(
        "INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description,
                                      source_type, source_id, created_by)
         VALUES ($1, 2026, 9999, '2026-12-15', 'Geç kayıt', 'test', $1,
                 (SELECT id FROM users LIMIT 1))",
    )
    .bind(Uuid::now_v7())
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        refused
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("DH003")
    );
    drop(tx);
    sqlx::query("UPDATE company_settings SET period_lock_date = '2026-12-31'")
        .execute(&db)
        .await
        .unwrap();

    // --- Yeni yıl ---
    let invoice: Uuid = sqlx::query_scalar(
        "SELECT id FROM sales_invoices
          WHERE customer_id = $1 AND status = 'posted' AND gross_amount = 168",
    )
    .bind(k1)
    .fetch_one(&db)
    .await
    .unwrap();
    // Açık kalem yıl dönümünde değişmedi: 168 EUR, belgenin kendi değeriyle.
    let open: Vec<OpenItem> = ok(admin
        .get(&format!(
            "/api/v1/open-items?direction=receivable&party_id={k1}"
        ))
        .await);
    assert_eq!(open.len(), 1);
    assert_eq!(
        (open[0].document_id, open[0].open_amount),
        (invoice, dec!(168))
    );
    pay_in(&admin, k1, bank, date(2027, Month::January, 5), invoice).await;
    let sale: SalesInvoice = ok(sell_b(&admin, k2, b, date(2027, Month::January, 6)).await);
    assert_eq!(sale.invoice_no.as_deref(), Some("KM-2027-00001"));

    // Ocak mizanı: devir kapanış sonrası bakiyeler; gelir ve gider yalnızca Ocak'ınki.
    let january = trial_balance(&admin, "2027-01-01", "2027-01-31").await;
    for (code, opening, closing) in [
        // − ters kayıt 18.890 + tahsilat 168 × 53
        ("102.01", dec!(306280), dec!(296294)),
        // K1: − ters kayıt 336 − tahsilat 8.400; K2: + 1.740
        ("120", dec!(12216), dec!(5220)),
        ("153", dec!(59600), dec!(58400)),
        ("197", dec!(1200), dec!(1200)),
        ("320", dec!(-5200), dec!(-5000)),
        ("391", dec!(-5380), dec!(-5620)),
        ("500", dec!(-321600), dec!(-321600)),
        // 01.01 devri: 590 → 570.
        ("570", dec!(0), dec!(-47116)),
        ("590", dec!(-47116), dec!(0)),
        ("600", dec!(0), dec!(-1500)),
        ("621", dec!(0), dec!(1200)),
        // ters kayıt 19.226 − tahsilatın kur farkı 504
        ("646", dec!(0), dec!(18722)),
        ("656", dec!(0), dec!(-200)),
    ] {
        assert_eq!(mizan(&january, code), (opening, closing), "{code}");
    }
    assert!(row(&january, "690").is_none());
    let totals: Vec<Decimal> = january
        .totals
        .as_ref()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    assert_eq!((totals[2], totals[3]), (dec!(379296), dec!(379296)));
    assert_eq!((totals[6], totals[7]), (dec!(381036), dec!(381036)));

    // 2026 mizanı kapanış öncesi: gelir ve gider yerinde, 590 yok, not düşülmüş.
    let year = trial_balance(&admin, "2026-01-01", "2026-12-31").await;
    assert_eq!(mizan(&year, "600").1, dec!(-101000));
    assert_eq!(mizan(&year, "646").1, dec!(-22116));
    assert_eq!(mizan(&year, "102.01").1, dec!(306280));
    assert!(row(&year, "590").is_none());
    assert!(
        year.notes
            .iter()
            .any(|n| n.contains("kapanış öncesi mizan"))
    );

    // Ekstreler: devir 31.12 bakiyesi, kur değerlemesi satırı yok.
    let k2_statement: Statement = ok(admin
        .get(&format!(
            "/api/v1/parties/{k2}/statement?currency=TRY&from=2027-01-01&to=2027-01-31"
        ))
        .await);
    assert_eq!(
        (
            k2_statement.opening_balance,
            k2_statement.lines.len(),
            k2_statement.closing_balance
        ),
        (dec!(3480), 1, dec!(5220))
    );
    let k1_statement: Statement = ok(admin
        .get(&format!(
            "/api/v1/parties/{k1}/statement?currency=EUR&from=2027-01-01"
        ))
        .await);
    assert_eq!(k1_statement.opening_balance, dec!(168));
    assert_eq!(k1_statement.closing_balance, Decimal::ZERO);
    assert!(
        k1_statement
            .lines
            .iter()
            .all(|l| l.source_type != "fx_revaluation"),
        "{:#?}",
        k1_statement.lines
    );

    // Parti maliyetleri bozulmadı: 153 = kalan miktar × partinin birim maliyeti.
    let lots: Decimal = sqlx::query_scalar(
        "SELECT sum(b.quantity * l.unit_cost_try) FROM lot_balances b JOIN lots l ON l.id = b.lot_id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(lots, dec!(58400));

    // Değişiklik geçmişi.
    let audit: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, summary FROM audit_log WHERE entity_type = 'year_end_closing'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        audit,
        [(
            "close".to_owned(),
            "2026 yılı kapatıldı: gelir 123.116,00 TL, gider 76.000,00 TL, dönem kârı \
             47.116,00 TL (590 Dönem Net Kârı). Dönem kilidi: yok → 31.12.2026"
                .to_owned()
        )]
    );
}

/// Yevmiye satırı: hesap kodu, borç, alacak (TL).
type LedgerLine = (String, Decimal, Decimal);

/// KKTC Tek Düzen Hesap Planı, 7/A seçeneği: 7 grubunda toplanan gider (kira, 770) yıl sonunda
/// 771 Yansıtma'nın alacağı karşılığında 632'ye aktarılır, 7 grubu kendi içinde kapanır; sonuç
/// 690'dan 692 üzerinden 590'a gider.
#[sqlx::test(migrations = "../../migrations")]
async fn costs_in_group_7_reach_the_income_statement_at_year_end(db: PgPool) {
    let OneMonth { admin, bank, .. } = one_month::build(&db).await;
    sqlx::query("INSERT INTO company_settings (legal_name) VALUES ('Deneme Firma')")
        .execute(&db)
        .await
        .unwrap();
    rates(&db, "2026-12-01", "2026-12-31", dec!(52)).await;
    let year_end = date(2026, Month::December, 31);
    let test_env = TestEnv::of(&db, &admin);
    let before: YearEndPreview = ok(test_env.get("/api/v1/period-end/year-end?year=2026").await);

    // Kira 100 EUR, EUR bankadan, kur 52: 770 borç 5.200.
    let rent: Uuid = sqlx::query_scalar("SELECT id FROM expense_categories WHERE name = 'Kira'")
        .fetch_one(&db)
        .await
        .unwrap();
    let expense: Expense = ok(admin
        .put(
            &format!("/api/v1/expenses/{}", Uuid::now_v7()),
            &ExpenseInput {
                expense_date: date(2026, Month::December, 15),
                category_id: rent,
                description: "Aralık kirası".to_owned(),
                document_no: None,
                payee_id: None,
                money_account_id: Some(bank),
                currency: Currency::Eur,
                net_amount: dec!(100),
                vat_percent: Decimal::ZERO,
                vat_amount: None,
                vat_deductible: true,
                notes: None,
                employee_id: None,
            },
        )
        .await);
    assert_eq!(expense.gross_try, dec!(5200));
    assert_eq!(
        balance_on(&db, "770", year_end).await,
        dec!(5200),
        "kira 770'te"
    );

    let preview: YearEndPreview = ok(test_env.get("/api/v1/period-end/year-end?year=2026").await);
    assert!(preview.problems.is_empty(), "{:?}", preview.problems);
    assert!(
        preview
            .accounts
            .iter()
            .any(|a| a.code == "770" && a.balance_try == dec!(5200))
    );
    assert_eq!(preview.expense_try, before.expense_try + dec!(5200));
    assert_eq!(preview.net_try, before.net_try - dec!(5200));

    let closed: YearEndPreview = ok(test_env
        .post("/api/v1/period-end/year-end", &YearEndInput { year: 2026 })
        .await);
    let record = closed.closed.expect("kapanış kaydı");
    assert_eq!(record.net_try, preview.net_try);

    let entries: Vec<(String, Vec<LedgerLine>)> = {
        let heads: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, description FROM journal_entries
              WHERE source_type = 'year_end_close' ORDER BY entry_no",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        let mut out = Vec::new();
        for (id, description) in heads {
            let lines: Vec<LedgerLine> = sqlx::query_as(
                "SELECT a.code, l.debit_try, l.credit_try FROM journal_lines l
                   JOIN accounts a ON a.id = l.account_id
                  WHERE l.entry_id = $1 ORDER BY l.line_no",
            )
            .bind(id)
            .fetch_all(&db)
            .await
            .unwrap();
            out.push((description, lines));
        }
        out
    };
    let descriptions: Vec<&str> = entries.iter().map(|(d, _)| d.as_str()).collect();
    assert_eq!(
        descriptions,
        [
            "2026 yıl sonu: 7 grubu giderlerinin gelir tablosuna yansıtılması",
            "2026 yıl sonu: 7 grubu hesaplarının kapanışı",
            "2026 yıl sonu: gelir ve gider hesaplarının kapanışı",
            "2026 yıl sonu: dönem kârı 692 Dönem Net Kârı veya Zararı hesabına",
            "2026 yıl sonu: dönem net kârı 590 Dönem Net Kârı hesabına",
        ]
    );
    assert_eq!(
        entries[0].1,
        [
            ("632".to_owned(), dec!(5200), dec!(0)),
            ("771".to_owned(), dec!(0), dec!(5200)),
        ]
    );
    assert_eq!(
        entries[1].1,
        [
            ("771".to_owned(), dec!(5200), dec!(0)),
            ("770".to_owned(), dec!(0), dec!(5200)),
        ]
    );
    assert!(
        entries[2]
            .1
            .contains(&("632".to_owned(), dec!(0), dec!(5200)))
    );
    for code in ["632", "690", "692", "770", "771"] {
        assert_eq!(
            balance_on(&db, code, year_end).await,
            Decimal::ZERO,
            "{code}"
        );
    }
    assert_eq!(balance_on(&db, "590", year_end).await, -preview.net_try);

    // Kâr/zarar raporu kapanış fişlerini saymaz: kira faaliyet giderlerinde, bir kez.
    let profit: ReportTable = ok(admin
        .get("/api/v1/reports/profit-loss?from=2026-12-01&to=2026-12-31&currency=TRY")
        .await);
    let rent_rows: Vec<&Row> = profit
        .rows
        .iter()
        .filter(|r| {
            r.cells[0]
                .label()
                .is_some_and(|l| l.starts_with("770") || l.starts_with("632"))
        })
        .collect();
    assert_eq!(rent_rows.len(), 1, "{:#?}", profit.rows);
    assert_eq!(number(&rent_rows[0].cells[1]), dec!(-5200));
}
