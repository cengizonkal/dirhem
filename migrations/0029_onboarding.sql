-- İlk kurulum sihirbazı: firmanın kısa adı, e-postası, logosu ve satış faturası numarasının öneki.

ALTER TABLE company_settings
    ADD COLUMN short_name     text,               -- menüde ve giriş ekranında; yoksa unvan
    ADD COLUMN email          text,               -- teklif ve ekstre başlığında
    ADD COLUMN invoice_prefix text NOT NULL DEFAULT 'KM'
                              CHECK (invoice_prefix ~ '^[A-Z0-9]{1,6}$');  -- KM → KM-2026-00236

-- Var olan kurulumda önek son yılın serisinden gelir: kesilen numaraların sırası değişmez.
UPDATE company_settings
   SET invoice_prefix = coalesce(
           (SELECT prefix FROM document_series
             WHERE doc_type = 'sales_invoice'
             ORDER BY year DESC
             LIMIT 1),
           'KM');

-- Firma logosu: tek satır. Sunucu yüklenen resmi küçültür ve PNG olarak yazar; yedekle birlikte
-- yedeklenir.
CREATE TABLE company_logo (
    id         boolean PRIMARY KEY DEFAULT true CHECK (id),
    content    bytea NOT NULL,
    sha256     text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now()
);
