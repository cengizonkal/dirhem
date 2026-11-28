-- Eski programdan aktarım ("Ayarlar → Eski programdan aktarım"): eski programın yedeği yüklenir.

-- Eski kaydın Dirhem'deki karşılığı. İkinci yükleme aynı kartı bulur (adı değişmiş olsa da).
CREATE TABLE legacy_links (
    kind      text NOT NULL CHECK (kind IN ('product', 'customer', 'supplier', 'employee', 'bank',
                                            'fixed_asset')),
    legacy_id bigint NOT NULL,                   -- eski programdaki kimlik
    target_id uuid NOT NULL,                     -- ürün, cari, kasa/banka hesabı ya da demirbaş
    PRIMARY KEY (kind, legacy_id)
);

-- Son yüklemenin açılış önerisi (açık kalemler, stok, bakiyesi girilecek hesaplar). Açılış
-- sayfası formları bununla doldurur; öneri kendi başına hiçbir şey yazmaz.
CREATE TABLE opening_proposals (
    id         int PRIMARY KEY CHECK (id = 1),
    proposal   jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by uuid NOT NULL REFERENCES users
);
