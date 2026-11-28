-- =====================================================================
-- Sistem
-- =====================================================================

-- Denetim izi: kim, ne zaman, neyi, neden. "Değişiklik geçmişi" ekranı buradan okur.
CREATE TABLE audit_log (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    user_id     uuid REFERENCES users,           -- zamanlanmış işlerde boş
    action      text NOT NULL,                   -- create, update, post, cancel, login …
    entity_type text NOT NULL,                   -- sales_invoice, product, exchange_rate …
    entity_id   uuid,
    summary     text NOT NULL,                   -- ekranda görünen cümle
    reason      text,                            -- iptal ve düzeltmelerde
    changes     jsonb,                           -- {"alan": [eski, yeni]}
    ip          inet
);
CREATE INDEX audit_log_entity_idx ON audit_log (entity_type, entity_id);
CREATE INDEX audit_log_time_idx ON audit_log (occurred_at);
CREATE INDEX audit_log_user_idx ON audit_log (user_id, occurred_at);

CREATE TRIGGER audit_log_append_only BEFORE UPDATE OR DELETE ON audit_log
    FOR EACH ROW EXECUTE FUNCTION forbid_change();
CREATE TRIGGER audit_log_no_truncate BEFORE TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_change();

-- Belgelere eklenen dosyalar (fatura fotoğrafı, PDF). Dosyanın kendisi diskte durur.
CREATE TABLE attachments (
    id           uuid PRIMARY KEY,
    entity_type  text NOT NULL,
    entity_id    uuid NOT NULL,
    file_name    text NOT NULL,
    content_type text NOT NULL,
    size_bytes   bigint NOT NULL CHECK (size_bytes > 0),
    sha256       text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    uploaded_at  timestamptz NOT NULL DEFAULT now(),
    uploaded_by  uuid NOT NULL REFERENCES users
);
CREATE INDEX attachments_entity_idx ON attachments (entity_type, entity_id);

-- Baskı düzenleri: matbu fatura formunun kenar boşlukları, ikinci yarının konumu, kalem sayısı.
CREATE TABLE print_layouts (
    code       text PRIMARY KEY,                 -- sales_invoice_form, quote, statement
    settings   jsonb NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by uuid NOT NULL REFERENCES users
);

-- Haftalık özetin saklanan kopyası.
CREATE TABLE weekly_reports (
    week_start   date PRIMARY KEY CHECK (extract(isodow FROM week_start) = 1),   -- pazartesi
    generated_at timestamptz NOT NULL DEFAULT now(),
    content      jsonb NOT NULL
);

-- =====================================================================
-- Geçiş (eski programdan gelen veriler)
-- =====================================================================

-- Geçmiş faturalar: salt okunur arşiv. Stok ve yevmiye kaydı üretmez.
CREATE TABLE legacy_invoices (
    id            uuid PRIMARY KEY,
    legacy_no     text NOT NULL UNIQUE,          -- GEC-…, KM-…
    form_no       int,
    customer_id   uuid REFERENCES parties,       -- eşlenebildiyse
    customer_name text NOT NULL,
    invoice_date  date NOT NULL,
    currency      text NOT NULL REFERENCES currencies,
    net_amount    numeric(18,2),
    vat_amount    numeric(18,2),
    gross_amount  numeric(18,2) NOT NULL,
    is_cancelled  boolean NOT NULL DEFAULT false,
    cancel_reason text
);
CREATE INDEX legacy_invoices_customer_idx ON legacy_invoices (customer_id, invoice_date);

CREATE TABLE legacy_invoice_lines (
    id           uuid PRIMARY KEY,
    invoice_id   uuid NOT NULL REFERENCES legacy_invoices,
    product_id   uuid REFERENCES products,       -- eşlenebildiyse
    product_name text NOT NULL,
    quantity     integer NOT NULL,
    unit_price   numeric(18,4),                  -- eski çıktıda yoksa boş
    vat_percent  numeric(5,2)
);
CREATE INDEX legacy_invoice_lines_product_idx ON legacy_invoice_lines (product_id);

-- Aktarımın satır satır kaydı: neyin, hangi sorunla geldiği ya da gelmediği.
CREATE TABLE legacy_import_log (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_file text NOT NULL,
    source_row  int,
    severity    text NOT NULL CHECK (severity IN ('info', 'warning', 'error')),
    message     text NOT NULL,
    imported_at timestamptz NOT NULL DEFAULT now()
);
