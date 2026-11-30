-- Teklifin yeni sürümü: gönderilmiş teklif değişmez; "Düzenle" kopyasını taslak olarak açar.
-- Yeni sürüm gönderilince eski teklif "reddedildi" olur ("Yerine TK-… gönderildi.").
ALTER TABLE quotes ADD COLUMN revises_id uuid REFERENCES quotes;
