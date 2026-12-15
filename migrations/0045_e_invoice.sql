-- KKTC e-Fatura: Maliye hesabı, gönderilen faturalar ve satış faturasının türü
-- (docs/e-fatura-plani.md).

-- ---------------------------------------------------------------------
-- 1. İzin
-- ---------------------------------------------------------------------
-- e-Fatura işletmenin Maliye hesabıyla kesilir; hesap her çalışana açık değildir.
INSERT INTO role_permissions (role_id, permission)
SELECT r.id, 'invoice.e_invoice' FROM roles r WHERE r.is_system AND r.name = 'Yönetici';

-- ---------------------------------------------------------------------
-- 2. Maliye hesapları
-- ---------------------------------------------------------------------
-- Gerçek ortam ve test ortamı ayrı hesaplardır. Parola şifreli durur; anahtarı veritabanında ve
-- yedekte değildir (`DIRHEM_SECRET_DIR`). Satıcı bilgisi Maliye'den okunur: faturadaki unvan,
-- belge no ve belge tipi oradaki kayıtla birebir aynı olmak zorundadır.
CREATE TABLE e_invoice_accounts (
    environment    text PRIMARY KEY CHECK (environment IN ('production', 'test')),
    username       text NOT NULL CHECK (btrim(username) <> ''),
    password       bytea NOT NULL,                  -- tek kullanımlık sayı + şifreli metin
    vkn            text CHECK (vkn ~ '^[0-9]{9}$'),
    title          text,                            -- Maliye'deki unvan
    document_no    text,
    document_type  text,
    branch         text CHECK (branch ~ '^[A-Z0-9]{1,9}$'),
    -- Seçili şubenin adresi (faturadaki satıcı adresi).
    branch_info    jsonb,
    tax_code       text,                            -- KDV'nin Maliye'deki kodu
    unit_code      text,                            -- "adet"in Maliye'deki kodu
    -- Son denetimde okunan listeler: mükellefler, şubeler, vergi, birim ve para birimi kodları.
    lists          jsonb NOT NULL DEFAULT '{}',
    stamp_balance  numeric(18,2),
    stamp_fee      numeric(18,2),
    stamp_exempt   boolean NOT NULL DEFAULT false,
    stamp_read_at  timestamptz,
    checked_at     timestamptz,                     -- son başarılı denetim
    -- Kullanıcı e-Fatura kesmeye başladı mı. Yalnız gerçek ortamda açılır.
    enabled        boolean NOT NULL DEFAULT false,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    updated_by     uuid NOT NULL REFERENCES users,
    CHECK (NOT enabled OR (environment = 'production' AND vkn IS NOT NULL AND title IS NOT NULL
                           AND document_no IS NOT NULL AND document_type IS NOT NULL
                           AND branch IS NOT NULL AND branch_info IS NOT NULL
                           AND tax_code IS NOT NULL AND unit_code IS NOT NULL))
);

-- Baskıda zorunlu olan Gelir ve Vergi Dairesi amblemi; Maliye'nin sitesinden indirilir.
CREATE TABLE e_invoice_emblem (
    id         boolean PRIMARY KEY DEFAULT true CHECK (id),
    svg        bytea NOT NULL,
    fetched_at timestamptz NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------------
-- 3. Satış faturasının türü
-- ---------------------------------------------------------------------
ALTER TABLE sales_invoices
    ADD COLUMN kind text NOT NULL DEFAULT 'printed' CHECK (kind IN ('printed', 'e_invoice'));
-- Matbu no yalnız matbu forma kesilen faturada vardır.
ALTER TABLE sales_invoices DROP CONSTRAINT sales_invoices_check2;
ALTER TABLE sales_invoices ADD CONSTRAINT sales_invoices_posted_check
    CHECK (status = 'draft' OR (invoice_no IS NOT NULL AND posted_at IS NOT NULL
                                AND posted_by IS NOT NULL
                                AND (kind = 'printed') = (form_no IS NOT NULL)));

-- ---------------------------------------------------------------------
-- 4. Maliye'ye gönderilen faturalar
-- ---------------------------------------------------------------------
-- Satır göndermeden önce ayrı bir işlemle yazılır: elektrik kesilse bile hangi numaranın ve
-- kodun gönderildiği bilinir. Deneme faturaları (test ortamı) da buradadır.
--
--   sending    gönderiliyor; sonucu programa yazılmadı
--   waiting    gönderildi, cevap gelmedi; fatura programda kesildi, program yeniden dener
--   accepted   Maliye kaydetti
--   refused    cevap beklenen faturayı Maliye sonradan reddetti; fatura programda kesili
--   cancelled  Maliye'de iptal edildi
--   failed     gönderilemedi ya da reddedildi; numarası harcanmadı, fatura taslak kaldı
CREATE TABLE e_invoices (
    code          uuid PRIMARY KEY,                 -- doğrulama kodu (UUIDv7)
    environment   text NOT NULL CHECK (environment IN ('production', 'test')),
    invoice_id    uuid NOT NULL REFERENCES sales_invoices ON DELETE CASCADE,
    status        text NOT NULL DEFAULT 'sending'
                  CHECK (status IN ('sending', 'waiting', 'accepted', 'refused', 'cancelled', 'failed')),
    number        text NOT NULL,                    -- 123456789-2026-DIRHEM-00000000001
    branch        text NOT NULL,
    year          integer NOT NULL,
    sequence      integer NOT NULL CHECK (sequence > 0),
    payload       jsonb NOT NULL,                   -- gönderilen metin; baskı da bundan yapılır
    pending       jsonb NOT NULL DEFAULT '[]',      -- stoğu bekleyen satır onayları
    error         text,                             -- son hata, kullanıcıya gösterilen cümle
    tries         integer NOT NULL DEFAULT 0,
    next_try_at   timestamptz,
    stamp_fee     numeric(18,2),
    ubl           text,                             -- Maliye'nin resmî XML'i
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    uuid NOT NULL REFERENCES users,
    accepted_at   timestamptz,
    -- İptal isteği Maliye'ye gitmeden önce yazılır; programdaki iptal kesinleşince durum
    -- "cancelled" olur. Arada program kapanırsa arka plan işi Maliye'ye sorar.
    cancel_started_at timestamptz,
    cancelled_at  timestamptz
);
-- Numara gönderilemeyen denemede harcanmaz; öbür hâllerde tekrar edemez.
CREATE UNIQUE INDEX e_invoices_number_uq ON e_invoices (environment, number) WHERE status <> 'failed';
-- Bir satış faturasının gerçek ortamda en çok bir canlı gönderimi vardır.
CREATE UNIQUE INDEX e_invoices_invoice_uq ON e_invoices (invoice_id)
    WHERE environment = 'production' AND status <> 'failed';
CREATE INDEX e_invoices_open_idx ON e_invoices (status) WHERE status IN ('sending', 'waiting', 'refused');

-- ---------------------------------------------------------------------
-- 5. Müşteri e-Fatura kullanıyor mu
-- ---------------------------------------------------------------------
-- "Faturayı kes" bölümünde varsayılan seçimi belirler.
ALTER TABLE parties ADD COLUMN is_e_invoice_user boolean NOT NULL DEFAULT false;
