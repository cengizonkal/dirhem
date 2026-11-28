-- Uçtan uca testlerin sentetik verisi (gerçek müşteri verisi değildir).
WITH u AS (SELECT id FROM users WHERE username = 'ali'),
     v5 AS (SELECT id FROM tax_rates WHERE percent = 5),
     v16 AS (SELECT id FROM tax_rates WHERE percent = 16)
INSERT INTO products (id, code, name, brand, kind, tax_rate_id, default_currency, list_price, expiry_tracked, created_by)
SELECT * FROM (VALUES
  ('01900000-0000-7000-8000-0000000000a1'::uuid, 'DSH-100', '100 MM DISH', 'Marka A', 'goods', (SELECT id FROM v5), 'EUR', 42.5, true, (SELECT id FROM u)),
  ('01900000-0000-7000-8000-0000000000a2'::uuid, 'PIP-1', 'ICSI PIPET', NULL, 'goods', (SELECT id FROM v5), 'EUR', 12.75, true, (SELECT id FROM u)),
  ('01900000-0000-7000-8000-0000000000a3'::uuid, 'MED-1', 'KÜLTÜR BESİYERİ', NULL, 'goods', (SELECT id FROM v16), 'EUR', 74.2, true, (SELECT id FROM u))
) AS t;
INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, list_price, expiry_tracked, created_by)
SELECT gen_random_uuid(), 'TEST-' || lpad(n::text, 2, '0'), 'Deneme ürünü ' || n, 'goods',
       (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', 1, false, (SELECT id FROM users WHERE username = 'ali')
  FROM generate_series(1, 16) n;
INSERT INTO parties (id, name, is_customer, default_currency, payment_term_days, created_by)
VALUES ('01900000-0000-7000-8000-0000000000c1', 'Işık Tüp Bebek Merkezi', true, 'EUR', 60, (SELECT id FROM users WHERE username = 'ali'));
INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on, cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
VALUES
  ('01900000-0000-7000-8000-0000000000d1', '01900000-0000-7000-8000-0000000000a1', current_date + 40, 'opening', '01900000-0000-7000-8000-0000000000d1', current_date - 30, 'EUR', 20, 1100, 20),
  ('01900000-0000-7000-8000-0000000000d2', '01900000-0000-7000-8000-0000000000a1', current_date + 400, 'opening', '01900000-0000-7000-8000-0000000000d2', current_date - 20, 'EUR', 20, 1100, 20),
  ('01900000-0000-7000-8000-0000000000d3', '01900000-0000-7000-8000-0000000000a2', current_date + 200, 'opening', '01900000-0000-7000-8000-0000000000d3', current_date - 20, 'EUR', 5, 275, 5),
  ('01900000-0000-7000-8000-0000000000d4', '01900000-0000-7000-8000-0000000000a3', current_date + 200, 'opening', '01900000-0000-7000-8000-0000000000d4', current_date - 20, 'EUR', 30, 1650, 30);
INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
SELECT gen_random_uuid(), id, 'opening', q, unit_cost_try, unit_cost_eur, 'opening', id, current_date - 20, (SELECT id FROM users WHERE username = 'ali')
  FROM (VALUES ('01900000-0000-7000-8000-0000000000d1'::uuid, 6), ('01900000-0000-7000-8000-0000000000d2'::uuid, 10),
               ('01900000-0000-7000-8000-0000000000d3'::uuid, 3), ('01900000-0000-7000-8000-0000000000d4'::uuid, 50)) AS t(lot, q)
  JOIN lots ON lots.id = t.lot;
