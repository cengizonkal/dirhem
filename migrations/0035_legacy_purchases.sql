-- Geçiş öncesi alış faturaları (aktarım dosyasının "Geçmiş alışlar" sayfası): salt okunur arşiv.
-- Muhasebe kaydı ve stok hareketi yoktur: geçiş günündeki stok ve tedarikçi borcu açılıştadır,
-- satılan malın maliyeti geçmiş satışlardan hesaplanır. Alış faturaları listesinde "eski
-- program" rozetiyle, bilgi için görünür.
CREATE TABLE legacy_purchases (
    id            uuid PRIMARY KEY,
    party_id      uuid REFERENCES parties,          -- eşlenebildiyse
    party_name    text NOT NULL,
    doc_no        text,
    purchase_date date NOT NULL,
    currency      text NOT NULL REFERENCES currencies,
    net_amount    numeric(18,2) NOT NULL,
    vat_amount    numeric(18,2) NOT NULL DEFAULT 0,
    gross_amount  numeric(18,2) NOT NULL,
    description   text,
    import_key    text NOT NULL UNIQUE,            -- satırın içeriğinin özeti: aynı satır bir kez
    CHECK (gross_amount = net_amount + vat_amount)
);
CREATE INDEX legacy_purchases_date_idx ON legacy_purchases (purchase_date);
CREATE INDEX legacy_purchases_party_idx ON legacy_purchases (party_id);
