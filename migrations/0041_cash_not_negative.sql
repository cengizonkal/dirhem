-- Kasa eksi bakiye veremez. KKTC Tek Düzen Hesap Planı Kılavuzu, 100 Kasa: "Hesap daima borç
-- bakiyesi verir veya sıfır olur. Hiçbir şekilde alacak bakiyesi vermez."
--
-- Kasadan çıkan her satır (kasa türündeki bir para hesabına alacak) commit anında denetlenir:
-- satırın gününden sonraki her günün akşamında, o kasanın o para birimindeki bakiyesi eksi
-- olmamalı. Denetim ertelenmiştir: aynı işlemdeki giriş, çıkıştan sonra yazılsa da sayılır.
-- Kasa satırı kilitlenir: aynı anda iki çıkış birbirini görmeden geçemez.
--
-- Yalnızca orijinal tutarı olan satırlar denetlenir: kur değerlemesinin TL fark satırı (orijinal
-- tutarı sıfır) döviz bakiyesini değiştirmez. Banka hesapları denetlenmez (kredili mevduat).
-- Göçten önce eksiye düşmüş bir kasaya yeni çıkış yazılamaz; önce eksik giriş kaydedilir.
CREATE FUNCTION check_cash_not_negative() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    cash_name    text;
    entry_day    date;
    short_day    date;
    short_amount numeric;
BEGIN
    SELECT m.name INTO cash_name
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
            USING ERRCODE = 'DH004';
    END IF;
    RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER journal_lines_cash_not_negative AFTER INSERT ON journal_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.debit_try = 0 AND NEW.amount_orig > 0)
    EXECUTE FUNCTION check_cash_not_negative();
