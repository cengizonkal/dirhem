-- Tahsilat, tediye ve çek akışı için eksikler (Faz 2 3.6).

-- Farklı para biriminde ödeme (ör. EUR fatura TL ile): fişe elle yazılan çevirme kuru.
-- 1 birim fatura para birimi kaç birim ödeme para birimi eder (EUR fatura, TL ödeme: 51,00).
ALTER TABLE payments
    ADD COLUMN conversion_rate numeric(18,6) CHECK (conversion_rate > 0);

-- Bir çek iki ödemede yer alır: müşteriden alınması (in) ve tedarikçiye cirosu (out).
-- İptal edilen ciro yeniden yapılabilsin diye iptal edilmişler sayılmaz.
ALTER TABLE payments DROP CONSTRAINT payments_cheque_id_key;
CREATE UNIQUE INDEX payments_cheque_direction_uq ON payments (cheque_id, direction)
    WHERE cheque_id IS NOT NULL AND status <> 'cancelled';

-- Eşleştirmenin defter değerleri. Kapatılan kısım belgenin kuruyla (settled_*), ödenen kısım
-- ödemenin kuruyla (paid_*) durur; fark kur farkıdır (fx_difference_try). Eşleştirme geri
-- alınırken ters kayıt bu değerlerle yazılır.
ALTER TABLE payment_allocations
    ADD COLUMN settled_try numeric(18,2) NOT NULL DEFAULT 0,
    ADD COLUMN settled_eur numeric(18,2) NOT NULL DEFAULT 0,
    ADD COLUMN paid_try    numeric(18,2) NOT NULL DEFAULT 0,
    ADD COLUMN paid_eur    numeric(18,2) NOT NULL DEFAULT 0;

-- Çekin 101'deki defter değeri (kapattığı alacakların defter değeri; domain
-- ChequeReceipt::cheque_value). Tahsil, ciro ve karşılıksız bu değerle 101'den çıkar.
-- Çek kartı taslak ödemeyle birlikte açılır; değer kesinleşince yazılır.
ALTER TABLE cheques
    ADD COLUMN value_try numeric(18,2),
    ADD COLUMN value_eur numeric(18,2);
