-- İthalat masrafları: taslak/kesinleşmiş durumu, KDV ve ödeme yeri.
-- Mal gelmeden girilen masraf taslak kalır; mal gelince partilere dağıtılıp kesinleşir.
-- Mal geldikten sonra girilen masraf hemen kesinleşir; satılmış kısmın payı satılan malın
-- maliyetine (621), satılmamış kısmınki partinin maliyetine (153) gider.
ALTER TABLE import_costs
    ADD COLUMN status           text NOT NULL DEFAULT 'draft'
                                CHECK (status IN ('draft', 'posted', 'cancelled')),
    ADD COLUMN vat_amount       numeric(18,2) NOT NULL DEFAULT 0 CHECK (vat_amount >= 0),
    ADD COLUMN money_account_id uuid REFERENCES money_accounts,   -- peşin ödendiyse
    ADD COLUMN vat_deductible   boolean NOT NULL DEFAULT true,
    ADD COLUMN posted_at        timestamptz,
    ADD COLUMN posted_by        uuid REFERENCES users,
    -- Masraf ya bir cariye (nakliyeci, gümrükçü) borç yazılır ya da kasadan/bankadan ödenir.
    ADD CONSTRAINT import_costs_paid_with CHECK (num_nonnulls(payee_id, money_account_id) = 1);

-- İthalatta ödenen KDV indirilebiliyor mu (müşavirin 3. sorusu). Varsayılan: evet (191).
-- Hayır olursa KDV de masraf gibi partilerin maliyetine girer.
ALTER TABLE company_settings
    ADD COLUMN import_vat_deductible boolean NOT NULL DEFAULT true;
