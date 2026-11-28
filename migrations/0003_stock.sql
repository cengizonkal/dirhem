-- =====================================================================
-- Stok
-- =====================================================================

-- Parti: bir stok girişi. Aynı ürünün farklı SKT ya da maliyetli girişleri ayrı partidir.
CREATE TABLE lots (
    id                uuid PRIMARY KEY,
    product_id        uuid NOT NULL REFERENCES products,
    expiry_date       date,                      -- SKT; takip edilen üründe zorunlu (uygulama denetler)
    lot_no            text,                      -- isteğe bağlı
    source_type       text NOT NULL CHECK (source_type IN
                      ('opening', 'purchase', 'loan', 'production', 'count')),
    source_id         uuid NOT NULL,             -- kaynak belge
    received_on       date NOT NULL,
    cost_currency     text NOT NULL REFERENCES currencies,   -- alışın para birimi
    unit_cost_orig    numeric(18,4) NOT NULL CHECK (unit_cost_orig >= 0),
    unit_cost_try     numeric(18,4) NOT NULL CHECK (unit_cost_try >= 0),   -- defter
    unit_cost_eur     numeric(18,4) NOT NULL CHECK (unit_cost_eur >= 0),   -- rapor
    cost_is_estimated boolean NOT NULL DEFAULT false,        -- açılış dağıtımı, ödünç geçici maliyeti
    created_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX lots_product_expiry_idx ON lots (product_id, expiry_date);

-- Partinin anlık miktarı. Eksiye düşemez.
-- Satırı parti oluşurken tetikleyici açar, miktarı yalnızca stok hareketi tetikleyicisi değiştirir;
-- uygulama bu tabloya doğrudan yazamaz.
CREATE TABLE lot_balances (
    lot_id   uuid PRIMARY KEY REFERENCES lots,
    quantity integer NOT NULL DEFAULT 0 CHECK (quantity >= 0)
);

CREATE FUNCTION create_lot_balance() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO lot_balances (lot_id) VALUES (NEW.id);
    RETURN NULL;
END $$;

CREATE TRIGGER lots_create_balance AFTER INSERT ON lots
    FOR EACH ROW EXECUTE FUNCTION create_lot_balance();

-- lot_balances'a yalnızca başka bir tetikleyicinin içinden yazılabilir.
CREATE FUNCTION forbid_direct_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF pg_trigger_depth() < 2 OR TG_OP = 'DELETE' THEN
        RAISE EXCEPTION '% tablosuna doğrudan yazılamaz; stok hareketi ekleyin', TG_TABLE_NAME
            USING ERRCODE = 'DH001';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER lot_balances_guard BEFORE INSERT OR UPDATE OR DELETE ON lot_balances
    FOR EACH ROW EXECUTE FUNCTION forbid_direct_change();

-- Stok hareketleri: yalnızca ekleme. Miktar girişte artı, çıkışta eksi.
CREATE TABLE stock_movements (
    id             uuid PRIMARY KEY,
    lot_id         uuid NOT NULL REFERENCES lots,
    movement_type  text NOT NULL CHECK (movement_type IN (
                   'opening', 'purchase', 'purchase_return', 'sale', 'sale_cancel', 'sale_return',
                   'loan_in', 'loan_return', 'production_in', 'production_use',
                   'giveaway', 'disposal', 'count_adjust')),
    quantity       integer NOT NULL CHECK (quantity <> 0),
    unit_cost_try  numeric(18,4) NOT NULL CHECK (unit_cost_try >= 0),   -- hareket anındaki maliyet
    unit_cost_eur  numeric(18,4) NOT NULL CHECK (unit_cost_eur >= 0),
    source_type    text NOT NULL,                -- hareketi doğuran belge
    source_id      uuid NOT NULL,
    source_line_id uuid,
    moved_on       date NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    created_by     uuid NOT NULL REFERENCES users
);
CREATE INDEX stock_movements_lot_idx ON stock_movements (lot_id, moved_on);
CREATE INDEX stock_movements_source_idx ON stock_movements (source_type, source_id);

CREATE FUNCTION apply_stock_movement() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- UPDATE satırı kilitler: aynı partiye eşzamanlı hareketler sıraya girer.
    UPDATE lot_balances SET quantity = quantity + NEW.quantity WHERE lot_id = NEW.lot_id;
    RETURN NULL;
END $$;

CREATE TRIGGER stock_movements_apply AFTER INSERT ON stock_movements
    FOR EACH ROW EXECUTE FUNCTION apply_stock_movement();
CREATE TRIGGER stock_movements_append_only BEFORE UPDATE OR DELETE ON stock_movements
    FOR EACH ROW EXECUTE FUNCTION forbid_change();
CREATE TRIGGER stock_movements_no_truncate BEFORE TRUNCATE ON stock_movements
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_change();

-- Sayım. Açılış stoğu da bir sayımdır (kind = 'opening').
CREATE TABLE stock_counts (
    id         uuid PRIMARY KEY,
    status     text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted')),
    kind       text NOT NULL CHECK (kind IN ('opening', 'periodic')),
    counted_on date NOT NULL,
    notes      text,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL REFERENCES users,
    posted_at  timestamptz,
    posted_by  uuid REFERENCES users
);

CREATE TRIGGER stock_counts_protect BEFORE UPDATE OR DELETE ON stock_counts
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document('status');

CREATE TABLE stock_count_lines (
    id                uuid PRIMARY KEY,
    count_id          uuid NOT NULL REFERENCES stock_counts ON DELETE CASCADE,
    product_id        uuid NOT NULL REFERENCES products,
    lot_id            uuid REFERENCES lots,      -- boşsa sayımda bulunan yeni parti
    expiry_date       date,
    expected_quantity integer NOT NULL DEFAULT 0 CHECK (expected_quantity >= 0),
    counted_quantity  integer NOT NULL CHECK (counted_quantity >= 0),
    unit_cost_try     numeric(18,4) CHECK (unit_cost_try >= 0),   -- yeni partinin maliyeti
    unit_cost_eur     numeric(18,4) CHECK (unit_cost_eur >= 0)
);
CREATE INDEX stock_count_lines_count_idx ON stock_count_lines (count_id);

CREATE TRIGGER stock_count_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON stock_count_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('stock_counts', 'count_id');

-- Başka firmadan ödünç alınan mal.
CREATE TABLE stock_loans (
    id          uuid PRIMARY KEY,
    status      text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    lender_id   uuid NOT NULL REFERENCES parties,
    received_on date NOT NULL,
    notes       text,
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  uuid NOT NULL REFERENCES users,
    cancelled_at  timestamptz,
    cancelled_by  uuid REFERENCES users,
    cancel_reason text,
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);

CREATE TRIGGER stock_loans_protect BEFORE UPDATE OR DELETE ON stock_loans
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

CREATE TABLE stock_loan_lines (
    id          uuid PRIMARY KEY,
    loan_id     uuid NOT NULL REFERENCES stock_loans ON DELETE CASCADE,
    product_id  uuid NOT NULL REFERENCES products,
    lot_id      uuid REFERENCES lots,            -- kesinleşirken oluşan parti
    expiry_date date,
    quantity    integer NOT NULL CHECK (quantity > 0)
);
CREATE INDEX stock_loan_lines_loan_idx ON stock_loan_lines (loan_id);

CREATE TRIGGER stock_loan_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON stock_loan_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('stock_loans', 'loan_id');

-- Ödüncün kapanışı: malla geri verme ya da faturaya dönüşme. Yalnızca ekleme.
-- Açık miktar = satır miktarı − kapanışların toplamı.
CREATE TABLE stock_loan_settlements (
    id               uuid PRIMARY KEY,
    loan_line_id     uuid NOT NULL REFERENCES stock_loan_lines,
    kind             text NOT NULL CHECK (kind IN ('returned', 'invoiced')),
    quantity         integer NOT NULL CHECK (quantity > 0),
    settled_on       date NOT NULL,
    purchase_line_id uuid,                       -- faturaya döndüyse alış satırı (aşağıda bağlanır)
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    CHECK ((kind = 'invoiced') = (purchase_line_id IS NOT NULL))
);
CREATE INDEX stock_loan_settlements_line_idx ON stock_loan_settlements (loan_line_id);

CREATE FUNCTION check_loan_settlement() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    borrowed numeric;
    settled  numeric;
BEGIN
    SELECT quantity INTO borrowed FROM stock_loan_lines WHERE id = NEW.loan_line_id FOR UPDATE;
    SELECT coalesce(sum(quantity), 0) INTO settled FROM stock_loan_settlements WHERE loan_line_id = NEW.loan_line_id;
    IF settled + NEW.quantity > borrowed THEN
        RAISE EXCEPTION 'ödünç alınandan fazlası kapatılamaz: alınan %, kapanan %', borrowed, settled + NEW.quantity
            USING ERRCODE = 'DH004';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER stock_loan_settlements_check BEFORE INSERT ON stock_loan_settlements
    FOR EACH ROW EXECUTE FUNCTION check_loan_settlement();
CREATE TRIGGER stock_loan_settlements_append_only BEFORE UPDATE OR DELETE ON stock_loan_settlements
    FOR EACH ROW EXECUTE FUNCTION forbid_change();

-- Üretim girişi: reçete yok; istenirse kullanılan malzeme stoktan düşülür.
CREATE TABLE production_entries (
    id            uuid PRIMARY KEY,
    status        text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    produced_on   date NOT NULL,
    product_id    uuid NOT NULL REFERENCES products,
    quantity      integer NOT NULL CHECK (quantity > 0),
    expiry_date   date,
    lot_id        uuid REFERENCES lots,          -- kesinleşirken oluşan parti
    unit_cost_try numeric(18,4) NOT NULL CHECK (unit_cost_try >= 0),
    unit_cost_eur numeric(18,4) NOT NULL CHECK (unit_cost_eur >= 0),
    notes         text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    uuid NOT NULL REFERENCES users,
    cancelled_at  timestamptz,
    cancelled_by  uuid REFERENCES users,
    cancel_reason text,
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);

CREATE TRIGGER production_entries_protect BEFORE UPDATE OR DELETE ON production_entries
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

CREATE TABLE production_inputs (
    entry_id uuid NOT NULL REFERENCES production_entries ON DELETE CASCADE,
    lot_id   uuid NOT NULL REFERENCES lots,
    quantity integer NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (entry_id, lot_id)
);

CREATE TRIGGER production_inputs_protect BEFORE INSERT OR UPDATE OR DELETE ON production_inputs
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('production_entries', 'entry_id');

-- Satış dışı stok çıkışı: stoktan verilen hediye ya da SKT'si geçen malın imhası.
CREATE TABLE stock_issues (
    id           uuid PRIMARY KEY,
    status       text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted', 'cancelled')),
    kind         text NOT NULL CHECK (kind IN ('giveaway', 'disposal')),
    issued_on    date NOT NULL,
    recipient_id uuid REFERENCES parties,        -- hediyenin verildiği müşteri
    notes        text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    created_by   uuid NOT NULL REFERENCES users,
    cancelled_at  timestamptz,
    cancelled_by  uuid REFERENCES users,
    cancel_reason text,
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);

CREATE TRIGGER stock_issues_protect BEFORE UPDATE OR DELETE ON stock_issues
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

CREATE TABLE stock_issue_lines (
    issue_id uuid NOT NULL REFERENCES stock_issues ON DELETE CASCADE,
    lot_id   uuid NOT NULL REFERENCES lots,
    quantity integer NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (issue_id, lot_id)
);

CREATE TRIGGER stock_issue_lines_protect BEFORE INSERT OR UPDATE OR DELETE ON stock_issue_lines
    FOR EACH ROW EXECUTE FUNCTION protect_posted_lines('stock_issues', 'issue_id');
