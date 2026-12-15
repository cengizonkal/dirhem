//! e-Fatura testleri: hesap, kesme, yarım kalan gönderim, iptal ve deneme
//! (docs/e-fatura-plani.md). Maliye'nin yerinde `common::ministry` durur.

use std::sync::Arc;

use axum::http::StatusCode;
use dirhem_api_types::{
    CancelSalesInvoice, DeliverySummary, DocumentStatus, EInvoiceAccountInput, EInvoiceAlerts,
    EInvoiceBranch, EInvoiceEnabled, EInvoiceSettings, EInvoiceStatus, EInvoiceTrial,
    EInvoiceTrialInput, PostEInvoice, PostPreview, PostSalesInvoice, SalesInvoice,
    SalesInvoiceInput, SalesInvoiceSummary, SalesLineInput, SearchResults,
};
use dirhem_domain::Currency;
use dirhem_server::AppState;
use dirhem_server::e_invoice::{issue, jobs};
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

use crate::common::ministry::{Ministry, PASSWORD, Trouble, VKN};
use crate::common::{Client, Reply};

struct World {
    ministry: Arc<Ministry>,
    state: AppState,
    admin: Client,
    db: PgPool,
    today: Date,
    customer: Uuid,
    dish: Uuid,
    lot: Uuid,
}

/// Firma, müşteri, 1.000 adet stok ve kurlar; e-Fatura henüz kurulmadı.
async fn world(db: &PgPool) -> World {
    let ministry = Ministry::new();
    let state = ministry.state(db);
    let admin = Client::signed_in(db, "ali", "Yönetici")
        .await
        .with_state(state.clone());
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(db)
        .await
        .unwrap();
    let (customer, dish, lot) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, tax_no, address, payment_term_days, created_by)
         VALUES ($1, 'X Tüp Bebek', true, '987654321', E'1. Sokak\\nLefkoşa', 30, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT $1::date - 60, c, k, 50, 'kktcmb'
           FROM unnest(ARRAY['EUR', 'USD']) c, unnest(ARRAY['buying', 'selling']) k",
    )
    .bind(today)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, created_by)
         VALUES ($1, 'DSH-100', '100 MM DISH', 'goods',
                 (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $2)",
    )
    .bind(dish)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO lots (id, product_id, source_type, source_id, received_on, cost_currency,
                           unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, 'opening', $1, $3::date - 60, 'EUR', 60, 3000, 60)",
    )
    .bind(lot)
    .bind(dish)
    .bind(today)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', 1000, 3000, 60, 'opening', $2, $3::date - 60, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(lot)
    .bind(today)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    World {
        ministry,
        state,
        admin,
        db: db.clone(),
        today,
        customer,
        dish,
        lot,
    }
}

fn ok(reply: &Reply) {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
}

/// Kullanıcının gördüğü hata metni.
fn told(reply: &Reply) -> String {
    let problem = reply.problem();
    format!("{} {}", problem.title, problem.detail.unwrap_or_default())
}

const ACCOUNT: &str = "/api/v1/e-invoice/accounts/production";

/// Hesabı kaydeder, bağlantıyı dener ve kesmeyi açar.
async fn connected(db: &PgPool) -> World {
    let world = world(db).await;
    let account = EInvoiceAccountInput {
        username: "ornek".to_owned(),
        password: Some(PASSWORD.to_owned()),
    };
    ok(&world.admin.put(ACCOUNT, &account).await);
    ok(&world.admin.post(&format!("{ACCOUNT}/check"), &()).await);
    ok(&world
        .admin
        .put(
            "/api/v1/e-invoice/enabled",
            &EInvoiceEnabled { enabled: true },
        )
        .await);
    world
}

fn line(product: Uuid, quantity: u32, price: Decimal, discount: Decimal) -> SalesLineInput {
    SalesLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        description: "Kalem".to_owned(),
        quantity,
        unit_price: price,
        discount_percent: discount,
        vat_percent: dec!(5),
        lots: Vec::new(),
    }
}

impl World {
    fn input(&self, lines: Vec<SalesLineInput>) -> SalesInvoiceInput {
        SalesInvoiceInput {
            customer_id: self.customer,
            invoice_date: self.today,
            due_date: None,
            currency: Currency::Eur,
            notes: None,
            lines,
        }
    }

    async fn draft_of(&self, input: &SalesInvoiceInput) -> Uuid {
        let id = Uuid::now_v7();
        ok(&self.admin.put(&url(id), input).await);
        id
    }

    /// 3 × 33,335 EUR, %10 iskonto.
    async fn draft(&self) -> Uuid {
        self.draft_of(&self.input(vec![line(self.dish, 3, dec!(33.335), dec!(10))]))
            .await
    }

    async fn issue(&self, id: Uuid) -> Reply {
        self.admin
            .post(
                &format!("{}/post-e-invoice", url(id)),
                &PostEInvoice {
                    pending: Vec::new(),
                },
            )
            .await
    }

    async fn invoice(&self, id: Uuid) -> SalesInvoice {
        self.admin.get(&url(id)).await.json()
    }

    async fn cancel(&self, id: Uuid) -> Reply {
        self.admin
            .post(
                &format!("{}/cancel", url(id)),
                &CancelSalesInvoice {
                    reason: "Yanlış müşteri".to_owned(),
                },
            )
            .await
    }

    async fn stock(&self) -> i32 {
        sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
            .bind(self.lot)
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    async fn entries(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM journal_entries")
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    /// Bekleyen işlerin zamanı gelmiş gibi yapar ve arka plan işini bir kez çalıştırır.
    async fn background(&self) {
        sqlx::query(
            "UPDATE e_invoices SET created_at = created_at - interval '1 hour',
                                   next_try_at = now() - interval '1 second',
                                   cancel_started_at = cancel_started_at - interval '1 hour'",
        )
        .execute(&self.db)
        .await
        .unwrap();
        issue::settle_open(&self.state).await.unwrap();
    }

    /// Fatura taslak kalmış, stok ve yevmiye değişmemiş olmalı.
    async fn assert_untouched(&self, id: Uuid) {
        let invoice = self.invoice(id).await;
        assert_eq!(invoice.status, DocumentStatus::Draft);
        assert_eq!(invoice.e_invoice, None);
        assert_eq!(self.stock().await, 1000);
        assert_eq!(self.entries().await, 0);
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/sales-invoices/{id}")
}

fn number(world: &World, sequence: u32) -> String {
    format!("{VKN}-{}-DIRHEM-{sequence:011}", world.today.year())
}

// ---------------------------------------------------------------------------
// Hesap
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn the_account_is_read_from_the_ministry(db: PgPool) {
    let world = world(&db).await;
    let account = |password: Option<&str>| EInvoiceAccountInput {
        username: "ornek".to_owned(),
        password: password.map(str::to_owned),
    };
    assert_eq!(
        world.admin.put(ACCOUNT, &account(None)).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let saved = world.admin.put(ACCOUNT, &account(Some("yanlış"))).await;
    ok(&saved);
    // Parola ne cevapta ne veritabanında açık durur.
    ok(&world.admin.put(ACCOUNT, &account(Some(PASSWORD))).await);
    let text = world.admin.get("/api/v1/e-invoice/settings").await;
    assert!(!String::from_utf8_lossy(&text.body).contains("gizli"));
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT password FROM e_invoice_accounts")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("gizli"));

    // Denenmeden açılamaz.
    let enable = EInvoiceEnabled { enabled: true };
    let reply = world.admin.put("/api/v1/e-invoice/enabled", &enable).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    let reply = world.admin.post(&format!("{ACCOUNT}/check"), &()).await;
    ok(&reply);
    let settings: EInvoiceSettings = reply.json();
    let account = settings.production.unwrap();
    // Unvandaki çift boşluk korunur: Maliye harfi harfine karşılaştırır.
    assert_eq!(account.title.as_deref(), Some("ÖRNEK  MEDİKAL LTD."));
    assert_eq!(account.branch.unwrap().code, "DIRHEM");
    assert_eq!(account.tax_code.as_deref(), Some("0002"));
    assert_eq!(account.unit_code.as_deref(), Some("C62"));
    assert_eq!(account.stamp.unwrap().invoices_left(), Some(40));
    assert_eq!(account.missing, Vec::<String>::new());
    assert!(settings.has_emblem);
    ok(&world.admin.put("/api/v1/e-invoice/enabled", &enable).await);

    // Çalışan ayarları ne görür ne değiştirir.
    let worker = Client::signed_in(&db, "veli", "Çalışan").await;
    assert_eq!(
        worker.get("/api/v1/e-invoice/settings").await.status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_wrong_password_and_an_offline_ministry_are_told(db: PgPool) {
    let world = world(&db).await;
    let account = EInvoiceAccountInput {
        username: "ornek".to_owned(),
        password: Some("yanlış".to_owned()),
    };
    ok(&world.admin.put(ACCOUNT, &account).await);
    let reply = world.admin.post(&format!("{ACCOUNT}/check"), &()).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(told(&reply).contains("parolayı kabul etmedi"));
    world.ministry.world().offline = true;
    let reply = world.admin.post(&format!("{ACCOUNT}/check"), &()).await;
    assert!(told(&reply).contains("Maliye'ye ulaşılamadı."));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_branch_is_opened_at_the_ministry(db: PgPool) {
    let world = connected(&db).await;
    let branch = EInvoiceBranch {
        code: "GIRNE".to_owned(),
        city: "Girne".to_owned(),
        address: "Liman Yolu 2".to_owned(),
        address2: None,
        phone: None,
        email: None,
    };
    let reply = world
        .admin
        .post(&format!("{ACCOUNT}/branches"), &branch)
        .await;
    ok(&reply);
    let settings: EInvoiceSettings = reply.json();
    assert_eq!(settings.production.unwrap().branch, Some(branch.clone()));
    assert_eq!(world.ministry.world().branches.len(), 3);
    let again = world
        .admin
        .post(&format!("{ACCOUNT}/branches"), &branch)
        .await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
}

// ---------------------------------------------------------------------------
// Kesme
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn an_e_invoice_is_issued_and_printed(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    let preview: PostPreview = world
        .admin
        .get(&format!("{}/preview", url(id)))
        .await
        .json();
    let offer = preview.e_invoice.unwrap();
    assert_eq!(offer.next_number, number(&world, 1));
    assert_eq!(offer.problem, None);
    assert!(!offer.suggested);

    let reply = world.issue(id).await;
    ok(&reply);
    let posted: SalesInvoice = reply.json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(posted.form_no, None);
    let info = posted.e_invoice.unwrap();
    assert_eq!(info.status, EInvoiceStatus::Accepted);
    assert_eq!(info.number, number(&world, 1));
    assert_eq!(world.stock().await, 997);
    assert_eq!(world.entries().await, 1);

    let sent = world.ministry.world().invoices[&info.code.to_string()].clone();
    assert_eq!(sent["paraBirimi"], "EUR");
    assert_eq!(sent["kur"], "50");
    assert_eq!(sent["musteri"]["vkn"], "987654321");
    // Satır sonu Maliye'nin kabul etmediği karakterdir.
    assert_eq!(sent["musteri"]["adresSatir1"], "1. Sokak Lefkoşa");
    // Tutarlar programdakiyle aynıdır.
    assert_eq!(
        sent["odenecekToplam"].as_str().unwrap().parse::<Decimal>(),
        Ok(posted.gross_amount)
    );

    // Aynı istek ikinci fatura kesmez.
    ok(&world.issue(id).await);
    assert_eq!(world.ministry.numbers().len(), 1);

    for path in ["pdf", "copy.pdf"] {
        let pdf = world.admin.get(&format!("{}/{path}", url(id))).await;
        ok(&pdf);
        assert!(pdf.body.starts_with(b"%PDF"));
        let name = pdf.headers["content-disposition"].to_str().unwrap();
        assert!(name.contains(&number(&world, 1)), "{name}");
    }

    // Resmî dosya arka planda iner.
    let ubl = format!("{}/ubl", url(id));
    assert_eq!(world.admin.get(&ubl).await.status, StatusCode::CONFLICT);
    world.background().await;
    let file = world.admin.get(&ubl).await;
    ok(&file);
    assert!(String::from_utf8_lossy(&file.body).contains(&info.code.to_string()));
    assert_eq!(
        world.invoice(id).await.e_invoice.unwrap().stamp_fee,
        Some(dec!(2.5))
    );

    // Listede e-Fatura numarasıyla bulunur.
    let found: Vec<SalesInvoiceSummary> = world
        .admin
        .get("/api/v1/sales-invoices?q=DIRHEM-00000000001")
        .await
        .json();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].e_invoice_no, Some(number(&world, 1)));
    let hits: SearchResults = world
        .admin
        .get("/api/v1/search?q=DIRHEM-00000000001")
        .await
        .json();
    assert!(hits.invoices[0].label.contains("e-Fatura"));
    let deliveries: Vec<DeliverySummary> = world
        .admin
        .get("/api/v1/deliveries?q=DIRHEM-00000000001")
        .await
        .json();
    assert_eq!(deliveries[0].e_invoice_no, Some(number(&world, 1)));
    let alerts: EInvoiceAlerts = world.admin.get("/api/v1/e-invoice/alerts").await.json();
    // Uyarı yok; hesap bağlı olduğu için gelen faturalar okunur.
    let quiet = EInvoiceAlerts {
        incoming: true,
        ..EInvoiceAlerts::default()
    };
    assert_eq!(alerts, quiet);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_invoice_leaves_nothing_behind(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    for trouble in [
        Trouble::Refuse("YENI_KURAL", "Bir kural bozuldu"),
        Trouble::Offline,
        Trouble::ServerError,
    ] {
        world.ministry.world().troubles = vec![trouble.clone()];
        let reply = world.issue(id).await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{trouble:?}");
        world.assert_untouched(id).await;
    }
    // Numara harcanmadı ve taslak yine değiştirilebilir.
    ok(&world
        .admin
        .put(
            &url(id),
            &world.input(vec![line(world.dish, 1, dec!(10), dec!(0))]),
        )
        .await);
    let posted: SalesInvoice = world.issue(id).await.json();
    assert_eq!(posted.e_invoice.unwrap().number, number(&world, 1));
    assert_eq!(
        posted.invoice_no.unwrap().split('-').next_back(),
        Some("00001")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unanswered_invoice_waits_and_is_settled_later(db: PgPool) {
    let world = connected(&db).await;
    // İstek kayboldu: Maliye'de yok. Program aynı numarayla yeniden gönderir.
    let lost = world.draft().await;
    world.ministry.world().troubles = vec![Trouble::LostRequest];
    let posted: SalesInvoice = world.issue(lost).await.json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(
        posted.e_invoice.as_ref().unwrap().status,
        EInvoiceStatus::Waiting
    );
    // Cevap gelmeden baskı verilmez.
    assert_eq!(
        world.admin.get(&format!("{}/pdf", url(lost))).await.status,
        StatusCode::CONFLICT
    );
    world.background().await;
    let info = world.invoice(lost).await.e_invoice.unwrap();
    assert_eq!(info.status, EInvoiceStatus::Accepted);
    assert_eq!(world.ministry.numbers(), [number(&world, 1)]);

    // Cevap kayboldu: Maliye'de var. İkinci kayıt açılmaz.
    let kept = world.draft().await;
    world.ministry.world().troubles = vec![Trouble::LostReply];
    let posted: SalesInvoice = world.issue(kept).await.json();
    assert_eq!(posted.e_invoice.unwrap().status, EInvoiceStatus::Accepted);
    assert_eq!(world.ministry.numbers().len(), 2);
    assert_eq!(world.stock().await, 994);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_waiting_invoice_that_is_refused_can_only_be_cancelled(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    world.ministry.world().troubles = vec![
        Trouble::LostRequest,
        Trouble::Refuse("YENI_KURAL", "Bir kural bozuldu"),
    ];
    ok(&world.issue(id).await);
    world.background().await;
    let info = world.invoice(id).await.e_invoice.unwrap();
    assert_eq!(info.status, EInvoiceStatus::Refused);
    assert!(info.error.unwrap().contains("Bir kural bozuldu"));
    assert_eq!(
        world.admin.get(&format!("{}/pdf", url(id))).await.status,
        StatusCode::CONFLICT
    );
    let alerts = "/api/v1/e-invoice/alerts";
    let list: EInvoiceAlerts = world.admin.get(alerts).await.json();
    assert_eq!(list.invoices.len(), 1);
    assert!(list.invoices[0].needs_action);
    // Maliye'de olmayan fatura yalnız programda iptal edilir.
    ok(&world.cancel(id).await);
    let list: EInvoiceAlerts = world.admin.get(alerts).await.json();
    assert!(list.invoices.is_empty());
    assert_eq!(world.stock().await, 1000);
    assert!(
        !world
            .ministry
            .world()
            .log
            .iter()
            .any(|l| l.starts_with("DELETE"))
    );
}

/// Program gönderim sırasında kapandı: kayıt `sending` kaldı, fatura taslak.
#[sqlx::test(migrations = "../../migrations")]
async fn an_interrupted_issue_is_settled_by_the_background_job(db: PgPool) {
    let world = connected(&db).await;
    for reached in [true, false] {
        let id = world.draft().await;
        let before = world.stock().await;
        ok(&world.issue(id).await);
        let code = world.invoice(id).await.e_invoice.unwrap().code;
        // Kesilmiş faturadan "yarım kalmış" durumu kurulur: ikinci bir taslak aynı gönderimle.
        let copy = world.draft().await;
        sqlx::query(
            "UPDATE e_invoices SET status = 'sending', invoice_id = $2, accepted_at = NULL,
                                   created_at = now() - interval '1 hour'
              WHERE code = $1",
        )
        .bind(code)
        .bind(copy)
        .execute(&db)
        .await
        .unwrap();
        if !reached {
            world.ministry.world().invoices.remove(&code.to_string());
        }
        // Sonuç belli olmadan taslak değiştirilemez, silinemez ve matbu forma kesilemez.
        let edit = world.input(vec![line(world.dish, 1, dec!(10), dec!(0))]);
        assert_eq!(
            world.admin.put(&url(copy), &edit).await.status,
            StatusCode::CONFLICT
        );
        assert_eq!(
            world.admin.delete(&url(copy)).await.status,
            StatusCode::CONFLICT
        );
        let printed = PostSalesInvoice {
            form_no: 1,
            pending: Vec::new(),
        };
        assert_eq!(
            world
                .admin
                .post(&format!("{}/post", url(copy)), &printed)
                .await
                .status,
            StatusCode::CONFLICT
        );
        issue::settle_open(&world.state).await.unwrap();
        let settled = world.invoice(copy).await;
        if reached {
            assert_eq!(settled.status, DocumentStatus::Posted);
            assert_eq!(settled.e_invoice.unwrap().status, EInvoiceStatus::Accepted);
            assert_eq!(world.stock().await, before - 6);
        } else {
            assert_eq!(settled.status, DocumentStatus::Draft);
            assert_eq!(settled.e_invoice, None);
            assert_eq!(world.stock().await, before - 3);
            ok(&world.admin.delete(&url(copy)).await);
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn known_problems_are_told_before_sending(db: PgPool) {
    let world = connected(&db).await;
    let goods = || vec![line(world.dish, 1, dec!(10), dec!(0))];
    let old = SalesInvoiceInput {
        invoice_date: world.today - Duration::days(15),
        ..world.input(goods())
    };
    let free = world.input(vec![line(world.dish, 1, Decimal::ZERO, dec!(0))]);
    for (input, text) in [(old, "14 günden eski"), (free, "fiyatı sıfır")] {
        let id = world.draft_of(&input).await;
        let preview: PostPreview = world
            .admin
            .get(&format!("{}/preview", url(id)))
            .await
            .json();
        let problem = preview.e_invoice.unwrap().problem.unwrap();
        assert!(problem.contains(text), "{problem}");
        assert_eq!(world.issue(id).await.status, StatusCode::CONFLICT);
    }
    // %100 iskontolu bedelsiz mal kabul edilir.
    let gift = world
        .draft_of(&world.input(vec![
            line(world.dish, 1, dec!(10), dec!(0)),
            line(world.dish, 1, dec!(5), dec!(100)),
        ]))
        .await;
    ok(&world.issue(gift).await);

    // Cihazın saati yanlışsa gönderilmez.
    let id = world.draft().await;
    world.ministry.world().skew = 3600;
    let reply = world.issue(id).await;
    assert!(told(&reply).contains("60 dakika geri"));
    world.ministry.world().skew = 0;
    // Pul yoksa gönderilmez.
    world.ministry.world().stamps = dec!(1);
    jobs::hourly(&world.state).await.unwrap();
    let alerts: EInvoiceAlerts = world.admin.get("/api/v1/e-invoice/alerts").await.json();
    assert!(alerts.stamp.unwrap().contains("pulu bitti"));
    let reply = world.issue(id).await;
    assert!(told(&reply).contains("Pul bakiyesi yetmiyor"));
    assert_eq!(world.ministry.numbers().len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_line_limit_belongs_to_the_printed_form(db: PgPool) {
    let world = connected(&db).await;
    let lines = || {
        (0..20)
            .map(|_| line(world.dish, 1, dec!(10), dec!(0)))
            .collect()
    };
    let id = world.draft_of(&world.input(lines())).await;
    let printed = PostSalesInvoice {
        form_no: 1,
        pending: Vec::new(),
    };
    let reply = world
        .admin
        .post(&format!("{}/post", url(id)), &printed)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    ok(&world.issue(id).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_number_used_outside_the_program_moves_the_series(db: PgPool) {
    let world = connected(&db).await;
    let first = world.draft().await;
    ok(&world.issue(first).await);
    // Portaldan aynı şubeyle iki fatura kesilmiş.
    {
        let mut ministry = world.ministry.world();
        let model = ministry.invoices.values().next().unwrap().clone();
        for sequence in [2, 3] {
            let mut other = model.clone();
            let code = Uuid::now_v7().to_string();
            other["faturaNo"] = number(&world, sequence).into();
            other["dogrulamaKodu"] = code.clone().into();
            ministry.invoices.insert(code, other);
        }
    }
    let id = world.draft().await;
    let reply = world.issue(id).await;
    assert!(told(&reply).contains("sırayı düzeltti"));
    let posted: SalesInvoice = world.issue(id).await.json();
    assert_eq!(posted.e_invoice.unwrap().number, number(&world, 4));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_permission_is_needed(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    let worker = Client::signed_in(&db, "veli", "Çalışan")
        .await
        .with_state(world.state.clone());
    let reply = worker
        .post(
            &format!("{}/post-e-invoice", url(id)),
            &PostEInvoice {
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let preview: PostPreview = worker.get(&format!("{}/preview", url(id))).await.json();
    assert!(
        preview
            .e_invoice
            .unwrap()
            .problem
            .unwrap()
            .contains("izniniz yok")
    );
}

// ---------------------------------------------------------------------------
// İptal
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn a_cancel_reaches_the_ministry_first(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    let posted: SalesInvoice = world.issue(id).await.json();
    let code = posted.e_invoice.unwrap().code.to_string();

    // Ulaşılamazsa programda da iptal edilmez.
    world.ministry.world().troubles = vec![Trouble::Offline];
    assert_eq!(world.cancel(id).await.status, StatusCode::CONFLICT);
    assert_eq!(world.invoice(id).await.status, DocumentStatus::Posted);
    assert_eq!(world.stock().await, 997);

    // Cevap kaybolsa da iptal olmuşsa programda da olur.
    world.ministry.world().troubles = vec![Trouble::LostReply];
    let reply = world.cancel(id).await;
    ok(&reply);
    let cancelled: SalesInvoice = reply.json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert_eq!(
        cancelled.e_invoice.unwrap().status,
        EInvoiceStatus::Cancelled
    );
    assert_eq!(world.ministry.world().cancelled, [code]);
    assert_eq!(world.stock().await, 1000);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_interrupted_cancel_is_noticed(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    let posted: SalesInvoice = world.issue(id).await.json();
    let code = posted.e_invoice.unwrap().code.to_string();
    world.ministry.world().cancelled.push(code);
    sqlx::query("UPDATE e_invoices SET cancel_started_at = now()")
        .execute(&db)
        .await
        .unwrap();
    world.background().await;
    let info = world.invoice(id).await.e_invoice.unwrap();
    assert!(info.error.unwrap().contains("Programda da iptal edin"));
    ok(&world.cancel(id).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_old_e_invoice_is_not_cancelled_and_reissued_with_today(db: PgPool) {
    let world = connected(&db).await;
    let id = world.draft().await;
    ok(&world.issue(id).await);
    // İki ay önce kesilmiş gibi: izleyen ayın 20'si geçti.
    let old = world.today - Duration::days(62);
    let move_to = |date: Date| {
        let db = db.clone();
        async move {
            let mut tx = db.begin().await.unwrap();
            sqlx::query("ALTER TABLE sales_invoices DISABLE TRIGGER USER")
                .execute(&mut *tx)
                .await
                .unwrap();
            sqlx::query("UPDATE sales_invoices SET invoice_date = $2, due_date = $2::date + 30 WHERE id = $1")
                .bind(id)
                .bind(date)
                .execute(&mut *tx)
                .await
                .unwrap();
            sqlx::query("ALTER TABLE sales_invoices ENABLE TRIGGER USER")
                .execute(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
    };
    move_to(old).await;
    let reply = world.cancel(id).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(told(&reply).contains("iptal edilebilirdi"));
    assert!(world.ministry.world().cancelled.is_empty());

    move_to(world.today).await;
    ok(&world.cancel(id).await);
    move_to(world.today - Duration::days(16)).await;
    let reply = world
        .admin
        .post(
            &format!("{}/reissue", url(id)),
            &serde_json::json!({"id": Uuid::now_v7()}),
        )
        .await;
    ok(&reply);
    let draft: SalesInvoice = reply.json();
    assert_eq!(draft.invoice_date, world.today);
    assert_eq!(draft.due_date, world.today + Duration::days(30));
}

// ---------------------------------------------------------------------------
// Deneme
// ---------------------------------------------------------------------------

#[sqlx::test(migrations = "../../migrations")]
async fn a_trial_changes_nothing_in_the_program(db: PgPool) {
    let world = world(&db).await;
    let id = world.draft().await;
    let trials = "/api/v1/e-invoice/trials";
    let input = EInvoiceTrialInput { invoice_id: id };
    assert_eq!(
        world.admin.post(trials, &input).await.status,
        StatusCode::CONFLICT
    );
    let account = EInvoiceAccountInput {
        username: "deneme".to_owned(),
        password: Some(PASSWORD.to_owned()),
    };
    let test = "/api/v1/e-invoice/accounts/test";
    ok(&world.admin.put(test, &account).await);
    ok(&world.admin.post(&format!("{test}/check"), &()).await);

    world.ministry.world().troubles = vec![Trouble::Refuse("YENI_KURAL", "Bir kural bozuldu")];
    let refused: EInvoiceTrial = world.admin.post(trials, &input).await.json();
    assert!(!refused.accepted);
    assert!(refused.error.unwrap().contains("Bir kural bozuldu"));
    let reply = world.admin.post(trials, &input).await;
    ok(&reply);
    let sent: EInvoiceTrial = reply.json();
    assert!(sent.accepted, "{:?}", sent.error);
    assert!(sent.verify_url.starts_with("https://test-efatura."));
    let pdf = world
        .admin
        .get(&format!("{trials}/{}/pdf", sent.code))
        .await;
    ok(&pdf);
    assert!(pdf.body.starts_with(b"%PDF"));
    let list: Vec<EInvoiceTrial> = world.admin.get(trials).await.json();
    assert_eq!(list.len(), 2);

    // Taslak taslak kalır, silinebilir.
    world.assert_untouched(id).await;
    ok(&world.admin.delete(&url(id)).await);
    // Saatlik iş gerçek ortam hesabı yokken bir şey yapmaz.
    jobs::hourly(&world.state).await.unwrap();
}
