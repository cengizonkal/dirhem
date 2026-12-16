//! Gelen e-Faturalar: indirme, alış ve masraf kaydı, çift kayıt, tedarikçinin iptali
//! (docs/e-fatura-plani.md Aşama 5). Maliye'nin yerinde `common::ministry` durur.

use std::sync::Arc;

use axum::http::StatusCode;
use dirhem_api_types::{
    CancelDocument, CancelPurchaseInvoice, DismissIncoming, DocumentStatus, EInvoiceAccountInput,
    EInvoiceAlerts, Expense, IncomingDocumentKind, IncomingInvoice, IncomingList, IncomingPart,
    IncomingStatus, LinkIncoming, PurchaseInvoice, PurchaseInvoiceInput, PurchaseLineInput,
    RecordIncoming, RecordIncomingLine,
};
use dirhem_domain::Currency;
use dirhem_server::AppState;
use dirhem_server::e_invoice::incoming;
use rust_decimal::{Decimal, dec};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::format_description::well_known::Rfc3339;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use crate::common::ministry::{Ministry, PASSWORD};
use crate::common::{Client, Reply};

const SELLER: &str = "555666777";
const LIST: &str = "/api/v1/incoming-e-invoices";

struct World {
    ministry: Arc<Ministry>,
    state: AppState,
    admin: Client,
    db: PgPool,
    today: Date,
    supplier: Uuid,
    glove: Uuid,
    medium: Uuid,
    freight: Uuid,
}

fn ok(reply: &Reply) {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
}

fn told(reply: &Reply) -> String {
    let problem = reply.problem();
    format!("{} {}", problem.title, problem.detail.unwrap_or_default())
}

/// Hatanın alanı ve metni.
fn fields(reply: &Reply) -> Vec<(String, String)> {
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    reply
        .problem()
        .errors
        .into_iter()
        .map(|error| (error.field, error.message))
        .collect()
}

/// Hesabı bağlı firma, VKN'si yazılmamış bir tedarikçi, iki ürün ve bir gider kategorisi.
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
    let (supplier, glove, medium) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO parties (id, name, is_supplier, payment_term_days, created_by)
         VALUES ($1, 'Örnek Tedarik', true, 30, $2)",
    )
    .bind(supplier)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    for (id, code, expiry) in [(glove, "ELD-1", false), (medium, "MED-1", true)] {
        sqlx::query(
            "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency,
                                   expiry_tracked, created_by)
             VALUES ($1, $2, 'Ürün ' || $2, 'goods',
                     (SELECT id FROM tax_rates WHERE percent = 16), 'TRY', $3, $4)",
        )
        .bind(id)
        .bind(code)
        .bind(expiry)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT $1::date - 60, c, k, 50, 'kktcmb'
           FROM unnest(ARRAY['EUR', 'USD']) c, unnest(ARRAY['buying', 'selling']) k",
    )
    .bind(today)
    .execute(db)
    .await
    .unwrap();
    let freight: Uuid = sqlx::query_scalar(
        "SELECT id FROM expense_categories WHERE is_active AND NOT personnel_cost
          ORDER BY name LIMIT 1",
    )
    .fetch_one(db)
    .await
    .unwrap();
    let account = EInvoiceAccountInput {
        username: "ornek".to_owned(),
        password: Some(PASSWORD.to_owned()),
    };
    let url = "/api/v1/e-invoice/accounts/production";
    ok(&admin.put(url, &account).await);
    ok(&admin.post(&format!("{url}/check"), &()).await);
    World {
        ministry,
        state,
        admin,
        db: db.clone(),
        today,
        supplier,
        glove,
        medium,
        freight,
    }
}

fn item(
    name: &str,
    code: Option<&str>,
    quantity: &str,
    price: &str,
    rate: &str,
    vat: &str,
) -> Value {
    json!({"adi": name, "saticiUrunKodu": code, "birimMiktari": quantity, "birimTur": "Kutu",
           "birimTurKod": "BX", "birimFiyat": price, "iskontoVeEkUcretler": [],
           "vergiler": [{"vergiKodu": "0002", "vergiOrani": rate, "vergiTutari": vat}]})
}

impl World {
    /// Maliye'ye bir gelen fatura koyar; kodunu döndürür. Maliye'nin verdiği anlar UTC'dir.
    fn arrive(
        &self,
        number: &str,
        items: &[Value],
        vat: &str,
        gross: &str,
        currency: &str,
    ) -> Uuid {
        let code = Uuid::now_v7();
        let noon = self.today.midnight().assume_utc() + Duration::hours(9);
        self.ministry.world().incoming.push(json!({
            "faturaNo": number, "dogrulamaKodu": code, "paraBirimi": currency,
            "kur": if currency == "TRY" { Value::Null } else { json!("50.5") },
            "faturaTarihi": noon.format(&Rfc3339).unwrap(),
            "olusturmaTarihi": OffsetDateTime::now_utc().format(&Rfc3339).unwrap(),
            "tedarikciUnvan": "ÖRNEK TEDARİK LTD.", "iptalEdildigiTarih": null,
            "tedarikci": {"unvan": "ÖRNEK TEDARİK LTD.", "vkn": SELLER, "sehir": "Gazimağusa",
                          "adresSatir1": "Liman Yolu 3", "telefon": "0392 111 11 11"},
            "malHizmetler": items, "faturaToplami": "0", "iskontoToplami": "0",
            "kdvToplami": vat, "vergiDahilToplam": gross,
        }));
        code
    }

    async fn refresh(&self) -> IncomingList {
        let reply = self.admin.post(&format!("{LIST}/refresh"), &()).await;
        ok(&reply);
        reply.json()
    }

    async fn invoice(&self, code: Uuid) -> IncomingInvoice {
        let reply = self.admin.get(&format!("{LIST}/{code}")).await;
        ok(&reply);
        reply.json()
    }

    fn input(&self, lines: Vec<RecordIncomingLine>) -> RecordIncoming {
        RecordIncoming {
            supplier_id: self.supplier,
            lines,
            received_on: None,
            due_date: None,
            money_account_id: None,
            vat_deductible: true,
            separate: false,
        }
    }

    async fn record(&self, code: Uuid, input: &RecordIncoming) -> Reply {
        self.admin
            .post(&format!("{LIST}/{code}/record"), input)
            .await
    }

    async fn purchase(&self, id: Uuid) -> PurchaseInvoice {
        self.admin
            .get(&format!("/api/v1/purchase-invoices/{id}"))
            .await
            .json()
    }

    async fn alerts(&self) -> EInvoiceAlerts {
        self.admin.get("/api/v1/e-invoice/alerts").await.json()
    }

    /// Yevmiyenin dengesi ve 320'nin tedarikçiye borcu (TL).
    async fn payable(&self) -> Decimal {
        sqlx::query_scalar(
            "SELECT coalesce(sum(l.credit_try - l.debit_try), 0)
               FROM journal_lines l WHERE l.party_id = $1",
        )
        .bind(self.supplier)
        .fetch_one(&self.db)
        .await
        .unwrap()
    }
}

fn pieces(product_id: Uuid, quantity: u32) -> RecordIncomingLine {
    RecordIncomingLine::Goods {
        product_id,
        parts: vec![IncomingPart {
            quantity,
            expiry_date: None,
            lot_no: None,
        }],
    }
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn invoices_are_downloaded_once_with_their_files(db: PgPool) {
    let world = world(&db).await;
    let code = world.arrive(
        "T-1",
        &[item("Eldiven", None, "2", "50", "16", "16")],
        "16",
        "116",
        "TRY",
    );
    let list = world.refresh().await;
    assert!(list.ready && list.checked_at.is_some() && list.error.is_none());
    assert_eq!(list.invoices.len(), 1);
    assert_eq!(list.invoices[0].status, IncomingStatus::Waiting);
    assert_eq!(list.invoices[0].invoice_date, world.today);
    assert_eq!(world.refresh().await.invoices.len(), 1);

    let invoice = world.invoice(code).await;
    assert_eq!(invoice.seller.vkn.as_deref(), Some(SELLER));
    assert_eq!(
        invoice.seller.address.as_deref(),
        Some("Liman Yolu 3, Gazimağusa")
    );
    assert_eq!(invoice.supplier, None);
    assert_eq!(invoice.lines[0].pieces, Some(2));
    assert_eq!(invoice.lines[0].net_amount, dec!(100));
    let file = world.admin.get(&format!("{LIST}/{code}/ubl")).await;
    ok(&file);
    assert!(String::from_utf8_lossy(&file.body).contains(&code.to_string()));
    assert_eq!(world.alerts().await.incoming_waiting, 1);
}

/// Geçiş gününden (ilk yevmiye) önceki fatura eski programdadır: burada görünmez, ayrıntısı da
/// istenmez.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn invoices_before_the_changeover_are_left_out(db: PgPool) {
    let world = world(&db).await;
    let line = [item("Eldiven", None, "1", "10", "0", "0")];
    let first = world.arrive("T-1", &line, "0", "10", "TRY");
    world.refresh().await;
    let expense = RecordIncomingLine::Expense {
        category_id: world.freight,
    };
    ok(&world.record(first, &world.input(vec![expense])).await);

    world.arrive("T-ESKI", &line, "0", "10", "TRY");
    {
        let mut ministry = world.ministry.world();
        let old = ministry.incoming.last_mut().unwrap();
        let before = world.today.midnight().assume_utc() - Duration::hours(15);
        old["faturaTarihi"] = json!(before.format(&Rfc3339).unwrap());
        // Ayrıntı istenseydi okunamaz ve denetim hata verirdi.
        old["malHizmetler"] = json!("okunmaz");
    }
    let list = world.refresh().await;
    assert_eq!(list.invoices.len(), 1);
    assert_eq!(list.invoices[0].code, first);
    assert_eq!(list.error, None);
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_failed_check_says_why_and_keeps_what_is_known(db: PgPool) {
    let world = world(&db).await;
    world.arrive(
        "T-1",
        &[item("Eldiven", None, "1", "10", "0", "0")],
        "0",
        "10",
        "TRY",
    );
    world.refresh().await;
    world.ministry.world().offline = true;
    let reply = world.admin.post(&format!("{LIST}/refresh"), &()).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let list: IncomingList = world.admin.get(LIST).await.json();
    assert!(list.error.is_some() && list.checked_at.is_some());
    assert_eq!(list.invoices.len(), 1);
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn without_an_account_nothing_is_asked(db: PgPool) {
    let ministry = Ministry::new();
    let state = ministry.state(&db);
    let admin = Client::signed_in(&db, "ali", "Yönetici")
        .await
        .with_state(state.clone());
    assert!(!incoming::refresh(&state).await.unwrap());
    let list: IncomingList = admin.get(LIST).await.json();
    assert!(!list.ready);
    let reply = admin.post(&format!("{LIST}/refresh"), &()).await;
    assert_eq!(reply.problem().actions[0].href, "/e-fatura");
    assert!(ministry.world().log.is_empty());
}

/// Mal (iki SKT'ye bölünmüş), iskonto ve nakliye aynı faturada: alış ve masraf fişi birlikte
/// kesilir, toplamları faturaya eşittir, tedarikçi ve ürün eşi sonraki faturada hazır gelir.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn goods_and_freight_are_recorded_to_the_cent(db: PgPool) {
    let world = world(&db).await;
    let mut medium = item("Besiyeri", Some("B-7"), "3", "33.335", "16", "14.40");
    medium["iskontoVeEkUcretler"] = json!([{"indirimMi": true, "oran": "10", "tutar": "10"}]);
    let items = [medium, item("Nakliye", None, "1", "20", "5", "1")];
    // 100,01 − 10,00 = 90,01; + 14,40 + 20,00 + 1,00 = 125,41.
    let code = world.arrive("T-2", &items, "15.40", "125.41", "TRY");
    world.refresh().await;

    let part = |quantity, days| IncomingPart {
        quantity,
        expiry_date: Some(world.today + Duration::days(days)),
        lot_no: Some(format!("L{days}")),
    };
    let input = world.input(vec![
        RecordIncomingLine::Goods {
            product_id: world.medium,
            parts: vec![part(100, 200), part(200, 400)],
        },
        RecordIncomingLine::Expense {
            category_id: world.freight,
        },
    ]);
    let reply = world.record(code, &input).await;
    ok(&reply);
    let saved: IncomingInvoice = reply.json();
    assert_eq!(saved.summary.status, IncomingStatus::Recorded);
    assert_eq!(saved.summary.documents.len(), 2);
    let total: Decimal = saved.summary.documents.iter().map(|d| d.gross_amount).sum();
    assert_eq!(total, dec!(125.41));

    let purchase = world.purchase(saved.summary.documents[0].id).await;
    assert_eq!(purchase.status, DocumentStatus::Posted);
    assert_eq!(purchase.incoming_code, Some(code));
    assert_eq!(purchase.supplier_invoice_no, "T-2");
    assert_eq!(purchase.net_amount, dec!(90.01));
    assert_eq!(purchase.vat_amount, dec!(14.40));
    let nets: Vec<Decimal> = purchase.lines.iter().map(|line| line.net_amount).collect();
    assert_eq!(nets, [dec!(30.00), dec!(60.01)]);
    assert_eq!(purchase.due_date, world.today + Duration::days(30));
    let stock: i64 = sqlx::query_scalar(
        "SELECT sum(b.quantity)::bigint FROM lot_balances b JOIN lots l ON l.id = b.lot_id
          WHERE l.product_id = $1",
    )
    .bind(world.medium)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(stock, 300);
    assert_eq!(world.payable().await, dec!(125.41));

    // Tekrarlanan istek ikinci kayıt açmaz.
    ok(&world.record(code, &input).await);
    assert_eq!(world.payable().await, dec!(125.41));

    // Sonraki fatura: tedarikçi VKN'den, ürün koddan, kategori addan bulunur.
    let items = [
        item("Besiyeri yeni ad", Some("B-7"), "2", "30", "16", "9.60"),
        item(" nakliye ", None, "1", "20", "5", "1"),
    ];
    let next = world.arrive("T-3", &items, "10.60", "90.60", "TRY");
    world.refresh().await;
    let next = world.invoice(next).await;
    assert_eq!(next.supplier.unwrap().id, world.supplier);
    assert_eq!(next.lines[0].product.as_ref().unwrap().id, world.medium);
    assert!(next.lines[0].product.as_ref().unwrap().expiry_tracked);
    assert_eq!(next.lines[0].pieces, Some(200));
    assert_eq!(next.lines[1].category_id, Some(world.freight));
}

/// Eşi bilinmeyen satırda kodu aynı olan ürün önerilir; kullanıcının seçimi ondan önce gelir.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_product_with_the_same_code_is_suggested(db: PgPool) {
    let world = world(&db).await;
    let line = |code| item("Eldiven", code, "1", "10", "0", "0");
    let items = [
        line(Some(" eld-1")),
        line(Some("ELD-9")),
        line(None),
        line(Some(" ")),
    ];
    let code = world.arrive("T-1", &items, "0", "40", "TRY");
    world.refresh().await;
    // Tedarikçi henüz seçilmedi; öneri yine gelir.
    let invoice = world.invoice(code).await;
    assert_eq!(invoice.supplier, None);
    let suggested = invoice.lines[0].product.as_ref().unwrap();
    assert_eq!(suggested.id, world.glove);
    assert!(suggested.same_code);
    for line in &invoice.lines[1..] {
        assert_eq!(line.product, None);
    }

    // Kullanıcı başka ürün seçti: sonraki faturada onun seçimi gelir, işaretsiz.
    let choice = || RecordIncomingLine::Goods {
        product_id: world.medium,
        parts: vec![IncomingPart {
            quantity: 1,
            expiry_date: Some(world.today + Duration::days(90)),
            lot_no: None,
        }],
    };
    let lines = vec![choice(), choice(), choice(), choice()];
    ok(&world.record(code, &world.input(lines)).await);
    let next = world.arrive("T-2", &[line(Some("ELD-1"))], "0", "10", "TRY");
    world.refresh().await;
    let product = world.invoice(next).await.lines[0].product.clone().unwrap();
    assert_eq!(product.id, world.medium);
    assert!(!product.same_code);

    // Aynı koda iki ürün uyuyorsa program seçmez.
    sqlx::query("UPDATE products SET code = 'med-1 ' WHERE id = $1")
        .bind(world.glove)
        .execute(&db)
        .await
        .unwrap();
    let double = world.arrive("T-3", &[line(Some("MED-1"))], "0", "10", "TRY");
    world.refresh().await;
    assert_eq!(world.invoice(double).await.lines[0].product, None);
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_refused_record_leaves_no_trace(db: PgPool) {
    let world = world(&db).await;
    let items = [
        item("Eldiven", None, "1", "10", "16", "1.60"),
        item("Besiyeri", None, "1", "10", "16", "1.60"),
    ];
    let code = world.arrive("T-4", &items, "3.20", "23.20", "TRY");
    world.refresh().await;
    // İkinci satırın ürünü SKT ister; hata o satırda görünür.
    let input = world.input(vec![
        RecordIncomingLine::Goods {
            product_id: world.glove,
            parts: vec![
                IncomingPart {
                    quantity: 1,
                    expiry_date: None,
                    lot_no: None,
                },
                IncomingPart {
                    quantity: 1,
                    expiry_date: None,
                    lot_no: None,
                },
            ],
        },
        pieces(world.medium, 1),
    ]);
    let errors = fields(&world.record(code, &input).await);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].0, "lines[1]");
    assert!(errors[0].1.contains("SKT"), "{errors:?}");
    let zero = world.input(vec![pieces(world.glove, 0), pieces(world.glove, 1)]);
    assert_eq!(fields(&world.record(code, &zero).await)[0].0, "lines[0]");

    assert_eq!(world.payable().await, dec!(0));
    let (purchases, tax_no): (i64, Option<String>) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM purchase_invoices), tax_no FROM parties WHERE id = $1",
    )
    .bind(world.supplier)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((purchases, tax_no), (0, None));
    assert_eq!(
        world.invoice(code).await.summary.status,
        IncomingStatus::Waiting
    );
}

/// Masraf faturası: KDV oranı başına bir fiş; peşin ödenirse kasadan çıkar.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn an_expense_has_one_slip_per_vat_rate(db: PgPool) {
    let world = world(&db).await;
    let items = [
        item("Akaryakıt", None, "10", "30", "16", "48"),
        item("Su", None, "2", "10", "5", "1"),
        item("Yağ", None, "1", "100", "16", "16"),
    ];
    let code = world.arrive("T-5", &items, "65", "485", "TRY");
    world.refresh().await;
    let all = || {
        (0..3)
            .map(|_| RecordIncomingLine::Expense {
                category_id: world.freight,
            })
            .collect::<Vec<_>>()
    };
    let reply = world.record(code, &world.input(all())).await;
    ok(&reply);
    let documents = reply.json::<IncomingInvoice>().summary.documents;
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].label, "Masraf: Akaryakıt ve 1 kalem daha");
    assert_eq!(documents[0].gross_amount, dec!(464));
    assert_eq!(documents[1].gross_amount, dec!(21));
    let slip: Expense = world
        .admin
        .get(&format!("/api/v1/expenses/{}", documents[0].id))
        .await
        .json();
    assert_eq!(slip.input.document_no.as_deref(), Some("T-5"));
    assert_eq!(slip.input.payee_id, Some(world.supplier));
    assert_eq!(slip.input.vat_amount, Some(dec!(64)));
    assert_eq!(world.payable().await, dec!(485));
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_purchase_typed_by_hand_is_linked_not_doubled(db: PgPool) {
    let world = world(&db).await;
    let typed = Uuid::now_v7();
    let input = PurchaseInvoiceInput {
        supplier_id: world.supplier,
        supplier_invoice_no: "elle-9".to_owned(),
        invoice_date: world.today,
        due_date: None,
        received_on: None,
        currency: Currency::Try,
        import_file_id: None,
        notes: None,
        prices_include_vat: false,
        lines: vec![PurchaseLineInput {
            id: Uuid::now_v7(),
            product_id: world.glove,
            quantity: 2,
            unit_price: dec!(50),
            vat_percent: dec!(16),
            expiry_date: None,
            lot_no: None,
        }],
    };
    let url = format!("/api/v1/purchase-invoices/{typed}");
    ok(&world.admin.put(&url, &input).await);
    ok(&world.admin.post(&format!("{url}/post"), &()).await);

    let code = world.arrive(
        "T-6",
        &[item("Eldiven", None, "2", "50", "16", "16")],
        "16",
        "116",
        "TRY",
    );
    world.refresh().await;
    // Tedarikçi henüz eşlenmedi; seçilince benzer kayıt görünür.
    assert!(world.invoice(code).await.possible.is_empty());
    let chosen: IncomingInvoice = world
        .admin
        .get(&format!("{LIST}/{code}?supplier_id={}", world.supplier))
        .await
        .json();
    assert_eq!(chosen.possible.len(), 1);
    assert_eq!(chosen.possible[0].id, typed);
    let errors = fields(
        &world
            .record(code, &world.input(vec![pieces(world.glove, 2)]))
            .await,
    );
    assert_eq!(errors[0].0, "separate");

    let link = LinkIncoming {
        supplier_id: world.supplier,
        kind: IncomingDocumentKind::Purchase,
        id: typed,
    };
    let reply = world
        .admin
        .post(&format!("{LIST}/{code}/link"), &link)
        .await;
    ok(&reply);
    let linked: IncomingInvoice = reply.json();
    assert_eq!(linked.summary.status, IncomingStatus::Recorded);
    assert_eq!(linked.summary.documents[0].id, typed);
    assert_eq!(world.payable().await, dec!(116));

    // Aynı gün, aynı tutarda ikinci bir fatura olabilir: bağlı alış artık benzer sayılmaz.
    let twin = world.arrive(
        "T-7",
        &[item("Eldiven", None, "2", "50", "16", "16")],
        "16",
        "116",
        "TRY",
    );
    world.refresh().await;
    ok(&world
        .record(twin, &world.input(vec![pieces(world.glove, 2)]))
        .await);
    assert_eq!(world.payable().await, dec!(232));
}

/// Kayıtlı fatura Maliye'de iptal edilirse uyarı çıkar; alış iptal edilince uyarı biter.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn the_sellers_cancellation_is_noticed(db: PgPool) {
    let world = world(&db).await;
    let one = [item("Eldiven", None, "1", "10", "0", "0")];
    let code = world.arrive("T-8", &one, "0", "10", "TRY");
    let unrecorded = world.arrive("T-9", &one, "0", "10", "TRY");
    world.refresh().await;
    ok(&world
        .record(code, &world.input(vec![pieces(world.glove, 1)]))
        .await);
    for row in &mut world.ministry.world().incoming {
        row["iptalEdildigiTarih"] = json!("2026-12-16T08:00:00Z");
    }
    incoming::refresh(&world.state).await.unwrap();

    let alerts = world.alerts().await;
    assert_eq!(alerts.incoming_waiting, 0);
    assert_eq!(alerts.incoming_cancelled.len(), 1);
    assert_eq!(alerts.incoming_cancelled[0].code, code);
    assert_eq!(
        world.invoice(unrecorded).await.summary.status,
        IncomingStatus::Cancelled
    );
    let reply = world
        .record(unrecorded, &world.input(vec![pieces(world.glove, 1)]))
        .await;
    assert!(told(&reply).contains("iptal"), "{}", told(&reply));

    let purchase = world.invoice(code).await.summary.documents[0].id;
    ok(&world
        .admin
        .post(
            &format!("/api/v1/purchase-invoices/{purchase}/cancel"),
            &CancelPurchaseInvoice {
                reason: "Tedarikçi iptal etti".to_owned(),
            },
        )
        .await);
    assert!(world.alerts().await.incoming_cancelled.is_empty());
    assert_eq!(
        world.invoice(code).await.summary.status,
        IncomingStatus::Cancelled
    );
    assert_eq!(world.payable().await, dec!(0));
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_cancelled_record_waits_again_and_can_be_dismissed(db: PgPool) {
    let world = world(&db).await;
    let code = world.arrive(
        "T-10",
        &[item("Kargo", None, "1", "10", "0", "0")],
        "0",
        "10",
        "TRY",
    );
    world.refresh().await;
    let expense = world.input(vec![RecordIncomingLine::Expense {
        category_id: world.freight,
    }]);
    ok(&world.record(code, &expense).await);
    let slip = world.invoice(code).await.summary.documents[0].id;
    ok(&world
        .admin
        .post(
            &format!("/api/v1/expenses/{slip}/cancel"),
            &CancelDocument {
                reason: "Yanlış kategori".to_owned(),
            },
        )
        .await);
    assert_eq!(
        world.invoice(code).await.summary.status,
        IncomingStatus::Waiting
    );

    let dismiss = format!("{LIST}/{code}/dismiss");
    let empty = DismissIncoming {
        reason: " ".to_owned(),
    };
    assert_eq!(
        fields(&world.admin.post(&dismiss, &empty).await)[0].0,
        "reason"
    );
    let reason = DismissIncoming {
        reason: "Kişisel".to_owned(),
    };
    ok(&world.admin.post(&dismiss, &reason).await);
    let dismissed = world.invoice(code).await.summary;
    assert_eq!(dismissed.status, IncomingStatus::Dismissed);
    assert_eq!(dismissed.dismiss_reason.as_deref(), Some("Kişisel"));
    assert_eq!(world.alerts().await.incoming_waiting, 0);
    ok(&world
        .admin
        .post(&format!("{LIST}/{code}/restore"), &())
        .await);
    assert_eq!(
        world.invoice(code).await.summary.status,
        IncomingStatus::Waiting
    );
}

#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn unreadable_and_foreign_invoices_say_what_to_do(db: PgPool) {
    let world = world(&db).await;
    let pound = world.arrive(
        "T-11",
        &[item("Eldiven", None, "1", "10", "0", "0")],
        "0",
        "10",
        "GBP",
    );
    let wrong = world.arrive(
        "T-12",
        &[item("Eldiven", None, "1", "10", "0", "0")],
        "0",
        "11",
        "TRY",
    );
    let euro = world.arrive(
        "T-13",
        &[item("Eldiven", None, "1", "10", "16", "1.60")],
        "1.60",
        "11.60",
        "EUR",
    );
    world.refresh().await;
    for (code, word) in [(pound, "GBP"), (wrong, "eşit değil")] {
        let invoice = world.invoice(code).await;
        assert!(invoice.problem.unwrap().contains(word));
        let reply = world
            .record(code, &world.input(vec![pieces(world.glove, 1)]))
            .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
    }
    assert_eq!(world.invoice(euro).await.rate, Some(dec!(50.5)));
    // Kayıt Dirhem'in kuruyla yapılır (50).
    ok(&world
        .record(euro, &world.input(vec![pieces(world.glove, 1)]))
        .await);
    assert_eq!(world.payable().await, dec!(580));
}

/// Kartında başka bir vergi no olan tedarikçi seçilemez; kart sessizce değişmez.
#[sqlx::test(migrator = "dirhem_server::migrations::MIGRATOR")]
async fn a_supplier_with_another_tax_number_is_refused(db: PgPool) {
    let world = world(&db).await;
    sqlx::query("UPDATE parties SET tax_no = '111222333' WHERE id = $1")
        .bind(world.supplier)
        .execute(&db)
        .await
        .unwrap();
    let code = world.arrive(
        "T-14",
        &[item("Eldiven", None, "1", "10", "0", "0")],
        "0",
        "10",
        "TRY",
    );
    world.refresh().await;
    let errors = fields(
        &world
            .record(code, &world.input(vec![pieces(world.glove, 1)]))
            .await,
    );
    assert_eq!(errors[0].0, "supplier_id");
    assert!(errors[0].1.contains("111222333"), "{errors:?}");
}
