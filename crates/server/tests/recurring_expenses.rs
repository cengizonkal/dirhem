//! Tekrarlayan gider testleri (Faz 5 3.2): aylık kira şablonu her ay hatırlatma üretir,
//! onaylanınca masraf fişi doğru kategori ve tutarla oluşur; aynı dönem için ikinci fiş açılmaz.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, DocumentStatus, Expense, ExpenseCategory, Frequency, MoneyAccountInput,
    MoneyAccountKind, RecurringExpense, RecurringExpenseInput, RecurringExpenseRun, Reminder,
    ReminderAction, ReminderKind, ReminderLogInput, Reminders,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Duration, Month};
use uuid::Uuid;

fn date(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

struct World {
    admin: Client,
    till: Uuid,
    supplier: Uuid,
    rent: Uuid,
    electricity: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', 50, 'tcmb'
           FROM generate_series('2026-10-01'::date, '2027-06-30'::date, '1 day') d",
    )
    .execute(db)
    .await
    .unwrap();
    let till = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/money-accounts/{till}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Cash,
                name: "Kasa TL".to_owned(),
                currency: Currency::Try,
                iban: None,
                is_active: true,
            },
        )
        .await;
    common::fund_till(db, &admin, till, rust_decimal::dec!(1_000_000)).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let supplier = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_supplier, created_by)
         VALUES ($1, 'Elektrik Kurumu', true, $2)",
    )
    .bind(supplier)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let categories: Vec<ExpenseCategory> = admin.get("/api/v1/expense-categories").await.json();
    let category = |name: &str| categories.iter().find(|c| c.input.name == name).unwrap().id;
    World {
        rent: category("Kira"),
        electricity: category("Elektrik"),
        admin,
        till,
        supplier,
    }
}

fn rent_template(world: &World) -> RecurringExpenseInput {
    RecurringExpenseInput {
        category_id: world.rent,
        description: "Dükkân kirası".to_owned(),
        payee_id: None,
        money_account_id: Some(world.till),
        currency: Currency::Try,
        net_amount: dec!(15000),
        vat_percent: Decimal::ZERO,
        vat_amount: None,
        vat_deductible: true,
        frequency: Frequency::Monthly,
        day_of_month: 5,
        starts_on: date(2026, Month::November, 1),
        ends_on: None,
        is_active: true,
        notes: None,
    }
}

async fn save(client: &Client, id: Uuid, input: &RecurringExpenseInput) -> common::Reply {
    client
        .put(&format!("/api/v1/recurring-expenses/{id}"), input)
        .await
}

async fn reminders(client: &Client, on: Date) -> Vec<Reminder> {
    let reply = client.get(&format!("/api/v1/reminders?date={on}")).await;
    assert_eq!(reply.status, StatusCode::OK);
    reply.json::<Reminders>().today
}

fn periods(list: &[Reminder], template: Uuid) -> Vec<Date> {
    list.iter()
        .filter(|r| r.kind == ReminderKind::RecurringExpense && r.source_id == template)
        .map(|r| r.period.unwrap())
        .collect()
}

fn run(period: Date, expense_date: Date, net: Decimal) -> RecurringExpenseRun {
    RecurringExpenseRun {
        expense_id: Uuid::now_v7(),
        period,
        expense_date,
        net_amount: net,
        vat_percent: Decimal::ZERO,
        vat_amount: None,
        document_no: None,
        notes: None,
    }
}

async fn open_expense(
    client: &Client,
    template: Uuid,
    request: &RecurringExpenseRun,
) -> common::Reply {
    client
        .post(
            &format!("/api/v1/recurring-expenses/{template}/expense"),
            request,
        )
        .await
}

async fn lines(db: &PgPool, source: Uuid) -> Vec<(String, Decimal, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try
           FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND e.reverses_id IS NULL ORDER BY l.line_no",
    )
    .bind(source)
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_monthly_rent_reminds_every_month_and_opens_one_expense_per_period(db: PgPool) {
    let world = world(&db).await;
    let rent = Uuid::now_v7();
    let reply = save(&world.admin, rent, &rent_template(&world)).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let saved: RecurringExpense = reply.json();
    assert_eq!(saved.category_name, "Kira");
    assert_eq!(saved.money_account_name.as_deref(), Some("Kasa TL"));

    let november = date(2026, Month::November, 1);
    let december = date(2026, Month::December, 1);
    // Giderin gününe (5'i) 3 gün kala görünür.
    assert!(
        periods(
            &reminders(&world.admin, date(2026, Month::November, 1)).await,
            rent
        )
        .is_empty()
    );
    let list = reminders(&world.admin, date(2026, Month::November, 2)).await;
    assert_eq!(periods(&list, rent), [november]);
    let item = list.iter().find(|r| r.source_id == rent).unwrap();
    assert_eq!(item.title, "Dükkân kirası · Kasım 2026");
    assert_eq!(item.due_date, date(2026, Month::November, 5));
    assert_eq!(item.item_date, november);
    assert_eq!(item.days_left, 3);
    assert_eq!(item.amount, dec!(15000));
    assert_eq!(item.currency, Currency::Try);
    // Fişi açılmayan dönem listede kalır; ertesi ayın dönemi de gelir.
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2026, Month::December, 2)).await,
            rent
        ),
        [november, december]
    );

    // "Fişi oluştur": o dönemin masraf fişi şablonun kategorisi ve tutarıyla kesinleşir.
    let request = run(november, date(2026, Month::November, 5), dec!(15000));
    let reply = open_expense(&world.admin, rent, &request).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let expense: Expense = reply.json();
    assert_eq!(expense.id, request.expense_id);
    assert_eq!(expense.status, DocumentStatus::Posted);
    assert_eq!(expense.input.category_id, world.rent);
    assert_eq!(expense.category_name, "Kira");
    assert_eq!(expense.input.description, "Dükkân kirası · Kasım 2026");
    assert_eq!(expense.input.money_account_id, Some(world.till));
    assert_eq!(expense.gross_amount, dec!(15000));
    let ledger = lines(&db, expense.id).await;
    assert_eq!(ledger[0], ("770".to_owned(), dec!(15000), dec!(0)));
    assert_eq!(ledger.last().unwrap().2, dec!(15000));
    let (template, period): (Option<Uuid>, Option<Date>) =
        sqlx::query_as("SELECT recurring_expense_id, recurring_period FROM expenses WHERE id = $1")
            .bind(expense.id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((template, period), (Some(rent), Some(november)));

    // Aynı istek ikinci fiş açmaz; aynı döneme başka fiş açılamaz.
    let again = open_expense(&world.admin, rent, &request).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json::<Expense>().id, expense.id);
    let other = open_expense(
        &world.admin,
        rent,
        &run(november, date(2026, Month::November, 6), dec!(15000)),
    )
    .await;
    assert_eq!(other.status, StatusCode::CONFLICT);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM expenses")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    // Veritabanı da aynı dönemin ikinci geçerli fişini kabul etmez.
    let duplicate = sqlx::query(
        "INSERT INTO expenses (id, status, expense_date, category_id, description, money_account_id,
                               currency, net_amount, gross_amount, rate_try, eur_rate_try,
                               gross_try, gross_eur, created_by, recurring_expense_id,
                               recurring_period)
         SELECT $1, 'posted', expense_date, category_id, description, money_account_id, currency,
                net_amount, gross_amount, rate_try, eur_rate_try, gross_try, gross_eur,
                created_by, recurring_expense_id, recurring_period
           FROM expenses WHERE id = $2",
    )
    .bind(Uuid::now_v7())
    .bind(expense.id)
    .execute(&db)
    .await;
    assert!(duplicate.is_err());

    // Kasım fişi açıldı: Aralık'ta yalnız Aralık hatırlatılır, Ocak'ta Ocak da gelir.
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2026, Month::December, 2)).await,
            rent
        ),
        [december]
    );
    let december_run = run(december, date(2026, Month::December, 5), dec!(15000));
    assert_eq!(
        open_expense(&world.admin, rent, &december_run).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2027, Month::January, 2)).await,
            rent
        ),
        [date(2027, Month::January, 1)]
    );
    let listed: Vec<RecurringExpense> = world.admin.get("/api/v1/recurring-expenses").await.json();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].last_expense.as_ref().unwrap().period, december);

    // İptal edilen fiş dönemi boşaltır: dönem yeniden hatırlatılır, yeni fiş açılabilir.
    let cancelled = world
        .admin
        .post(
            &format!("/api/v1/expenses/{}/cancel", expense.id),
            &CancelDocument {
                reason: "Yanlış tutar".to_owned(),
            },
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK);
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2026, Month::December, 10)).await,
            rent
        ),
        [november]
    );
    let reopened = open_expense(
        &world.admin,
        rent,
        &run(november, date(2026, Month::November, 5), dec!(14500)),
    )
    .await;
    assert_eq!(reopened.status, StatusCode::CREATED);
    assert_eq!(reopened.json::<Expense>().gross_amount, dec!(14500));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_variable_bill_on_credit_is_corrected_when_the_expense_is_opened(db: PgPool) {
    let world = world(&db).await;
    let power = Uuid::now_v7();
    let template = RecurringExpenseInput {
        category_id: world.electricity,
        description: "Elektrik faturası".to_owned(),
        payee_id: Some(world.supplier),
        money_account_id: None,
        net_amount: dec!(1000),
        vat_percent: dec!(20),
        day_of_month: 31,
        ..rent_template(&world)
    };
    assert_eq!(
        save(&world.admin, power, &template).await.status,
        StatusCode::CREATED
    );
    // Ay 30 çekiyorsa ayın son günü; KDV dahil tahmini tutar.
    let list = reminders(&world.admin, date(2026, Month::November, 27)).await;
    let item = list.iter().find(|r| r.source_id == power).unwrap();
    assert_eq!(item.due_date, date(2026, Month::November, 30));
    assert_eq!(item.amount, dec!(1200));
    assert_eq!(item.party_name.as_deref(), Some("Elektrik Kurumu"));

    // Bu ayın faturası farklı: tutar fişte düzeltilir.
    let mut request = run(
        date(2026, Month::November, 1),
        date(2026, Month::November, 28),
        dec!(1234.56),
    );
    request.vat_percent = dec!(20);
    request.document_no = Some("EL-2026-11".to_owned());
    let reply = open_expense(&world.admin, power, &request).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let expense: Expense = reply.json();
    assert_eq!(expense.gross_amount, dec!(1481.47));
    assert_eq!(expense.input.payee_id, Some(world.supplier));
    assert_eq!(expense.input.document_no.as_deref(), Some("EL-2026-11"));
    assert_eq!(expense.category_name, "Elektrik");
    // Veresiye: tedarikçiye borç (320).
    assert!(
        lines(&db, expense.id)
            .await
            .iter()
            .any(|(code, _, credit)| code == "320" && *credit == dec!(1481.47))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn templates_are_checked_paused_skipped_and_quarterly(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let mut input = rent_template(&world);

    input.money_account_id = None;
    let reply = save(&world.admin, id, &input).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "money_account_id");
    input.money_account_id = Some(world.till);
    input.day_of_month = 0;
    input.ends_on = Some(date(2026, Month::October, 1));
    input.description = " ".to_owned();
    let fields: Vec<String> = save(&world.admin, id, &input)
        .await
        .problem()
        .errors
        .into_iter()
        .map(|e| e.field)
        .collect();
    assert_eq!(fields, ["description", "day_of_month", "ends_on"]);
    input = rent_template(&world);
    input.currency = Currency::Eur;
    let reply = save(&world.admin, id, &input).await;
    assert_eq!(reply.problem().errors[0].field, "money_account_id");

    // Üç aylık: başlangıç ayından sayılır.
    input = RecurringExpenseInput {
        description: "Sigorta".to_owned(),
        frequency: Frequency::Quarterly,
        day_of_month: 10,
        ..rent_template(&world)
    };
    // Çalışan da şablon girer (kart izni).
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert_eq!(
        save(&employee, id, &input).await.status,
        StatusCode::CREATED
    );
    assert!(
        periods(
            &reminders(&world.admin, date(2026, Month::December, 9)).await,
            id
        )
        .len()
            == 1
    );
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2027, Month::February, 7)).await,
            id
        ),
        [
            date(2026, Month::November, 1),
            date(2027, Month::February, 1)
        ]
    );
    // Şablonun dönemi olmayan ay için fiş açılmaz.
    let reply = open_expense(
        &world.admin,
        id,
        &run(
            date(2026, Month::December, 1),
            date(2026, Month::December, 10),
            dec!(100),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "period");

    // Bir dönem atlanınca bir daha hatırlatılmaz.
    let skip = ReminderLogInput {
        id: Uuid::now_v7(),
        kind: ReminderKind::RecurringExpense,
        source_id: id,
        item_date: date(2026, Month::November, 1),
        action: ReminderAction::Skipped,
        snooze_until: None,
        note: Some("Peşin ödendi".to_owned()),
    };
    assert_eq!(
        world
            .admin
            .post("/api/v1/reminders/log", &skip)
            .await
            .status,
        StatusCode::CREATED
    );
    assert_eq!(
        periods(
            &reminders(&world.admin, date(2027, Month::February, 7)).await,
            id
        ),
        [date(2027, Month::February, 1)]
    );

    // Durdurulan şablon hatırlatılmaz; değişiklik geçmişe yazılır.
    input.is_active = false;
    assert_eq!(save(&world.admin, id, &input).await.status, StatusCode::OK);
    assert!(
        periods(
            &reminders(&world.admin, date(2027, Month::February, 7)).await,
            id
        )
        .is_empty()
    );
    let changes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE entity_type = 'recurring_expense' AND entity_id = $1",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(changes, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_template_list_shows_the_next_open_period(db: PgPool) {
    let world = world(&db).await;
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    let this_month = today.replace_day(1).unwrap();
    let id = Uuid::now_v7();
    let input = RecurringExpenseInput {
        starts_on: this_month,
        day_of_month: 28,
        ..rent_template(&world)
    };
    let saved: RecurringExpense = save(&world.admin, id, &input).await.json();
    assert_eq!(saved.next_period, Some(this_month));
    assert_eq!(saved.next_due, Some(this_month.replace_day(28).unwrap()));
    assert_eq!(saved.last_expense, None);

    // Bu ayın dönemi atlanınca sıradaki dönem gelecek ay.
    let skip = ReminderLogInput {
        id: Uuid::now_v7(),
        kind: ReminderKind::RecurringExpense,
        source_id: id,
        item_date: this_month,
        action: ReminderAction::Skipped,
        snooze_until: None,
        note: None,
    };
    assert_eq!(
        world
            .admin
            .post("/api/v1/reminders/log", &skip)
            .await
            .status,
        StatusCode::CREATED
    );
    let next_month = (this_month + Duration::days(32)).replace_day(1).unwrap();
    let listed: Vec<RecurringExpense> = world.admin.get("/api/v1/recurring-expenses").await.json();
    assert_eq!(listed[0].next_period, Some(next_month));
}
