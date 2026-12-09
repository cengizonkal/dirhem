//! Masraf fişi ve gider kategorisi testleri (Faz 2 3.9).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, DocumentStatus, EmployeeInput, Expense, ExpenseCategory, ExpenseCategoryInput,
    ExpenseInput, MoneyAccountInput, MoneyAccountKind,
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
    supplier: Uuid,
    categories: Vec<ExpenseCategory>,
}

impl World {
    fn category(&self, name: &str) -> Uuid {
        self.categories
            .iter()
            .find(|c| c.input.name == name)
            .unwrap()
            .id
    }
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-20', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(db)
    .await
    .unwrap();
    let till = Uuid::now_v7();
    admin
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
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let supplier = Uuid::now_v7();
    sqlx::query("INSERT INTO parties (id, name, is_supplier, created_by) VALUES ($1, 'Elektrik Kurumu', true, $2)")
        .bind(supplier)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
    let categories: Vec<ExpenseCategory> = admin.get("/api/v1/expense-categories").await.json();
    World {
        admin,
        till,
        supplier,
        categories,
    }
}

fn expense(category: Uuid, currency: Currency, net: Decimal, percent: Decimal) -> ExpenseInput {
    ExpenseInput {
        expense_date: day(20),
        category_id: category,
        description: "Kasım faturası".to_owned(),
        document_no: Some("A-123".to_owned()),
        payee_id: None,
        money_account_id: None,
        currency,
        net_amount: net,
        vat_percent: percent,
        vat_amount: None,
        vat_deductible: true,
        notes: None,
        employee_id: None,
    }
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
async fn categories_are_seeded_and_their_account_is_a_settings_matter(db: PgPool) {
    let world = world(&db).await;
    // 12 gider kategorisi, demirbaş alımı (255, Faz 3 göçü), akaryakıt (KDV oranları göçü) ve
    // ihtiyat sandığı primleri (göç 0039).
    assert_eq!(world.categories.len(), 15);
    // İki prim kategorisi: personel maliyetine sayılır, KDV'siz, aynı hesapta.
    let premium = |name: &str| {
        world
            .categories
            .iter()
            .find(|c| c.input.name == name)
            .unwrap()
    };
    let (social, fund) = (
        premium("Sosyal sigorta primleri"),
        premium("İhtiyat sandığı primleri"),
    );
    assert!(social.input.personnel_cost && fund.input.personnel_cost);
    assert_eq!(fund.input.vat_percent, Some(dec!(0)));
    assert_eq!(fund.input.account_id, social.input.account_id);
    // KDV oranları 2025 KDV Oranları Tüzüğü'ne göre gelir; içeriği karışık olanda oran yoktur.
    let rate = |name: &str| {
        world
            .categories
            .iter()
            .find(|c| c.input.name == name)
            .unwrap()
            .input
            .vat_percent
    };
    assert_eq!(rate("Yemek"), Some(dec!(5)));
    assert_eq!(rate("Akaryakıt"), Some(dec!(10)));
    assert_eq!(rate("Elektrik"), Some(dec!(10)));
    assert_eq!(rate("Araç"), Some(dec!(16)));
    assert_eq!(rate("Kira"), Some(dec!(0)));
    assert_eq!(rate("Demirbaş alımı"), None);
    assert_eq!(
        world
            .categories
            .iter()
            .find(|c| c.input.name == "Akaryakıt")
            .unwrap()
            .account_code,
        "760",
        "akaryakıt araç kategorisinin hesabına yazılır"
    );
    let assets = world
        .categories
        .iter()
        .find(|c| c.input.name == "Demirbaş alımı")
        .unwrap();
    assert_eq!(assets.account_code, "255");
    let rent = world
        .categories
        .iter()
        .find(|c| c.input.name == "Kira")
        .unwrap();
    assert_eq!(rent.account_code, "770");
    let gifts = world
        .categories
        .iter()
        .find(|c| c.input.name == "Müşterilere verilen hediyeler")
        .unwrap();
    assert_eq!(gifts.account_code, "760");

    let change = ExpenseCategoryInput {
        name: "Kira".to_owned(),
        account_id: gifts.input.account_id,
        is_active: true,
        personnel_cost: true,
        vat_percent: Some(dec!(16.00)),
    };
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee
            .put(&format!("/api/v1/expense-categories/{}", rent.id), &change)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let reply = world
        .admin
        .put(&format!("/api/v1/expense-categories/{}", rent.id), &change)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let saved = reply.json::<ExpenseCategory>();
    assert_eq!(saved.account_code, "760");
    assert!(saved.input.personnel_cost);
    // Kategorinin KDV oranı saklanır; masraf fişi kategori seçilince bu oranı alır.
    assert_eq!(saved.input.vat_percent, Some(dec!(16)));
    let listed = world
        .admin
        .get("/api/v1/expense-categories")
        .await
        .json::<Vec<ExpenseCategory>>();
    let rent_listed = listed.iter().find(|c| c.id == rent.id).unwrap();
    assert_eq!(rent_listed.input.vat_percent, Some(dec!(16)));
    // Oran boşaltılabilir.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/expense-categories/{}", rent.id),
            &ExpenseCategoryInput {
                vat_percent: None,
                ..change.clone()
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json::<ExpenseCategory>().input.vat_percent, None);
    let reply = world
        .admin
        .put(
            &format!("/api/v1/expense-categories/{}", rent.id),
            &ExpenseCategoryInput {
                vat_percent: Some(dec!(101)),
                ..change.clone()
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Başlangıçta yalnızca iki prim kategorisi personel maliyetine sayılır.
    let flagged: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM expense_categories WHERE personnel_cost AND id <> $1 ORDER BY name",
    )
    .bind(rent.id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        flagged,
        ["İhtiyat sandığı primleri", "Sosyal sigorta primleri"]
    );
    // Gelir hesabı gider kategorisine bağlanmaz.
    let income: Uuid = sqlx::query_scalar("SELECT id FROM accounts WHERE code = '600'")
        .fetch_one(&db)
        .await
        .unwrap();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/expense-categories/{}", rent.id),
            &ExpenseCategoryInput {
                account_id: income,
                ..change
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_cash_expense_posts_expense_vat_and_till(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let mut input = expense(
        world.category("Elektrik"),
        Currency::Try,
        dec!(1000),
        dec!(16),
    );
    input.money_account_id = Some(world.till);
    let url = format!("/api/v1/expenses/{id}");
    let reply = world.admin.put(&url, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let saved: Expense = reply.json();
    assert_eq!(saved.status, DocumentStatus::Posted);
    assert_eq!(
        (saved.gross_amount, saved.gross_try),
        (dec!(1160.00), dec!(1160.00))
    );
    assert_eq!(
        lines(&db, id).await,
        [
            ("770".to_owned(), dec!(1000), dec!(0)),
            ("191".to_owned(), dec!(160), dec!(0)),
            ("100.01".to_owned(), dec!(0), dec!(1160)),
        ]
    );
    // Aynı istek ikinci fiş açmaz.
    assert_eq!(world.admin.put(&url, &input).await.status, StatusCode::OK);
    let entries: i64 =
        sqlx::query_scalar("SELECT count(*) FROM journal_entries WHERE source_type = 'expense'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(entries, 1);

    // İptal: çalışan yapamaz; yönetici yapınca hesaplar sıfırlanır.
    let cancel = CancelDocument {
        reason: "yanlış tutar".to_owned(),
    };
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee
            .post(&format!("{url}/cancel"), &cancel)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let reply = world.admin.post(&format!("{url}/cancel"), &cancel).await;
    assert_eq!(reply.json::<Expense>().status, DocumentStatus::Cancelled);
    // Kasaya konan para (331 → 100.01) dışında hesaplar sıfırlanır.
    let open: Vec<(String, Decimal)> = sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_type = 'expense'
          GROUP BY a.code
         HAVING sum(l.debit_try - l.credit_try) <> 0",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(open.is_empty(), "{open:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_credit_expense_owes_the_supplier_and_a_gift_keeps_its_vat(db: PgPool) {
    let world = world(&db).await;
    // Veresiye: belgedeki KDV tutarı yazılır.
    let id = Uuid::now_v7();
    let mut input = expense(
        world.category("Elektrik"),
        Currency::Try,
        dec!(1000),
        dec!(5),
    );
    input.payee_id = Some(world.supplier);
    input.vat_amount = Some(dec!(50.01));
    world
        .admin
        .put(&format!("/api/v1/expenses/{id}"), &input)
        .await;
    assert_eq!(
        lines(&db, id).await,
        [
            ("770".to_owned(), dec!(1000), dec!(0)),
            ("191".to_owned(), dec!(50.01), dec!(0)),
            ("320".to_owned(), dec!(0), dec!(1050.01)),
        ]
    );
    let party: Option<Uuid> = sqlx::query_scalar(
        "SELECT l.party_id FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          JOIN accounts a ON a.id = l.account_id WHERE e.source_id = $1 AND a.code = '320'",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(party, Some(world.supplier));

    // Hediyede KDV indirilmiyor: KDV gidere girer, 191 yok. EUR masraf, kur 50.
    let gift = Uuid::now_v7();
    let mut input = expense(
        world.category("Müşterilere verilen hediyeler"),
        Currency::Eur,
        dec!(100),
        dec!(16),
    );
    input.payee_id = Some(world.supplier);
    input.vat_deductible = false;
    world
        .admin
        .put(&format!("/api/v1/expenses/{gift}"), &input)
        .await;
    assert_eq!(
        lines(&db, gift).await,
        [
            ("760".to_owned(), dec!(5800), dec!(0)),
            ("320".to_owned(), dec!(0), dec!(5800)),
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn expense_input_is_checked(db: PgPool) {
    let world = world(&db).await;
    // EUR masraf TL kasadan ödenmez.
    let mut input = expense(world.category("Ofis"), Currency::Eur, dec!(10), dec!(0));
    input.money_account_id = Some(world.till);
    let reply = world
        .admin
        .put(&format!("/api/v1/expenses/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "money_account_id");
    // Ödeme yeri yok, açıklama boş, tutar sıfır.
    let mut input = expense(world.category("Ofis"), Currency::Try, dec!(0), dec!(0));
    input.description = " ".to_owned();
    let problem = world
        .admin
        .put(&format!("/api/v1/expenses/{}", Uuid::now_v7()), &input)
        .await
        .problem();
    let mut fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["description", "money_account_id", "net_amount"]);
}

/// Prim fişi personele bağlanır: personelin sayfasındaki "Primler" listesi `employee_id` ile,
/// Personel sayfasındaki "Girilen primler" listesi `personnel_cost` ile süzer. Personel yalnız
/// prim kategorisinde (personel maliyetine sayılır) seçilir.
#[sqlx::test(migrations = "../../migrations")]
async fn a_premium_expense_belongs_to_an_employee(db: PgPool) {
    let world = world(&db).await;
    let employee = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/employees/{employee}"),
            &EmployeeInput {
                name: "Ayşe Yılmaz".to_owned(),
                national_id: None,
                phone: None,
                hired_on: None,
                job_title: None,
                net_salary: dec!(60000),
                iban: None,
                is_active: true,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let premium_category = world.category("Sosyal sigorta primleri");
    let premium = ExpenseInput {
        description: "Kasım 2026 primi".to_owned(),
        money_account_id: Some(world.till),
        employee_id: Some(employee),
        ..expense(premium_category, Currency::Try, dec!(18450), dec!(0))
    };
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(&format!("/api/v1/expenses/{id}"), &premium)
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let saved: Expense = reply.json();
    assert_eq!(saved.input.employee_id, Some(employee));
    assert_eq!(saved.employee_name.as_deref(), Some("Ayşe Yılmaz"));

    // Personeli olmayan bir kira fişi: süzgeçlerin dışında kalır.
    let rent = ExpenseInput {
        money_account_id: Some(world.till),
        ..expense(world.category("Kira"), Currency::Try, dec!(1000), dec!(0))
    };
    let reply = world
        .admin
        .put(&format!("/api/v1/expenses/{}", Uuid::now_v7()), &rent)
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    for filter in [
        format!("employee_id={employee}"),
        "personnel_cost=true".to_owned(),
    ] {
        let list: Vec<Expense> = world
            .admin
            .get(&format!("/api/v1/expenses?{filter}"))
            .await
            .json();
        assert_eq!(
            list.iter().map(|e| e.id).collect::<Vec<_>>(),
            [id],
            "{filter}"
        );
    }
    let all: Vec<Expense> = world.admin.get("/api/v1/expenses").await.json();
    assert_eq!(all.len(), 2);

    // Personel yalnız prim kategorisinde seçilir; cari (tedarikçi) personel değildir.
    for wrong in [
        ExpenseInput {
            employee_id: Some(employee),
            ..rent.clone()
        },
        ExpenseInput {
            employee_id: Some(world.supplier),
            ..premium.clone()
        },
    ] {
        let reply = world
            .admin
            .put(&format!("/api/v1/expenses/{}", Uuid::now_v7()), &wrong)
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// Yanlış tarihle kesilen fiş tek adımda düzeltilir: eski fiş iptal olur, yerine yenisi kesilir;
/// belge eki ve demirbaş kartının bağı yeni fişe geçer.
#[sqlx::test(migrations = "../../migrations")]
async fn a_posted_expense_is_corrected_in_one_step(db: PgPool) {
    let world = world(&db).await;
    let old = Uuid::now_v7();
    let mut input = expense(
        world.category("Elektrik"),
        Currency::Try,
        dec!(1000),
        dec!(16),
    );
    input.money_account_id = Some(world.till);
    let reply = world
        .admin
        .put(&format!("/api/v1/expenses/{old}"), &input)
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    sqlx::query(
        "INSERT INTO attachments (id, entity_type, entity_id, file_name, content_type,
                                  size_bytes, sha256, uploaded_by)
         SELECT $1, 'expense', $2, 'fatura.pdf', 'application/pdf', 10, repeat('a', 64), id
           FROM users LIMIT 1",
    )
    .bind(Uuid::now_v7())
    .bind(old)
    .execute(&db)
    .await
    .unwrap();
    let asset = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO fixed_assets (id, name, acquired_on, expense_id, currency, cost, cost_try,
                                   cost_eur, created_by)
         SELECT $1, 'Sayaç', '2026-11-20', $2, 'TRY', 1000, 1000, 20, id FROM users LIMIT 1",
    )
    .bind(asset)
    .bind(old)
    .execute(&db)
    .await
    .unwrap();

    // İptal izni olmayan düzeltemez; eski fiş olduğu gibi kalır.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let new = Uuid::now_v7();
    let url = format!("/api/v1/expenses/{new}?replaces={old}");
    input.expense_date = day(22);
    assert_eq!(
        employee.put(&url, &input).await.status,
        StatusCode::FORBIDDEN
    );
    // Yeni fiş kesilemezse (açıklama boş) eski fiş iptal olmaz.
    let mut broken = input.clone();
    broken.description = String::new();
    assert_eq!(
        world.admin.put(&url, &broken).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let untouched: Expense = world
        .admin
        .get(&format!("/api/v1/expenses/{old}"))
        .await
        .json();
    assert_eq!(untouched.status, DocumentStatus::Posted);

    // Doğru tarih 22 Kasım.
    let reply = world.admin.put(&url, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let corrected: Expense = reply.json();
    assert_eq!(corrected.id, new);
    assert_eq!(corrected.status, DocumentStatus::Posted);
    assert_eq!(corrected.input.expense_date, day(22));
    assert_eq!(corrected.gross_amount, dec!(1160.00));
    assert_eq!(corrected.attachment_count, 1);

    let cancelled: Expense = world
        .admin
        .get(&format!("/api/v1/expenses/{old}"))
        .await
        .json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert_eq!(
        cancelled.cancel_reason.as_deref(),
        Some("Düzeltildi: yerine 22.11.2026 tarihli yeni fiş kesildi")
    );
    assert_eq!(cancelled.attachment_count, 0);
    let linked: Option<Uuid> =
        sqlx::query_scalar("SELECT expense_id FROM fixed_assets WHERE id = $1")
            .bind(asset)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(linked, Some(new));

    // Eski fişin kaydı ters kayıtla kapanır; yeni fişin kaydı yeni tarihlidir.
    let old_balance: Decimal = sqlx::query_scalar(
        "SELECT coalesce(sum(abs(t.net)), 0) FROM (
             SELECT sum(l.debit_try - l.credit_try) AS net
               FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
              WHERE e.source_id = $1 GROUP BY l.account_id) t",
    )
    .bind(old)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(old_balance, dec!(0));
    assert_eq!(
        lines(&db, new).await,
        [
            ("770".to_owned(), dec!(1000), dec!(0)),
            ("191".to_owned(), dec!(160), dec!(0)),
            ("100.01".to_owned(), dec!(0), dec!(1160)),
        ]
    );
    let entry_date: Date = sqlx::query_scalar(
        "SELECT entry_date FROM journal_entries WHERE source_id = $1 AND reverses_id IS NULL",
    )
    .bind(new)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(entry_date, day(22));

    // Aynı istek tekrar gelirse ikinci fiş açılmaz.
    let again = world.admin.put(&url, &input).await;
    assert_eq!(again.status, StatusCode::OK);
    let posted: i64 = sqlx::query_scalar("SELECT count(*) FROM expenses WHERE status = 'posted'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(posted, 1);

    // İptal edilmiş fiş düzeltilemez.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/expenses/{}?replaces={old}", Uuid::now_v7()),
            &input,
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}
