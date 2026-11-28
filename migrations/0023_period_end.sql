-- Faz 5 3.3 ve 3.5: dönem sonu kur değerlemesi ve yıl sonu kapanışı.
--
-- Müşavirin 2. (değerleme) ve 4. (hesap planı) sorularının cevabı beklenirken varsayılanlarla:
-- hesap grupları ayar, hesaplar posting_rules eşlemesiyle değiştirilebilir.

-- Yıl sonu kapanışının hesapları (Tekdüzen Hesap Planı). Gelir ve gider hesapları 690'a
-- kapatılır, 690'ın bakiyesi 590'a (kâr) ya da 591'e (zarar) aktarılır. Vergi karşılığı (691)
-- ayrılmaz; müşavir yapar. Kod anahtar değildir: eşleme değiştirilebilir.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '590', 'Dönem Net Kârı',           'equity', false),
    (gen_random_uuid(), '591', 'Dönem Net Zararı (-)',     'equity', false),
    (gen_random_uuid(), '690', 'Dönem Kârı veya Zararı',   'income', false)
ON CONFLICT (code) DO NOTHING;

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('year_end.result', '690', 'Yıl sonu kapanışı: gelir ve gider hesaplarının kapatıldığı hesap'),
        ('year_end.profit', '590', 'Yıl sonu kapanışı: dönem net kârı'),
        ('year_end.loss',   '591', 'Yıl sonu kapanışı: dönem net zararı')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code
ON CONFLICT (rule_key) DO NOTHING;

-- Kur değerlemesinde değerlenen hesaplar: kodu bu öneklerden biriyle başlayan hesapların
-- dövizli (TL dışı) satırları. Varsayılan Tekdüzen'in parasal grupları: 10 hazır değerler
-- (kasa, alınan çekler, bankalar), 12/13 ve 22/23 alacaklar, 30/40 mali borçlar (banka
-- kredileri), 32/33 ve 42/43 borçlar. Avanslar (159, 340), stok, KDV ve duran varlıklar
-- parasal değildir, değerlenmez.
ALTER TABLE company_settings
    ADD COLUMN fx_revaluation_groups text[] NOT NULL
        DEFAULT '{10,12,13,22,23,30,32,33,40,42,43}';

-- Kur değerlemesi: dönem sonu günü (revaluation_date) yazılan fiş ve ertesi gün (reversal_date)
-- yazılan ters kaydı. İkisinin de kaynağı bu kayıttır (`journal_entries.source_type =
-- 'fx_revaluation'`). Ters kayıt şarttır: tahsilat ve ödemeler kur farkını belgenin defter
-- değerinden hesaplar; değerleme farkı yerinde kalsaydı aynı fark ikinci kez yazılırdı.
-- İptal, iki fişin ters fişidir (dönem kilitli değilse).
CREATE TABLE fx_revaluations (
    id               uuid PRIMARY KEY,
    revaluation_date date NOT NULL,
    reversal_date    date NOT NULL CHECK (reversal_date = revaluation_date + 1),
    rate_kind        text NOT NULL CHECK (rate_kind IN ('buying', 'selling')),
    gain_try         numeric(18,2) NOT NULL CHECK (gain_try >= 0),
    loss_try         numeric(18,2) NOT NULL CHECK (loss_try >= 0),
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    cancelled_at     timestamptz,
    cancelled_by     uuid REFERENCES users,
    CHECK ((cancelled_at IS NULL) = (cancelled_by IS NULL))
);
-- Aynı gün iki kez değerlenmez (iptal edilen sayılmaz).
CREATE UNIQUE INDEX fx_revaluations_date_idx ON fx_revaluations (revaluation_date)
    WHERE cancelled_at IS NULL;

-- Değerlemenin satırları: kesinleştiği andaki önizleme tablosu.
CREATE TABLE fx_revaluation_lines (
    revaluation_id uuid NOT NULL REFERENCES fx_revaluations,
    line_no        int NOT NULL CHECK (line_no > 0),
    account_id     uuid NOT NULL REFERENCES accounts,
    party_id       uuid REFERENCES parties,
    currency       text NOT NULL REFERENCES currencies CHECK (currency <> 'TRY'),
    balance        numeric(18,2) NOT NULL,            -- döviz bakiyesi, borç artı
    rate           numeric(18,6) NOT NULL CHECK (rate > 0),
    rate_date      date NOT NULL,
    target_try     numeric(18,2) NOT NULL,            -- döviz bakiyesi × kur
    book_try       numeric(18,2) NOT NULL,            -- defterdeki TL bakiyesi
    difference_try numeric(18,2) NOT NULL,            -- target_try − book_try
    PRIMARY KEY (revaluation_id, line_no),
    CHECK (difference_try = target_try - book_try)
);

CREATE TRIGGER fx_revaluation_lines_append_only BEFORE UPDATE OR DELETE ON fx_revaluation_lines
    FOR EACH ROW EXECUTE FUNCTION forbid_change();

-- Yıl sonu kapanışı. Kapanış fişleri yılın son günü yazılır (`source_type =
-- 'year_end_close'`); bilanço hesapları yeni yıla ayrıca fişle devredilmez: bakiyeler
-- yevmiyeden birikimli hesaplanır, yeni yılın devri kapanış sonrası bakiyedir. Kapanınca o gün
-- ve öncesi kilitlenir; kilit kapanış gününden geriye alınamaz.
CREATE TABLE year_end_closings (
    id                 uuid PRIMARY KEY,
    fiscal_year        int NOT NULL UNIQUE CHECK (fiscal_year BETWEEN 2000 AND 2999),
    closing_date       date NOT NULL UNIQUE,
    income_try         numeric(18,2) NOT NULL CHECK (income_try >= 0),
    expense_try        numeric(18,2) NOT NULL CHECK (expense_try >= 0),
    net_try            numeric(18,2) NOT NULL,         -- artı kâr (590), eksi zarar (591)
    previous_lock_date date,
    created_at         timestamptz NOT NULL DEFAULT now(),
    created_by         uuid NOT NULL REFERENCES users,
    CHECK (closing_date = make_date(fiscal_year, 12, 31)),
    CHECK (net_try = income_try - expense_try)
);

CREATE TRIGGER year_end_closings_append_only BEFORE UPDATE OR DELETE ON year_end_closings
    FOR EACH ROW EXECUTE FUNCTION forbid_change();
CREATE TRIGGER year_end_closings_no_truncate BEFORE TRUNCATE ON year_end_closings
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_change();

-- Kapanan yıla kayıt atılamaz: dönem kilidinden bağımsız ikinci denetim (kilit elle geri
-- alınsa da). Kapanış fişleri kapanış kaydından önce yazılır. TG_ARGV[0]: tarih sütunu.
CREATE FUNCTION check_closed_year() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    row_date date := (to_jsonb(NEW) ->> TG_ARGV[0])::date;
    closed   date;
BEGIN
    SELECT max(closing_date) INTO closed FROM year_end_closings;
    IF closed IS NOT NULL AND row_date <= closed THEN
        RAISE EXCEPTION 'yıl kapanmış: % tarihine kayıt atılamaz (kapanış: %)', row_date, closed
            USING ERRCODE = 'DH003';
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER journal_entries_closed_year BEFORE INSERT ON journal_entries
    FOR EACH ROW EXECUTE FUNCTION check_closed_year('entry_date');
CREATE TRIGGER stock_movements_closed_year BEFORE INSERT ON stock_movements
    FOR EACH ROW EXECUTE FUNCTION check_closed_year('moved_on');
