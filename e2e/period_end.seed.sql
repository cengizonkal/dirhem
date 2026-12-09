-- Dönem sonu senaryosu (e2e/period_end.test.cjs): kapatılabilecek geçmiş bir yıl (2025).
-- Sentetik veri. Aralık 2025 kuru EUR 45.
INSERT INTO company_settings (legal_name) VALUES ('Deneme Ltd.');

INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
SELECT d, 'EUR', k, CASE k WHEN 'buying' THEN 45 ELSE 46 END, 'kktcmb'
  FROM generate_series('2025-12-01'::date, '2025-12-31'::date, '1 day') d,
       (VALUES ('buying'), ('selling')) AS kind(k);

-- 10.12.2025: Işık Tüp Bebek'e 1.000 EUR satış (kur 40); 15.12.2025: işletme sahibinin ödediği
-- 5.000 TL genel gider. Fiş numaraları seriyle birlikte: program 3'ten devam eder.
-- Fiş ve satırları tek işlemde: denge commit anında denetlenir.
BEGIN;
INSERT INTO document_series (doc_type, year, prefix, last_number) VALUES ('journal_entry', 2025, 'Y', 2);
INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
VALUES
  ('01900000-0000-7000-8000-0000000000e1', 2025, 1, '2025-12-10', 'Satış (deneme)', 'e2e_seed',
   '01900000-0000-7000-8000-0000000000e1', (SELECT id FROM users WHERE username = 'ali')),
  ('01900000-0000-7000-8000-0000000000e2', 2025, 2, '2025-12-15', 'Genel gider (deneme)', 'e2e_seed',
   '01900000-0000-7000-8000-0000000000e2', (SELECT id FROM users WHERE username = 'ali'));
INSERT INTO journal_lines (id, entry_id, line_no, account_id, party_id, debit_try, credit_try, currency, amount_orig, amount_eur)
VALUES
  (gen_random_uuid(), '01900000-0000-7000-8000-0000000000e1', 1, (SELECT id FROM accounts WHERE code = '120'),
   '01900000-0000-7000-8000-0000000000c1', 40000, 0, 'EUR', 1000, 1000),
  (gen_random_uuid(), '01900000-0000-7000-8000-0000000000e1', 2, (SELECT id FROM accounts WHERE code = '600'),
   NULL, 0, 40000, 'EUR', 1000, 1000),
  (gen_random_uuid(), '01900000-0000-7000-8000-0000000000e2', 1, (SELECT id FROM accounts WHERE code = '632'),
   NULL, 5000, 0, 'TRY', 5000, 125),
  (gen_random_uuid(), '01900000-0000-7000-8000-0000000000e2', 2, (SELECT id FROM accounts WHERE code = '331'),
   NULL, 0, 5000, 'TRY', 5000, 125);
COMMIT;
