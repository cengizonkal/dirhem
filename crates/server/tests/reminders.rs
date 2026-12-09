//! Vade hatırlatmaları testleri (Faz 5 3.1): alacak ve çek ayardaki gün kadar önce listede,
//! hatırlatılan kalem kural gününe, ertelenen seçilen güne kadar görünmez.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    ChequeInput, DocumentKind, Payment, PaymentDirection, PaymentInput, PaymentMethod,
    PostSalesInvoice, Reminder, ReminderAction, ReminderKind, ReminderLogEntry, ReminderLogInput,
    ReminderRules, Reminders, SalesInvoiceInput, SalesLineInput, Settings,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Duration, Month};
use uuid::Uuid;

fn date(month: Month, day: u8) -> Date {
    Date::from_calendar_date(2026, month, day).unwrap()
}

struct World {
    admin: Client,
    customer: Uuid,
    user: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users ORDER BY created_at LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, phone, default_currency, payment_term_days,
                              created_by)
         VALUES ($1, 'Işık Tüp Bebek', true, '0533 123 45 67', 'EUR', 30, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-24', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(db)
    .await
    .unwrap();
    World {
        admin,
        customer,
        user,
    }
}

/// 24.11'de kesilen, vadesi `due` olan 1.000 EUR + %5 KDV satış faturası.
async fn invoice(world: &World, db: &PgPool, due: Date) -> Uuid {
    let service = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, expiry_tracked,
                               created_by)
         VALUES ($1, 'SRV-' || left($1::text, 8), 'Hizmet', 'service',
                 (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', false, $2)",
    )
    .bind(service)
    .bind(world.user)
    .execute(db)
    .await
    .unwrap();
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: date(Month::November, 24),
                due_date: Some(due),
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: service,
                    description: "Hizmet".to_owned(),
                    quantity: 1,
                    unit_price: dec!(1000),
                    discount_percent: Decimal::ZERO,
                    vat_percent: dec!(5),
                    lots: Vec::new(),
                }],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let posted = world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no: 1,
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(
        posted.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&posted.body)
    );
    id
}

/// 24.11'de alınan, vadesi `due` olan 2.000 EUR çek (avans; faturaya eşlenmez).
async fn cheque(world: &World, due: Date) -> Uuid {
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/payments/{id}"),
            &PaymentInput {
                direction: PaymentDirection::In,
                party_id: world.customer,
                payment_date: date(Month::November, 24),
                method: PaymentMethod::Cheque,
                money_account_id: None,
                cheque: Some(ChequeInput {
                    cheque_no: "778899".to_owned(),
                    bank_name: "İş Bankası".to_owned(),
                    drawer: None,
                    due_date: due,
                }),
                currency: Currency::Eur,
                amount: dec!(2000),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: Vec::new(),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(
        posted.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&posted.body)
    );
    posted.json::<Payment>().cheque.unwrap().id
}

/// Geçişte devralınmış açık alacak (eski programın faturası); tarihleri serbestçe seçilir.
async fn opening_item(world: &World, db: &PgPool, doc_no: Option<&str>, due: Date) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO opening_items (id, party_id, direction, doc_no, doc_date, due_date, currency,
                                    amount, rate_try, created_by)
         VALUES ($1, $2, 'receivable', $3, $4, $5, 'EUR', 500, 50, $6)",
    )
    .bind(id)
    .bind(world.customer)
    .bind(doc_no)
    .bind(due - Duration::days(30))
    .bind(due)
    .bind(world.user)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn reminders(client: &Client, on: Date) -> Reminders {
    let reply = client.get(&format!("/api/v1/reminders?date={on}")).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

fn find(list: &[Reminder], source: Uuid) -> Option<&Reminder> {
    list.iter().find(|r| r.source_id == source)
}

async fn today(db: &PgPool) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(db)
        .await
        .unwrap()
}

fn log(
    kind: ReminderKind,
    source: Uuid,
    item_date: Date,
    action: ReminderAction,
) -> ReminderLogInput {
    ReminderLogInput {
        id: Uuid::now_v7(),
        kind,
        source_id: source,
        item_date,
        action,
        snooze_until: None,
        note: None,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_receivable_and_a_cheque_appear_the_configured_days_before_their_due_day(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, &db, date(Month::December, 10)).await;
    let cheque = cheque(&world, date(Month::December, 20)).await;

    // Varsayılan kural: alacak 7 gün, çek 3 gün kala.
    let before = reminders(&world.admin, date(Month::December, 2)).await;
    assert!(find(&before.today, invoice).is_none());
    let first = reminders(&world.admin, date(Month::December, 3)).await;
    let item = find(&first.today, invoice).expect("vadeye 7 gün kala listede");
    assert_eq!(item.kind, ReminderKind::Receivable);
    assert_eq!(item.document_kind, Some(DocumentKind::SalesInvoice));
    assert_eq!(item.days_left, 7);
    assert_eq!(item.due_date, date(Month::December, 10));
    assert_eq!(item.amount, dec!(1050));
    assert_eq!(item.currency, Currency::Eur);
    assert_eq!(item.party_name.as_deref(), Some("Işık Tüp Bebek"));
    assert_eq!(item.phone.as_deref(), Some("0533 123 45 67"));
    assert!(item.title.starts_with("Fatura "), "{}", item.title);
    assert!(find(&first.today, cheque).is_none());

    assert!(
        find(
            &reminders(&world.admin, date(Month::December, 16))
                .await
                .today,
            cheque
        )
        .is_none()
    );
    let on_17 = reminders(&world.admin, date(Month::December, 17)).await;
    let item = find(&on_17.today, cheque).expect("çek vadesine 3 gün kala listede");
    assert_eq!(item.kind, ReminderKind::Cheque);
    assert_eq!(item.days_left, 3);
    assert_eq!(item.amount, dec!(2000));
    assert_eq!(item.title, "Çek 778899 · İş Bankası");
    // Hiç işlem görmeyen kalem, vadesi geçse de listede kalır; vadesi geçen önce gelir.
    assert_eq!(on_17.today[0].source_id, invoice);
    assert_eq!(on_17.today[0].days_left, -7);

    // Kural firma ayarıdır: alacak 10 gün kala, çek 0 (vade günü).
    let mut settings: Settings = world.admin.get("/api/v1/settings").await.json();
    assert_eq!(settings.fields.reminders, ReminderRules::default());
    settings.fields.legal_name = "Dirhem Ltd.".to_owned();
    settings.fields.reminders.receivable_days_before = 10;
    settings.fields.reminders.cheque_days_before = 0;
    let reply = world.admin.put("/api/v1/settings", &settings.fields).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply
            .json::<Settings>()
            .fields
            .reminders
            .receivable_days_before,
        10
    );
    assert!(
        find(
            &reminders(&world.admin, date(Month::November, 30))
                .await
                .today,
            invoice
        )
        .is_some()
    );
    assert!(
        find(
            &reminders(&world.admin, date(Month::December, 19))
                .await
                .today,
            cheque
        )
        .is_none()
    );
    assert!(
        find(
            &reminders(&world.admin, date(Month::December, 20))
                .await
                .today,
            cheque
        )
        .is_some()
    );

    // Çalışan da görür.
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert!(
        find(
            &reminders(&employee, date(Month::December, 20)).await.today,
            invoice
        )
        .is_some()
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reminded_item_waits_for_the_next_rule_day_and_a_snoozed_one_for_its_day(db: PgPool) {
    let world = world(&db).await;
    let today = today(&db).await;
    let soon = opening_item(&world, &db, Some("ESKI-1"), today + Duration::days(3)).await;
    let late = opening_item(&world, &db, None, today - Duration::days(10)).await;

    let list = reminders(&world.admin, today).await;
    let item = find(&list.today, soon).unwrap();
    assert_eq!(item.document_kind, Some(DocumentKind::Opening));
    assert_eq!(item.document_no.as_deref(), Some("ESKI-1"));
    let old = find(&list.today, late).unwrap();
    assert_eq!(old.document_no, None, "numarasız açılış kalemi");
    assert_eq!(old.title, "Açılış kalemi");

    // Hatırlatıldı: vade gününe kadar listeden düşer.
    let reminded = log(
        ReminderKind::Receivable,
        soon,
        today + Duration::days(3),
        ReminderAction::Reminded,
    );
    let reply = world.admin.post("/api/v1/reminders/log", &reminded).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let entry: ReminderLogEntry = reply.json();
    assert_eq!(entry.next_on, Some(today + Duration::days(3)));
    assert_eq!(entry.user_name, "ali");
    // Aynı istek ikinci kayıt açmaz.
    let again = world.admin.post("/api/v1/reminders/log", &reminded).await;
    assert_eq!(again.status, StatusCode::OK);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM reminder_log")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);

    let list = reminders(&world.admin, today).await;
    assert!(find(&list.today, soon).is_none());
    let waiting = find(&list.later, soon).expect("sonra gelecekler arasında");
    assert_eq!(
        waiting.last.as_ref().unwrap().action,
        ReminderAction::Reminded
    );
    assert!(
        find(
            &reminders(&world.admin, today + Duration::days(2))
                .await
                .today,
            soon
        )
        .is_none()
    );
    assert!(
        find(
            &reminders(&world.admin, today + Duration::days(3))
                .await
                .today,
            soon
        )
        .is_some()
    );

    // Ertelenen kalem ertelenen güne kadar görünmez; not ve kim saklanır.
    let mut snooze = log(
        ReminderKind::Receivable,
        late,
        today - Duration::days(10),
        ReminderAction::Snoozed,
    );
    snooze.note = Some("  Cuma ödeyecekmiş  ".to_owned());
    // Gün seçilmeden ve geçmiş güne ertelenmez.
    let reply = world.admin.post("/api/v1/reminders/log", &snooze).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "snooze_until");
    snooze.snooze_until = Some(today - Duration::days(1));
    let reply = world.admin.post("/api/v1/reminders/log", &snooze).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    snooze.snooze_until = Some(today + Duration::days(4));
    let reply = world.admin.post("/api/v1/reminders/log", &snooze).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    for day in 0..4 {
        let list = reminders(&world.admin, today + Duration::days(day)).await;
        assert!(find(&list.today, late).is_none(), "{day}. gün görünmemeli");
    }
    let list = reminders(&world.admin, today + Duration::days(4)).await;
    let back = find(&list.today, late).expect("ertelenen gün geri gelir");
    let last = back.last.as_ref().unwrap();
    assert_eq!(last.action, ReminderAction::Snoozed);
    assert_eq!(last.note.as_deref(), Some("Cuma ödeyecekmiş"));
    assert_eq!(last.next_on, Some(today + Duration::days(4)));

    // Vadesi geçmiş kalem hatırlatılınca vadeden sonraki haftalık güne kadar düşer.
    let reply = world
        .admin
        .post(
            "/api/v1/reminders/log",
            &log(
                ReminderKind::Receivable,
                late,
                today - Duration::days(10),
                ReminderAction::Reminded,
            ),
        )
        .await;
    assert_eq!(
        reply.json::<ReminderLogEntry>().next_on,
        Some(today + Duration::days(4))
    );

    // Bilinmeyen kalem kaydedilmez.
    let reply = world
        .admin
        .post(
            "/api/v1/reminders/log",
            &log(ReminderKind::Cheque, soon, today, ReminderAction::Reminded),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "source_id");

    // Ödenen kalem listeden çıkar.
    sqlx::query("DELETE FROM opening_items WHERE id = $1")
        .bind(soon)
        .execute(&db)
        .await
        .unwrap();
    let list = reminders(&world.admin, today + Duration::days(3)).await;
    assert!(find(&list.today, soon).is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn reminder_rules_are_checked_and_old_clients_keep_the_defaults(db: PgPool) {
    let world = world(&db).await;
    let mut body = serde_json::json!({
        "legal_name": "Dirhem Ltd.", "tax_office": null, "tax_no": null, "address": null,
        "phone": null, "rate_kind": "buying", "rate_date_rule": "same_day",
        "expiry_warn_days": [180, 90], "invoice_max_lines": 15,
    });
    // Kuralı göndermeyen istemci varsayılanları yazar.
    let reply = world.admin.put("/api/v1/settings", &body).await;
    assert_eq!(reply.status, StatusCode::OK);
    let saved: Settings = reply.json();
    assert_eq!(saved.fields.reminders, ReminderRules::default());
    let raw: serde_json::Value = world.admin.get("/api/v1/settings").await.json();
    assert_eq!(raw["receivable_days_before"], 7);
    assert_eq!(raw["overdue_repeat_days"], 7);
    assert_eq!(raw["cheque_days_before"], 3);
    assert_eq!(raw["recurring_days_before"], 3);

    body["overdue_repeat_days"] = 400.into();
    let reply = world.admin.put("/api/v1/settings", &body).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "overdue_repeat_days");

    // Tekrar 0: vade gününden sonra yeniden hatırlatılmaz.
    body["overdue_repeat_days"] = 0.into();
    assert_eq!(
        world.admin.put("/api/v1/settings", &body).await.status,
        StatusCode::OK
    );
    let today = today(&db).await;
    let late = opening_item(&world, &db, Some("ESKI-2"), today - Duration::days(1)).await;
    let reply = world
        .admin
        .post(
            "/api/v1/reminders/log",
            &log(
                ReminderKind::Receivable,
                late,
                today - Duration::days(1),
                ReminderAction::Reminded,
            ),
        )
        .await;
    assert_eq!(reply.json::<ReminderLogEntry>().next_on, None);
    let list = reminders(&world.admin, today + Duration::days(60)).await;
    assert!(find(&list.today, late).is_none());
    assert!(find(&list.later, late).is_none());
}
