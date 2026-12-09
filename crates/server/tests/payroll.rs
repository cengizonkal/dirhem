//! Personel, maaş tahakkuku ve maaş ödemesi testleri (Faz 2 3.9).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, DocumentStatus, Employee, EmployeeInput, EmployeeStatement, MoneyAccountInput,
    MoneyAccountKind, OwnerMovementDirection, OwnerMovementInput, PayrollAccrual,
    PayrollAccrualInput, SalaryPayment, SalaryPaymentInput,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(month: Month, day: u8) -> Date {
    Date::from_calendar_date(2026, month, day).unwrap()
}

struct World {
    admin: Client,
    till: Uuid,
    bank_eur: Uuid,
    employee: Uuid,
}

async fn money_account(client: &Client, name: &str, currency: Currency) -> Uuid {
    let id = Uuid::now_v7();
    client
        .put(
            &format!("/api/v1/money-accounts/{id}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Cash,
                name: name.to_owned(),
                currency,
                iban: None,
                is_active: true,
            },
        )
        .await;
    id
}

fn ayse() -> EmployeeInput {
    EmployeeInput {
        name: "Ayşe Kaya".to_owned(),
        national_id: Some("12345678901".to_owned()),
        phone: Some("0533 000 00 00".to_owned()),
        hired_on: Some(day(Month::January, 2)),
        job_title: Some("Ofis".to_owned()),
        net_salary: dec!(30000),
        iban: Some("TR33 0006 1005 1978 6457 8413 26".to_owned()),
        is_active: true,
    }
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-01', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(db)
    .await
    .unwrap();
    let till = money_account(&admin, "Kasa TL", Currency::Try).await;
    let bank_eur = money_account(&admin, "Kasa EUR", Currency::Eur).await;
    // Kasaya para: işletme sahibi koydu.
    admin
        .put(
            &format!("/api/v1/owner-movements/{}", Uuid::now_v7()),
            &OwnerMovementInput {
                moved_on: day(Month::November, 1),
                direction: OwnerMovementDirection::Deposit,
                money_account_id: till,
                amount: dec!(100000),
                notes: None,
            },
        )
        .await;
    let employee = Uuid::now_v7();
    let reply = admin
        .put(&format!("/api/v1/employees/{employee}"), &ayse())
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    World {
        admin,
        till,
        bank_eur,
        employee,
    }
}

fn accrual(world: &World, extras: Decimal) -> PayrollAccrualInput {
    PayrollAccrualInput {
        employee_id: world.employee,
        period: day(Month::November, 1),
        net_salary: None,
        extras,
        notes: None,
    }
}

fn payment(world: &World, amount: Decimal) -> SalaryPaymentInput {
    SalaryPaymentInput {
        employee_id: world.employee,
        payment_date: day(Month::December, 1),
        money_account_id: world.till,
        amount,
        notes: None,
    }
}

async fn balance_335(db: &PgPool) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(l.credit_try - l.debit_try), 0)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = '335'",
    )
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn salaries_are_only_for_payroll_managers(db: PgPool) {
    let world = world(&db).await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    for url in [
        "/api/v1/employees".to_owned(),
        format!("/api/v1/employees/{}", world.employee),
        "/api/v1/payroll/accruals".to_owned(),
    ] {
        assert_eq!(
            employee.get(&url).await.status,
            StatusCode::FORBIDDEN,
            "{url}"
        );
    }
    let list: Vec<Employee> = world.admin.get("/api/v1/employees").await.json();
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0].input.iban.as_deref(),
        Some("TR330006100519786457841326")
    );
    // Personel cari listesinde görünmez.
    let parties: Vec<serde_json::Value> = world.admin.get("/api/v1/parties").await.json();
    assert!(parties.is_empty());

    let mut bad = ayse();
    bad.iban = Some("TR330006100519786457841327".to_owned());
    bad.name = String::new();
    let problem = world
        .admin
        .put(&format!("/api/v1/employees/{}", Uuid::now_v7()), &bad)
        .await
        .problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["name", "iban"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_accrual_and_its_payment_leave_nothing_owed(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let url = format!("/api/v1/payroll/accruals/{id}");
    let reply = world.admin.put(&url, &accrual(&world, dec!(2000))).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let saved: PayrollAccrual = reply.json();
    assert_eq!((saved.net_salary, saved.extras), (dec!(30000), dec!(2000)));
    assert_eq!(
        world
            .admin
            .put(&url, &accrual(&world, dec!(2000)))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(balance_335(&db).await, dec!(32000));
    let (code, date): (String, Date) = sqlx::query_as(
        "SELECT a.code, e.entry_date FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND l.debit_try > 0",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    // Maaş gideri 770'e (yıl sonunda 632'ye yansıtılır), ayın son günü.
    assert_eq!((code.as_str(), date), ("770", day(Month::November, 30)));

    // Aynı ay ikinci kez tahakkuk edilmez; dönem ayın ilk günü olmalı.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/accruals/{}", Uuid::now_v7()),
            &accrual(&world, dec!(0)),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let mut wrong = accrual(&world, dec!(0));
    wrong.period = day(Month::November, 15);
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/accruals/{}", Uuid::now_v7()),
            &wrong,
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "period");

    // Fazla ödeme yok (avans yok); EUR kasadan maaş ödenmez.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/payments/{}", Uuid::now_v7()),
            &payment(&world, dec!(40000)),
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "amount");
    let mut euro = payment(&world, dec!(100));
    euro.money_account_id = world.bank_eur;
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/payments/{}", Uuid::now_v7()),
            &euro,
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "money_account_id");

    let pay = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/payments/{pay}"),
            &payment(&world, dec!(32000)),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let paid: SalaryPayment = reply.json();
    assert_eq!(paid.payment_no, "MO-2026-0001");
    assert_eq!(balance_335(&db).await, dec!(0));

    let statement: EmployeeStatement = world
        .admin
        .get(&format!("/api/v1/employees/{}/statement", world.employee))
        .await
        .json();
    assert_eq!(statement.lines.len(), 2);
    assert_eq!(statement.lines[0].accrued, dec!(32000));
    assert_eq!(statement.lines[1].paid, dec!(32000));
    assert_eq!(statement.closing, dec!(0));
    let list: Vec<Employee> = world.admin.get("/api/v1/employees").await.json();
    assert_eq!(list[0].balance_try, dec!(0));

    // İptaller: ödeme geri alınınca borç geri gelir, tahakkuk iptal edilince sıfırlanır.
    let cancel = CancelDocument {
        reason: "yanlış ay".to_owned(),
    };
    let reply = world
        .admin
        .post(&format!("/api/v1/payroll/payments/{pay}/cancel"), &cancel)
        .await;
    assert_eq!(
        reply.json::<SalaryPayment>().status,
        DocumentStatus::Cancelled
    );
    assert_eq!(balance_335(&db).await, dec!(32000));
    let reply = world.admin.post(&format!("{url}/cancel"), &cancel).await;
    assert_eq!(
        reply.json::<PayrollAccrual>().status,
        DocumentStatus::Cancelled
    );
    assert_eq!(balance_335(&db).await, dec!(0));
    // İptal edilen ayın tahakkuku yeniden yapılabilir.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payroll/accruals/{}", Uuid::now_v7()),
            &accrual(&world, dec!(0)),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
}
