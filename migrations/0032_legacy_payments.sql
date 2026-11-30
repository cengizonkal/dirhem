-- Geçiş öncesi tahsilat ve ödemeler (aktarım dosyasının "Geçmiş tahsilat ve ödemeler" sayfası):
-- salt okunur arşiv. Muhasebe kaydı yoktur; cari ekstresinde devrin üstünde, bilgi için görünür.
CREATE TABLE legacy_payments (
    id           uuid PRIMARY KEY,
    party_id     uuid REFERENCES parties,           -- eşlenebildiyse
    party_name   text NOT NULL,
    payment_date date NOT NULL,
    direction    text NOT NULL CHECK (direction IN ('in', 'out')),   -- tahsilat / ödeme
    currency     text NOT NULL REFERENCES currencies,
    amount       numeric(18,2) NOT NULL CHECK (amount > 0),
    doc_no       text,
    description  text,
    import_key   text NOT NULL UNIQUE              -- satırın içeriğinin özeti: aynı satır bir kez
);
CREATE INDEX legacy_payments_party_idx ON legacy_payments (party_id, currency, payment_date);
