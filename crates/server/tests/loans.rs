//! Kredi ve taksit takibi testleri (Faz 5 3.4): kullandırım, plan, taksit ödemesi, kur farkı,
//! erken kapama, iptal, dönem kilidi, yetki.
//!
//! Tarihler 2025'tedir: bugünden önce oldukları için ödenmemiş taksitler her zaman "gecikmiş"
//! görünür; testin sonucu çalıştığı güne bağlı değildir.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, DocumentStatus, DueInstallment, InstallmentState, Loan, LoanInput,
    LoanInstallmentInput, LoanPayment, LoanPaymentInput, LoanPaymentKind, LoanPlanInput,
    LoanStatus, LoanSummary, MoneyAccountInput, MoneyAccountKind, Reminder, ReminderAction,
    ReminderKind, ReminderLogInput, Reminders,
};
use dirhem_domain::Currency;
use dirhem_domain::loan::{PlanFrequency, PlanMethod, PlanRequest, plan};
use dirhem_server::loans::due_installments;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::from_calendar_date(year, Month::try_from(month).unwrap(), day).unwrap()
}

async fn rate(db: &PgPool, day: Date, value: Decimal) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ($1, 'EUR', 'buying', $2, 'tcmb')",
    )
    .bind(day)
    .bind(value)
    .execute(db)
    .await
    .unwrap();
}

async fn money_account(client: &Client, name: &str, currency: Currency) -> Uuid {
    let id = Uuid::now_v7();
    let reply = client
        .put(
            &format!("/api/v1/money-accounts/{id}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: name.to_owned(),
                currency,
                iban: None,
                is_active: true,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    id
}

struct World {
    admin: Client,
    bank_try: Uuid,
    bank_eur: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    for (day, value) in [
        (date(2025, 1, 2), dec!(50)),
        (date(2025, 2, 3), dec!(52)),
        (date(2025, 3, 3), dec!(49)),
    ] {
        rate(db, day, value).await;
    }
    World {
        bank_try: money_account(&admin, "İş Bankası TL", Currency::Try).await,
        bank_eur: money_account(&admin, "İş Bankası EUR", Currency::Eur).await,
        admin,
    }
}

fn loan_input(account: Uuid, currency: Currency, principal: Decimal, fee: Decimal) -> LoanInput {
    LoanInput {
        name: format!("İşletme kredisi {currency}"),
        reference: Some("KR-778899".to_owned()),
        lender_name: "İş Bankası".to_owned(),
        party_id: None,
        money_account_id: account,
        currency,
        principal,
        disbursement_fee: fee,
        interest_rate: Some(dec!(12)),
        disbursed_on: date(2025, 1, 2),
        notes: None,
    }
}

async fn open_loan(client: &Client, input: &LoanInput) -> Uuid {
    let id = Uuid::now_v7();
    let reply = client.put(&format!("/api/v1/loans/{id}"), input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    id
}

fn row(due: Date, principal: Decimal, interest: Decimal, charges: Decimal) -> LoanInstallmentInput {
    LoanInstallmentInput {
        id: Uuid::now_v7(),
        due_date: due,
        principal,
        interest,
        charges,
    }
}

async fn save_plan(client: &Client, loan: Uuid, rows: Vec<LoanInstallmentInput>) -> Loan {
    let reply = client
        .put(
            &format!("/api/v1/loans/{loan}/installments"),
            &LoanPlanInput { installments: rows },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

async fn disburse(client: &Client, loan: Uuid) -> Loan {
    let reply = client
        .post(
            &format!("/api/v1/loans/{loan}/disburse"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

fn pay_input(loan: &Loan, seq: usize, paid_on: Date, account: Uuid) -> LoanPaymentInput {
    LoanPaymentInput {
        loan_id: loan.id,
        kind: LoanPaymentKind::Installment,
        installment_id: Some(loan.installments[seq - 1].input.id),
        paid_on,
        money_account_id: account,
        interest: None,
        charges: None,
        notes: None,
    }
}

async fn pay(client: &Client, input: &LoanPaymentInput) -> LoanPayment {
    let reply = client
        .put(&format!("/api/v1/loan-payments/{}", Uuid::now_v7()), input)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

async fn get_loan(client: &Client, id: Uuid) -> Loan {
    let reply = client.get(&format!("/api/v1/loans/{id}")).await;
    assert_eq!(reply.status, StatusCode::OK);
    reply.json()
}

/// Hesap planındaki koda göre TL bakiye (borç − alacak).
async fn code_balance(db: &PgPool, code: &str) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(l.debit_try - l.credit_try), 0)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = $1",
    )
    .bind(code)
    .fetch_one(db)
    .await
    .unwrap()
}

/// Kasa/banka hesabının bakiyesi: kendi para biriminde ve TL.
async fn account_balance(db: &PgPool, money_account: Uuid) -> (Decimal, Decimal) {
    sqlx::query_as(
        "SELECT coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END), 0),
                coalesce(sum(l.debit_try - l.credit_try), 0)
           FROM journal_lines l JOIN money_accounts m ON m.account_id = l.account_id
          WHERE m.id = $1",
    )
    .bind(money_account)
    .fetch_one(db)
    .await
    .unwrap()
}

/// 300'ün kredinin para birimindeki bakiyesi (borç − alacak).
async fn loan_account_original(db: &PgPool, currency: &str) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END), 0)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          WHERE a.code = '300' AND l.currency = $1",
    )
    .bind(currency)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn lock_period(db: &PgPool, until: Date) {
    let updated = sqlx::query("UPDATE company_settings SET period_lock_date = $1")
        .bind(until)
        .execute(db)
        .await
        .unwrap()
        .rows_affected();
    if updated == 0 {
        sqlx::query(
            "INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('Firma', $1)",
        )
        .bind(until)
        .execute(db)
        .await
        .unwrap();
    }
}

fn reason(text: &str) -> CancelDocument {
    CancelDocument {
        reason: text.to_owned(),
    }
}

/// 120.000 TL, %12, 12 ay eşit taksit, 1.200 TL kullandırım masrafı.
async fn lira_loan(world: &World) -> Loan {
    let id = open_loan(
        &world.admin,
        &loan_input(world.bank_try, Currency::Try, dec!(120000), dec!(1200)),
    )
    .await;
    let rows = plan(&PlanRequest {
        principal: dec!(120000),
        annual_rate: dec!(12),
        count: 12,
        first_due: date(2025, 2, 3),
        frequency: PlanFrequency::Monthly,
        method: PlanMethod::EqualInstallment,
    })
    .unwrap()
    .into_iter()
    .map(|r| row(r.due_date, r.principal, r.interest, Decimal::ZERO))
    .collect();
    save_plan(&world.admin, id, rows).await;
    disburse(&world.admin, id).await
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_lira_loan_is_disbursed_and_two_installments_are_paid(db: PgPool) {
    let world = world(&db).await;
    let loan = lira_loan(&world).await;
    assert_eq!(loan.status, LoanStatus::Active);
    assert_eq!(loan.installments.len(), 12);
    // Eşit taksit: 120.000 · 0,01 · 1,01¹² / (1,01¹² − 1) = 10.661,85.
    assert_eq!(
        (
            loan.installments[0].input.principal,
            loan.installments[0].input.interest
        ),
        (dec!(9461.85), dec!(1200.00))
    );
    assert_eq!(
        (
            loan.installments[1].input.principal,
            loan.installments[1].input.interest
        ),
        (dec!(9556.47), dec!(1105.38))
    );
    assert_eq!(loan.installments[1].total, dec!(10661.85));
    // Kullandırım: banka 118.800 borç, 780 1.200 borç, 300 120.000 alacak.
    assert_eq!(code_balance(&db, "300").await, dec!(-120000));
    assert_eq!(code_balance(&db, "780").await, dec!(1200));
    assert_eq!(
        account_balance(&db, world.bank_try).await,
        (dec!(118800), dec!(118800))
    );

    let first = pay(
        &world.admin,
        &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
    )
    .await;
    assert_eq!(first.amount, dec!(10661.85));
    assert_eq!(first.fx_difference_try, dec!(0));
    let second = pay(
        &world.admin,
        &pay_input(&loan, 2, date(2025, 3, 3), world.bank_try),
    )
    .await;
    assert_eq!(second.installment_seq, Some(2));

    // Elle: 300 = −120.000 + 9.461,85 + 9.556,47 = −100.981,68
    //       780 = 1.200 (masraf) + 1.200,00 + 1.105,38 = 3.505,38
    //       banka = 118.800 − 2 × 10.661,85 = 97.476,30
    assert_eq!(code_balance(&db, "300").await, dec!(-100981.68));
    assert_eq!(code_balance(&db, "780").await, dec!(3505.38));
    assert_eq!(
        account_balance(&db, world.bank_try).await,
        (dec!(97476.30), dec!(97476.30))
    );
    assert_eq!(code_balance(&db, "646").await, dec!(0));
    assert_eq!(code_balance(&db, "656").await, dec!(0));

    let loan = get_loan(&world.admin, loan.id).await;
    assert_eq!(loan.remaining_principal, dec!(100981.68));
    assert_eq!(loan.remaining_principal_try, dec!(100981.68));
    assert_eq!(loan.paid_principal, dec!(19018.32));
    assert_eq!(loan.paid_interest, dec!(2305.38));
    assert_eq!(loan.installments[0].state, InstallmentState::Paid);
    assert_eq!(loan.installments[1].paid_on, Some(date(2025, 3, 3)));
    // Geri kalan on taksitin vadesi geçti (2025).
    assert_eq!(loan.installments[2].state, InstallmentState::Overdue);
    assert_eq!(loan.overdue_count, 10);
    // Ekstre: kullandırım ve iki ödeme, kalan anapara.
    let balances: Vec<Decimal> = loan.movements.iter().map(|m| m.balance).collect();
    assert_eq!(balances, [dec!(120000), dec!(110538.15), dec!(100981.68)]);

    // Aynı istek tekrar gelirse ikinci ödeme açılmaz.
    let id = Uuid::now_v7();
    let input = pay_input(&loan, 3, date(2025, 3, 3), world.bank_try);
    let url = format!("/api/v1/loan-payments/{id}");
    assert_eq!(
        world.admin.put(&url, &input).await.status,
        StatusCode::CREATED
    );
    assert_eq!(world.admin.put(&url, &input).await.status, StatusCode::OK);
    // Aynı taksit başka kimlikle ikinci kez ödenmez.
    let again = world
        .admin
        .put(&format!("/api/v1/loan-payments/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert!(again.problem().title.contains("3. taksit ödenmiş"));

    // Liste ve vadesi gelen taksitler.
    let list: Vec<LoanSummary> = world.admin.get("/api/v1/loans").await.json();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].next_due_date, Some(date(2025, 5, 3)));
    assert_eq!(list[0].overdue_count, 9);
    let due = due_installments(&db, date(2025, 6, 30)).await.unwrap();
    assert_eq!(
        due.iter().map(|d| d.seq).collect::<Vec<_>>(),
        [4, 5],
        "{due:?}"
    );
    assert!(due.iter().all(|d| d.overdue));
    let reply: Vec<DueInstallment> = world
        .admin
        .get("/api/v1/loans/installments?due_before=2025-05-03")
        .await
        .json();
    assert_eq!(reply.len(), 1);
    assert_eq!(reply[0].total, dec!(10661.85));
    assert_eq!(reply[0].money_account_id, world.bank_try);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_euro_loan_books_exchange_differences_on_its_principal(db: PgPool) {
    let world = world(&db).await;
    let id = open_loan(
        &world.admin,
        &loan_input(world.bank_eur, Currency::Eur, dec!(10000), Decimal::ZERO),
    )
    .await;
    let draft = save_plan(
        &world.admin,
        id,
        vec![
            row(date(2025, 2, 3), dec!(4000), dec!(100), dec!(0)),
            row(date(2025, 3, 3), dec!(6000), dec!(60), dec!(5)),
        ],
    )
    .await;
    assert_eq!(draft.status, LoanStatus::Draft);
    let loan = disburse(&world.admin, id).await;
    // Kullandırım 50'den: 10.000 EUR = 500.000 TL.
    let disbursement = loan.disbursement.clone().unwrap();
    assert_eq!(
        (disbursement.rate_try, disbursement.principal_try),
        (dec!(50), dec!(500000))
    );
    assert_eq!(code_balance(&db, "300").await, dec!(-500000));
    assert_eq!(loan_account_original(&db, "EUR").await, dec!(-10000));

    // 1. taksit 52'den: anapara defterde 200.000 TL, faiz 100 × 52 = 5.200 TL, banka
    // 4.100 × 52 = 213.200 TL; fark 4.000 × (52 − 50) = 8.000 TL kur zararı. Kılavuz gereği
    // borçlanmanın kur zararı 656'ya değil finansman giderine (780) yazılır: 780 = 5.200 + 8.000.
    let first = pay(
        &world.admin,
        &pay_input(&loan, 1, date(2025, 2, 3), world.bank_eur),
    )
    .await;
    assert_eq!(first.amount, dec!(4100));
    assert_eq!(first.amount_try, dec!(213200));
    assert_eq!(first.principal_book_try, dec!(200000));
    assert_eq!(first.fx_difference_try, dec!(-8000));
    assert_eq!(code_balance(&db, "656").await, dec!(0));
    assert_eq!(code_balance(&db, "780").await, dec!(13200));

    // 2. taksit 49'dan: kalan 6.000 EUR defterde 300.000 TL; faiz 60 × 49 = 2.940, masraf
    // 5 × 49 = 245; banka 6.065 × 49 = 297.185; fark 6.000 × (50 − 49) = 6.000 TL kur kârı.
    let second = pay(
        &world.admin,
        &pay_input(&loan, 2, date(2025, 3, 3), world.bank_eur),
    )
    .await;
    assert_eq!(second.amount_try, dec!(297185));
    assert_eq!(second.fx_difference_try, dec!(6000));
    assert_eq!(code_balance(&db, "646").await, dec!(-6000));
    assert_eq!(code_balance(&db, "656").await, dec!(0));
    // 780 = faiz 5.200 + 2.940, masraf 245, kur zararı 8.000.
    assert_eq!(code_balance(&db, "780").await, dec!(16385));
    // 300 hem TL'de hem EUR'da kapandı; satırlar EUR ile yazıldı.
    assert_eq!(code_balance(&db, "300").await, dec!(0));
    assert_eq!(loan_account_original(&db, "EUR").await, dec!(0));
    let lines_in_euro: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          WHERE a.code = '300' AND l.currency = 'EUR' AND l.amount_eur = l.amount_orig",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(lines_in_euro, 3);
    // Banka: 10.000 − 4.100 − 6.065 = −165 EUR; TL 500.000 − 213.200 − 297.185 = −10.385.
    assert_eq!(
        account_balance(&db, world.bank_eur).await,
        (dec!(-165), dec!(-10385))
    );

    let loan = get_loan(&world.admin, id).await;
    assert_eq!(loan.status, LoanStatus::Closed);
    assert_eq!(loan.remaining_principal, dec!(0));
    assert_eq!(loan.remaining_principal_try, dec!(0));
    assert_eq!(loan.fx_difference_try, dec!(-2000));
    assert!(
        due_installments(&db, date(2030, 1, 1))
            .await
            .unwrap()
            .is_empty()
    );
    // Kapanan krediye ödeme yapılmaz.
    let closed = world
        .admin
        .put(
            &format!("/api/v1/loan-payments/{}", Uuid::now_v7()),
            &LoanPaymentInput {
                kind: LoanPaymentKind::Payoff,
                installment_id: None,
                ..pay_input(&loan, 1, date(2025, 3, 3), world.bank_eur)
            },
        )
        .await;
    assert_eq!(closed.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_early_payoff_closes_the_remaining_principal(db: PgPool) {
    let world = world(&db).await;
    let id = open_loan(
        &world.admin,
        &loan_input(world.bank_eur, Currency::Eur, dec!(10000), Decimal::ZERO),
    )
    .await;
    save_plan(
        &world.admin,
        id,
        vec![
            row(date(2025, 2, 3), dec!(4000), dec!(100), dec!(0)),
            row(date(2025, 3, 3), dec!(6000), dec!(60), dec!(0)),
        ],
    )
    .await;
    let loan = disburse(&world.admin, id).await;
    // Hesap kredinin para biriminde olmalı.
    let wrong = world
        .admin
        .put(
            &format!("/api/v1/loan-payments/{}", Uuid::now_v7()),
            &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Erken kapama 52'den: kalan 10.000 EUR + 30 EUR faiz + 20 EUR komisyon.
    let payoff = pay(
        &world.admin,
        &LoanPaymentInput {
            loan_id: id,
            kind: LoanPaymentKind::Payoff,
            installment_id: None,
            paid_on: date(2025, 2, 3),
            money_account_id: world.bank_eur,
            interest: Some(dec!(30)),
            charges: Some(dec!(20)),
            notes: Some("Erken kapama".to_owned()),
        },
    )
    .await;
    assert_eq!(payoff.principal, dec!(10000));
    assert_eq!(payoff.amount, dec!(10050));
    assert_eq!(payoff.fx_difference_try, dec!(-20000));
    let loan = get_loan(&world.admin, id).await;
    assert_eq!(loan.status, LoanStatus::Closed);
    assert!(
        loan.installments
            .iter()
            .all(|i| i.state == InstallmentState::Settled)
    );
    assert_eq!(code_balance(&db, "300").await, dec!(0));
    // 780 = faiz ve komisyon 2.600 + erken kapamanın kur zararı 20.000.
    assert_eq!(code_balance(&db, "780").await, dec!(22600));
    // Erken kapamadan sonra plan değişmez; iptal edilince kredi yeniden açılır.
    let locked = world
        .admin
        .put(
            &format!("/api/v1/loans/{id}/installments"),
            &LoanPlanInput {
                installments: vec![row(date(2025, 2, 3), dec!(10000), dec!(0), dec!(0))],
            },
        )
        .await;
    assert_eq!(locked.status, StatusCode::CONFLICT);
    let reply = world
        .admin
        .post(
            &format!("/api/v1/loan-payments/{}/cancel", payoff.id),
            &reason("banka iade etti"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let loan = get_loan(&world.admin, id).await;
    assert_eq!(loan.status, LoanStatus::Active);
    assert_eq!(loan.remaining_principal, dec!(10000));
    assert_eq!(code_balance(&db, "300").await, dec!(-500000));
}

#[sqlx::test(migrations = "../../migrations")]
async fn payments_and_the_disbursement_are_cancelled_with_reversing_entries(db: PgPool) {
    let world = world(&db).await;
    let loan = lira_loan(&world).await;
    let first = pay(
        &world.admin,
        &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
    )
    .await;
    let second = pay(
        &world.admin,
        &pay_input(&loan, 2, date(2025, 3, 3), world.bank_try),
    )
    .await;

    // Neden zorunlu.
    let url = format!("/api/v1/loan-payments/{}/cancel", second.id);
    assert_eq!(
        world.admin.post(&url, &reason("  ")).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Ödemesi olan kredinin kullandırımı iptal edilmez.
    let disbursement_url = format!("/api/v1/loans/{}/disbursement/cancel", loan.id);
    let blocked = world
        .admin
        .post(&disbursement_url, &reason("yanlış kredi"))
        .await;
    assert_eq!(blocked.status, StatusCode::CONFLICT);

    let reply = world.admin.post(&url, &reason("yanlış tarih")).await;
    assert_eq!(reply.status, StatusCode::OK);
    let cancelled: LoanPayment = reply.json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert_eq!(cancelled.cancel_reason.as_deref(), Some("yanlış tarih"));
    // Tekrar iptal aynı sonucu verir.
    assert_eq!(
        world.admin.post(&url, &reason("yanlış tarih")).await.status,
        StatusCode::OK
    );
    // 300 = −120.000 + 9.461,85; 780 = 1.200 + 1.200.
    assert_eq!(code_balance(&db, "300").await, dec!(-110538.15));
    assert_eq!(code_balance(&db, "780").await, dec!(2400));
    let reversals: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_entries
          WHERE source_type = 'loan_payment' AND source_id = $1 AND reverses_id IS NOT NULL",
    )
    .bind(second.id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(reversals, 1);
    let loan_now = get_loan(&world.admin, loan.id).await;
    assert_eq!(loan_now.installments[1].state, InstallmentState::Overdue);
    // Ekstrede iptal edilen ödeme görünür ama kalan anaparaya katılmaz.
    let last = loan_now.movements.last().unwrap();
    assert_eq!(
        (last.status, last.balance),
        (DocumentStatus::Cancelled, dec!(110538.15))
    );
    // Ödenmiş taksit plandan değişmez; ödemesi iptal edilen taksit silinmez ama düzeltilir.
    let mut rows: Vec<LoanInstallmentInput> = loan_now
        .installments
        .iter()
        .map(|i| i.input.clone())
        .collect();
    rows[0].interest = dec!(1100);
    let refused = world
        .admin
        .put(
            &format!("/api/v1/loans/{}/installments", loan.id),
            &LoanPlanInput {
                installments: rows.clone(),
            },
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    rows[0].interest = dec!(1200);
    rows[1].interest = dec!(1105.00);
    let fixed = save_plan(&world.admin, loan.id, rows).await;
    assert_eq!(fixed.installments[1].total, dec!(10661.47));

    // Bütün ödemeler iptal edilince kullandırım da iptal edilir; kredi taslağa döner.
    world
        .admin
        .post(
            &format!("/api/v1/loan-payments/{}/cancel", first.id),
            &reason("yanlış"),
        )
        .await;
    let reply = world
        .admin
        .post(&disbursement_url, &reason("kredi açılmadı"))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let draft: Loan = reply.json();
    assert_eq!(draft.status, LoanStatus::Draft);
    assert!(draft.disbursement.is_none());
    assert!(!draft.deletable);
    assert_eq!(code_balance(&db, "300").await, dec!(0));
    assert_eq!(code_balance(&db, "780").await, dec!(0));
    assert_eq!(
        account_balance(&db, world.bank_try).await,
        (dec!(0), dec!(0))
    );
    // Taslakta tutar değişir, yeniden kullandırılır.
    let mut input = loan_input(world.bank_try, Currency::Try, dec!(120000), dec!(1000));
    input.name = loan.input.name.clone();
    assert_eq!(
        world
            .admin
            .put(&format!("/api/v1/loans/{}", loan.id), &input)
            .await
            .status,
        StatusCode::OK
    );
    let again = disburse(&world.admin, loan.id).await;
    assert_eq!(again.status, LoanStatus::Active);
    assert_eq!(code_balance(&db, "780").await, dec!(1000));
    // Kullandırılmış kredinin tutarı değişmez.
    input.principal = dec!(130000);
    let refused = world
        .admin
        .put(&format!("/api/v1/loans/{}", loan.id), &input)
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Değişiklik geçmişi: kart, plan, kullandırım, ödemeler ve iptaller krediye yazılır.
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE entity_type = 'loan' AND entity_id = $1 ORDER BY id",
    )
    .bind(loan.id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        actions,
        [
            "create", "update", "disburse", "repay", "repay", "cancel", "update", "cancel",
            "cancel", "update", "disburse"
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_locked_period_takes_no_loan_entry(db: PgPool) {
    let world = world(&db).await;
    let loan = lira_loan(&world).await;
    let first = pay(
        &world.admin,
        &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
    )
    .await;
    lock_period(&db, date(2025, 2, 28)).await;

    // Kilitli döneme ödeme yazılmaz, oradaki ödeme iptal edilmez.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/loan-payments/{}", Uuid::now_v7()),
            &pay_input(&loan, 2, date(2025, 2, 20), world.bank_try),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
    let reply = world
        .admin
        .post(
            &format!("/api/v1/loan-payments/{}/cancel", first.id),
            &reason("yanlış"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
    // Açık döneme ödeme yazılır.
    pay(
        &world.admin,
        &pay_input(&loan, 2, date(2025, 3, 3), world.bank_try),
    )
    .await;

    // Kullandırım tarihi kilitli dönemdeyse kullandırılmaz.
    let id = open_loan(
        &world.admin,
        &loan_input(world.bank_try, Currency::Try, dec!(1000), Decimal::ZERO),
    )
    .await;
    save_plan(
        &world.admin,
        id,
        vec![row(date(2025, 6, 2), dec!(1000), dec!(10), dec!(0))],
    )
    .await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/loans/{id}/disburse"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_plan_must_add_up_to_the_loan_before_disbursement(db: PgPool) {
    let world = world(&db).await;
    let id = open_loan(
        &world.admin,
        &loan_input(world.bank_try, Currency::Try, dec!(1000), Decimal::ZERO),
    )
    .await;
    let url = format!("/api/v1/loans/{id}/disburse");
    let reply = world.admin.post(&url, &serde_json::json!({})).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let reply = world
        .admin
        .put(
            &format!("/api/v1/loans/{id}/installments"),
            &LoanPlanInput {
                installments: vec![row(date(2025, 6, 2), dec!(900), dec!(10), dec!(0))],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Plan vadeye göre sıralanır.
    let loan = save_plan(
        &world.admin,
        id,
        vec![
            row(date(2025, 7, 2), dec!(500), dec!(5), dec!(0)),
            row(date(2025, 6, 2), dec!(500), dec!(10), dec!(1)),
        ],
    )
    .await;
    assert_eq!(
        loan.installments
            .iter()
            .map(|i| (i.seq, i.input.due_date))
            .collect::<Vec<_>>(),
        [(1, date(2025, 6, 2)), (2, date(2025, 7, 2))]
    );
    // Kullandırılmayan kredinin taksitleri hatırlatmaya düşmez.
    assert!(
        due_installments(&db, date(2030, 1, 1))
            .await
            .unwrap()
            .is_empty()
    );
    // Taslak silinir.
    assert!(loan.deletable);
    assert_eq!(
        world
            .admin
            .delete(&format!("/api/v1/loans/{id}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        world.admin.get(&format!("/api/v1/loans/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_employee_without_cost_view_cannot_see_or_touch_loans(db: PgPool) {
    let world = world(&db).await;
    let loan = lira_loan(&world).await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.get("/api/v1/loans").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        employee
            .get(&format!("/api/v1/loans/{}", loan.id))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        employee.get("/api/v1/loans/installments").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        employee
            .put(
                &format!("/api/v1/loans/{}", Uuid::now_v7()),
                &loan_input(world.bank_try, Currency::Try, dec!(1000), Decimal::ZERO),
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        employee
            .put(
                &format!("/api/v1/loan-payments/{}", Uuid::now_v7()),
                &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // Maliyet görme izni verilen çalışan ödeme yapar ama iptal edemez (fatura iptali izni yok).
    sqlx::query(
        "INSERT INTO role_permissions (role_id, permission)
         SELECT id, 'cost.view' FROM roles WHERE name = 'Çalışan'",
    )
    .execute(&db)
    .await
    .unwrap();
    let trusted = Client::signed_in(&db, "muhasebe", "Çalışan").await;
    let payment = pay(
        &trusted,
        &pay_input(&loan, 1, date(2025, 2, 3), world.bank_try),
    )
    .await;
    assert_eq!(
        trusted
            .post(
                &format!("/api/v1/loan-payments/{}/cancel", payment.id),
                &reason("yanlış"),
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn upcoming_installments_appear_in_reminders_for_cost_viewers_only(db: PgPool) {
    let world = world(&db).await;
    let loan = lira_loan(&world).await;
    // İlk taksit 3 Şubat 2025; alacak kuralı vadeye 7 gün kala hatırlatır.
    let reminders: Reminders = world
        .admin
        .get("/api/v1/reminders?date=2025-01-28")
        .await
        .json();
    let installments: Vec<&Reminder> = reminders
        .today
        .iter()
        .filter(|r| r.kind == ReminderKind::LoanInstallment)
        .collect();
    assert_eq!(installments.len(), 1, "{:?}", reminders.today);
    assert_eq!(installments[0].due_date, date(2025, 2, 3));
    assert_eq!(installments[0].days_left, 6);
    assert_eq!(installments[0].amount, loan.installments[0].total);
    assert!(installments[0].title.ends_with("· 1. taksit"));
    // Daha erken gün listede değil.
    let early: Reminders = world
        .admin
        .get("/api/v1/reminders?date=2025-01-20")
        .await
        .json();
    assert!(
        early
            .today
            .iter()
            .all(|r| r.kind != ReminderKind::LoanInstallment)
    );
    // Çalışan krediyi görmez; taksiti de görmez, kaydını da atamaz.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let theirs: Reminders = employee
        .get("/api/v1/reminders?date=2025-01-28")
        .await
        .json();
    assert!(
        theirs
            .today
            .iter()
            .all(|r| r.kind != ReminderKind::LoanInstallment)
    );
    let reply = employee
        .post(
            "/api/v1/reminders/log",
            &ReminderLogInput {
                id: Uuid::now_v7(),
                kind: ReminderKind::LoanInstallment,
                source_id: installments[0].source_id,
                item_date: installments[0].item_date,
                action: ReminderAction::Reminded,
                snooze_until: None,
                note: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}
