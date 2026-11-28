-- KKTC Tek Düzen Hesap Planı Kılavuzu'na uyum (Gelir ve Vergi Dairesi; 2000 mali yılından
-- geçerli). Kılavuz: https://www.vergi.gov.ct.tr/sites/default/files/KKTC%20TEKD%C3%9CZEN%20HESAP%20PLANI.doc
--
-- 1. Giderler 7 grubunda izlenir (7/A seçeneği: fonksiyon esasına göre; ticaret işletmeleri
--    için 7/A ve 7/B ikisi de serbest). Masraflar ve maaş 760 / 770'e, kredi faizi ve
--    masrafları 780'e yazılır. Yıl sonunda yansıtma hesapları (761, 771, 781) üzerinden gelir
--    tablosu hesaplarına (631, 632, 660) aktarılır, sonra 7 grubu kendi içinde kapanır.
--    Aktarımlar `cost_transfers` tablosundadır; müşavir 7/B isterse eşlemeler değiştirilir.
-- 2. Borçlanmayla ilgili kur zararı 656'ya değil finansman giderine (780) yazılır (656'nın
--    tanımı: "Borçlanma ile ilgili kur farkları bu hesaba alınmaz, finansman gideri olarak
--    muhasebeleştirilir."). Kur kârı 646'da kalır.
-- 3. Dönem kârı 690'dan 692 Dönem Net Kârı veya Zararı üzerinden 590 / 591'e aktarılır.
--    Vergi karşılığı (691) yine müşavirdedir.
--
-- Daha önce 631 / 632'ye yazılmış kayıtlar yerinde kalır; yıl sonu onları da 690'a kapatır.

INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '660', 'Kısa Vadeli Borçlanma Giderleri (-)',                 'expense', false),
    (gen_random_uuid(), '692', 'Dönem Net Kârı veya Zararı',                          'income',  false),
    (gen_random_uuid(), '760', 'Pazarlama Satış ve Dağıtım Giderleri',                'expense', false),
    (gen_random_uuid(), '761', 'Pazarlama Satış ve Dağıtım Giderleri Yansıtma Hesabı', 'expense', false),
    (gen_random_uuid(), '770', 'Genel Yönetim Giderleri',                             'expense', false),
    (gen_random_uuid(), '771', 'Genel Yönetim Giderleri Yansıtma Hesabı',             'expense', false),
    (gen_random_uuid(), '781', 'Finansman Giderleri Yansıtma Hesabı',                 'expense', false)
ON CONFLICT (code) DO NOTHING;

-- 7 grubu hesap adlarında (-) yoktur (kılavuzun hesap planı).
UPDATE accounts SET name = 'Finansman Giderleri'
 WHERE code = '780' AND name = 'Finansman Giderleri (-)';

-- Yıl sonu aktarımı: gider hesabı → yansıtma hesabı → gelir tablosu hesabı.
CREATE TABLE cost_transfers (
    cost_account_id       uuid PRIMARY KEY REFERENCES accounts,
    reflection_account_id uuid NOT NULL UNIQUE REFERENCES accounts,
    target_account_id     uuid NOT NULL REFERENCES accounts,
    CHECK (cost_account_id <> reflection_account_id),
    CHECK (target_account_id NOT IN (cost_account_id, reflection_account_id))
);

INSERT INTO cost_transfers (cost_account_id, reflection_account_id, target_account_id)
SELECT c.id, r.id, t.id
  FROM (VALUES ('760', '761', '631'),
               ('770', '771', '632'),
               ('780', '781', '660')) AS v(cost, reflection, target)
  JOIN accounts c ON c.code = v.cost
  JOIN accounts r ON r.code = v.reflection
  JOIN accounts t ON t.code = v.target;

-- Masraf ve maaş artık 7 grubuna: eşleme 631 / 632'de duruyorsa 760 / 770'e taşınır
-- (müşavirin değiştirdiği bir eşlemeye dokunulmaz).
UPDATE posting_rules r SET account_id = (SELECT id FROM accounts WHERE code = '760')
 WHERE r.rule_key = 'stock.giveaway'
   AND r.account_id = (SELECT id FROM accounts WHERE code = '631');
UPDATE posting_rules r SET account_id = (SELECT id FROM accounts WHERE code = '770')
 WHERE r.rule_key = 'payroll.expense'
   AND r.account_id = (SELECT id FROM accounts WHERE code = '632');

UPDATE expense_categories SET account_id = (SELECT id FROM accounts WHERE code = '760')
 WHERE account_id = (SELECT id FROM accounts WHERE code = '631');
UPDATE expense_categories SET account_id = (SELECT id FROM accounts WHERE code = '770')
 WHERE account_id = (SELECT id FROM accounts WHERE code = '632');

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('loan.fx_loss', '780', 'Kredi kur farkı zararı (borçlanma: finansman gideri)'),
        ('year_end.net', '692', 'Yıl sonu kapanışı: 690''ın devredildiği dönem net kârı veya zararı')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code
ON CONFLICT (rule_key) DO NOTHING;
