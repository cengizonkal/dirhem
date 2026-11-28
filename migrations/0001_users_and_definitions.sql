-- Dirhem veritabanı şeması. Gerekçeler: docs/veritabani-tasarimi.md
--
-- Kurallar:
--   * Anahtarlar uuid (UUIDv7); değeri uygulama üretir, veritabanında varsayılan yoktur.
--   * Tutar numeric(18,2), birim fiyat ve maliyet numeric(18,4), kur numeric(18,6), miktar integer (adet).
--   * Her tutarın yanında para birimi vardır. Belgeler üç tutar taşır: kendi para birimi, TRY, EUR.
--   * Sabit seçenekler ENUM yerine text + CHECK ile tutulur (sonradan değiştirmesi kolay).
--   * Zaman damgaları timestamptz, belge tarihleri date.
--   * Göçler yalnızca ileri yönlüdür; uygulanmış bir dosya değiştirilmez, yenisi eklenir.

-- =====================================================================
-- Ortak fonksiyonlar
-- =====================================================================

-- Yalnızca ekleme yapılan tablolar: UPDATE, DELETE ve TRUNCATE yasak.
CREATE FUNCTION forbid_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION '% tablosunda % yapılamaz: kayıtlar değiştirilemez', TG_TABLE_NAME, TG_OP
        USING ERRCODE = 'DH001';
END $$;

-- Kesinleşmiş belgeyi korur.
--   taslak      : serbestçe düzenlenir ve silinir
--   kesinleşmiş : yalnızca TG_ARGV'de sayılan sütunlar değişebilir; silinemez
--   iptal       : hiçbir şey değişmez
CREATE FUNCTION protect_posted_document() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    mutable text[] := TG_ARGV::text[];
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.status <> 'draft' THEN
            RAISE EXCEPTION '%: kesinleşmiş belge silinemez', TG_TABLE_NAME USING ERRCODE = 'DH001';
        END IF;
        RETURN OLD;
    END IF;
    IF OLD.status = 'draft' THEN
        RETURN NEW;
    END IF;
    IF OLD.status = 'cancelled' THEN
        RAISE EXCEPTION '%: iptal edilmiş belge değiştirilemez', TG_TABLE_NAME USING ERRCODE = 'DH001';
    END IF;
    IF NEW.status = 'draft' THEN
        RAISE EXCEPTION '%: kesinleşmiş belge taslağa dönemez', TG_TABLE_NAME USING ERRCODE = 'DH001';
    END IF;
    IF (to_jsonb(OLD) - mutable) IS DISTINCT FROM (to_jsonb(NEW) - mutable) THEN
        RAISE EXCEPTION '%: kesinleşmiş belge değiştirilemez; iptal edip yenisini kesin', TG_TABLE_NAME
            USING ERRCODE = 'DH001';
    END IF;
    RETURN NEW;
END $$;

-- Kesinleşmiş belgenin satırlarını korur.
--   TG_ARGV[0]: üst tablo, TG_ARGV[1]: satırdaki üst belge sütunu
CREATE FUNCTION protect_posted_lines() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    parent_id     uuid;
    parent_status text;
BEGIN
    IF TG_OP = 'INSERT' THEN
        parent_id := (to_jsonb(NEW) ->> TG_ARGV[1])::uuid;
    ELSE
        parent_id := (to_jsonb(OLD) ->> TG_ARGV[1])::uuid;
    END IF;
    EXECUTE format('SELECT status FROM %I WHERE id = $1', TG_ARGV[0]) INTO parent_status USING parent_id;
    -- Üst belge bulunamadıysa taslak silinirken satırları da siliniyordur.
    IF parent_status IS NOT NULL AND parent_status <> 'draft' THEN
        RAISE EXCEPTION '%: kesinleşmiş belgenin satırları değiştirilemez', TG_TABLE_NAME USING ERRCODE = 'DH001';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END $$;

-- =====================================================================
-- Kullanıcılar ve yetkiler
-- =====================================================================

CREATE TABLE roles (
    id        uuid PRIMARY KEY,
    name      text NOT NULL UNIQUE,              -- Yönetici, Çalışan
    is_system boolean NOT NULL DEFAULT false     -- silinemeyen hazır roller
);

-- İzin adları kodda tanımlıdır: invoice.cancel, report.profit, stock.pending_sale …
CREATE TABLE role_permissions (
    role_id    uuid NOT NULL REFERENCES roles ON DELETE CASCADE,
    permission text NOT NULL,
    PRIMARY KEY (role_id, permission)
);

CREATE TABLE users (
    id            uuid PRIMARY KEY,
    username      text NOT NULL,
    display_name  text NOT NULL,
    password_hash text NOT NULL,                 -- Argon2id
    role_id       uuid NOT NULL REFERENCES roles,
    is_active     boolean NOT NULL DEFAULT true,
    failed_logins int NOT NULL DEFAULT 0 CHECK (failed_logins >= 0),
    locked_until  timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX users_username_uq ON users (lower(username));
-- Oturumlar tower-sessions'ın kendi tablosunda durur; burada tanımlanmaz.

-- =====================================================================
-- Tanımlar
-- =====================================================================

CREATE TABLE currencies (
    code   text PRIMARY KEY CHECK (code ~ '^[A-Z]{3}$'),   -- ISO 4217: TRY, EUR, USD
    name   text NOT NULL,
    symbol text NOT NULL
);

-- Günlük kurlar: 1 birim döviz kaç TRY eder.
CREATE TABLE exchange_rates (
    rate_date  date NOT NULL,
    currency   text NOT NULL REFERENCES currencies CHECK (currency <> 'TRY'),
    rate_kind  text NOT NULL CHECK (rate_kind IN ('buying', 'selling')),   -- TCMB döviz alış / satış
    rate       numeric(18,6) NOT NULL CHECK (rate > 0),
    source     text NOT NULL CHECK (source IN ('tcmb', 'manual')),
    entered_by uuid REFERENCES users,                                      -- elle girildiyse
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (rate_date, currency, rate_kind),
    CHECK ((source = 'manual') = (entered_by IS NOT NULL))
);

CREATE TABLE tax_rates (
    id        uuid PRIMARY KEY,
    name      text NOT NULL UNIQUE,              -- "KDV %5"
    percent   numeric(5,2) NOT NULL CHECK (percent BETWEEN 0 AND 100),
    is_active boolean NOT NULL DEFAULT true
);

-- Hesap planı. Kodlar müşavirin planına göre değişebileceği için anahtar değildir.
CREATE TABLE accounts (
    id             uuid PRIMARY KEY,
    code           text NOT NULL UNIQUE,         -- 120, 102.01
    name           text NOT NULL,
    kind           text NOT NULL CHECK (kind IN ('asset', 'liability', 'equity', 'income', 'expense')),
    parent_id      uuid REFERENCES accounts,
    is_postable    boolean NOT NULL DEFAULT true,   -- ana hesaplara kayıt atılmaz
    requires_party boolean NOT NULL DEFAULT false,  -- 120, 320, 335: satırda cari zorunlu
    is_active      boolean NOT NULL DEFAULT true
);

-- Belge türü → hesap eşlemeleri. Örnek anahtarlar:
--   sales.receivable → 120, sales.revenue → 600, vat.output → 391, vat.input → 191,
--   stock.goods → 153, cogs → 621, fx.gain → 646, fx.loss → 656, cheques.received → 101
CREATE TABLE posting_rules (
    rule_key    text PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts,
    description text NOT NULL
);

-- Boşluksuz numara sayaçları. Numara, belge kesinleşirken aynı transaction içinde
-- "UPDATE … SET last_number = last_number + 1 RETURNING" ile alınır.
CREATE TABLE document_series (
    doc_type    text NOT NULL,                   -- sales_invoice, quote, payment, journal_entry …
    year        int NOT NULL CHECK (year BETWEEN 2000 AND 2999),
    prefix      text NOT NULL,                   -- KM → KM-2026-00236
    last_number int NOT NULL DEFAULT 0 CHECK (last_number >= 0),
    PRIMARY KEY (doc_type, year)
);

-- Tek satırlık ayar tablosu.
CREATE TABLE company_settings (
    id                boolean PRIMARY KEY DEFAULT true CHECK (id),
    legal_name        text NOT NULL,
    tax_office        text,
    tax_no            text,
    address           text,
    phone             text,
    book_currency     text NOT NULL DEFAULT 'TRY' REFERENCES currencies,   -- resmi defter
    report_currency   text NOT NULL DEFAULT 'EUR' REFERENCES currencies,   -- yönetim raporları
    rate_kind         text NOT NULL DEFAULT 'buying' CHECK (rate_kind IN ('buying', 'selling')),
    rate_date_rule    text NOT NULL DEFAULT 'same_day'
                      CHECK (rate_date_rule IN ('same_day', 'previous_business_day')),
    period_lock_date  date,                      -- bu tarih ve öncesine kayıt atılamaz
    expiry_warn_days  int[] NOT NULL DEFAULT '{180,90}',
    invoice_max_lines int NOT NULL DEFAULT 15 CHECK (invoice_max_lines > 0),
    timezone          text NOT NULL DEFAULT 'Europe/Nicosia'
);
