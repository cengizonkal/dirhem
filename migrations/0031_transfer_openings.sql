-- Aktarım dosyasının açılışları (docs/aktarim-dosyasi.md, 7.3). Her sayfanın açılışı tek bir
-- fiştir. Düzeltilmiş dosya yüklenince sayfanın satırları değiştiyse ve açılış Dirhem'de işlem
-- görmediyse eski fiş ters kayıtla kapanır, yenisi yazılır.
CREATE TABLE transfer_openings (
    sheet       text PRIMARY KEY CHECK (sheet IN ('money', 'items', 'stock', 'cheques', 'loans',
                                                  'other')),
    source_id   uuid NOT NULL,                   -- açılış fişinin kaynağı (journal_entries.source_id)
    fingerprint text NOT NULL,                   -- dosyadaki satırların özeti
    written_at  timestamptz NOT NULL DEFAULT now(),
    written_by  uuid NOT NULL REFERENCES users
);

-- Açık kalemin yazıldığı açılış (aktarım dosyasından gelenlerde dolu).
ALTER TABLE opening_items ADD COLUMN source_id uuid;
CREATE INDEX opening_items_source_idx ON opening_items (source_id) WHERE source_id IS NOT NULL;

-- Aktarım dosyasından açılan portföy çeki ve kredi kullandırımı: hangi açılışla yazıldı.
ALTER TABLE cheques ADD COLUMN opening_id uuid;
ALTER TABLE loan_disbursements ADD COLUMN opening_id uuid;
