-- Geçiş öncesi kayıtlar (eski programdan aktarım): şirketin kuruluşundan geçiş gününe kadarki
-- maaşlar, sigorta ve ihtiyat sandığı primleri ve masraflar eski tarihleriyle deftere girer;
-- böylece kâr/zarar ve personel maliyeti raporları geçişten öncesini de gösterir.
--
-- Karşı hesap açılış hesabıdır (`opening.equity`, 500): bu kayıtların ödemesi kasa ve banka
-- açılış bakiyelerinin içindedir, ödenmemiş olanı açılışın açık kalemlerindedir. Bu yüzden
-- böyle bir masrafın ödendiği kasa/banka hesabı ya da borçlanılan carisi yoktur; maaşı da
-- personelin 335 bakiyesine girmez.

ALTER TABLE expenses ADD COLUMN before_opening boolean NOT NULL DEFAULT false;

-- 0005'teki adsız kısıt: "num_nonnulls(payee_id, money_account_id) >= 1".
ALTER TABLE expenses DROP CONSTRAINT expenses_check1;
ALTER TABLE expenses ADD CONSTRAINT expenses_paid_with_check
    CHECK (before_opening OR num_nonnulls(payee_id, money_account_id) >= 1);

ALTER TABLE payroll_accruals ADD COLUMN before_opening boolean NOT NULL DEFAULT false;

-- Eski kaydın karşılığı: maaş, prim ve masraf da eşlenir (ikinci yükleme eklemez).
ALTER TABLE legacy_links DROP CONSTRAINT legacy_links_kind_check;
ALTER TABLE legacy_links ADD CONSTRAINT legacy_links_kind_check
    CHECK (kind IN ('product', 'customer', 'supplier', 'employee', 'bank', 'fixed_asset',
                    'payroll_accrual', 'premium', 'expense'));
