-- Faz 3: üretim girişi (3.5) ve demirbaş listesi (3.6) için eksikler.

-- Malzemesiz üretimde maliyet elle girilir: girildiği para birimi ve birim maliyet. Malzemeli
-- üretimde ikisi de boştur; maliyet kullanılan partilerden hesaplanır (unit_cost_try/_eur
-- kesinleşirken yazılır).
ALTER TABLE production_entries
    ADD COLUMN cost_currency  text REFERENCES currencies,
    ADD COLUMN unit_cost_orig numeric(18,4) CHECK (unit_cost_orig >= 0),
    ADD CONSTRAINT production_entries_manual_cost_check
        CHECK ((cost_currency IS NULL) = (unit_cost_orig IS NULL));

-- Malzemesiz üretimin karşı hesabı. Malzemeli üretim 153'ten 153'e aktarmadır (malzeme
-- partileri alacak, üretilen parti borç); malzemesizde elle girilen maliyet 153'e borç, bu
-- hesaba alacak yazılır. Varsayılan 731 Genel Üretim Giderleri Yansıtma: maliyetin unsurları
-- (stokta izlenmeyen malzeme, emek) zaten gider yazılmıştır, üretimle stoğa aktarılır.
-- Müşavirin cevabına göre eşleme değişebilir (ör. 397); kod anahtar değildir.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '731', 'Genel Üretim Giderleri Yansıtma Hesabı', 'expense', false)
ON CONFLICT (code) DO NOTHING;

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT 'production.offset', a.id, 'Üretim girişi: malzemesiz üretimin elle girilen maliyetinin karşı hesabı'
  FROM accounts a WHERE a.code = '731';

-- Demirbaş alımı gider değil varlıktır (PLAN.md 6.9). Masraf fişiyle alınan demirbaş bu
-- kategoriyle girilince 255 Demirbaşlar borçlanır (KDV'si indirilebiliyorsa 191). Müşavirin 7.
-- sorusunun cevabına göre hesap ve tutar sınırı değişebilir.
INSERT INTO expense_categories (id, name, account_id)
SELECT gen_random_uuid(), 'Demirbaş alımı', a.id FROM accounts a WHERE a.code = '255'
ON CONFLICT (name) DO NOTHING;

-- Bir masraf fişiyle birden çok demirbaş alınabilir (ör. iki bilgisayar); kartlar fişe bağlanır.
CREATE INDEX fixed_assets_expense_idx ON fixed_assets (expense_id) WHERE expense_id IS NOT NULL;
CREATE INDEX fixed_assets_acquired_idx ON fixed_assets (acquired_on);
