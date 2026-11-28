-- Hazırlık ve teslimat senaryosu: SKT'si yakın partinin üretici numarası (lot no) olsun;
-- hazırlık listesi bunu "lot L-2401" diye yazar.
UPDATE lots SET lot_no = 'L-2401' WHERE id = '01900000-0000-7000-8000-0000000000d1';
