-- Eski faturalar senaryosu: aktarım aracının yazdığı biçimde sentetik arşiv.
INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id, customer_name, invoice_date,
                             currency, net_amount, vat_amount, gross_amount, is_cancelled, cancel_reason)
VALUES
  ('01900000-0000-7000-8000-0000000000e1', 'KM-2026-00143', 201, '01900000-0000-7000-8000-0000000000c1',
   'Işık Tüp Bebek', '2026-03-05', 'EUR', 1000.00, 50.00, 1050.00, false, NULL),
  ('01900000-0000-7000-8000-0000000000e2', 'KM-2026-00150', 205, '01900000-0000-7000-8000-0000000000c1',
   'Işık Tüp Bebek', '2026-04-09', 'EUR', 200.00, 10.00, 210.00, true, 'Yanlış müşteri'),
  ('01900000-0000-7000-8000-0000000000e3', 'GEC-0007', NULL, NULL,
   'Kartı olmayan klinik', '2026-01-20', 'TRY', 5000.00, 250.00, 5250.00, false, NULL);
INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name, quantity, unit_price, vat_percent)
VALUES
  ('01900000-0000-7000-8000-0000000000f1', '01900000-0000-7000-8000-0000000000e1',
   '01900000-0000-7000-8000-0000000000a1', '100 MM DISH', 400, 38.5, 5),
  ('01900000-0000-7000-8000-0000000000f2', '01900000-0000-7000-8000-0000000000e1',
   NULL, 'toplu stok', 3, NULL, 5);
