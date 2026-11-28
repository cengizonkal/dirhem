-- Cari ve kasa/banka kartları için eksikler ve hesap eşlemelerinin başlangıç verisi.

-- Tedarikçinin ödeme koşulu (PLAN.md 6.2): ön ödemeli ya da vadeli (vade günü payment_term_days'te).
ALTER TABLE parties
    ADD COLUMN supplier_payment_terms text CHECK (supplier_payment_terms IN ('prepaid', 'deferred'));

-- Belge türü → hesap eşlemeleri (docs/veritabani-tasarimi.md, PLAN.md 4.3).
-- Anahtarlar kodda tanımlıdır (crates/domain, posting::RuleKey); hesap kodları müşavirin planına göre
-- sonradan değiştirilebilir. Kasa ve banka ana hesapları (100, 102), kasa/banka kartı açılırken
-- altına açılan hesapların (100.01, 102.01 …) üst hesabıdır.
INSERT INTO posting_rules (rule_key, account_id, description)
SELECT r.rule_key, a.id, r.description
  FROM (VALUES
        ('sales.receivable',  '120', 'Satış faturası: müşteri alacağı'),
        ('sales.revenue',     '600', 'Satış faturası: satış geliri'),
        ('vat.output',        '391', 'Hesaplanan KDV (satış)'),
        ('vat.input',         '191', 'İndirilecek KDV (alış)'),
        ('stock.goods',       '153', 'Ticari mallar (parti bazında)'),
        ('cogs',              '621', 'Satılan ticari mallar maliyeti'),
        ('fx.gain',           '646', 'Kur farkı kârı'),
        ('fx.loss',           '656', 'Kur farkı zararı'),
        ('purchase.payable',  '320', 'Alış faturası: tedarikçi borcu'),
        ('cheques.received',  '101', 'Müşteriden alınan çekler'),
        ('advances.given',    '159', 'İthalat ön ödemeleri (verilen sipariş avansları)'),
        ('money.cash',        '100', 'Kasa hesaplarının üst hesabı'),
        ('money.bank',        '102', 'Banka hesaplarının üst hesabı')
      ) AS r(rule_key, code, description)
  JOIN accounts a ON a.code = r.code;
