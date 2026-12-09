//! Teklif ve proforma testleri (Faz 3 3.1): taslak, numara serisi, durum geçişleri, faturaya
//! dönüştürme, PDF. Teklif stok hareketi ve yevmiye üretmez.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    AuditPage, ConvertQuote, CopyQuote, DocumentStatus, MoneyAccountInput, MoneyAccountKind,
    PostSalesInvoice, ProblemCode, Quote, QuoteInput, QuoteKind, QuoteLineInput, QuoteStatus,
    QuoteSummary, RejectQuote, SalesInvoice,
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
    customer: Uuid,
    dish: Uuid,
    pipette: Uuid,
    admin: Client,
}

async fn user_id(db: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users ORDER BY created_at LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn product(db: &PgPool, code: &str, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, $2, $3, 'goods', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', true, $4)",
    )
    .bind(id)
    .bind(code)
    .bind(name)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

/// EUR maliyetli parti açar (açılış stoğu).
async fn lot(db: &PgPool, product: Uuid, expiry: Date, quantity: i32) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, $3, 'opening', $1, '2026-11-01', 'EUR', 60, 2940, 60)",
    )
    .bind(id)
    .bind(product)
    .bind(expiry)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur,
                                      source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', $3, 2940, 60, 'opening', $2, '2026-11-01', $4)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(quantity)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, payment_term_days, created_by)
         VALUES ($1, 'X Tüp Bebek', true, 60, $2)",
    )
    .bind(customer)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    for (currency, rate) in [("EUR", dec!(50)), ("USD", dec!(42))] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ('2026-11-24', $1, 'buying', $2, 'tcmb')",
        )
        .bind(currency)
        .bind(rate)
        .execute(db)
        .await
        .unwrap();
    }
    World {
        customer,
        dish: product(db, "DSH-100", "100 MM DISH").await,
        pipette: product(db, "PIP-1", "ICSI PIPET").await,
        admin,
    }
}

fn line(product: Uuid, quantity: u32, price: Decimal, discount: Decimal) -> QuoteLineInput {
    QuoteLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        description: "Kalem".to_owned(),
        quantity,
        unit_price: price,
        discount_percent: discount,
        vat_percent: dec!(5),
    }
}

fn draft(world: &World, kind: QuoteKind, lines: Vec<QuoteLineInput>) -> QuoteInput {
    QuoteInput {
        kind,
        customer_id: world.customer,
        quote_date: day(24),
        valid_until: Some(day(30)),
        currency: Currency::Eur,
        notes: Some("Teslim süresi iki hafta.".to_owned()),
        lines,
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/quotes/{id}")
}

async fn counts(db: &PgPool) -> (i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM stock_movements), (SELECT count(*) FROM journal_entries)",
    )
    .fetch_one(db)
    .await
    .unwrap()
}

/// Taslak açar ve gönderir; gönderilmiş teklifi döndürür.
async fn sent(client: &Client, input: &QuoteInput) -> Quote {
    let id = Uuid::now_v7();
    let reply = client.put(&url(id), input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = client.post(&format!("{}/send", url(id)), &()).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_quote_moves_through_its_states_without_stock_or_ledger(db: PgPool) {
    let world = world(&db).await;
    lot(&db, world.dish, day(30).replace_year(2028).unwrap(), 20).await;
    let before = counts(&db).await;

    let id = Uuid::now_v7();
    let mut input = draft(
        &world,
        QuoteKind::Quote,
        vec![line(world.dish, 10, dec!(100), dec!(0))],
    );
    let reply = world.admin.put(&url(id), &input).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let saved: Quote = reply.json();
    assert_eq!(saved.status, QuoteStatus::Draft);
    assert_eq!(saved.quote_no, None);
    assert_eq!(saved.gross_amount, dec!(1050.00));

    // Taslak düzenlenir: %10 iskonto.
    input.lines[0].discount_percent = dec!(10);
    let reply = world.admin.put(&url(id), &input).await;
    assert_eq!(reply.status, StatusCode::OK);
    let saved: Quote = reply.json();
    assert_eq!(saved.net_amount, dec!(900.00));
    assert_eq!(saved.vat_amount, dec!(45.00));
    assert_eq!(saved.gross_amount, dec!(945.00));

    // Taslak için karar girilmez, fatura açılmaz.
    let reply = world.admin.post(&format!("{}/accept", url(id)), &()).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let reply = world
        .admin
        .post(
            &format!("{}/invoice", url(id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: Some(day(24)),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    let reply = world.admin.post(&format!("{}/send", url(id)), &()).await;
    assert_eq!(reply.status, StatusCode::OK);
    let quote: Quote = reply.json();
    assert_eq!(quote.status, QuoteStatus::Sent);
    assert_eq!(quote.quote_no.as_deref(), Some("TK-2026-0001"));
    assert!(quote.sent_at.is_some());
    assert_eq!(quote.sent_by.as_deref(), Some("ali"));
    // Tekrar eden istek numarayı değiştirmez.
    let again: Quote = world
        .admin
        .post(&format!("{}/send", url(id)), &())
        .await
        .json();
    assert_eq!(again.quote_no.as_deref(), Some("TK-2026-0001"));

    // Gönderilmiş teklif değiştirilemez ve silinemez.
    let reply = world.admin.put(&url(id), &input).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Kopyala"));
    let reply = world.admin.delete(&url(id)).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    // Veritabanı da korur.
    let direct = sqlx::query("UPDATE quotes SET gross_amount = 1 WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await;
    assert!(direct.is_err());
    let direct = sqlx::query("UPDATE quote_lines SET quantity = 1 WHERE quote_id = $1")
        .bind(id)
        .execute(&db)
        .await;
    assert!(direct.is_err());

    // Kabul ↔ ret.
    let accepted: Quote = world
        .admin
        .post(&format!("{}/accept", url(id)), &())
        .await
        .json();
    assert_eq!(accepted.status, QuoteStatus::Accepted);
    assert!(accepted.decided_at.is_some());
    let reply = world
        .admin
        .post(
            &format!("{}/reject", url(id)),
            &RejectQuote {
                reason: Some(" fiyat yüksek ".to_owned()),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let rejected: Quote = reply.json();
    assert_eq!(rejected.status, QuoteStatus::Rejected);
    assert_eq!(rejected.reject_reason.as_deref(), Some("fiyat yüksek"));
    // Reddedilmiş teklif faturaya dönmez.
    let reply = world
        .admin
        .post(
            &format!("{}/invoice", url(id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: Some(day(24)),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let accepted: Quote = world
        .admin
        .post(&format!("{}/accept", url(id)), &())
        .await
        .json();
    assert_eq!(accepted.status, QuoteStatus::Accepted);
    assert_eq!(accepted.reject_reason, None);

    // Hiçbir aşamada stok hareketi ya da yevmiye yok.
    assert_eq!(counts(&db).await, before);

    // Değişiklik geçmişi.
    let page: AuditPage = world
        .admin
        .get(&format!("/api/v1/audit?entity_type=quote&entity_id={id}"))
        .await
        .json();
    let actions: Vec<&str> = page.entries.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(
        actions,
        ["accept", "reject", "accept", "send", "update", "create"]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_kind_has_its_own_gapless_series(db: PgPool) {
    let world = world(&db).await;
    let lines = || vec![line(world.dish, 1, dec!(10), dec!(0))];
    let first = sent(&world.admin, &draft(&world, QuoteKind::Quote, lines())).await;
    let proforma = sent(&world.admin, &draft(&world, QuoteKind::Proforma, lines())).await;
    // Silinen taslak numara harcamaz.
    let wasted = Uuid::now_v7();
    world
        .admin
        .put(&url(wasted), &draft(&world, QuoteKind::Quote, lines()))
        .await;
    assert_eq!(
        world.admin.delete(&url(wasted)).await.status,
        StatusCode::NO_CONTENT
    );
    let second = sent(&world.admin, &draft(&world, QuoteKind::Quote, lines())).await;
    assert_eq!(first.quote_no.as_deref(), Some("TK-2026-0001"));
    assert_eq!(proforma.quote_no.as_deref(), Some("PF-2026-0001"));
    assert_eq!(second.quote_no.as_deref(), Some("TK-2026-0002"));

    // Liste ve süzgeçler.
    let all: Vec<QuoteSummary> = world.admin.get("/api/v1/quotes").await.json();
    assert_eq!(all.len(), 3);
    let proformas: Vec<QuoteSummary> = world.admin.get("/api/v1/quotes?kind=proforma").await.json();
    assert_eq!(proformas.len(), 1);
    assert_eq!(proformas[0].quote_no.as_deref(), Some("PF-2026-0001"));
    let found: Vec<QuoteSummary> = world
        .admin
        .get("/api/v1/quotes?q=tk-2026-0002")
        .await
        .json();
    assert_eq!(found.len(), 1);
    let by_customer: Vec<QuoteSummary> = world
        .admin
        .get("/api/v1/quotes?q=t%C3%BCp%20bebek")
        .await
        .json();
    assert_eq!(by_customer.len(), 3);
    let drafts: Vec<QuoteSummary> = world.admin.get("/api/v1/quotes?status=draft").await.json();
    assert!(drafts.is_empty());
    let reply = world.admin.get("/api/v1/quotes?status=posted").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_accepted_quote_becomes_a_draft_invoice_once(db: PgPool) {
    let world = world(&db).await;
    let dish_lot = lot(&db, world.dish, day(30).replace_year(2028).unwrap(), 20).await;
    lot(&db, world.pipette, day(30).replace_year(2028).unwrap(), 20).await;
    let input = QuoteInput {
        currency: Currency::Usd,
        ..draft(
            &world,
            QuoteKind::Proforma,
            vec![
                line(world.dish, 3, dec!(42.5), dec!(5)),
                QuoteLineInput {
                    vat_percent: dec!(16),
                    ..line(world.pipette, 2, dec!(12.75), dec!(0))
                },
            ],
        )
    };
    let quote = sent(&world.admin, &input).await;
    let accepted: Quote = world
        .admin
        .post(&format!("{}/accept", url(quote.id)), &())
        .await
        .json();
    assert_eq!(accepted.status, QuoteStatus::Accepted);
    let before = counts(&db).await;

    let invoice_id = Uuid::now_v7();
    let request = ConvertQuote {
        id: invoice_id,
        invoice_date: Some(day(24)),
    };
    let reply = world
        .admin
        .post(&format!("{}/invoice", url(quote.id)), &request)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let invoice: SalesInvoice = reply.json();
    assert_eq!(invoice.status, DocumentStatus::Draft);
    assert_eq!(invoice.customer_id, world.customer);
    assert_eq!(invoice.currency, Currency::Usd);
    assert_eq!(invoice.invoice_date, day(24));
    // Vade müşterinin 60 günü.
    assert_eq!(invoice.due_date, day(24) + time::Duration::days(60));
    assert_eq!(invoice.gross_amount, quote.gross_amount);
    let reference = invoice.quote.clone().unwrap();
    assert_eq!(reference.id, quote.id);
    assert_eq!(reference.quote_no, "PF-2026-0001");
    assert_eq!(invoice.lines.len(), quote.lines.len());
    for (invoice_line, quote_line) in invoice.lines.iter().zip(&quote.lines) {
        let (a, b) = (&invoice_line.input, &quote_line.input);
        assert_eq!(a.product_id, b.product_id);
        assert_eq!(a.description, b.description);
        assert_eq!(a.quantity, b.quantity);
        assert_eq!(a.unit_price, b.unit_price);
        assert_eq!(a.discount_percent, b.discount_percent);
        assert_eq!(a.vat_percent, b.vat_percent);
        assert_eq!(invoice_line.net_amount, quote_line.net_amount);
        // Parti seçilmez: kesinleşirken FEFO.
        assert!(a.lots.is_empty());
    }
    // Dönüştürme de stok ve yevmiye üretmez.
    assert_eq!(counts(&db).await, before);

    let converted: Quote = world.admin.get(&url(quote.id)).await.json();
    assert_eq!(converted.status, QuoteStatus::Invoiced);
    assert_eq!(converted.invoices.len(), 1);
    assert_eq!(converted.invoices[0].id, invoice_id);
    assert!(!converted.can_invoice());

    // Aynı istek tekrarlanırsa aynı fatura döner; başka bir istek reddedilir.
    let again = world
        .admin
        .post(&format!("{}/invoice", url(quote.id)), &request)
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json::<SalesInvoice>().id, invoice_id);
    let second = world
        .admin
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: None,
            },
        )
        .await;
    assert_eq!(second.status, StatusCode::CONFLICT);
    assert!(
        second
            .problem()
            .title
            .contains("zaten faturaya dönüştürüldü")
    );
    let invoices: i64 = sqlx::query_scalar("SELECT count(*) FROM sales_invoices")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(invoices, 1);
    // Faturalanmış teklifin kararı değişmez.
    let reply = world
        .admin
        .post(
            &format!("{}/reject", url(quote.id)),
            &RejectQuote::default(),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    // Taslak fatura kesilir: stok FEFO ile düşer, yevmiye yazılır.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{invoice_id}/post"),
            &PostSalesInvoice {
                form_no: 501,
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted: SalesInvoice = reply.json();
    assert_eq!(posted.invoice_no.as_deref(), Some("KM-2026-00001"));
    assert_eq!(
        posted.quote.map(|q| q.quote_no).as_deref(),
        Some("PF-2026-0001")
    );
    let dish_left: i32 = sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
        .bind(dish_lot)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(dish_left, 17);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_quote_whose_invoice_was_deleted_can_be_converted_again(db: PgPool) {
    let world = world(&db).await;
    let quote = sent(
        &world.admin,
        &draft(
            &world,
            QuoteKind::Quote,
            vec![line(world.dish, 1, dec!(10), dec!(0))],
        ),
    )
    .await;
    // Gönderilmiş teklif kabul beklemeden de dönüştürülür; kabul edilmiş sayılır.
    let first = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: first,
                invoice_date: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let converted: Quote = world.admin.get(&url(quote.id)).await.json();
    assert_eq!(converted.status, QuoteStatus::Invoiced);
    assert!(converted.decided_at.is_some());

    assert_eq!(
        world
            .admin
            .delete(&format!("/api/v1/sales-invoices/{first}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let orphan: Quote = world.admin.get(&url(quote.id)).await.json();
    assert!(orphan.invoices.is_empty());
    assert!(orphan.can_invoice());
    let reply = world
        .admin
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_employee_prepares_sends_and_converts(db: PgPool) {
    let world = world(&db).await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    let quote = sent(
        &employee,
        &draft(
            &world,
            QuoteKind::Quote,
            vec![line(world.dish, 2, dec!(10), dec!(0))],
        ),
    )
    .await;
    assert_eq!(quote.sent_by.as_deref(), Some("ayse"));
    let reply = employee
        .post(
            &format!("{}/reject", url(quote.id)),
            &RejectQuote::default(),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = employee
        .post(&format!("{}/accept", url(quote.id)), &())
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = employee
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn drafts_are_validated_and_empty_ones_are_not_sent(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &url(id),
            &QuoteInput {
                valid_until: Some(day(1)),
                ..draft(
                    &world,
                    QuoteKind::Quote,
                    vec![line(Uuid::now_v7(), 1, dec!(10), dec!(0))],
                )
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Validation);
    let fields: Vec<&str> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["valid_until", "lines[0]"]);

    // Kalemsiz taslak kaydedilir ama gönderilmez.
    let reply = world
        .admin
        .put(&url(id), &draft(&world, QuoteKind::Quote, Vec::new()))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let reply = world.admin.post(&format!("{}/send", url(id)), &()).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let numbered: i64 = sqlx::query_scalar("SELECT count(*) FROM document_series")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(numbered, 0);

    assert_eq!(
        world.admin.get(&url(Uuid::now_v7())).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sent_quote_is_corrected_through_a_copy(db: PgPool) {
    let world = world(&db).await;
    let quote = sent(
        &world.admin,
        &draft(
            &world,
            QuoteKind::Proforma,
            vec![
                line(world.dish, 2, dec!(10), dec!(0)),
                line(world.pipette, 1, dec!(5), dec!(0)),
            ],
        ),
    )
    .await;
    let copy_id = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            &format!("{}/copy", url(quote.id)),
            &CopyQuote {
                id: copy_id,
                revise: false,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let copy: Quote = reply.json();
    assert_eq!(copy.status, QuoteStatus::Draft);
    assert_eq!(copy.kind, QuoteKind::Proforma);
    assert_eq!(copy.quote_no, None);
    assert_eq!(copy.lines.len(), 2);
    assert_eq!(copy.gross_amount, quote.gross_amount);
    assert_eq!(copy.notes, quote.notes);
    // Geçerlilik süresi korunur (6 gün).
    assert_eq!(
        copy.valid_until.unwrap() - copy.quote_date,
        time::Duration::days(6)
    );
    let again = world
        .admin
        .post(
            &format!("{}/copy", url(quote.id)),
            &CopyQuote {
                id: copy_id,
                revise: false,
            },
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    // Kopya düzenlenebilir.
    let reply = world
        .admin
        .put(
            &url(copy_id),
            &draft(
                &world,
                QuoteKind::Proforma,
                vec![line(world.dish, 3, dec!(10), dec!(0))],
            ),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn editing_a_sent_quote_opens_a_new_version_that_replaces_it(db: PgPool) {
    let world = world(&db).await;
    let quote = sent(
        &world.admin,
        &draft(
            &world,
            QuoteKind::Quote,
            vec![
                line(world.dish, 2, dec!(10), dec!(0)),
                line(world.pipette, 1, dec!(5), dec!(0)),
            ],
        ),
    )
    .await;
    let old_no = quote.quote_no.clone().unwrap();
    // "Düzenle": yeni sürüm taslak olarak açılır; eski teklif gönderilmiş kalır.
    let revise = |id: Uuid| CopyQuote { id, revise: true };
    let version_id = Uuid::now_v7();
    let reply = world
        .admin
        .post(&format!("{}/copy", url(quote.id)), &revise(version_id))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let version: Quote = reply.json();
    assert_eq!(version.status, QuoteStatus::Draft);
    assert_eq!(version.revises_no.as_deref(), Some(old_no.as_str()));
    // İkinci kez "Düzenle": aynı taslak açılır.
    let again: Quote = world
        .admin
        .post(&format!("{}/copy", url(quote.id)), &revise(Uuid::now_v7()))
        .await
        .json();
    assert_eq!(again.id, version_id);
    // Müşteri iskonto istedi, bir kalem çıktı.
    let reply = world
        .admin
        .put(
            &url(version_id),
            &draft(
                &world,
                QuoteKind::Quote,
                vec![line(world.dish, 2, dec!(10), dec!(10))],
            ),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = world
        .admin
        .post(&format!("{}/send", url(version_id)), &serde_json::json!({}))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let new: Quote = reply.json();
    assert_ne!(new.quote_no.as_deref(), Some(old_no.as_str()));
    // Eski teklif kapandı: yerine yeni sürüm gönderildi.
    let old: Quote = world.admin.get(&url(quote.id)).await.json();
    assert_eq!(old.status, QuoteStatus::Rejected);
    assert_eq!(
        old.reject_reason,
        Some(format!("Yerine {} gönderildi.", new.quote_no.unwrap()))
    );
    // Kapanan teklif yeniden düzenlenmez.
    let reply = world
        .admin
        .post(&format!("{}/copy", url(quote.id)), &revise(Uuid::now_v7()))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn quote_and_proforma_print_as_pdf(db: PgPool) {
    let world = world(&db).await;
    let account = MoneyAccountInput {
        kind: MoneyAccountKind::Bank,
        name: "Örnek Banka EUR".to_owned(),
        currency: Currency::Eur,
        iban: Some("TR330006100519786457841326".to_owned()),
        is_active: true,
    };
    let reply = world
        .admin
        .put(
            &format!("/api/v1/money-accounts/{}", Uuid::now_v7()),
            &account,
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);

    let many: Vec<QuoteLineInput> = (0..60)
        .map(|n| line(world.dish, n + 1, dec!(42.5), dec!(0)))
        .collect();
    for (kind, lines) in [
        (
            QuoteKind::Quote,
            vec![line(world.dish, 1, dec!(10), dec!(5))],
        ),
        (QuoteKind::Proforma, many),
    ] {
        let id = Uuid::now_v7();
        world.admin.put(&url(id), &draft(&world, kind, lines)).await;
        // Taslağın da PDF'i alınır.
        let reply = world.admin.get(&format!("{}/pdf", url(id))).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert!(reply.body.starts_with(b"%PDF"));
        world.admin.post(&format!("{}/send", url(id)), &()).await;
        let reply = world.admin.get(&format!("{}/pdf", url(id))).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert!(reply.body.starts_with(b"%PDF"));
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unanswered_quote_past_its_validity_is_expired(db: PgPool) {
    let world = world(&db).await;
    let old = |kind| QuoteInput {
        quote_date: Date::from_calendar_date(2020, Month::January, 1).unwrap(),
        valid_until: Some(Date::from_calendar_date(2020, Month::January, 15).unwrap()),
        ..draft(&world, kind, vec![line(world.dish, 1, dec!(10), dec!(0))])
    };
    let id = Uuid::now_v7();
    world.admin.put(&url(id), &old(QuoteKind::Quote)).await;
    let draft_quote: Quote = world.admin.get(&url(id)).await.json();
    assert!(!draft_quote.expired);
    let quote: Quote = world
        .admin
        .post(&format!("{}/send", url(id)), &())
        .await
        .json();
    assert!(quote.expired);
    assert_eq!(quote.quote_no.as_deref(), Some("TK-2020-0001"));
    let list: Vec<QuoteSummary> = world.admin.get("/api/v1/quotes").await.json();
    assert!(list[0].expired);
    let accepted: Quote = world
        .admin
        .post(&format!("{}/accept", url(id)), &())
        .await
        .json();
    assert!(!accepted.expired);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reissued_invoice_stays_linked_to_its_quote(db: PgPool) {
    let world = world(&db).await;
    lot(&db, world.dish, day(30).replace_year(2028).unwrap(), 20).await;
    let quote = sent(
        &world.admin,
        &draft(
            &world,
            QuoteKind::Quote,
            vec![line(world.dish, 2, dec!(10), dec!(0))],
        ),
    )
    .await;
    let invoice_id = Uuid::now_v7();
    world
        .admin
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: invoice_id,
                invoice_date: Some(day(24)),
            },
        )
        .await;
    let invoice_url = format!("/api/v1/sales-invoices/{invoice_id}");
    let reply = world
        .admin
        .post(
            &format!("{invoice_url}/post"),
            &PostSalesInvoice {
                form_no: 7,
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = world
        .admin
        .post(
            &format!("{invoice_url}/cancel"),
            &dirhem_api_types::CancelSalesInvoice {
                reason: "Yanlış tarih".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    // Bütün faturası iptal edilmiş teklif yeniden dönüştürülebilir …
    let cancelled: Quote = world.admin.get(&url(quote.id)).await.json();
    assert!(cancelled.can_invoice());

    // … ama fatura "düzelterek yeniden kes" ile açılınca yenisi de teklife bağlıdır.
    let new_id = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            &format!("{invoice_url}/reissue"),
            &serde_json::json!({ "id": new_id }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let reissued: SalesInvoice = reply.json();
    assert_eq!(reissued.quote.map(|q| q.id), Some(quote.id));
    let linked: Quote = world.admin.get(&url(quote.id)).await.json();
    assert_eq!(linked.invoices.len(), 2);
    assert!(!linked.can_invoice());
    let reply = world
        .admin
        .post(
            &format!("{}/invoice", url(quote.id)),
            &ConvertQuote {
                id: Uuid::now_v7(),
                invoice_date: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}
