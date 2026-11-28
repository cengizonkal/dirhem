-- =====================================================================
-- Muhasebe
-- =====================================================================

-- Yevmiye fişi. Kullanıcı elle fiş girmez; her fiş bir belgeden üretilir.
-- Fişler değiştirilemez: düzeltme, ters fişle yapılır (reverses_id).
CREATE TABLE journal_entries (
    id          uuid PRIMARY KEY,
    fiscal_year int NOT NULL,
    entry_no    int NOT NULL CHECK (entry_no > 0),       -- yıl içinde boşluksuz
    entry_date  date NOT NULL,
    description text NOT NULL,
    source_type text NOT NULL,                   -- sales_invoice, payment, expense, opening …
    source_id   uuid NOT NULL,
    reverses_id uuid UNIQUE REFERENCES journal_entries,  -- ters fiş ise iptal ettiği fiş
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  uuid NOT NULL REFERENCES users,
    UNIQUE (fiscal_year, entry_no),
    CHECK (fiscal_year = extract(year FROM entry_date))
);
CREATE INDEX journal_entries_source_idx ON journal_entries (source_type, source_id);
CREATE INDEX journal_entries_date_idx ON journal_entries (entry_date);

CREATE TABLE journal_lines (
    id          uuid PRIMARY KEY,
    entry_id    uuid NOT NULL REFERENCES journal_entries,
    line_no     int NOT NULL CHECK (line_no > 0),
    account_id  uuid NOT NULL REFERENCES accounts,
    party_id    uuid REFERENCES parties,         -- 120 / 320 / 335 satırlarında cari
    lot_id      uuid REFERENCES lots,            -- 153 satırlarında parti
    debit_try   numeric(18,2) NOT NULL DEFAULT 0 CHECK (debit_try >= 0),
    credit_try  numeric(18,2) NOT NULL DEFAULT 0 CHECK (credit_try >= 0),
    currency    text NOT NULL REFERENCES currencies,                 -- işlemin kendi para birimi
    amount_orig numeric(18,2) NOT NULL CHECK (amount_orig >= 0),     -- o para birimindeki tutar
    amount_eur  numeric(18,2) NOT NULL CHECK (amount_eur >= 0),      -- rapor karşılığı
    UNIQUE (entry_id, line_no),
    CHECK ((debit_try > 0) <> (credit_try > 0)),                     -- borç ya da alacak, ikisi birden değil
    CHECK (currency <> 'TRY' OR amount_orig = debit_try + credit_try)
);
CREATE INDEX journal_lines_account_idx ON journal_lines (account_id);
CREATE INDEX journal_lines_party_idx ON journal_lines (party_id) WHERE party_id IS NOT NULL;

-- Fiş dengesi: borç toplamı = alacak toplamı (TRY). Commit anında denetlenir.
--   TG_ARGV[0]: satırdaki fiş kimliği sütunu (journal_entries'te id, journal_lines'ta entry_id)
CREATE FUNCTION check_entry_balanced() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    target_id    uuid := (to_jsonb(NEW) ->> TG_ARGV[0])::uuid;
    total_debit  numeric;
    total_credit numeric;
    line_count   int;
BEGIN
    SELECT coalesce(sum(debit_try), 0), coalesce(sum(credit_try), 0), count(*)
      INTO total_debit, total_credit, line_count
      FROM journal_lines
     WHERE entry_id = target_id;
    IF line_count < 2 THEN
        RAISE EXCEPTION 'yevmiye fişinde en az iki satır olmalı' USING ERRCODE = 'DH002';
    END IF;
    IF total_debit <> total_credit THEN
        RAISE EXCEPTION 'yevmiye fişi dengesiz: borç %, alacak %', total_debit, total_credit
            USING ERRCODE = 'DH002';
    END IF;
    RETURN NULL;
END $$;

-- Cari zorunlu hesaplarda party_id boş olamaz.
CREATE FUNCTION check_line_party() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.party_id IS NULL AND (SELECT requires_party FROM accounts WHERE id = NEW.account_id) THEN
        RAISE EXCEPTION 'bu hesapta cari zorunlu' USING ERRCODE = 'DH002';
    END IF;
    IF NOT (SELECT is_postable FROM accounts WHERE id = NEW.account_id) THEN
        RAISE EXCEPTION 'ana hesaba kayıt atılamaz' USING ERRCODE = 'DH002';
    END IF;
    RETURN NEW;
END $$;

-- Dönem kilidi: kilit tarihine ve öncesine kayıt atılamaz. TG_ARGV[0]: tarih sütunu.
CREATE FUNCTION check_period_lock() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    lock_date date;
    row_date  date := (to_jsonb(NEW) ->> TG_ARGV[0])::date;
BEGIN
    SELECT period_lock_date INTO lock_date FROM company_settings;
    IF lock_date IS NOT NULL AND row_date <= lock_date THEN
        RAISE EXCEPTION 'dönem kilitli: % tarihine kayıt atılamaz (kilit: %)', row_date, lock_date
            USING ERRCODE = 'DH003';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER journal_entries_period_lock BEFORE INSERT ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION check_period_lock('entry_date');
CREATE TRIGGER stock_movements_period_lock BEFORE INSERT ON stock_movements
    FOR EACH ROW EXECUTE FUNCTION check_period_lock('moved_on');

CREATE TRIGGER journal_lines_party BEFORE INSERT ON journal_lines
    FOR EACH ROW EXECUTE FUNCTION check_line_party();

CREATE CONSTRAINT TRIGGER journal_entries_balanced AFTER INSERT ON journal_entries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_entry_balanced('id');
CREATE CONSTRAINT TRIGGER journal_lines_balanced AFTER INSERT ON journal_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_entry_balanced('entry_id');

CREATE TRIGGER journal_entries_append_only BEFORE UPDATE OR DELETE ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION forbid_change();
CREATE TRIGGER journal_entries_no_truncate BEFORE TRUNCATE ON journal_entries
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_change();
CREATE TRIGGER journal_lines_append_only BEFORE UPDATE OR DELETE ON journal_lines
    FOR EACH ROW EXECUTE FUNCTION forbid_change();
CREATE TRIGGER journal_lines_no_truncate BEFORE TRUNCATE ON journal_lines
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_change();
