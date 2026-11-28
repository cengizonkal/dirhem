-- Veritabanının zorladığı kurallar. tests/schema.rs bu dosyayı, göçleri uygulanmış boş bir
-- veritabanında tek seferde çalıştırır. Bir kontrol tutmazsa betik hata verir ve test düşer.

-- Verilen SQL'in beklenen hata koduyla (ve istenirse mesajıyla) reddedildiğini doğrular.
CREATE FUNCTION expect_error(q text, state text, message_like text DEFAULT '%') RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    got text;
    msg text;
BEGIN
    BEGIN
        EXECUTE q;
    EXCEPTION WHEN OTHERS THEN
        got := SQLSTATE;
        msg := SQLERRM;
    END;
    IF got IS NULL THEN
        RAISE EXCEPTION 'beklenen hata oluşmadı (%): %', state, q;
    END IF;
    IF got <> state OR msg NOT LIKE message_like THEN
        RAISE EXCEPTION 'beklenen % "%" yerine % "%" geldi: %', state, message_like, got, msg, q;
    END IF;
END $$;

-- ---------------------------------------------------------------------
-- Deneme verisi (para birimleri göçle gelir)
-- ---------------------------------------------------------------------
INSERT INTO roles VALUES ('00000000-0000-0000-0000-0000000000a1', 'Deneme rolü', false);
INSERT INTO users (id, username, display_name, password_hash, role_id)
VALUES ('00000000-0000-0000-0000-0000000000b1', 'deneme', 'Deneme', 'x', '00000000-0000-0000-0000-0000000000a1');
INSERT INTO company_settings (legal_name) VALUES ('Deneme');
INSERT INTO tax_rates VALUES ('00000000-0000-0000-0000-0000000000c5', 'Deneme %5', 5, true);
INSERT INTO accounts (id, code, name, kind, requires_party) VALUES
    ('00000000-0000-0000-0000-000000000102', 'T102', 'Bankalar', 'asset', false),
    ('00000000-0000-0000-0000-000000000120', 'T120', 'Alıcılar', 'asset', true),
    ('00000000-0000-0000-0000-000000000153', 'T153', 'Ticari Mallar', 'asset', false),
    ('00000000-0000-0000-0000-000000000391', 'T391', 'Hesaplanan KDV', 'liability', false),
    ('00000000-0000-0000-0000-000000000600', 'T600', 'Yurt İçi Satışlar', 'income', false),
    ('00000000-0000-0000-0000-000000000621', 'T621', 'SMM', 'expense', false),
    ('00000000-0000-0000-0000-000000000646', 'T646', 'Kambiyo Kârları', 'income', false);
INSERT INTO accounts (id, code, name, kind, is_postable) VALUES
    ('00000000-0000-0000-0000-000000000001', 'T1', 'Dönen Varlıklar', 'asset', false);
INSERT INTO parties (id, name, is_customer, created_by) VALUES
    ('00000000-0000-0000-0000-0000000000d1', 'X Tüp Bebek', true, '00000000-0000-0000-0000-0000000000b1');
INSERT INTO parties (id, name, is_supplier, created_by) VALUES
    ('00000000-0000-0000-0000-0000000000d2', 'Ödünç Veren Firma', true, '00000000-0000-0000-0000-0000000000b1');
INSERT INTO products (id, code, name, brand, tax_rate_id, default_currency, created_by) VALUES
    ('00000000-0000-0000-0000-0000000000e1', 'P-001', '100 MM DISH', 'Marka', '00000000-0000-0000-0000-0000000000c5', 'EUR', '00000000-0000-0000-0000-0000000000b1');

-- ---------------------------------------------------------------------
-- 1. Stok: parti bakiyesi tetikleyiciyle güncellenir, eksiye düşemez
-- ---------------------------------------------------------------------
INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on, cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
VALUES ('00000000-0000-0000-0000-0000000000f1', '00000000-0000-0000-0000-0000000000e1', '2028-03-31', 'opening',
        '00000000-0000-0000-0000-000000000001', '2026-11-01', 'EUR', 60, 2940, 60);
DO $$ BEGIN
    ASSERT (SELECT quantity FROM lot_balances) = 0, 'yeni partinin bakiyesi sıfırla açılmalı';
END $$;

INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by) VALUES
    (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'opening', 10, 2940, 60, 'stock_count', gen_random_uuid(), '2026-11-01', '00000000-0000-0000-0000-0000000000b1'),
    (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'sale', -4, 2940, 60, 'sales_invoice', gen_random_uuid(), '2026-11-02', '00000000-0000-0000-0000-0000000000b1');
DO $$ BEGIN
    ASSERT (SELECT quantity FROM lot_balances) = 6, '10 giriş − 4 çıkış = 6 olmalı';
    ASSERT (SELECT quantity FROM stock_on_hand WHERE product_id = '00000000-0000-0000-0000-0000000000e1') = 6;
    ASSERT (SELECT value_eur FROM stock_on_hand WHERE product_id = '00000000-0000-0000-0000-0000000000e1') = 360;
    ASSERT (SELECT nearest_expiry FROM stock_on_hand WHERE product_id = '00000000-0000-0000-0000-0000000000e1') = '2028-03-31';
END $$;

-- Eldekinden fazlası çıkamaz.
SELECT expect_error($q$INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'sale', -7, 2940, 60, 'sales_invoice', gen_random_uuid(), '2026-11-03', '00000000-0000-0000-0000-0000000000b1')$q$,
    '23514', '%lot_balances_quantity_check%');
-- Sıfır miktarlı ve ondalıklı hareket olmaz.
SELECT expect_error($q$INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'sale', 0, 2940, 60, 'sales_invoice', gen_random_uuid(), '2026-11-03', '00000000-0000-0000-0000-0000000000b1')$q$,
    '23514');
-- Hareketler ve bakiye elle değiştirilemez.
SELECT expect_error($q$UPDATE stock_movements SET quantity = 99$q$, 'DH001');
SELECT expect_error($q$DELETE FROM stock_movements$q$, 'DH001');
SELECT expect_error($q$TRUNCATE stock_movements$q$, 'DH001');
SELECT expect_error($q$UPDATE lot_balances SET quantity = 1000$q$, 'DH001', '%doğrudan yazılamaz%');
SELECT expect_error($q$DELETE FROM lot_balances$q$, 'DH001', '%doğrudan yazılamaz%');
SELECT expect_error($q$INSERT INTO lot_balances VALUES ('00000000-0000-0000-0000-0000000000f1', 5)$q$, 'DH001', '%doğrudan yazılamaz%');

-- ---------------------------------------------------------------------
-- 2. Yevmiye: PLAN.md 4.2 örneği (EUR fatura, sonra farklı kurla tahsilat)
-- ---------------------------------------------------------------------
INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
VALUES ('00000000-0000-0000-0000-000000001001', 2026, 1, '2026-11-10', 'Satış faturası', 'sales_invoice', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
INSERT INTO journal_lines (id, entry_id, line_no, account_id, party_id, lot_id, debit_try, credit_try, currency, amount_orig, amount_eur) VALUES
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 1, '00000000-0000-0000-0000-000000000120', '00000000-0000-0000-0000-0000000000d1', NULL, 52500, 0, 'EUR', 1050, 1050),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 2, '00000000-0000-0000-0000-000000000600', NULL, NULL, 0, 50000, 'EUR', 1000, 1000),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 3, '00000000-0000-0000-0000-000000000391', NULL, NULL, 0, 2500, 'EUR', 50, 50),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 4, '00000000-0000-0000-0000-000000000621', NULL, NULL, 29400, 0, 'TRY', 29400, 600),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 5, '00000000-0000-0000-0000-000000000153', NULL, '00000000-0000-0000-0000-0000000000f1', 0, 29400, 'TRY', 29400, 600);
SET CONSTRAINTS ALL IMMEDIATE;   -- dengeli fiş denetimden geçer
SET CONSTRAINTS ALL DEFERRED;
DO $$ BEGIN
    ASSERT (SELECT balance FROM party_balances WHERE currency = 'EUR') = 1050, 'müşteri 1.050 EUR borçlu olmalı';
    ASSERT (SELECT balance_try FROM party_balances WHERE currency = 'EUR') = 52500;
END $$;

INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
VALUES ('00000000-0000-0000-0000-000000001002', 2026, 2, '2026-11-20', 'Tahsilat', 'payment', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
INSERT INTO journal_lines (id, entry_id, line_no, account_id, party_id, debit_try, credit_try, currency, amount_orig, amount_eur) VALUES
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001002', 1, '00000000-0000-0000-0000-000000000102', NULL, 53550, 0, 'EUR', 1050, 1050),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001002', 2, '00000000-0000-0000-0000-000000000120', '00000000-0000-0000-0000-0000000000d1', 0, 52500, 'EUR', 1050, 1050),
    (gen_random_uuid(), '00000000-0000-0000-0000-000000001002', 3, '00000000-0000-0000-0000-000000000646', NULL, 0, 1050, 'TRY', 1050, 0);
SET CONSTRAINTS ALL IMMEDIATE;
SET CONSTRAINTS ALL DEFERRED;
DO $$ BEGIN
    ASSERT (SELECT balance FROM party_balances WHERE currency = 'EUR') = 0, 'tahsilattan sonra EUR bakiye sıfır olmalı';
    ASSERT (SELECT balance_try FROM party_balances WHERE currency = 'EUR') = 0, 'tahsilattan sonra TL bakiye sıfır olmalı';
END $$;

-- ---------------------------------------------------------------------
-- 3. Yevmiye kısıtları
-- ---------------------------------------------------------------------
SELECT expect_error($q$
    INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES ('00000000-0000-0000-0000-000000001003', 2026, 3, '2026-11-21', 'Dengesiz', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
    INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur) VALUES
        (gen_random_uuid(), '00000000-0000-0000-0000-000000001003', 1, '00000000-0000-0000-0000-000000000102', 100, 0, 'TRY', 100, 2),
        (gen_random_uuid(), '00000000-0000-0000-0000-000000001003', 2, '00000000-0000-0000-0000-000000000600', 0, 99.99, 'TRY', 99.99, 2);
    SET CONSTRAINTS ALL IMMEDIATE$q$, 'DH002', '%dengesiz%');
SET CONSTRAINTS ALL DEFERRED;

SELECT expect_error($q$
    INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES ('00000000-0000-0000-0000-000000001004', 2026, 4, '2026-11-21', 'Satırsız', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
    SET CONSTRAINTS ALL IMMEDIATE$q$, 'DH002', '%en az iki satır%');
SET CONSTRAINTS ALL DEFERRED;

SELECT expect_error($q$
    INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES ('00000000-0000-0000-0000-000000001005', 2026, 5, '2026-11-21', 'Carisiz', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
    INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000001005', 1, '00000000-0000-0000-0000-000000000120', 100, 0, 'TRY', 100, 2)$q$,
    'DH002', '%cari zorunlu%');

SELECT expect_error($q$
    INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES ('00000000-0000-0000-0000-000000001006', 2026, 6, '2026-11-21', 'Ana hesaba', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1');
    INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000001006', 1, '00000000-0000-0000-0000-000000000001', 100, 0, 'TRY', 100, 2)$q$,
    'DH002', '%ana hesaba%');

-- Bir satırda hem borç hem alacak olmaz; ikisi de sıfır olmaz.
SELECT expect_error($q$INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 9, '00000000-0000-0000-0000-000000000102', 10, 10, 'TRY', 20, 0)$q$, '23514');
SELECT expect_error($q$INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 9, '00000000-0000-0000-0000-000000000102', 0, 0, 'TRY', 0, 0)$q$, '23514');
-- TRY satırında orijinal tutar TL tutarına eşittir.
SELECT expect_error($q$INSERT INTO journal_lines (id, entry_id, line_no, account_id, debit_try, credit_try, currency, amount_orig, amount_eur)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000001001', 9, '00000000-0000-0000-0000-000000000102', 10, 0, 'TRY', 11, 0)$q$, '23514');
-- Fiş yılı tarihle uyuşmalı; aynı yılda numara tekrar edemez.
SELECT expect_error($q$INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES (gen_random_uuid(), 2025, 7, '2026-11-21', 'Yanlış yıl', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
SELECT expect_error($q$INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES (gen_random_uuid(), 2026, 1, '2026-11-21', 'Aynı numara', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1')$q$, '23505');
-- Fişler değiştirilemez, silinemez.
SELECT expect_error($q$UPDATE journal_lines SET debit_try = 1 WHERE debit_try > 0$q$, 'DH001');
SELECT expect_error($q$DELETE FROM journal_lines$q$, 'DH001');
SELECT expect_error($q$UPDATE journal_entries SET description = 'x'$q$, 'DH001');
SELECT expect_error($q$DELETE FROM journal_entries$q$, 'DH001');
SELECT expect_error($q$TRUNCATE journal_entries, journal_lines$q$, 'DH001');

-- ---------------------------------------------------------------------
-- 4. Dönem kilidi
-- ---------------------------------------------------------------------
UPDATE company_settings SET period_lock_date = '2026-10-31';
SELECT expect_error($q$INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description, source_type, source_id, created_by)
    VALUES (gen_random_uuid(), 2026, 50, '2026-10-31', 'Kilitli döneme', 'test', gen_random_uuid(), '00000000-0000-0000-0000-0000000000b1')$q$,
    'DH003', '%dönem kilitli%');
SELECT expect_error($q$INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'sale', -1, 2940, 60, 'sales_invoice', gen_random_uuid(), '2026-10-15', '00000000-0000-0000-0000-0000000000b1')$q$,
    'DH003', '%dönem kilitli%');
-- Kilitten sonraki güne kayıt atılabilir.
INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'count_adjust', 1, 2940, 60, 'stock_count', gen_random_uuid(), '2026-11-01', '00000000-0000-0000-0000-0000000000b1');
INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur, source_type, source_id, moved_on, created_by)
VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000f1', 'count_adjust', -1, 2940, 60, 'stock_count', gen_random_uuid(), '2026-11-01', '00000000-0000-0000-0000-0000000000b1');

-- ---------------------------------------------------------------------
-- 5. Satış faturası: taslak → kesinleşmiş → iptal
-- ---------------------------------------------------------------------
INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try, eur_rate_try, net_amount, vat_amount, gross_amount, gross_try, gross_eur, created_by)
VALUES ('00000000-0000-0000-0000-000000002001', '00000000-0000-0000-0000-0000000000d1', '2026-11-10', '2026-12-10', 'EUR', 50, 50, 1000, 50, 1050, 52500, 1050, '00000000-0000-0000-0000-0000000000b1');
INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description, quantity, unit_price, vat_percent, net_amount, vat_amount)
VALUES ('00000000-0000-0000-0000-000000002101', '00000000-0000-0000-0000-000000002001', 1, '00000000-0000-0000-0000-0000000000e1', '100 MM DISH', 9, 100, 5, 900, 45);
-- Taslak serbestçe düzenlenir.
UPDATE sales_invoice_lines SET quantity = 10, net_amount = 1000, vat_amount = 50 WHERE id = '00000000-0000-0000-0000-000000002101';
UPDATE sales_invoices SET notes = 'taslak notu' WHERE id = '00000000-0000-0000-0000-000000002001';

-- Numarasız ve matbu numarasız kesinleşemez.
SELECT expect_error($q$UPDATE sales_invoices SET status = 'posted' WHERE id = '00000000-0000-0000-0000-000000002001'$q$, '23514');
SELECT expect_error($q$UPDATE sales_invoices SET status = 'posted', invoice_no = 'KM-2026-00236', posted_at = now(), posted_by = '00000000-0000-0000-0000-0000000000b1'
    WHERE id = '00000000-0000-0000-0000-000000002001'$q$, '23514');
UPDATE sales_invoices SET status = 'posted', invoice_no = 'KM-2026-00236', form_no = 228, posted_at = now(), posted_by = '00000000-0000-0000-0000-0000000000b1'
 WHERE id = '00000000-0000-0000-0000-000000002001';

-- Kesinleşmiş fatura ve satırları değişmez.
SELECT expect_error($q$UPDATE sales_invoices SET gross_amount = 1, net_amount = 1, vat_amount = 0 WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%değiştirilemez%');
SELECT expect_error($q$UPDATE sales_invoices SET notes = 'x' WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%değiştirilemez%');
SELECT expect_error($q$UPDATE sales_invoices SET form_no = 300 WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%değiştirilemez%');
SELECT expect_error($q$UPDATE sales_invoice_lines SET unit_price = 1 WHERE id = '00000000-0000-0000-0000-000000002101'$q$, 'DH001', '%satırları%');
SELECT expect_error($q$DELETE FROM sales_invoice_lines WHERE id = '00000000-0000-0000-0000-000000002101'$q$, 'DH001', '%satırları%');
SELECT expect_error($q$INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description, quantity, unit_price, vat_percent, net_amount, vat_amount)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000002001', 2, '00000000-0000-0000-0000-0000000000e1', 'x', 1, 1, 5, 1, 0.05)$q$, 'DH001', '%satırları%');
SELECT expect_error($q$DELETE FROM sales_invoices WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%silinemez%');
SELECT expect_error($q$UPDATE sales_invoices SET status = 'draft' WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%taslağa dönemez%');

-- Teslim işareti kesinleşmiş faturada da konabilir.
UPDATE sales_invoices SET delivery_status = 'delivered', delivered_at = now(), delivered_by = '00000000-0000-0000-0000-0000000000b1'
 WHERE id = '00000000-0000-0000-0000-000000002001';

-- İptal: neden ve iptal eden zorunlu.
SELECT expect_error($q$UPDATE sales_invoices SET status = 'cancelled', cancelled_at = now(), cancelled_by = '00000000-0000-0000-0000-0000000000b1', cancel_reason = '  '
    WHERE id = '00000000-0000-0000-0000-000000002001'$q$, '23514');
SELECT expect_error($q$UPDATE sales_invoices SET status = 'cancelled', cancelled_at = now(), cancel_reason = 'yanlış adet'
    WHERE id = '00000000-0000-0000-0000-000000002001'$q$, '23514');

-- ---------------------------------------------------------------------
-- 6. Matbu numara: kesinleşmişler arasında tekrar edemez, iptalden sonra yeniden kullanılabilir
-- ---------------------------------------------------------------------
INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try, eur_rate_try, created_by)
VALUES ('00000000-0000-0000-0000-000000002002', '00000000-0000-0000-0000-0000000000d1', '2026-11-11', '2026-12-11', 'EUR', 50, 50, '00000000-0000-0000-0000-0000000000b1');
SELECT expect_error($q$UPDATE sales_invoices SET status = 'posted', invoice_no = 'KM-2026-00237', form_no = 228, posted_at = now(), posted_by = '00000000-0000-0000-0000-0000000000b1'
    WHERE id = '00000000-0000-0000-0000-000000002002'$q$, '23505', '%sales_invoices_form_no_uq%');

UPDATE sales_invoices SET status = 'cancelled', cancelled_at = now(), cancelled_by = '00000000-0000-0000-0000-0000000000b1', cancel_reason = 'yanlış adet'
 WHERE id = '00000000-0000-0000-0000-000000002001';
-- İptal edilmiş faturada hiçbir şey değişmez.
SELECT expect_error($q$UPDATE sales_invoices SET cancel_reason = 'başka' WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%iptal edilmiş%');
SELECT expect_error($q$UPDATE sales_invoices SET status = 'posted', cancelled_at = NULL, cancelled_by = NULL, cancel_reason = NULL
    WHERE id = '00000000-0000-0000-0000-000000002001'$q$, 'DH001', '%iptal edilmiş%');

UPDATE sales_invoices SET status = 'posted', invoice_no = 'KM-2026-00237', form_no = 228, posted_at = now(), posted_by = '00000000-0000-0000-0000-0000000000b1',
       replaces_id = '00000000-0000-0000-0000-000000002001'
 WHERE id = '00000000-0000-0000-0000-000000002002';
DO $$ BEGIN
    ASSERT (SELECT count(*) FROM sales_invoices WHERE form_no = 228) = 2, 'iptal edilen ve yerine kesilen fatura aynı matbu numarayı taşıyabilmeli';
    ASSERT (SELECT count(*) FROM sales_invoices WHERE form_no = 228 AND status = 'posted') = 1;
    ASSERT (SELECT count(*) FROM sales_invoice_open_amounts) = 1, 'iptal edilen fatura açık alacaklarda görünmemeli';
END $$;
-- Program numarası her durumda tekildir.
SELECT expect_error($q$INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try, eur_rate_try, invoice_no, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-0000000000d1', '2026-11-11', '2026-12-11', 'EUR', 50, 50, 'KM-2026-00236', '00000000-0000-0000-0000-0000000000b1')$q$, '23505');

-- ---------------------------------------------------------------------
-- 7. Taslak silinince satırları da silinir
-- ---------------------------------------------------------------------
INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try, eur_rate_try, created_by)
VALUES ('00000000-0000-0000-0000-000000002003', '00000000-0000-0000-0000-0000000000d1', '2026-11-12', '2026-12-12', 'EUR', 50, 50, '00000000-0000-0000-0000-0000000000b1');
INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description, quantity, unit_price, vat_percent, net_amount, vat_amount)
VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000002003', 1, '00000000-0000-0000-0000-0000000000e1', 'x', 1, 1, 5, 1, 0.05);
DELETE FROM sales_invoices WHERE id = '00000000-0000-0000-0000-000000002003';
DO $$ BEGIN
    ASSERT (SELECT count(*) FROM sales_invoice_lines WHERE invoice_id = '00000000-0000-0000-0000-000000002003') = 0;
    ASSERT (SELECT count(*) FROM sales_invoice_lines) = 1, 'iptal edilen faturanın satırı yerinde durmalı';
END $$;

-- ---------------------------------------------------------------------
-- 8. Ödünç mal: kapanışlar ayrı kayıt, alınandan fazlası kapatılamaz
-- ---------------------------------------------------------------------
INSERT INTO stock_loans (id, lender_id, received_on, created_by)
VALUES ('00000000-0000-0000-0000-000000003001', '00000000-0000-0000-0000-0000000000d2', '2026-11-15', '00000000-0000-0000-0000-0000000000b1');
INSERT INTO stock_loan_lines (id, loan_id, product_id, quantity)
VALUES ('00000000-0000-0000-0000-000000003101', '00000000-0000-0000-0000-000000003001', '00000000-0000-0000-0000-0000000000e1', 20);
UPDATE stock_loans SET status = 'posted' WHERE id = '00000000-0000-0000-0000-000000003001';
SELECT expect_error($q$UPDATE stock_loan_lines SET quantity = 5$q$, 'DH001', '%satırları%');

INSERT INTO stock_loan_settlements (id, loan_line_id, kind, quantity, settled_on, created_by)
VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000003101', 'returned', 15, '2026-11-18', '00000000-0000-0000-0000-0000000000b1');
SELECT expect_error($q$INSERT INTO stock_loan_settlements (id, loan_line_id, kind, quantity, settled_on, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000003101', 'returned', 6, '2026-11-19', '00000000-0000-0000-0000-0000000000b1')$q$,
    'DH004', '%fazlası kapatılamaz%');
SELECT expect_error($q$INSERT INTO stock_loan_settlements (id, loan_line_id, kind, quantity, settled_on, created_by)
    VALUES (gen_random_uuid(), '00000000-0000-0000-0000-000000003101', 'invoiced', 1, '2026-11-19', '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
SELECT expect_error($q$DELETE FROM stock_loan_settlements$q$, 'DH001');
SELECT expect_error($q$UPDATE stock_loan_settlements SET quantity = 1$q$, 'DH001');
DO $$ BEGIN
    ASSERT (SELECT open_quantity FROM open_stock_loans) = 5, '20 alındı, 15 geri verildi: 5 açık kalmalı';
END $$;
SELECT expect_error($q$UPDATE stock_loans SET status = 'cancelled', cancelled_at = now() WHERE id = '00000000-0000-0000-0000-000000003001'$q$, '23514');

-- ---------------------------------------------------------------------
-- 9. Stoğu bekleyen satış: açık miktar eşleşmeden hesaplanır
-- ---------------------------------------------------------------------
INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try, eur_rate_try, net_amount, vat_amount, gross_amount, gross_try, gross_eur, created_by)
VALUES ('00000000-0000-0000-0000-000000002004', '00000000-0000-0000-0000-0000000000d1', '2026-11-22', '2026-12-22', 'EUR', 50, 50, 800, 40, 840, 42000, 840, '00000000-0000-0000-0000-0000000000b1');
INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description, quantity, unit_price, vat_percent, net_amount, vat_amount)
VALUES ('00000000-0000-0000-0000-000000002104', '00000000-0000-0000-0000-000000002004', 1, '00000000-0000-0000-0000-0000000000e1', '100 MM DISH', 8, 100, 5, 800, 40);
INSERT INTO sales_invoice_line_lots VALUES ('00000000-0000-0000-0000-000000002104', '00000000-0000-0000-0000-0000000000f1', 6);
INSERT INTO pending_sale_lines (line_id, quantity, reason, approved_by)
VALUES ('00000000-0000-0000-0000-000000002104', 2, 'loan_expected', '00000000-0000-0000-0000-0000000000b1');
DO $$ BEGIN
    ASSERT (SELECT count(*) FROM pending_sales) = 0, 'taslak fatura bekleyenler listesinde görünmemeli';
END $$;
UPDATE sales_invoices SET status = 'posted', invoice_no = 'KM-2026-00238', form_no = 229, posted_at = now(), posted_by = '00000000-0000-0000-0000-0000000000b1'
 WHERE id = '00000000-0000-0000-0000-000000002004';
DO $$ BEGIN
    ASSERT (SELECT open_quantity FROM pending_sales) = 2, '8 satıldı, 6 partiye eşlendi: 2 bekliyor olmalı';
END $$;

-- ---------------------------------------------------------------------
-- 10. Ödeme, çek ve tanım kısıtları
-- ---------------------------------------------------------------------
-- Çekle ödemede çek, diğerlerinde kasa/banka zorunlu.
SELECT expect_error($q$INSERT INTO payments (id, direction, party_id, payment_date, method, currency, amount, rate_try, eur_rate_try, amount_try, amount_eur, created_by)
    VALUES (gen_random_uuid(), 'in', '00000000-0000-0000-0000-0000000000d1', '2026-11-20', 'cheque', 'EUR', 100, 51, 51, 5100, 100, '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
SELECT expect_error($q$INSERT INTO payments (id, direction, party_id, payment_date, method, currency, amount, rate_try, eur_rate_try, amount_try, amount_eur, created_by)
    VALUES (gen_random_uuid(), 'in', '00000000-0000-0000-0000-0000000000d1', '2026-11-20', 'cash', 'EUR', 100, 51, 51, 5100, 100, '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
-- Kur: TRY için kur girilmez; elle girilen kurda giren kişi zorunlu.
SELECT expect_error($q$INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source) VALUES ('2026-11-20', 'TRY', 'buying', 1, 'tcmb')$q$, '23514');
SELECT expect_error($q$INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source) VALUES ('2026-11-20', 'EUR', 'buying', 51, 'manual')$q$, '23514');
SELECT expect_error($q$INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source) VALUES ('2026-11-20', 'EUR', 'buying', 0, 'tcmb')$q$, '23514');
-- Ürün: marka zorunlu değil; hizmette SKT takibi olmaz; stok kodu tekildir.
INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, created_by)
VALUES (gen_random_uuid(), 'P-002', 'Markasız mal', 'goods', '00000000-0000-0000-0000-0000000000c5', 'EUR', '00000000-0000-0000-0000-0000000000b1');
SELECT expect_error($q$INSERT INTO products (id, code, name, kind, expiry_tracked, tax_rate_id, default_currency, created_by)
    VALUES (gen_random_uuid(), 'H-001', 'Montaj', 'service', true, '00000000-0000-0000-0000-0000000000c5', 'EUR', '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
SELECT expect_error($q$INSERT INTO products (id, code, name, tax_rate_id, default_currency, created_by)
    VALUES (gen_random_uuid(), 'P-001', 'Aynı kod', '00000000-0000-0000-0000-0000000000c5', 'EUR', '00000000-0000-0000-0000-0000000000b1')$q$, '23505');
-- Cari en az bir rolde olmalı; kullanıcı adı büyük/küçük harf ayırmadan tekildir.
SELECT expect_error($q$INSERT INTO parties (id, name, created_by) VALUES (gen_random_uuid(), 'Rolsüz', '00000000-0000-0000-0000-0000000000b1')$q$, '23514');
SELECT expect_error($q$INSERT INTO users (id, username, display_name, password_hash, role_id)
    VALUES (gen_random_uuid(), 'DENEME', 'x', 'x', '00000000-0000-0000-0000-0000000000a1')$q$, '23505');
-- Ayar tablosu tek satırlıdır.
SELECT expect_error($q$INSERT INTO company_settings (id, legal_name) VALUES (false, 'ikinci')$q$, '23514');
SELECT expect_error($q$INSERT INTO company_settings (legal_name) VALUES ('ikinci')$q$, '23505');
-- Boşa giden form nedensiz kaydedilemez.
SELECT expect_error($q$INSERT INTO void_forms (form_no, reason, voided_by) VALUES (230, ' ', '00000000-0000-0000-0000-0000000000b1')$q$, '23514');

-- ---------------------------------------------------------------------
-- 11. Denetim izi yalnızca ekleme
-- ---------------------------------------------------------------------
INSERT INTO audit_log (user_id, action, entity_type, summary)
VALUES ('00000000-0000-0000-0000-0000000000b1', 'cancel', 'sales_invoice', 'KM-2026-00236 iptal edildi');
SELECT expect_error($q$UPDATE audit_log SET summary = 'x'$q$, 'DH001');
SELECT expect_error($q$DELETE FROM audit_log$q$, 'DH001');
SELECT expect_error($q$TRUNCATE audit_log$q$, 'DH001');
