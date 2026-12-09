-- Geçmiş yıllara devir (KKTC Tek Düzen Hesap Planı Kılavuzu): 590 Dönem Net Kârı yalnız
-- dönemin net kârıdır. Yıl kapanınca yeni yılın ilk günü 590'ın bakiyesi 570 Geçmiş Yıllar
-- Kârları'na, 591'inki 580 Geçmiş Yıllar Zararları'na aktarılır. Ferdi işletmede müşavir kârı
-- sermayeye (500) almak isterse eşleme değiştirilir; kod değişmez.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '570', 'Geçmiş Yıllar Kârları',      'equity', false),
    (gen_random_uuid(), '580', 'Geçmiş Yıllar Zararları (-)', 'equity', false)
ON CONFLICT (code) DO NOTHING;

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('year_end.retained_profit', '570', 'Yeni yılın ilk günü: 590''ın devredildiği hesap'),
        ('year_end.retained_loss',   '580', 'Yeni yılın ilk günü: 591''in devredildiği hesap')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code
ON CONFLICT (rule_key) DO NOTHING;
