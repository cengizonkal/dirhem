-- =====================================================================
-- Kasa, banka, çek, ödeme
-- =====================================================================

-- Kasa ve banka hesapları, para birimi bazında: "Kasa TL", "İş Bankası EUR".
CREATE TABLE money_accounts (
    id         uuid PRIMARY KEY,
    kind       text NOT NULL CHECK (kind IN ('cash', 'bank')),
    name       text NOT NULL UNIQUE,
    currency   text NOT NULL REFERENCES currencies,
    account_id uuid NOT NULL REFERENCES accounts,        -- 100.xx ya da 102.xx
    iban       text,
    is_active  boolean NOT NULL DEFAULT true
);

-- Müşteriden alınan çekler.
CREATE TABLE cheques (
    id                  uuid PRIMARY KEY,
    party_id            uuid NOT NULL REFERENCES parties,    -- çeki veren müşteri
    cheque_no           text NOT NULL,
    bank_name           text NOT NULL,
    drawer              text,                    -- keşideci, müşteriden farklıysa
    due_date            date NOT NULL,
    currency            text NOT NULL REFERENCES currencies,
    amount              numeric(18,2) NOT NULL CHECK (amount > 0),
    status              text NOT NULL DEFAULT 'portfolio'
                        CHECK (status IN ('portfolio', 'collected', 'endorsed', 'bounced', 'returned')),
    status_date         date NOT NULL,
    collected_into_id   uuid REFERENCES money_accounts,      -- tahsil edildiği hesap
    endorsed_to_id      uuid REFERENCES parties,             -- ciro edildiği tedarikçi
    notes               text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          uuid NOT NULL REFERENCES users,
    UNIQUE (bank_name, cheque_no),
    CHECK ((status = 'collected') = (collected_into_id IS NOT NULL)),
    CHECK ((status = 'endorsed') = (endorsed_to_id IS NOT NULL))
);
CREATE INDEX cheques_due_idx ON cheques (due_date) WHERE status = 'portfolio';

-- Tahsilat (in) ve tediye (out).
CREATE TABLE payments (
    id               uuid PRIMARY KEY,
    status           text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    payment_no       text UNIQUE,
    direction        text NOT NULL CHECK (direction IN ('in', 'out')),
    party_id         uuid NOT NULL REFERENCES parties,
    payment_date     date NOT NULL,
    method           text NOT NULL CHECK (method IN ('transfer', 'cash', 'cheque')),
    money_account_id uuid REFERENCES money_accounts,     -- havale ve nakitte
    cheque_id        uuid UNIQUE REFERENCES cheques,     -- çekte
    import_file_id   uuid REFERENCES import_files,       -- ithalat ön ödemesi ise
    currency         text NOT NULL REFERENCES currencies,
    amount           numeric(18,2) NOT NULL CHECK (amount > 0),
    rate_try         numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try     numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    amount_try       numeric(18,2) NOT NULL,
    amount_eur       numeric(18,2) NOT NULL,
    notes            text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    posted_at        timestamptz,
    posted_by        uuid REFERENCES users,
    cancelled_at     timestamptz,
    cancelled_by     uuid REFERENCES users,
    cancel_reason    text,
    CHECK ((method = 'cheque') = (cheque_id IS NOT NULL)),
    CHECK ((method = 'cheque') = (money_account_id IS NULL)),
    CHECK (status = 'draft' OR payment_no IS NOT NULL),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);
CREATE INDEX payments_party_idx ON payments (party_id, payment_date);

CREATE TRIGGER payments_protect BEFORE UPDATE OR DELETE ON payments
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- Geçişte devralınan açık kalemler: eski programdan gelen ödenmemiş faturalar ve borçlar.
CREATE TABLE opening_items (
    id         uuid PRIMARY KEY,
    party_id   uuid NOT NULL REFERENCES parties,
    direction  text NOT NULL CHECK (direction IN ('receivable', 'payable')),
    doc_no     text,                             -- eski fatura numarası
    doc_date   date NOT NULL,
    due_date   date NOT NULL,
    currency   text NOT NULL REFERENCES currencies,
    amount     numeric(18,2) NOT NULL CHECK (amount > 0),
    rate_try   numeric(18,6) NOT NULL CHECK (rate_try > 0),    -- açılış fişindeki kur
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL REFERENCES users
);
CREATE INDEX opening_items_party_idx ON opening_items (party_id);

-- Ödemenin kapattığı belgeler. Kısmi ödeme ve farklı para biriminde ödeme desteklenir.
CREATE TABLE payment_allocations (
    id                  uuid PRIMARY KEY,
    payment_id          uuid NOT NULL REFERENCES payments,
    sales_invoice_id    uuid REFERENCES sales_invoices,
    purchase_invoice_id uuid REFERENCES purchase_invoices,
    opening_item_id     uuid REFERENCES opening_items,
    settled_amount      numeric(18,2) NOT NULL CHECK (settled_amount > 0),   -- belgenin para biriminde kapanan
    paid_amount         numeric(18,2) NOT NULL CHECK (paid_amount > 0),      -- ödemenin para biriminde karşılığı
    fx_difference_try   numeric(18,2) NOT NULL DEFAULT 0,                    -- artı kâr, eksi zarar
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          uuid NOT NULL REFERENCES users,
    voided_at           timestamptz,             -- eşleştirme geri alındıysa; satır silinmez
    voided_by           uuid REFERENCES users,
    CHECK (num_nonnulls(sales_invoice_id, purchase_invoice_id, opening_item_id) = 1),
    CHECK ((voided_at IS NULL) = (voided_by IS NULL))
);
CREATE INDEX payment_allocations_payment_idx ON payment_allocations (payment_id);
CREATE INDEX payment_allocations_sales_idx ON payment_allocations (sales_invoice_id);
CREATE INDEX payment_allocations_purchase_idx ON payment_allocations (purchase_invoice_id);
CREATE INDEX payment_allocations_opening_idx ON payment_allocations (opening_item_id);

-- Hesaplar arası virman ve döviz bozdurma.
CREATE TABLE money_transfers (
    id                uuid PRIMARY KEY,
    status            text NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'cancelled')),
    transfer_date     date NOT NULL,
    from_account_id   uuid NOT NULL REFERENCES money_accounts,
    to_account_id     uuid NOT NULL REFERENCES money_accounts,
    from_amount       numeric(18,2) NOT NULL CHECK (from_amount > 0),
    to_amount         numeric(18,2) NOT NULL CHECK (to_amount > 0),
    fx_difference_try numeric(18,2) NOT NULL DEFAULT 0,
    notes             text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    created_by        uuid NOT NULL REFERENCES users,
    cancelled_at  timestamptz,
    cancelled_by  uuid REFERENCES users,
    cancel_reason text,
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> '')),
    CHECK (from_account_id <> to_account_id)
);

CREATE TRIGGER money_transfers_protect BEFORE UPDATE OR DELETE ON money_transfers
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- İşletme sahibinin kasadan aldığı ya da koyduğu para. Gider değildir.
CREATE TABLE owner_movements (
    id               uuid PRIMARY KEY,
    status           text NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'cancelled')),
    moved_on         date NOT NULL,
    direction        text NOT NULL CHECK (direction IN ('withdrawal', 'deposit')),
    money_account_id uuid NOT NULL REFERENCES money_accounts,
    amount           numeric(18,2) NOT NULL CHECK (amount > 0),
    notes            text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    cancelled_at  timestamptz,
    cancelled_by  uuid REFERENCES users,
    cancel_reason text,
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);

CREATE TRIGGER owner_movements_protect BEFORE UPDATE OR DELETE ON owner_movements
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- =====================================================================
-- Gider, demirbaş, personel
-- =====================================================================

CREATE TABLE expense_categories (
    id         uuid PRIMARY KEY,
    name       text NOT NULL UNIQUE,             -- kira, elektrik, su, yemek, araç, kongre desteği …
    account_id uuid NOT NULL REFERENCES accounts,
    is_active  boolean NOT NULL DEFAULT true
);

CREATE TABLE expenses (
    id               uuid PRIMARY KEY,
    status           text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    expense_date     date NOT NULL,
    category_id      uuid NOT NULL REFERENCES expense_categories,
    description      text NOT NULL,
    document_no      text,
    payee_id         uuid REFERENCES parties,            -- veresiye ise borçlanılan firma
    money_account_id uuid REFERENCES money_accounts,     -- peşin ise ödendiği hesap
    currency         text NOT NULL REFERENCES currencies,
    net_amount       numeric(18,2) NOT NULL CHECK (net_amount > 0),
    vat_percent      numeric(5,2) NOT NULL DEFAULT 0 CHECK (vat_percent BETWEEN 0 AND 100),
    vat_amount       numeric(18,2) NOT NULL DEFAULT 0 CHECK (vat_amount >= 0),
    gross_amount     numeric(18,2) NOT NULL,
    rate_try         numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try     numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    gross_try        numeric(18,2) NOT NULL,
    gross_eur        numeric(18,2) NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    cancelled_at     timestamptz,
    cancelled_by     uuid REFERENCES users,
    cancel_reason    text,
    CHECK (gross_amount = net_amount + vat_amount),
    CHECK (num_nonnulls(payee_id, money_account_id) >= 1),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);
CREATE INDEX expenses_date_idx ON expenses (expense_date);

CREATE TRIGGER expenses_protect BEFORE UPDATE OR DELETE ON expenses
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- Demirbaş listesi. Amortisman müşavirde kalır.
CREATE TABLE fixed_assets (
    id          uuid PRIMARY KEY,
    name        text NOT NULL,
    acquired_on date NOT NULL,
    supplier_id uuid REFERENCES parties,
    document_no text,
    expense_id  uuid REFERENCES expenses,        -- alışın masraf fişi, varsa
    currency    text NOT NULL REFERENCES currencies,
    cost        numeric(18,2) NOT NULL CHECK (cost > 0),
    cost_try    numeric(18,2) NOT NULL,
    cost_eur    numeric(18,2) NOT NULL,
    disposed_on date,
    notes       text,
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  uuid NOT NULL REFERENCES users
);

-- Aylık maaş tahakkuku. Ödemesi payments tablosundan yapılır (cari = personel).
CREATE TABLE payroll_accruals (
    id          uuid PRIMARY KEY,
    employee_id uuid NOT NULL REFERENCES parties,
    period      date NOT NULL CHECK (extract(day FROM period) = 1),   -- ayın ilk günü
    net_salary  numeric(18,2) NOT NULL CHECK (net_salary >= 0),
    extras      numeric(18,2) NOT NULL DEFAULT 0 CHECK (extras >= 0),   -- prim, fazla mesai
    currency    text NOT NULL DEFAULT 'TRY' REFERENCES currencies,
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  uuid NOT NULL REFERENCES users,
    UNIQUE (employee_id, period)
);
