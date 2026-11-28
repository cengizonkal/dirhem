-- =====================================================================
-- Satış
-- =====================================================================

CREATE TABLE quotes (
    id           uuid PRIMARY KEY,
    kind         text NOT NULL CHECK (kind IN ('quote', 'proforma')),
    status       text NOT NULL DEFAULT 'draft'
                 CHECK (status IN ('draft', 'sent', 'accepted', 'rejected', 'invoiced')),
    quote_no     text UNIQUE,                    -- gönderilince verilir
    customer_id  uuid NOT NULL REFERENCES parties,
    quote_date   date NOT NULL,
    valid_until  date,
    currency     text NOT NULL REFERENCES currencies,
    net_amount   numeric(18,2) NOT NULL DEFAULT 0,
    vat_amount   numeric(18,2) NOT NULL DEFAULT 0,
    gross_amount numeric(18,2) NOT NULL DEFAULT 0,
    notes        text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    created_by   uuid NOT NULL REFERENCES users,
    CHECK (status = 'draft' OR quote_no IS NOT NULL)
);

CREATE TABLE quote_lines (
    id               uuid PRIMARY KEY,
    quote_id         uuid NOT NULL REFERENCES quotes ON DELETE CASCADE,
    line_no          int NOT NULL CHECK (line_no > 0),
    product_id       uuid NOT NULL REFERENCES products,
    description      text NOT NULL,
    quantity         integer NOT NULL CHECK (quantity > 0),
    unit_price       numeric(18,4) NOT NULL CHECK (unit_price >= 0),
    discount_percent numeric(5,2) NOT NULL DEFAULT 0 CHECK (discount_percent BETWEEN 0 AND 100),
    vat_percent      numeric(5,2) NOT NULL CHECK (vat_percent BETWEEN 0 AND 100),
    net_amount       numeric(18,2) NOT NULL,
    vat_amount       numeric(18,2) NOT NULL,
    UNIQUE (quote_id, line_no)
);

CREATE TABLE sales_invoices (
    id              uuid PRIMARY KEY,
    status          text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    invoice_no      text UNIQUE,                 -- KM-2026-00236; kesinleşince verilir
    form_no         int CHECK (form_no > 0),     -- matbu fatura numarası
    customer_id     uuid NOT NULL REFERENCES parties,
    invoice_date    date NOT NULL,
    due_date        date NOT NULL,
    currency        text NOT NULL REFERENCES currencies,
    rate_try        numeric(18,6) NOT NULL CHECK (rate_try > 0),       -- belge para birimi → TRY (TRY'de 1)
    eur_rate_try    numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),   -- o günkü EUR/TRY (rapor için)
    net_amount      numeric(18,2) NOT NULL DEFAULT 0,    -- iskonto düşülmüş, KDV hariç
    vat_amount      numeric(18,2) NOT NULL DEFAULT 0,
    gross_amount    numeric(18,2) NOT NULL DEFAULT 0,
    gross_try       numeric(18,2) NOT NULL DEFAULT 0,
    gross_eur       numeric(18,2) NOT NULL DEFAULT 0,
    delivery_status text NOT NULL DEFAULT 'preparing' CHECK (delivery_status IN ('preparing', 'delivered')),
    delivered_at    timestamptz,
    delivered_by    uuid REFERENCES users,
    quote_id        uuid REFERENCES quotes,
    replaces_id     uuid REFERENCES sales_invoices,      -- "iptal et ve yeniden kes": iptal edilen fatura
    notes           text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by      uuid NOT NULL REFERENCES users,
    posted_at       timestamptz,
    posted_by       uuid REFERENCES users,
    cancelled_at    timestamptz,
    cancelled_by    uuid REFERENCES users,
    cancel_reason   text,
    CHECK (due_date >= invoice_date),
    CHECK (gross_amount = net_amount + vat_amount),
    CHECK (status = 'draft' OR (invoice_no IS NOT NULL AND form_no IS NOT NULL
                                AND posted_at IS NOT NULL AND posted_by IS NOT NULL)),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> '')),
    CHECK ((delivery_status = 'delivered') = (delivered_at IS NOT NULL))
);
-- Matbu numara, iptal edilmemiş faturalar arasında tekrar edemez.
CREATE UNIQUE INDEX sales_invoices_form_no_uq ON sales_invoices (form_no) WHERE status = 'posted';
CREATE INDEX sales_invoices_customer_idx ON sales_invoices (customer_id, invoice_date);
CREATE INDEX sales_invoices_due_idx ON sales_invoices (due_date) WHERE status = 'posted';

CREATE TRIGGER sales_invoices_protect BEFORE UPDATE OR DELETE ON sales_invoices
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason',
        'delivery_status', 'delivered_at', 'delivered_by');

CREATE TABLE sales_invoice_lines (
    id               uuid PRIMARY KEY,
    invoice_id       uuid NOT NULL REFERENCES sales_invoices ON DELETE CASCADE,
    line_no          int NOT NULL CHECK (line_no > 0),
    product_id       uuid NOT NULL REFERENCES products,
    description      text NOT NULL,              -- faturaya basılan ad
    quantity         integer NOT NULL CHECK (quantity > 0),
    unit_price       numeric(18,4) NOT NULL CHECK (unit_price >= 0),
    discount_percent numeric(5,2) NOT NULL DEFAULT 0 CHECK (discount_percent BETWEEN 0 AND 100),
    vat_percent      numeric(5,2) NOT NULL CHECK (vat_percent BETWEEN 0 AND 100),
    net_amount       numeric(18,2) NOT NULL,     -- miktar × fiyat − iskonto
    vat_amount       numeric(18,2) NOT NULL,
    UNIQUE (invoice_id, line_no)
);
CREATE INDEX sales_invoice_lines_product_idx ON sales_invoice_lines (product_id);

CREATE TRIGGER sales_invoice_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON sales_invoice_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('sales_invoices', 'invoice_id');

-- Satırın düştüğü partiler. Miktar bir partiyi aşarsa satır birden fazla partiye bölünür.
CREATE TABLE sales_invoice_line_lots (
    line_id  uuid NOT NULL REFERENCES sales_invoice_lines ON DELETE CASCADE,
    lot_id   uuid NOT NULL REFERENCES lots,
    quantity integer NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (line_id, lot_id)
);

-- Stoğu bekleyen satış: mal gelmeden kesilen fatura satırı için yönetici izni.
-- Mal gelince satır sales_invoice_line_lots'a eşlenir. Açık miktar saklanmaz:
-- satır miktarı − eşlenen miktar (pending_sales görünümü).
CREATE TABLE pending_sale_lines (
    line_id     uuid PRIMARY KEY REFERENCES sales_invoice_lines ON DELETE CASCADE,
    quantity    integer NOT NULL CHECK (quantity > 0),     -- kesinleşirken stoksuz kalan miktar
    reason      text NOT NULL CHECK (reason IN ('loan_expected', 'to_be_produced', 'purchase_not_entered', 'other')),
    approved_by uuid NOT NULL REFERENCES users,
    approved_at timestamptz NOT NULL DEFAULT now()
);

-- Boşa giden matbu formlar: numara boşluklarının açıklaması.
CREATE TABLE void_forms (
    form_no   int PRIMARY KEY CHECK (form_no > 0),
    reason    text NOT NULL CHECK (btrim(reason) <> ''),
    voided_at timestamptz NOT NULL DEFAULT now(),
    voided_by uuid NOT NULL REFERENCES users
);

-- =====================================================================
-- Alış ve ithalat
-- =====================================================================

-- İthalat dosyası: bir sevkiyatın faturaları ve masrafları (yurt dışı ve Türkiye alımları).
CREATE TABLE import_files (
    id               uuid PRIMARY KEY,
    file_no          text NOT NULL UNIQUE,       -- IMP-2026-0010
    status           text NOT NULL DEFAULT 'open'
                     CHECK (status IN ('open', 'paid', 'received', 'closed', 'cancelled')),
    supplier_id      uuid NOT NULL REFERENCES parties,
    opened_on        date NOT NULL,
    received_on      date,
    allocation_basis text NOT NULL DEFAULT 'value' CHECK (allocation_basis IN ('value', 'quantity')),
    notes            text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users
);

CREATE TABLE purchase_invoices (
    id                  uuid PRIMARY KEY,
    status              text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    supplier_id         uuid NOT NULL REFERENCES parties,
    supplier_invoice_no text NOT NULL,
    import_file_id      uuid REFERENCES import_files,    -- boşsa yerel alış
    invoice_date        date NOT NULL,
    due_date            date NOT NULL,
    received_on         date,                    -- malın geldiği gün; ithalatta faturadan sonra
    currency            text NOT NULL REFERENCES currencies,
    rate_try            numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try        numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    net_amount          numeric(18,2) NOT NULL DEFAULT 0,
    vat_amount          numeric(18,2) NOT NULL DEFAULT 0,
    gross_amount        numeric(18,2) NOT NULL DEFAULT 0,
    gross_try           numeric(18,2) NOT NULL DEFAULT 0,
    gross_eur           numeric(18,2) NOT NULL DEFAULT 0,
    notes               text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          uuid NOT NULL REFERENCES users,
    posted_at           timestamptz,
    posted_by           uuid REFERENCES users,
    cancelled_at        timestamptz,
    cancelled_by        uuid REFERENCES users,
    cancel_reason       text,
    CHECK (gross_amount = net_amount + vat_amount),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);
-- Aynı tedarikçi faturası iki kez girilemez.
CREATE UNIQUE INDEX purchase_invoices_supplier_no_uq
    ON purchase_invoices (supplier_id, supplier_invoice_no) WHERE status = 'posted';
CREATE INDEX purchase_invoices_import_idx ON purchase_invoices (import_file_id);

CREATE TRIGGER purchase_invoices_protect BEFORE UPDATE OR DELETE ON purchase_invoices
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason', 'received_on');

CREATE TABLE purchase_invoice_lines (
    id          uuid PRIMARY KEY,
    invoice_id  uuid NOT NULL REFERENCES purchase_invoices ON DELETE CASCADE,
    line_no     int NOT NULL CHECK (line_no > 0),
    product_id  uuid NOT NULL REFERENCES products,
    quantity    integer NOT NULL CHECK (quantity > 0),
    unit_price  numeric(18,4) NOT NULL CHECK (unit_price >= 0),
    vat_percent numeric(5,2) NOT NULL CHECK (vat_percent BETWEEN 0 AND 100),
    net_amount  numeric(18,2) NOT NULL,
    vat_amount  numeric(18,2) NOT NULL,
    expiry_date date,
    lot_no      text,
    UNIQUE (invoice_id, line_no)
);

CREATE TRIGGER purchase_invoice_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON purchase_invoice_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('purchase_invoices', 'invoice_id');

ALTER TABLE stock_loan_settlements
    ADD FOREIGN KEY (purchase_line_id) REFERENCES purchase_invoice_lines;

-- Alış satırının oluşturduğu parti. Mal sonradan geldiği için satırdan ayrı tutulur.
CREATE TABLE purchase_line_lots (
    line_id uuid PRIMARY KEY REFERENCES purchase_invoice_lines,
    lot_id  uuid NOT NULL UNIQUE REFERENCES lots
);

-- İthalat masrafları: kalem kalem ya da tek toplam satır.
CREATE TABLE import_costs (
    id             uuid PRIMARY KEY,
    import_file_id uuid NOT NULL REFERENCES import_files,
    kind           text NOT NULL CHECK (kind IN ('freight', 'customs', 'transport', 'broker', 'bank', 'other', 'lump_sum')),
    description    text,
    cost_date      date NOT NULL,
    payee_id       uuid REFERENCES parties,      -- nakliyeci, gümrükçü …
    currency       text NOT NULL REFERENCES currencies,
    amount         numeric(18,2) NOT NULL CHECK (amount > 0),
    rate_try       numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try   numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    amount_try     numeric(18,2) NOT NULL,
    amount_eur     numeric(18,2) NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    created_by     uuid NOT NULL REFERENCES users
);
CREATE INDEX import_costs_file_idx ON import_costs (import_file_id);

-- Masrafın alış satırlarına dağıtımı. Toplamı masrafın tutarına kuruşu kuruşuna eşittir.
CREATE TABLE import_cost_allocations (
    cost_id    uuid NOT NULL REFERENCES import_costs ON DELETE CASCADE,
    line_id    uuid NOT NULL REFERENCES purchase_invoice_lines,
    amount_try numeric(18,2) NOT NULL,
    amount_eur numeric(18,2) NOT NULL,
    PRIMARY KEY (cost_id, line_id)
);
