//! Kasa/banka testleri: hareket dökümü, virman, döviz bozdurma, işletme sahibi (Faz 2 3.7).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, DocumentStatus, MoneyAccountBalance, MoneyAccountInput, MoneyAccountKind,
    MoneyAccountStatement, MoneyTransfer, MoneyTransferInput, OwnerMovementDirection,
    OwnerMovementInput,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

struct World {
    admin: Client,
    till: Uuid,
    bank_try: Uuid,
    bank_eur: Uuid,
}

async fn account(client: &Client, name: &str, kind: MoneyAccountKind, currency: Currency) -> Uuid {
    let id = Uuid::now_v7();
    let reply = client
        .put(
            &format!("/api/v1/money-accounts/{id}"),
            &MoneyAccountInput {
                kind,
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

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    for (date, rate) in [("2026-11-10", dec!(48)), ("2026-11-20", dec!(50))] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ($1::date, 'EUR', 'buying', $2, 'tcmb')",
        )
        .bind(date)
        .bind(rate)
        .execute(db)
        .await
        .unwrap();
    }
    World {
        till: account(&admin, "Kasa TL", MoneyAccountKind::Cash, Currency::Try).await,
        bank_try: account(&admin, "Banka TL", MoneyAccountKind::Bank, Currency::Try).await,
        bank_eur: account(&admin, "Banka EUR", MoneyAccountKind::Bank, Currency::Eur).await,
        admin,
    }
}

async fn deposit(client: &Client, account: Uuid, date: Date, amount: Decimal) -> Uuid {
    let id = Uuid::now_v7();
    let reply = client
        .put(
            &format!("/api/v1/owner-movements/{id}"),
            &OwnerMovementInput {
                moved_on: date,
                direction: OwnerMovementDirection::Deposit,
                money_account_id: account,
                amount,
                notes: None,
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    id
}

async fn balances(client: &Client) -> Vec<(String, Decimal, Decimal)> {
    let list: Vec<MoneyAccountBalance> = client.get("/api/v1/money-accounts/balances").await.json();
    list.into_iter()
        .map(|b| (b.name, b.balance, b.balance_try))
        .collect()
}

fn transfer(
    from: Uuid,
    to: Uuid,
    amount: Decimal,
    to_amount: Option<Decimal>,
) -> MoneyTransferInput {
    MoneyTransferInput {
        transfer_date: day(20),
        from_account_id: from,
        to_account_id: to,
        from_amount: amount,
        to_amount,
        notes: None,
    }
}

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

#[sqlx::test(migrations = "../../migrations")]
async fn a_transfer_moves_money_and_a_cancel_moves_it_back(db: PgPool) {
    let world = world(&db).await;
    deposit(&world.admin, world.till, day(10), dec!(10000)).await;
    let id = Uuid::now_v7();
    let url = format!("/api/v1/money-transfers/{id}");
    let reply = world
        .admin
        .put(
            &url,
            &transfer(world.till, world.bank_try, dec!(4000), None),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    // Aynı istek ikinci virman açmaz.
    let again = world
        .admin
        .put(
            &url,
            &transfer(world.till, world.bank_try, dec!(4000), None),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(
        balances(&world.admin).await,
        [
            ("Kasa TL".to_owned(), dec!(6000), dec!(6000)),
            ("Banka EUR".to_owned(), dec!(0), dec!(0)),
            ("Banka TL".to_owned(), dec!(4000), dec!(4000)),
        ]
    );

    let statement: MoneyAccountStatement = world
        .admin
        .get(&format!(
            "/api/v1/money-accounts/{}/movements?from=2026-11-15",
            world.till
        ))
        .await
        .json();
    assert_eq!(statement.opening, dec!(10000));
    assert_eq!(statement.movements.len(), 1);
    assert_eq!(statement.movements[0].money_out, dec!(4000));
    assert_eq!(statement.movements[0].source_type, "money_transfer");
    assert_eq!(statement.closing, dec!(6000));

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let cancel = CancelDocument {
        reason: "yanlış hesap".to_owned(),
    };
    assert_eq!(
        employee
            .post(&format!("{url}/cancel"), &cancel)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let reply = world.admin.post(&format!("{url}/cancel"), &cancel).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json::<MoneyTransfer>().status,
        DocumentStatus::Cancelled
    );
    assert_eq!(balances(&world.admin).await[0].1, dec!(10000));
    assert_eq!(code_balance(&db, "102.01").await, dec!(0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn selling_euros_books_the_fx_gain(db: PgPool) {
    let world = world(&db).await;
    // 1.000 EUR, kur 48 iken yatırıldı: defter değeri 48.000 TL.
    deposit(&world.admin, world.bank_eur, day(10), dec!(1000)).await;
    // 500 EUR, kur 50 iken 25.000 TL'ye bozduruluyor: defter değeri 24.000, kâr 1.000.
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/money-transfers/{id}"),
            &transfer(world.bank_eur, world.bank_try, dec!(500), Some(dec!(25000))),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let exchange: MoneyTransfer = reply.json();
    assert_eq!(exchange.fx_difference_try, dec!(1000));
    assert_eq!(code_balance(&db, "646").await, dec!(-1000));
    let list = balances(&world.admin).await;
    assert!(
        list.contains(&("Banka EUR".to_owned(), dec!(500), dec!(24000))),
        "{list:?}"
    );
    assert!(
        list.contains(&("Banka TL".to_owned(), dec!(25000), dec!(25000))),
        "{list:?}"
    );

    // Bakiyeyi aşan bozdurma ve giren tutarı olmayan bozdurma reddedilir.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/money-transfers/{}", Uuid::now_v7()),
            &transfer(world.bank_eur, world.bank_try, dec!(600), Some(dec!(30000))),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "from_amount");
    let reply = world
        .admin
        .put(
            &format!("/api/v1/money-transfers/{}", Uuid::now_v7()),
            &transfer(world.bank_eur, world.bank_try, dec!(100), None),
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "to_amount");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_owners_money_goes_through_331_not_expenses(db: PgPool) {
    let world = world(&db).await;
    deposit(&world.admin, world.till, day(10), dec!(10000)).await;
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/owner-movements/{id}"),
            &OwnerMovementInput {
                moved_on: day(20),
                direction: OwnerMovementDirection::Withdrawal,
                money_account_id: world.till,
                amount: dec!(2000),
                notes: Some("market".to_owned()),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(code_balance(&db, "331").await, dec!(-8000));
    assert_eq!(code_balance(&db, "100.01").await, dec!(8000));
    let expenses: Decimal = sqlx::query_scalar(
        "SELECT coalesce(sum(l.debit_try), 0) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.kind = 'expense'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(expenses, dec!(0));
}

/// İşletme sahibinin kasadan aldığı para.
fn withdrawal(account: Uuid, date: Date, amount: Decimal) -> OwnerMovementInput {
    OwnerMovementInput {
        moved_on: date,
        direction: OwnerMovementDirection::Withdrawal,
        money_account_id: account,
        amount,
        notes: None,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_till_never_goes_below_zero(db: PgPool) {
    let world = world(&db).await;
    let new = || format!("/api/v1/owner-movements/{}", Uuid::now_v7());

    // Boş kasadan para çıkmaz; hiçbir kayıt yazılmaz.
    let reply = world
        .admin
        .put(&new(), &withdrawal(world.till, day(12), dec!(100)))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(
        reply.problem().title,
        "Kasa eksiye düşer: \"Kasa TL\" bakiyesi 12.11.2026 günü -100,00 TL olur. Kasa eksi \
         bakiye veremez. Önce kasaya giren parayı kaydedin: tahsilat, bankadan çekilen para ya da \
         işletme sahibinin koyduğu para."
    );
    // Hata, para girişinin yollarını düğme olarak taşır; virman ve sahip hareketi o kasayla açılır.
    let actions: Vec<(String, String)> = reply
        .problem()
        .actions
        .into_iter()
        .map(|action| (action.label, action.href))
        .collect();
    assert_eq!(
        actions,
        [
            ("Tahsilat gir".to_owned(), "/tahsilat/yeni".to_owned()),
            (
                "Virman / bozdurma".to_owned(),
                format!("/kasa-banka?virman={}", world.till)
            ),
            (
                "Kasaya koy".to_owned(),
                format!("/kasa-banka?koy={}", world.till)
            ),
        ]
    );
    let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_entries")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(entries, 0);

    let funded = deposit(&world.admin, world.till, day(14), dec!(1000)).await;
    let reply = world
        .admin
        .put(&new(), &withdrawal(world.till, day(20), dec!(800)))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    // Geriye tarihli çıkış sonraki bir günü eksiye düşürür: 16.11'de 300 → 20.11 akşamı -100.
    let title = world
        .admin
        .put(&new(), &withdrawal(world.till, day(16), dec!(300)))
        .await
        .problem()
        .title;
    assert!(title.contains("20.11.2026 günü -100,00 TL"), "{title}");
    // Girişten önceki bir güne çıkış.
    let title = world
        .admin
        .put(&new(), &withdrawal(world.till, day(13), dec!(1)))
        .await
        .problem()
        .title;
    assert!(title.contains("13.11.2026 günü -1,00 TL"), "{title}");
    // Kalan parayla çıkış olur: bakiye sıfıra iner.
    let reply = world
        .admin
        .put(&new(), &withdrawal(world.till, day(16), dec!(200)))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(code_balance(&db, "100.01").await, dec!(0));
    // Harcanmış parayı getiren giriş iptal edilemez.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/owner-movements/{funded}/cancel"),
            &CancelDocument {
                reason: "yanlış".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.starts_with("Kasa eksiye düşer"));
    // Banka hesabı denetlenmez.
    let reply = world
        .admin
        .put(&new(), &withdrawal(world.bank_try, day(20), dec!(500)))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_locked_period_takes_no_cash_movement(db: PgPool) {
    let world = world(&db).await;
    sqlx::query("INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('Firma', '2026-11-15')")
        .execute(&db)
        .await
        .unwrap();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/owner-movements/{}", Uuid::now_v7()),
            &OwnerMovementInput {
                moved_on: day(10),
                direction: OwnerMovementDirection::Deposit,
                money_account_id: world.till,
                amount: dec!(100),
                notes: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let problem = reply.problem();
    assert!(problem.title.contains("Dönem kilitli"));
    // Kilidi açabilen için kilidin sayfasına düğme.
    assert_eq!(problem.actions.len(), 1);
    assert_eq!(problem.actions[0].href, "/kdv");
    assert_eq!(
        problem.actions[0].needs,
        Some(dirhem_api_types::Permission::PeriodLock)
    );
}
