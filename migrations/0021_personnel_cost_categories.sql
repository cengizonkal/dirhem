-- Faz 4 3.3: personel maliyeti raporu. Maaş tahakkuklarının yanında hangi gider kategorilerinin
-- personel maliyetine sayılacağı kategoride işaretlidir (ad anahtar değildir; kategori yeniden
-- adlandırılsa da işaret kalır). Başlangıçta yalnızca sosyal sigorta primleri: "Vergi, resim ve
-- harçlar" kategorisine personelle ilgisiz vergiler (damga, harç) de girer; maaştan kesilen
-- vergiler için ayrı bir kategori açılıp işaretlenebilir.
ALTER TABLE expense_categories
    ADD COLUMN personnel_cost boolean NOT NULL DEFAULT false;

UPDATE expense_categories SET personnel_cost = true
 WHERE name = 'Sosyal sigorta primleri';
