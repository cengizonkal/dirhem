-- "İhtiyat sandığı primleri" kategorisi eski programın aktarımında KDV oranı olmadan açıldı
-- (göç 0034'ün listesinde yoktu). Oranı boş kategori masraf fişini genel oranla (%16) açar;
-- prim KDV'sizdir, "Sosyal sigorta primleri" gibi %0 olmalı. Elle oran verilmiş kategoriye
-- dokunulmaz.
UPDATE expense_categories
   SET vat_percent = 0
 WHERE lower(name) = lower('İhtiyat sandığı primleri')
   AND vat_percent IS NULL;
