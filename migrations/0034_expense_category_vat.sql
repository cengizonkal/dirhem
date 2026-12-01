-- Gider kategorisinin KDV oranı. Masraf fişinde kategori seçilince oran buradan gelir;
-- boşsa fiş genel oranla (%16) açılır.
ALTER TABLE expense_categories
    ADD COLUMN vat_percent numeric(5,2) CHECK (vat_percent BETWEEN 0 AND 100);

-- Kurulumda ve eski programın aktarımında açılan kategorilerin oranları: 2025 Yılı Katma Değer
-- Vergisi Oranları Tüzüğü (R.G. 31.12.2024). Müşavir doğrulayacak. Adı değiştirilmiş kategoriye
-- dokunulmaz. İçeriği karışık olanlar boş kalır: hediye, kongre, demirbaş alımı, temsil ve
-- ağırlama, telefon ve internet (cep telefonu %20, sabit hat ve internet %16), diğer.
UPDATE expense_categories c SET vat_percent = r.percent
  FROM (VALUES
        ('Kira',                     0),   -- Cetvel I (B) 1: taşınmaz mal kiralama
        ('Su',                       0),   -- Cetvel I (A) 21: su teslimleri
        ('Yemek',                    5),   -- Cetvel II (B) 11: restoran, catering, paket servis
        ('Akaryakıt',               10),   -- Cetvel III (A) 1: benzin, motorin
        ('Elektrik',                10),   -- Cetvel III (B) 2: elektrik şebekesi hizmetleri
        ('Reklam ve tanıtım',       10),   -- Cetvel III (B) 4, 5 (yerel gazete ilanı %5)
        ('Araç',                    16),   -- Cetvel IV (genel oran): bakım, onarım, parça
        ('Tamir ve bakım',          16),   -- Cetvel IV (genel oran)
        ('Ofis',                    16),   -- Cetvel IV (genel oran): kırtasiye, ofis malzemesi
        ('Muhasebe ve müşavirlik',  16),   -- Cetvel IV (genel oran)
        ('Dışarıdan hizmet',        16),   -- Cetvel IV (genel oran)
        ('Banka masrafları',         0),   -- KDV'siz
        ('Sosyal sigorta primleri',  0),   -- KDV'siz
        ('Vergi, resim ve harçlar',  0),   -- KDV'siz
        ('Meslek odası aidatları',   0)    -- KDV'siz
      ) AS r(name, percent)
 WHERE lower(c.name) = lower(r.name);

-- Akaryakıtın oranı araç bakımından farklıdır (Cetvel III (A) 1: benzin, motorin %10); ayrı
-- kategori olur. Hesabı "Araç" kategorisininki, o yoksa 760. Yakıt kategorisi varsa eklenmez.
INSERT INTO expense_categories (id, name, account_id, vat_percent)
SELECT gen_random_uuid(), 'Akaryakıt', a.account_id, 10
  FROM (SELECT coalesce((SELECT account_id FROM expense_categories WHERE name = 'Araç'),
                        (SELECT id FROM accounts WHERE code = '760')) AS account_id) a
 WHERE a.account_id IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM expense_categories
                    WHERE lower(name) LIKE '%yakıt%' OR lower(name) LIKE '%yakit%'
                       OR lower(name) LIKE '%benzin%' OR lower(name) LIKE '%mazot%');
