-- Alış faturasında birim fiyatlar KDV dahil yazılabilir (tedarikçinin faturası fiyatları öyle
-- gösteriyorsa). İşaretliyse `purchase_invoice_lines.unit_price` KDV dahildir; kalemin KDV'si
-- KDV dahil tutarın içinden çıkar, `net_amount` kalandır. Eski kayıtlar KDV hariçtir.
ALTER TABLE purchase_invoices
    ADD COLUMN prices_include_vat boolean NOT NULL DEFAULT false;
