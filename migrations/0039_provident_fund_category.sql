-- "İhtiyat sandığı primleri" kategorisi yalnız eski programın aktarımıyla açılıyordu; yeni
-- kurulumda yoktu. Personel sayfasındaki "İhtiyat sandığı primi gir" işlemi bu kategoriyle
-- çalışır: kategori yoksa açılır. Hesabı "Sosyal sigorta primleri" ile aynıdır (aktarım da böyle
-- açar); personel maliyetine sayılır ve KDV'sizdir (%0). Var olan kategoriye dokunulmaz.
INSERT INTO expense_categories (id, name, account_id, personnel_cost, vat_percent)
SELECT gen_random_uuid(), 'İhtiyat sandığı primleri', s.account_id, true, 0
  FROM expense_categories s
 WHERE s.name = 'Sosyal sigorta primleri'
   AND NOT EXISTS (
       SELECT 1 FROM expense_categories c
        WHERE lower(c.name) = lower('İhtiyat sandığı primleri')
   );
