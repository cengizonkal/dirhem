-- Gelen e-Faturalar: tedarikçinin Maliye'nin sistemine kestiği faturalar (docs/e-fatura-plani.md
-- Aşama 5). Program indirir, kullanıcı alış ya da masraf olarak kaydeder.

CREATE TABLE incoming_e_invoices (
    code           uuid PRIMARY KEY,            -- Maliye'nin doğrulama kodu
    number         text NOT NULL,
    seller_vkn     text,
    seller_title   text NOT NULL,
    invoice_date   date NOT NULL,
    currency       text NOT NULL,               -- Dirhem'in tutmadığı para birimi de olabilir
    net_amount     numeric(18,2) NOT NULL,
    vat_amount     numeric(18,2) NOT NULL,
    gross_amount   numeric(18,2) NOT NULL,
    detail         jsonb NOT NULL,              -- Maliye'nin verdiği ayrıntı, olduğu gibi
    ubl            text,                        -- resmî dosya; saklanması zorunlu (tüzük m.17)
    first_seen_at  timestamptz NOT NULL DEFAULT now(),
    cancelled_at   timestamptz,                 -- tedarikçi Maliye'de iptal etti
    purchase_id    uuid REFERENCES purchase_invoices,
    dismissed_at   timestamptz,
    dismissed_by   uuid REFERENCES users,
    dismiss_reason text,
    CHECK ((dismissed_at IS NULL) = (dismissed_by IS NULL)),
    CHECK (dismissed_at IS NULL OR btrim(coalesce(dismiss_reason, '')) <> '')
);
CREATE INDEX incoming_e_invoices_purchase_idx ON incoming_e_invoices (purchase_id);

-- Gelen faturadan kesilen masraf fişleri: kategori ve KDV oranı başına bir fiş.
CREATE TABLE incoming_e_invoice_expenses (
    expense_id uuid PRIMARY KEY REFERENCES expenses,
    code       uuid NOT NULL REFERENCES incoming_e_invoices ON DELETE CASCADE
);
CREATE INDEX incoming_e_invoice_expenses_code_idx ON incoming_e_invoice_expenses (code);

-- Tedarikçinin satırı bizde hangi ürün ya da gider kategorisi. Sonraki faturada hazır gelir.
CREATE TABLE supplier_items (
    supplier_id         uuid NOT NULL REFERENCES parties ON DELETE CASCADE,
    item                text NOT NULL,          -- 'kod:…' (tedarikçinin ürün kodu) ya da 'ad:…'
    product_id          uuid REFERENCES products,
    expense_category_id uuid REFERENCES expense_categories,
    units               integer CHECK (units > 0), -- faturadaki bir birim kaç adet
    PRIMARY KEY (supplier_id, item),
    CHECK ((product_id IS NULL) <> (expense_category_id IS NULL))
);

ALTER TABLE e_invoice_accounts
    ADD COLUMN incoming_checked_at timestamptz,
    ADD COLUMN incoming_error      text;
