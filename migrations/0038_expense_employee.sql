-- Prim fişinin personeli. Sigorta ve ihtiyat sandığı primleri masraf fişidir; fiş bir personele
-- bağlanınca personelin sayfasındaki "Primler" listesinde de görünür. İsteğe bağlıdır: birkaç
-- kişinin primi tek fişle de girilebilir. Deftere etkisi yoktur.
ALTER TABLE expenses ADD COLUMN employee_id uuid REFERENCES parties;
CREATE INDEX expenses_employee_idx ON expenses (employee_id) WHERE employee_id IS NOT NULL;

-- Eski programdan ve aktarım dosyasından gelen primlerin açıklaması "Kurum · Ad soyad · Dönem"
-- biçimindedir: personel adından bağlanır. Aynı adda iki personel varsa fiş bağlanmaz.
-- Kesinleşmiş fiş değiştirilemez (`expenses_protect`); bu bir kerelik bağlama için tetikleyici
-- göçün işlemi içinde kapatılır. Yalnız yeni sütun yazılır.
ALTER TABLE expenses DISABLE TRIGGER expenses_protect;
UPDATE expenses e
   SET employee_id = p.id
  FROM expense_categories c, parties p
 WHERE c.id = e.category_id
   AND c.personnel_cost
   AND p.is_employee
   AND e.description LIKE '% · ' || p.name || ' · %'
   AND (SELECT count(*) FROM parties o WHERE o.is_employee AND o.name = p.name) = 1;
ALTER TABLE expenses ENABLE TRIGGER expenses_protect;
