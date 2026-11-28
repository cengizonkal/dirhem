-- Faz 5 3.4: kredi ve taksit takibi. Kapsam: işletmenin bankadan aldığı kredi.
--
-- Kredi kartı (loans) kullandırılana kadar taslaktır; ödeme planı (loan_installments)
-- bankanın planına göre elle girilir ya da üretilip düzeltilir. Kullandırım
-- (loan_disbursements) ve taksit ödemesi (loan_payments) kaydedilince kesinleşir ve yevmiye
-- fişi yazar; düzeltme iptal (ters fiş) ile yapılır.
--
-- Hesaplar: anapara 300 Banka Kredileri, faiz 780 Finansman Giderleri, BSMV ve masraflar
-- da varsayılan olarak 780. Kısa/uzun vade ayrımı (400 Banka Kredileri) yapılmaz: bütün
-- anapara 300'de izlenir; müşavir isterse dönem sonunda ayrımı kendisi yapar. Eşlemeler
-- (posting_rules) sonradan değiştirilebilir; kod anahtar değildir.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '300', 'Banka Kredileri',         'liability', false),
    (gen_random_uuid(), '780', 'Finansman Giderleri (-)', 'expense',   false)
ON CONFLICT (code) DO NOTHING;

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('loan.principal', '300', 'Kredi anaparası: kullandırım ve taksit ödemesi'),
        ('loan.interest',  '780', 'Kredi faizi'),
        ('loan.charges',   '780', 'Kredi BSMV''si, masrafı ve komisyonu')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code
ON CONFLICT (rule_key) DO NOTHING;

-- Kredi kartı. Kullandırılınca tutar, para birimi, tarih, hesap ve masraf değişmez (sunucu
-- denetler); değiştirmek için kullandırım iptal edilir.
CREATE TABLE loans (
    id               uuid PRIMARY KEY,
    name             text NOT NULL CHECK (btrim(name) <> ''),   -- "İş Bankası işletme kredisi"
    reference        text,                                     -- bankanın kredi numarası
    lender_name      text NOT NULL CHECK (btrim(lender_name) <> ''),  -- banka
    party_id         uuid REFERENCES parties,                  -- bankanın cari kartı, varsa
    money_account_id uuid NOT NULL REFERENCES money_accounts,  -- kullandırımın yattığı hesap
    currency         text NOT NULL REFERENCES currencies,
    principal        numeric(18,2) NOT NULL CHECK (principal > 0),
    disbursement_fee numeric(18,2) NOT NULL DEFAULT 0 CHECK (disbursement_fee >= 0),
    interest_rate    numeric(9,4) CHECK (interest_rate >= 0),  -- yıllık %, bilgi için
    disbursed_on     date NOT NULL,                            -- kullandırım tarihi
    notes            text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    CHECK (disbursement_fee < principal)
);

-- Ödeme planı. Toplam = anapara + faiz + masraf. Sıra numarası vadeye göre verilir; plan
-- kaydedilirken numaralar yer değiştirebildiği için tekillik işlem sonunda denetlenir.
CREATE TABLE loan_installments (
    id        uuid PRIMARY KEY,
    loan_id   uuid NOT NULL REFERENCES loans,
    seq       int NOT NULL CHECK (seq > 0),
    due_date  date NOT NULL,
    principal numeric(18,2) NOT NULL CHECK (principal >= 0),
    interest  numeric(18,2) NOT NULL DEFAULT 0 CHECK (interest >= 0),
    charges   numeric(18,2) NOT NULL DEFAULT 0 CHECK (charges >= 0),   -- BSMV, masraf
    CONSTRAINT loan_installments_seq_key UNIQUE (loan_id, seq) DEFERRABLE INITIALLY DEFERRED,
    CHECK (principal + interest + charges > 0)
);
CREATE INDEX loan_installments_due_idx ON loan_installments (due_date);

-- Kullandırım. Kredinin en çok bir kesinleşmiş kullandırımı olur.
CREATE TABLE loan_disbursements (
    id               uuid PRIMARY KEY,
    loan_id          uuid NOT NULL REFERENCES loans,
    status           text NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'cancelled')),
    disbursed_on     date NOT NULL,
    money_account_id uuid NOT NULL REFERENCES money_accounts,
    currency         text NOT NULL REFERENCES currencies,
    principal        numeric(18,2) NOT NULL CHECK (principal > 0),
    fee              numeric(18,2) NOT NULL DEFAULT 0 CHECK (fee >= 0),
    rate_try         numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try     numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    principal_try    numeric(18,2) NOT NULL,   -- anaparanın defter değeri (kullandırım kuruyla)
    principal_eur    numeric(18,2) NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    cancelled_at     timestamptz,
    cancelled_by     uuid REFERENCES users,
    cancel_reason    text,
    CHECK (fee < principal),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);
CREATE UNIQUE INDEX loan_disbursements_posted_idx ON loan_disbursements (loan_id) WHERE status = 'posted';

CREATE TRIGGER loan_disbursements_protect BEFORE UPDATE OR DELETE ON loan_disbursements
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- Taksit ödemesi (installment) ya da erken kapama (payoff: kalan anaparanın tamamı).
-- Anapara defterde kullandırım kuruyla kapanır (principal_book_*); hesaptan çıkan para ödeme
-- günü kuruyla (amount_try). Fark kur farkıdır: artı kâr (646), eksi zarar (656).
CREATE TABLE loan_payments (
    id                 uuid PRIMARY KEY,
    loan_id            uuid NOT NULL REFERENCES loans,
    kind               text NOT NULL CHECK (kind IN ('installment', 'payoff')),
    installment_id     uuid REFERENCES loan_installments,
    status             text NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'cancelled')),
    paid_on            date NOT NULL,
    money_account_id   uuid NOT NULL REFERENCES money_accounts,
    currency           text NOT NULL REFERENCES currencies,
    principal          numeric(18,2) NOT NULL CHECK (principal >= 0),
    interest           numeric(18,2) NOT NULL DEFAULT 0 CHECK (interest >= 0),
    charges            numeric(18,2) NOT NULL DEFAULT 0 CHECK (charges >= 0),
    amount             numeric(18,2) NOT NULL,
    rate_try           numeric(18,6) NOT NULL CHECK (rate_try > 0),
    eur_rate_try       numeric(18,6) NOT NULL CHECK (eur_rate_try > 0),
    amount_try         numeric(18,2) NOT NULL,
    principal_book_try numeric(18,2) NOT NULL,
    principal_book_eur numeric(18,2) NOT NULL,
    fx_difference_try  numeric(18,2) NOT NULL DEFAULT 0,
    notes              text,
    created_at         timestamptz NOT NULL DEFAULT now(),
    created_by         uuid NOT NULL REFERENCES users,
    cancelled_at       timestamptz,
    cancelled_by       uuid REFERENCES users,
    cancel_reason      text,
    CHECK (amount = principal + interest + charges AND amount > 0),
    CHECK ((kind = 'installment') = (installment_id IS NOT NULL)),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''))
);
CREATE INDEX loan_payments_loan_idx ON loan_payments (loan_id, paid_on);
CREATE UNIQUE INDEX loan_payments_installment_posted_idx ON loan_payments (installment_id)
    WHERE status = 'posted';
CREATE UNIQUE INDEX loan_payments_payoff_posted_idx ON loan_payments (loan_id)
    WHERE status = 'posted' AND kind = 'payoff';

CREATE TRIGGER loan_payments_protect BEFORE UPDATE OR DELETE ON loan_payments
    FOR EACH ROW EXECUTE FUNCTION protect_posted_document(
        'status', 'cancelled_at', 'cancelled_by', 'cancel_reason');

-- Ödenmiş taksitin vadesi ve tutarları değişmez, taksit silinmez (sıra numarası değişebilir).
CREATE FUNCTION protect_paid_installment() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM loan_payments WHERE installment_id = OLD.id AND status = 'posted')
       AND (TG_OP = 'DELETE'
            OR (OLD.loan_id, OLD.due_date, OLD.principal, OLD.interest, OLD.charges)
               IS DISTINCT FROM (NEW.loan_id, NEW.due_date, NEW.principal, NEW.interest, NEW.charges))
    THEN
        RAISE EXCEPTION 'loan_installments: ödenmiş taksit değiştirilemez' USING ERRCODE = 'DH001';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER loan_installments_protect BEFORE UPDATE OR DELETE ON loan_installments
    FOR EACH ROW EXECUTE FUNCTION protect_paid_installment();
