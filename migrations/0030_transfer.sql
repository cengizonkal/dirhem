-- Aktarım dosyası ("Ayarlar → Aktarım", docs/aktarim-dosyasi.md).

-- Dosyadaki kodun Dirhem'deki karşılığı: ikinci yükleme aynı kaydı bulur (adı değişmiş olsa da).
-- Anahtar dosyadaki kodun karşılaştırma halidir (büyük/küçük harf ve Türkçe harf farkı yok).
CREATE TABLE import_links (
    kind      text NOT NULL CHECK (kind IN ('party', 'employee', 'fixed_asset', 'cheque', 'loan',
                                            'past_expense', 'past_payment')),
    key       text NOT NULL CHECK (btrim(key) <> ''),
    target_id uuid NOT NULL,
    PRIMARY KEY (kind, key)
);

-- Geçmiş fatura kaleminin birim maliyeti (faturanın para biriminde): geçmiş satışın maliyeti
-- bununla hesaplanır.
ALTER TABLE legacy_invoice_lines ADD COLUMN unit_cost numeric(18,4) CHECK (unit_cost >= 0);
