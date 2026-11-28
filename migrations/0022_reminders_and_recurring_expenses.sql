-- Faz 5 3.1 ve 3.2: vade hatırlatmaları ve tekrarlayan giderler.
--
-- Hatırlatmalar program içinde gösterilir (yöneticiye ve çalışana); müşteriye kendiliğinden
-- mesaj gitmez. Kural firma ayarıdır: alacağın vadesine kaç gün kala, vadesi geçince kaç günde
-- bir; çekin vadesine kaç gün kala; tekrarlayan giderin gününe kaç gün kala.
ALTER TABLE company_settings
    ADD COLUMN receivable_reminder_days int NOT NULL DEFAULT 7
        CHECK (receivable_reminder_days BETWEEN 0 AND 365),
    ADD COLUMN overdue_repeat_days      int NOT NULL DEFAULT 7
        CHECK (overdue_repeat_days BETWEEN 0 AND 365),     -- 0: vade gününden sonra tekrar yok
    ADD COLUMN cheque_reminder_days     int NOT NULL DEFAULT 3
        CHECK (cheque_reminder_days BETWEEN 0 AND 365),
    ADD COLUMN recurring_reminder_days  int NOT NULL DEFAULT 3
        CHECK (recurring_reminder_days BETWEEN 0 AND 365);

-- Tekrarlayan gider şablonu (PLAN.md 6.9): ör. aylık kira. Alanlar masraf fişininkilerdir.
-- Dönemler başlangıç ayından sayılır (üç aylık: başlangıç ayı, +3, +6 …); giderin günü ayın
-- `day_of_month`'u, ay kısaysa son günü. Silinmez; durdurulur (`is_active`).
CREATE TABLE recurring_expenses (
    id               uuid PRIMARY KEY,
    category_id      uuid NOT NULL REFERENCES expense_categories,
    description      text NOT NULL CHECK (btrim(description) <> ''),
    payee_id         uuid REFERENCES parties,            -- veresiye: borçlanılan tedarikçi
    money_account_id uuid REFERENCES money_accounts,     -- peşin: ödendiği kasa/banka
    currency         text NOT NULL REFERENCES currencies,
    net_amount       numeric(18,2) NOT NULL CHECK (net_amount > 0),
    vat_percent      numeric(5,2) NOT NULL DEFAULT 0 CHECK (vat_percent BETWEEN 0 AND 100),
    vat_amount       numeric(18,2) CHECK (vat_amount >= 0),  -- boşsa net × oran
    vat_deductible   boolean NOT NULL DEFAULT true,
    frequency        text NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
    day_of_month     int NOT NULL CHECK (day_of_month BETWEEN 1 AND 31),
    starts_on        date NOT NULL,
    ends_on          date CHECK (ends_on >= starts_on),
    is_active        boolean NOT NULL DEFAULT true,
    notes            text,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       uuid NOT NULL REFERENCES users,
    CHECK (num_nonnulls(payee_id, money_account_id) = 1)
);

-- Şablondan açılan masraf fişi şablonu ve dönemi (dönemin ilk günü) taşır. Bir şablonun bir
-- dönemi için tek geçerli fiş olur; iptal edilen fiş dönemi boşaltır.
ALTER TABLE expenses
    ADD COLUMN recurring_expense_id uuid REFERENCES recurring_expenses,
    ADD COLUMN recurring_period     date CHECK (extract(day FROM recurring_period) = 1),
    ADD CONSTRAINT expenses_recurring_check
        CHECK ((recurring_expense_id IS NULL) = (recurring_period IS NULL));
CREATE UNIQUE INDEX expenses_recurring_period_uq ON expenses (recurring_expense_id, recurring_period)
    WHERE recurring_expense_id IS NOT NULL AND status <> 'cancelled';

-- Hatırlatma kayıtları: kim, ne zaman, ne yaptı (hatırlattı, erteledi, atladı), not ve kalemin
-- yeniden görüneceği gün. Kalem kaynağıyla (`kind`, `source_id`) ve gününe (`item_date`: vade ya
-- da dönemin ilk günü) bağlıdır; faturanın vadesi değişirse kalem baştan hatırlatılır. Kalemin
-- son kaydı geçerlidir. `kind` kodda tanımlıdır (crates/api-types, ReminderKind); yeni bir
-- kaynak (ör. kredi taksiti) göç gerektirmez.
CREATE TABLE reminder_log (
    id         uuid PRIMARY KEY,
    kind       text NOT NULL,
    source_id  uuid NOT NULL,
    item_date  date NOT NULL,
    action     text NOT NULL CHECK (action IN ('reminded', 'snoozed', 'skipped')),
    note       text,
    next_on    date,                                     -- boşsa bir daha hatırlatılmaz
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL REFERENCES users,
    CHECK (action <> 'skipped' OR next_on IS NULL),
    CHECK (action <> 'snoozed' OR next_on IS NOT NULL)
);
CREATE INDEX reminder_log_item_idx ON reminder_log (kind, source_id, item_date, created_at DESC);
