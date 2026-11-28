-- Faz 2 muhasebe kuralları için hesaplar ve eşlemeler.
-- Anahtarlar kodda tanımlıdır (crates/domain, posting::RuleKey; seed_account_code ile aynı).
--
-- Gider hesapları müşavirin 4. sorusunun cevabına bağlıdır (631/632 ya da 7 grubu).
-- 631 ve 632 varsayılandır; gider kategorileri (expense_categories) bunlara eşlenir.
-- Hesap kodları ve eşlemeler sonradan değiştirilebilir; kod anahtar değildir.
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    (gen_random_uuid(), '331', 'Ortaklara Borçlar',                        'liability', false),
    (gen_random_uuid(), '631', 'Pazarlama Satış ve Dağıtım Giderleri (-)', 'expense',   false),
    (gen_random_uuid(), '632', 'Genel Yönetim Giderleri (-)',              'expense',   false),
    (gen_random_uuid(), '689', 'Diğer Olağandışı Gider ve Zararlar (-)',   'expense',   false)
ON CONFLICT (code) DO NOTHING;

INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('sales.returns',        '610', 'Satış iadesi faturası: satıştan iadeler'),
        ('stock.count_shortage', '197', 'Sayım noksanı'),
        ('stock.count_surplus',  '397', 'Sayım fazlası'),
        ('stock.giveaway',       '631', 'Stoktan müşterilere verilen hediyeler'),
        ('stock.disposal',       '689', 'SKT''si geçen partinin imhası'),
        ('payroll.expense',      '632', 'Maaş gideri'),
        ('payroll.payable',      '335', 'Personele borçlar: maaş tahakkuku ve ödemesi'),
        ('owner.current',        '331', 'İşletme sahibinin kasadan aldığı ve koyduğu para'),
        ('opening.equity',       '500', 'Açılış fişinin karşı hesabı')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code;
