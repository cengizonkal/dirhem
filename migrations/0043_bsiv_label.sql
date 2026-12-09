-- KKTC'de bankanın kredide kestiği vergi Banka ve Sigorta İşlemleri Vergisi'dir (BSİV);
-- BSMV Türkiye'nin vergisidir. Hesap eşlemesinin açıklaması düzeltilir (müşavirin değiştirdiği
-- açıklamaya dokunulmaz).
UPDATE posting_rules
   SET description = 'Kredi BSİV''i (Banka ve Sigorta İşlemleri Vergisi), masrafı ve komisyonu'
 WHERE rule_key = 'loan.charges'
   AND description = 'Kredi BSMV''si, masrafı ve komisyonu';
