-- Kur kaynağı KKTC Merkez Bankası (09.12.2026 kararı). Daha önce TCMB'den çekilen kurlar
-- `tcmb` kaynağıyla kalır; yeni kurlar `kktcmb` kaynağıyla yazılır. Kesinleşmiş belgeler kendi
-- kurunu taşıdığı için değişmez.
ALTER TABLE exchange_rates DROP CONSTRAINT exchange_rates_source_check;
ALTER TABLE exchange_rates
    ADD CONSTRAINT exchange_rates_source_check CHECK (source IN ('kktcmb', 'tcmb', 'manual'));
