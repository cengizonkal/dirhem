-- Gider kategorileri, masraf fişi, personel ve maaş için eksikler (Faz 2 3.7, 3.9).

-- Gider kategorilerinin başlangıç verisi. Hesaplar müşavirin 4. sorusunun cevabına bağlıdır:
-- varsayılan 632 Genel Yönetim Giderleri; müşteriye dönük olanlar (hediye, kongre, araç) 631
-- Pazarlama Satış ve Dağıtım Giderleri. Eşleme ayarlardan değiştirilir; kod anahtar değildir.
INSERT INTO expense_categories (id, name, account_id)
SELECT gen_random_uuid(), c.name, a.id
  FROM (VALUES
        ('Kira',                            '632'),
        ('Elektrik',                        '632'),
        ('Su',                              '632'),
        ('Yemek',                           '632'),
        ('Ofis',                            '632'),
        ('Araç',                            '631'),
        ('Tamir ve bakım',                  '632'),
        ('Müşterilere verilen hediyeler',   '631'),
        ('Kongre destekleri',               '631'),
        ('Banka masrafları',                '632'),
        ('Sosyal sigorta primleri',         '632'),
        ('Vergi, resim ve harçlar',         '632')
      ) AS c(name, code)
  JOIN accounts a ON a.code = c.code;

-- Masrafın KDV'si indirilebiliyor mu (ör. hediyede indirilemeyebilir). Hayırsa KDV gidere girer.
ALTER TABLE expenses
    ADD COLUMN vat_deductible boolean NOT NULL DEFAULT true,
    ADD COLUMN notes          text;

-- Maaş tahakkuku iptal edilebilir (ters fiş); aynı ay için yalnızca bir geçerli tahakkuk olur.
ALTER TABLE payroll_accruals
    ADD COLUMN status        text NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'cancelled')),
    ADD COLUMN notes         text,
    ADD COLUMN cancelled_at  timestamptz,
    ADD COLUMN cancelled_by  uuid REFERENCES users,
    ADD COLUMN cancel_reason text,
    ADD CONSTRAINT payroll_accruals_cancel_check
        CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    ADD CONSTRAINT payroll_accruals_reason_check
        CHECK (status <> 'cancelled' OR (cancelled_by IS NOT NULL AND btrim(coalesce(cancel_reason, '')) <> ''));
ALTER TABLE payroll_accruals DROP CONSTRAINT payroll_accruals_employee_id_period_key;
CREATE UNIQUE INDEX payroll_accruals_period_uq ON payroll_accruals (employee_id, period)
    WHERE status = 'posted';

-- Personelin telefonu ve IBAN'ı parties tablosunda (phone, iban) durur.

-- Personel kartları ve maaşlar ayrı izinle görülür (crates/api-types, Permission::PayrollManage).
INSERT INTO role_permissions (role_id, permission)
SELECT r.id, 'payroll.manage' FROM roles r WHERE r.is_system AND r.name = 'Yönetici';
