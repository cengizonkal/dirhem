-- Hata mesajlarına yardım: beklenmeyen hataların kaydı ve eksi kasa hatasında kasanın kimliği.

-- ---------------------------------------------------------------------
-- 1. Hata kayıtları
-- ---------------------------------------------------------------------
-- Beklenmeyen sunucu hatası kullanıcıya ayrıntısız gösterilir; kullanıcı yalnız bir kod görür
-- ("Hata kodu: K7Q2M9"). Ayrıntı burada durur: firma ayarlarını değiştirebilen "Hata kayıtları"
-- sayfasında kodu arar ve kaydı destek için kopyalar. Sunucu en yeni 200 kaydı tutar.
CREATE TABLE server_errors (
    id          uuid        PRIMARY KEY,
    -- Kullanıcının gördüğü kod.
    reference   text        NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    -- İstek: "PUT /api/v1/sales-invoices/…".
    request     text        NOT NULL,
    -- Hatanın ayrıntısı (veritabanı ya da program mesajı).
    detail      text        NOT NULL,
    -- Hatanın çıktığı program sürümü.
    version     text
);
CREATE INDEX server_errors_occurred_at ON server_errors (occurred_at DESC);

-- ---------------------------------------------------------------------
-- 2. Eksi kasa hatası kasanın kimliğini taşır
-- ---------------------------------------------------------------------
-- Kural 0041'deki gibidir; hata ayrıca DETAIL alanında kasanın kimliğini verir. Sunucu bu
-- kimlikle hata kutusuna "Virman / bozdurma" ve "Kasaya koy" düğmelerini ekler: form o kasa
-- seçili açılır.
CREATE OR REPLACE FUNCTION check_cash_not_negative() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    cash_id      uuid;
    cash_name    text;
    entry_day    date;
    short_day    date;
    short_amount numeric;
BEGIN
    SELECT m.id, m.name INTO cash_id, cash_name
      FROM money_accounts m
     WHERE m.account_id = NEW.account_id AND m.kind = 'cash'
       FOR UPDATE;
    IF cash_name IS NULL THEN
        RETURN NULL;
    END IF;
    SELECT entry_date INTO entry_day FROM journal_entries WHERE id = NEW.entry_id;
    SELECT d.day, d.balance INTO short_day, short_amount
      FROM (SELECT e.entry_date AS day,
                   sum(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END))
                       OVER (ORDER BY e.entry_date) AS balance
              FROM journal_lines l
              JOIN journal_entries e ON e.id = l.entry_id
             WHERE l.account_id = NEW.account_id AND l.currency = NEW.currency
             GROUP BY e.entry_date) d
     WHERE d.day >= entry_day AND d.balance < 0
     ORDER BY d.day
     LIMIT 1;
    IF short_day IS NOT NULL THEN
        RAISE EXCEPTION 'Kasa eksiye düşer: "%" bakiyesi % günü -% % olur. Kasa eksi bakiye '
                        'veremez. Önce kasaya giren parayı kaydedin: tahsilat, bankadan çekilen '
                        'para ya da işletme sahibinin koyduğu para',
            cash_name, to_char(short_day, 'DD.MM.YYYY'),
            translate(to_char(-short_amount, 'FM999,999,999,990.00'), ',.', '.,'),
            CASE NEW.currency WHEN 'TRY' THEN 'TL' ELSE NEW.currency END
            USING ERRCODE = 'DH004', DETAIL = cash_id::text;
    END IF;
    RETURN NULL;
END $$;
