//! Dönem sonu kur değerlemesi (Faz 5 3.3): "bir ay" senaryosunun 30 Kasım bakiyeleri, kur 51.
//!
//! | Bakiye | Döviz | Defterde | 51 ile | Fark |
//! |---|---:|---:|---:|---:|
//! | 102.01 Banka EUR | 5.890 | 287.390 | 300.390 | +13.000 (646) |
//! | 120 K1 | 168 | 8.400 | 8.568 | +168 (646) |
//! | 320 Gümrükçü | −100 | −5.000 | −5.100 | −100 (656) |
//!
//! K2'nin TL bakiyesi, stok (153), KDV (391) ve avans (159) değerlenmez.

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::*;
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

use one_month::{OneMonth, day};

fn december(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::December, day).unwrap()
}

fn ok<T: serde::de::DeserializeOwned>(reply: common::Reply) -> T {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Hesabın (kodu bu önekle başlayan hesapların) gün akşamı TL bakiyesi; borç artı.
async fn balance_on(db: &PgPool, code: &str, date: Date) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(l.debit_try - l.credit_try), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE a.code = $1 AND e.entry_date <= $2",
    )
    .bind(code)
    .bind(date)
    .fetch_one(db)
    .await
    .unwrap()
}

/// Carinin hesaptaki TL ve döviz bakiyesi.
async fn party_on(db: &PgPool, code: &str, party: Uuid, date: Date) -> (Decimal, Decimal) {
    sqlx::query_as(
        "SELECT coalesce(sum(l.debit_try - l.credit_try), 0),
                coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE a.code = $1 AND l.party_id = $2 AND e.entry_date <= $3",
    )
    .bind(code)
    .bind(party)
    .bind(date)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn configure(db: &PgPool) {
    sqlx::query("INSERT INTO company_settings (legal_name) VALUES ('Deneme Firma')")
        .execute(db)
        .await
        .unwrap();
}

async fn december_rates(db: &PgPool, rate: Decimal) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', $1, 'tcmb'
           FROM generate_series('2026-12-01'::date, '2026-12-31'::date, '1 day') d",
    )
    .bind(rate)
    .execute(db)
    .await
    .unwrap();
}

async fn preview(admin: &Client, date: &str) -> RevaluationPreview {
    ok(admin
        .get(&format!("/api/v1/period-end/revaluation?date={date}"))
        .await)
}

fn line<'a>(preview: &'a [RevaluationLine], code: &str) -> &'a RevaluationLine {
    preview
        .iter()
        .find(|l| l.account_code == code)
        .unwrap_or_else(|| panic!("{code} satırı yok: {preview:#?}"))
}

#[sqlx::test(migrations = "../../migrations")]
async fn month_end_revaluation_moves_only_the_lira_value(db: PgPool) {
    let OneMonth {
        admin, k1, broker, ..
    } = one_month::build(&db).await;
    let before = preview(&admin, "2026-11-30").await;
    assert!(before.problems.is_empty(), "{:?}", before.problems);
    assert_eq!(before.nothing_to_do, None);
    assert_eq!(before.reversal_date, december(1));
    assert_eq!(before.rates.len(), 1);
    assert_eq!(before.rates[0].rate, dec!(51));
    assert_eq!(before.lines.len(), 3, "{:#?}", before.lines);
    let bank = line(&before.lines, "102.01");
    assert_eq!(
        (
            bank.balance,
            bank.book_try,
            bank.target_try,
            bank.difference_try
        ),
        (dec!(5890), dec!(287390), dec!(300390), dec!(13000))
    );
    let k1_line = line(&before.lines, "120");
    assert_eq!(k1_line.party_id, Some(k1));
    assert_eq!(k1_line.party_name.as_deref(), Some("K1 Tüp Bebek"));
    assert_eq!(
        (k1_line.balance, k1_line.book_try, k1_line.difference_try),
        (dec!(168), dec!(8400), dec!(168))
    );
    let payable = line(&before.lines, "320");
    assert_eq!(payable.party_id, Some(broker));
    assert_eq!(
        (payable.balance, payable.target_try, payable.difference_try),
        (dec!(-100), dec!(-5100), dec!(-100))
    );
    assert_eq!((before.gain_try, before.loss_try), (dec!(13168), dec!(100)));

    let done: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    assert_eq!(done.lines.len(), 3);
    assert_eq!((done.gain_try, done.loss_try), (dec!(13168), dec!(100)));
    assert_eq!(done.created_by, "ali");

    // 30 Kasım akşamı: TL değerleri kurla; döviz bakiyeleri aynı.
    assert_eq!(balance_on(&db, "102.01", day(30)).await, dec!(300390));
    assert_eq!(
        balance_on(&db, "120", day(30)).await,
        dec!(11880) + dec!(168)
    );
    assert_eq!(
        party_on(&db, "120", k1, day(30)).await,
        (dec!(8568), dec!(168))
    );
    assert_eq!(
        party_on(&db, "320", broker, day(30)).await,
        (dec!(-5100), dec!(-100))
    );
    assert_eq!(
        balance_on(&db, "646", day(30)).await,
        dec!(-2890) - dec!(13168)
    );
    assert_eq!(balance_on(&db, "656", day(30)).await, dec!(100));
    // EUR raporu değişmez: değerleme satırlarının EUR karşılığı ve döviz tutarı yok.
    let (eur, own): (Decimal, Decimal) = sqlx::query_as(
        "SELECT coalesce(sum(l.amount_eur), 0), coalesce(sum(l.amount_orig) FILTER (WHERE l.currency <> 'TRY'), 0)
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE e.source_type = 'fx_revaluation'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((eur, own), (Decimal::ZERO, Decimal::ZERO));

    // 1 Aralık: ters kayıt defteri belge değerlerine döndürür.
    assert_eq!(balance_on(&db, "102.01", december(1)).await, dec!(287390));
    assert_eq!(
        party_on(&db, "120", k1, december(1)).await,
        (dec!(8400), dec!(168))
    );
    assert_eq!(balance_on(&db, "646", december(1)).await, dec!(-2890));
    assert_eq!(balance_on(&db, "656", december(1)).await, Decimal::ZERO);
    let entries: Vec<(Date, String)> = sqlx::query_as(
        "SELECT entry_date, description FROM journal_entries
          WHERE source_type = 'fx_revaluation' AND source_id = $1 ORDER BY entry_date",
    )
    .bind(done.id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        entries,
        [
            (day(30), "Kur değerlemesi · 30.11.2026".to_owned()),
            (
                december(1),
                "Kur değerlemesinin ters kaydı · 30.11.2026".to_owned()
            )
        ]
    );

    // Aynı gün ikinci kez değerlenmez; önizleme kesinleşmiş değerlemeyi gösterir.
    let again = admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let after = preview(&admin, "2026-11-30").await;
    assert_eq!(after.existing.as_ref().map(|r| r.id), Some(done.id));
    assert_eq!(after.existing.unwrap().lines.len(), 3);
    // Bakiyeler artık kurla aynı: yeni bir fark yok.
    assert!(after.lines.iter().all(|l| l.difference_try.is_zero()));

    // Liste ve değişiklik geçmişi.
    let list: Vec<Revaluation> = ok(admin.get("/api/v1/period-end/revaluations").await);
    assert_eq!(list.len(), 1);
    let audit: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, summary FROM audit_log WHERE entity_type = 'fx_revaluation'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        audit,
        [(
            "revalue".to_owned(),
            "Kur değerlemesi 30.11.2026: kâr 13.168,00 TL, zarar 100,00 TL; ters kaydı 01.12.2026"
                .to_owned()
        )]
    );
}

/// Değerleme + ters kayıt + sonraki tahsilat: toplam kur farkı değerlemesiz durumla aynı.
#[sqlx::test(migrations = "../../migrations")]
async fn a_later_collection_does_not_count_the_difference_twice(db: PgPool) {
    let OneMonth {
        admin, k1, bank, ..
    } = one_month::build(&db).await;
    december_rates(&db, dec!(52)).await;
    let _: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    // 5 Aralık: K1 168 EUR öder (kur 52); fatura 50 kuruyla 8.400 TL'de.
    let invoice: Uuid = sqlx::query_scalar(
        "SELECT id FROM sales_invoices
          WHERE customer_id = $1 AND status = 'posted' AND gross_amount = 168",
    )
    .bind(k1)
    .fetch_one(&db)
    .await
    .unwrap();
    let payment = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{payment}"),
            &PaymentInput {
                direction: PaymentDirection::In,
                party_id: k1,
                payment_date: december(5),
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
            &format!("/api/v1/payments/{payment}/post"),
            &serde_json::json!({}),
        )
        .await);
    // Kur farkı yalnızca tahsilatta: 168 × 52 − 8.400 = 336. Kasım değerlemesinin 168'i ters
    // kayıtla geri alındı; toplam 646 = 2.890 + 336, değerleme hiç yapılmamış gibi.
    assert_eq!(balance_on(&db, "646", december(31)).await, dec!(-3226));
    assert_eq!(balance_on(&db, "656", december(31)).await, Decimal::ZERO);
    assert_eq!(
        party_on(&db, "120", k1, december(31)).await,
        (Decimal::ZERO, Decimal::ZERO)
    );
    assert_eq!(
        balance_on(&db, "102.01", december(31)).await,
        dec!(287390) + dec!(8736)
    );
    // Açık kalem belgenin kendi değeriyle kapandı: kalan yok.
    let open: Vec<OpenItem> = ok(admin
        .get(&format!(
            "/api/v1/open-items?direction=receivable&party_id={k1}"
        ))
        .await);
    assert!(open.is_empty(), "{open:#?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_locked_period_and_an_employee_are_refused(db: PgPool) {
    let OneMonth { admin, .. } = one_month::build(&db).await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    for uri in [
        "/api/v1/period-end/revaluation?date=2026-11-30",
        "/api/v1/period-end/revaluations",
        "/api/v1/period-end/settings",
        "/api/v1/period-end/year-end?year=2026",
    ] {
        assert_eq!(
            employee.get(uri).await.status,
            StatusCode::FORBIDDEN,
            "{uri}"
        );
    }
    assert_eq!(
        employee
            .post(
                "/api/v1/period-end/revaluations",
                &RevaluationInput { date: day(30) }
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        employee
            .post("/api/v1/period-end/year-end", &YearEndInput { year: 2026 })
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    configure(&db).await;
    let reply = admin
        .put(
            "/api/v1/settings/period-lock",
            &PeriodLock {
                lock_date: Some(day(30)),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let locked = preview(&admin, "2026-11-30").await;
    assert_eq!(
        locked.problems,
        ["Dönem kilitli: 30.11.2026 ve öncesine kayıt atılamaz."]
    );
    let refused = admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    let journal: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_entries WHERE source_type = 'fx_revaluation'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(journal, 0);
}

/// Değerlenecek bir şey yoksa bu sorun değil bilgidir: sorunlar listesine girmez (sayfa hata
/// gibi göstermez), ama değerleme de yazılmaz.
#[sqlx::test(migrations = "../../migrations")]
async fn nothing_to_revalue_is_information_not_a_problem(db: PgPool) {
    let OneMonth { admin, .. } = one_month::build(&db).await;
    // Ekim sonunda henüz hiçbir kayıt yok.
    let empty = preview(&admin, "2026-10-31").await;
    assert_eq!(
        empty.nothing_to_do.as_deref(),
        Some("Değerlenecek dövizli bakiye yok.")
    );
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    assert!(empty.lines.is_empty());
    let refused = admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput {
                date: Date::from_calendar_date(2026, Month::October, 31).unwrap(),
            },
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(
        String::from_utf8_lossy(&refused.body).contains("Değerlenecek dövizli bakiye yok."),
        "{}",
        String::from_utf8_lossy(&refused.body)
    );
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM fx_revaluations")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(written, 0);

    // Kesinleşen değerlemeden sonra aynı gün: engel "zaten yapılmış"tır, bilgi değil.
    let _: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    let after = preview(&admin, "2026-11-30").await;
    assert_eq!(after.nothing_to_do, None);
    assert_eq!(after.problems.len(), 1, "{:?}", after.problems);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_cancelled_revaluation_can_be_made_again(db: PgPool) {
    let OneMonth { admin, .. } = one_month::build(&db).await;
    let first: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    let cancelled: Revaluation = ok(admin
        .post(
            &format!("/api/v1/period-end/revaluations/{}/cancel", first.id),
            &serde_json::json!({}),
        )
        .await);
    assert!(cancelled.cancelled_at.is_some());
    assert_eq!(cancelled.cancelled_by.as_deref(), Some("ali"));
    // İki fişin de tersi kendi gününde: 30 Kasım akşamı yine belge değerleri.
    assert_eq!(balance_on(&db, "102.01", day(30)).await, dec!(287390));
    assert_eq!(balance_on(&db, "646", december(1)).await, dec!(-2890));
    let twice = admin
        .post(
            &format!("/api/v1/period-end/revaluations/{}/cancel", first.id),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    // Aynı gün yeniden değerlenebilir.
    let second: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: day(30) },
        )
        .await);
    assert_eq!(second.gain_try, dec!(13168));
    assert_eq!(balance_on(&db, "102.01", day(30)).await, dec!(300390));
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE entity_type = 'fx_revaluation' ORDER BY occurred_at, id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(actions, ["revalue", "cancel", "revalue"]);
}

/// Değerlenen hesaplar ayardan: kod önekleri. Yeni açılan dövizli kredi hesabı (300) grubuyla
/// kendiliğinden girer.
#[sqlx::test(migrations = "../../migrations")]
async fn the_account_groups_decide_what_is_revalued(db: PgPool) {
    let OneMonth { admin, bank, .. } = one_month::build(&db).await;
    // 20 Kasım: bankadan 1.000 EUR kredi (kur 50), 300 Banka Kredileri.
    sqlx::query(
        "INSERT INTO accounts (id, code, name, kind, requires_party)
         VALUES (gen_random_uuid(), '300', 'Banka Kredileri', 'liability', false)
         ON CONFLICT (code) DO NOTHING",
    )
    .execute(&db)
    .await
    .unwrap();
    let mut tx = db.begin().await.unwrap();
    let entry = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description,
                                      source_type, source_id, created_by)
         VALUES ($1, 2026, 9000, '2026-11-20', 'Kredi', 'test', $1,
                 (SELECT id FROM users LIMIT 1))",
    )
    .bind(entry)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try,
                                    currency, amount_orig, amount_eur)
         VALUES (gen_random_uuid(), $1, 1, (SELECT account_id FROM money_accounts WHERE id = $2),
                 50000, 0, 'EUR', 1000, 1000),
                (gen_random_uuid(), $1, 2, (SELECT id FROM accounts WHERE code = '300'),
                 0, 50000, 'EUR', 1000, 1000)",
    )
    .bind(entry)
    .bind(bank)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let all = preview(&admin, "2026-11-30").await;
    let loan = line(&all.lines, "300");
    assert_eq!(
        (loan.balance, loan.book_try, loan.difference_try),
        (dec!(-1000), dec!(-50000), dec!(-1000))
    );
    assert_eq!(line(&all.lines, "102.01").difference_try, dec!(14000));
    assert!(all.account_groups.contains(&"30".to_owned()));

    // Ayar kaydedilmeden grup değişmez; kaydedilince yalnızca banka.
    let settings = PeriodEndSettings {
        account_groups: vec!["102".to_owned(), " 102 ".to_owned(), String::new()],
    };
    assert_eq!(
        admin
            .put("/api/v1/period-end/settings", &settings)
            .await
            .status,
        StatusCode::CONFLICT
    );
    configure(&db).await;
    let saved: PeriodEndSettings = ok(admin.put("/api/v1/period-end/settings", &settings).await);
    assert_eq!(saved.account_groups, ["102"]);
    let only_bank = preview(&admin, "2026-11-30").await;
    assert_eq!(only_bank.lines.len(), 1);
    assert_eq!(only_bank.lines[0].account_code, "102.01");
    let wrong = admin
        .put(
            "/api/v1/period-end/settings",
            &PeriodEndSettings {
                account_groups: vec!["12%".to_owned()],
            },
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let audit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE entity_type = 'period_end_settings'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(audit, 1);
}

/// Dövizli kredi (300): ay sonu değerlemesi ve ertesi günkü ters kaydı, sonraki taksitte kur
/// farkını değiştirmez. Kredi modülü kalan anaparanın defter değerini kendi tablolarından
/// (kullandırım kuru) bulur; değerleme farkı 300'de kalsaydı taksitte ikinci kez yazılırdı.
///
/// 02.01.2025 10.000 EUR kullandırım (kur 50): 300 ve banka 500.000 TL. 31.01 değerleme (51):
/// 300 −10.000 (656), banka +10.000 (646); ters kaydı 01.02. 03.02 1. taksit (52): 4.000 EUR
/// anapara defterde 200.000 TL, banka 4.100 × 52 = 213.200; kur zararı 8.000 — değerlemesiz
/// durumla (`tests/loans.rs`) aynı.
#[sqlx::test(migrations = "../../migrations")]
async fn a_loan_instalment_after_a_revaluation_counts_its_difference_once(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let on = |month: Month, day: u8| Date::from_calendar_date(2025, month, day).unwrap();
    for (day, rate) in [
        (on(Month::January, 2), dec!(50)),
        (on(Month::January, 31), dec!(51)),
        (on(Month::February, 3), dec!(52)),
    ] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ($1, 'EUR', 'buying', $2, 'tcmb')",
        )
        .bind(day)
        .bind(rate)
        .execute(&db)
        .await
        .unwrap();
    }
    let bank = Uuid::now_v7();
    let _: MoneyAccount = ok(admin
        .put(
            &format!("/api/v1/money-accounts/{bank}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "Banka EUR".to_owned(),
                currency: Currency::Eur,
                iban: None,
                is_active: true,
            },
        )
        .await);
    let loan_id = Uuid::now_v7();
    let _: Loan = ok(admin
        .put(
            &format!("/api/v1/loans/{loan_id}"),
            &LoanInput {
                name: "İşletme kredisi EUR".to_owned(),
                reference: None,
                lender_name: "İş Bankası".to_owned(),
                party_id: None,
                money_account_id: bank,
                currency: Currency::Eur,
                principal: dec!(10000),
                disbursement_fee: Decimal::ZERO,
                interest_rate: Some(dec!(12)),
                disbursed_on: on(Month::January, 2),
                notes: None,
            },
        )
        .await);
    let installment = |due: Date, principal: Decimal, interest: Decimal| LoanInstallmentInput {
        id: Uuid::now_v7(),
        due_date: due,
        principal,
        interest,
        charges: Decimal::ZERO,
    };
    let _: Loan = ok(admin
        .put(
            &format!("/api/v1/loans/{loan_id}/installments"),
            &LoanPlanInput {
                installments: vec![
                    installment(on(Month::February, 3), dec!(4000), dec!(100)),
                    installment(on(Month::March, 3), dec!(6000), dec!(60)),
                ],
            },
        )
        .await);
    let loan: Loan = ok(admin
        .post(
            &format!("/api/v1/loans/{loan_id}/disburse"),
            &serde_json::json!({}),
        )
        .await);

    let month_end = on(Month::January, 31);
    let shown = preview(&admin, "2025-01-31").await;
    let principal = line(&shown.lines, "300");
    assert_eq!(
        (
            principal.balance,
            principal.book_try,
            principal.difference_try
        ),
        (dec!(-10000), dec!(-500000), dec!(-10000))
    );
    let revaluation: Revaluation = ok(admin
        .post(
            "/api/v1/period-end/revaluations",
            &RevaluationInput { date: month_end },
        )
        .await);
    assert_eq!(
        (revaluation.gain_try, revaluation.loss_try),
        (dec!(10000), dec!(10000))
    );
    assert_eq!(balance_on(&db, "300", month_end).await, dec!(-510000));
    assert_eq!(balance_on(&db, "656", month_end).await, Decimal::ZERO);
    assert_eq!(balance_on(&db, "780", month_end).await, dec!(10000));
    assert_eq!(
        balance_on(&db, "300", on(Month::February, 1)).await,
        dec!(-500000)
    );

    let payment: LoanPayment = ok(admin
        .put(
            &format!("/api/v1/loan-payments/{}", Uuid::now_v7()),
            &LoanPaymentInput {
                loan_id,
                kind: LoanPaymentKind::Installment,
                installment_id: Some(loan.installments[0].input.id),
                paid_on: on(Month::February, 3),
                money_account_id: bank,
                interest: None,
                charges: None,
                notes: None,
            },
        )
        .await);
    assert_eq!(
        (payment.principal_book_try, payment.fx_difference_try),
        (dec!(200000), dec!(-8000))
    );
    let after = on(Month::February, 28);
    // Kur farkı yalnızca taksitte: 646 net 0. Kredinin kur zararı (değerlemede de) 656'ya değil
    // finansman giderine yazılır: 780 = faiz 100 × 52 + kur zararı 8.000.
    assert_eq!(balance_on(&db, "646", after).await, Decimal::ZERO);
    assert_eq!(balance_on(&db, "656", after).await, Decimal::ZERO);
    assert_eq!(balance_on(&db, "780", after).await, dec!(13200));
    // 300 kalan 6.000 EUR'nun kullandırım kurundaki değeri; kredi tablosuyla aynı.
    assert_eq!(balance_on(&db, "300", after).await, dec!(-300000));
    let loan: Loan = ok(admin.get(&format!("/api/v1/loans/{loan_id}")).await);
    assert_eq!(
        (loan.remaining_principal, loan.remaining_principal_try),
        (dec!(6000), dec!(300000))
    );
}
