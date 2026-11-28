-- Eski programın sahte verili küçük bir kopyası: `old_program` testleri için.
-- Tablolar eski programın şemasıyla aynıdır (yalnızca aktarımın okuduğu tablolar); veriler
-- uydurmadır. Yedeği yeniden üretmek için (PostgreSQL 17 ya da 18):
--   createdb sahte && psql -q -d sahte -f eski-program.sql
--   pg_dump --format=custom --no-owner --dbname=sahte --file=eski-program.dump
-- Sıkıştırmasız kopya `--compress=0` ile alınır (eski-program-z0.dump).

CREATE TABLE public.alis_fatura_detaylari (
    id bigint NOT NULL,
    alis_id bigint NOT NULL,
    urun_id bigint,
    miktar double precision,
    birim_fiyat double precision,
    kdv_orani double precision,
    para_birimi text,
    lot_no text,
    skt text,
    stoga_ekle bigint,
    kdv_maliyete_dahil bigint,
    doviz_tl_kuru double precision,
    eur_tl_kuru double precision,
    maliyet_tl double precision,
    maliyet_eur double precision,
    lot_id bigint,
    is_test bigint,
    test_batch_id text,
    birim_fiyat_kdv_dahil bigint
);
CREATE TABLE public.alislar (
    id bigint NOT NULL,
    tedarikci_id bigint NOT NULL,
    tarih text NOT NULL,
    belge_no text,
    toplam double precision,
    para_birimi text,
    durum text,
    aciklama text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.banka_hesaplari (
    id bigint NOT NULL,
    banka_adi text NOT NULL,
    hesap_adi text,
    para_birimi text,
    iban text NOT NULL,
    swift text,
    aciklama text
);
CREATE TABLE public.demirbaslar (
    id bigint NOT NULL,
    tarih text NOT NULL,
    kategori text,
    demirbas_adi text NOT NULL,
    marka_model text,
    seri_no text,
    adet double precision,
    birim_fiyat double precision,
    toplam double precision,
    para_birimi text,
    tedarikci text,
    belge_no text,
    konum text,
    durum text,
    notlar text,
    kaynak_turu text,
    belge_tutari double precision,
    deger_durumu text,
    deger_guncelleme_tarihi text,
    deger_guncelleme_notu text
);
CREATE TABLE public.doviz_kurlari (
    tarih text NOT NULL,
    para_birimi text NOT NULL,
    tl_kuru double precision NOT NULL,
    kullanilan_tarih text,
    kaynak text,
    kayit_tarihi text
);
CREATE TABLE public.ithalat_dosyalari (
    id bigint NOT NULL,
    dosya_no text,
    tedarikci_id bigint,
    fatura_no text,
    fatura_tarihi text,
    gumruk_tarihi text,
    fatura_dovizi text,
    fatura_doviz_tl_kuru double precision,
    eur_tl_kuru double precision,
    dagitim_yontemi text,
    toplam_mal_tl double precision,
    toplam_masraf_tl double precision,
    toplam_maliyet_tl double precision,
    toplam_maliyet_eur double precision,
    durum text,
    aciklama text,
    kayit_tarihi text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.lotlar (
    id bigint NOT NULL,
    urun_id bigint NOT NULL,
    lot_no text NOT NULL,
    skt text,
    giris_tarihi text,
    miktar double precision,
    kalan_miktar double precision,
    aciklama text,
    gercek_birim_maliyet double precision,
    maliyet_para_birimi text,
    maliyet_tl double precision,
    maliyet_eur double precision,
    kaynak_tipi text,
    kaynak_id bigint,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.musteriler (
    id bigint NOT NULL,
    firma_adi text NOT NULL,
    telefon text,
    email text,
    adres text,
    vergi_no text
);
CREATE TABLE public.giderler (
    id bigint NOT NULL,
    tarih text NOT NULL,
    kategori text NOT NULL,
    firma_kisi text,
    belge_no text,
    aciklama text,
    tutar double precision NOT NULL,
    para_birimi text NOT NULL,
    odeme_tipi text,
    banka_hesap text,
    notlar text,
    musteri_id bigint,
    belge_durumu text,
    karliliga_dahil bigint,
    gider_sinifi text,
    referans_no text,
    is_test bigint,
    test_batch_id text,
    durum text,
    iptal_tarihi text,
    iptal_aciklama text,
    iptal_kullanici text,
    donemsel_mi bigint,
    donem_baslangic text,
    donem_bitis text,
    donem_ay_sayisi bigint
);
CREATE TABLE public.gider_odemeleri (
    id bigint NOT NULL,
    gider_id bigint NOT NULL,
    tarih text NOT NULL,
    tutar double precision NOT NULL,
    para_birimi text NOT NULL,
    odeme_tipi text,
    banka_hesap text,
    referans_no text,
    aciklama text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.personel_maaslari (
    id bigint NOT NULL,
    personel_id bigint NOT NULL,
    donem text NOT NULL,
    brut_maas double precision,
    prim double precision,
    fazla_mesai double precision,
    ek_odeme double precision,
    kesinti double precision,
    avans double precision,
    net_maas double precision,
    para_birimi text,
    odeme_tarihi text,
    banka_hesap text,
    referans_no text,
    durum text,
    aciklama text
);
CREATE TABLE public.personel_sigorta (
    id bigint NOT NULL,
    personel_id bigint NOT NULL,
    donem text NOT NULL,
    kurum text,
    calisan_payi double precision,
    isveren_payi double precision,
    toplam double precision,
    para_birimi text,
    odeme_tarihi text,
    referans_no text,
    durum text,
    aciklama text
);
CREATE TABLE public.personeller (
    id bigint NOT NULL,
    ad_soyad text NOT NULL,
    tc_kimlik text,
    personel_no text,
    gorev text,
    departman text,
    ise_giris_tarihi text,
    isten_cikis_tarihi text,
    telefon text,
    email text,
    adres text,
    banka_adi text,
    iban text,
    maas double precision,
    para_birimi text,
    sigorta_no text,
    yillik_izin_hakki double precision,
    durum text,
    notlar text
);
CREATE TABLE public.satis_detaylari (
    id bigint NOT NULL,
    satis_id bigint,
    urun_id bigint,
    miktar double precision,
    birim_fiyat double precision,
    toplam double precision,
    ara_toplam double precision,
    iskonto_orani double precision,
    iskonto_tutari double precision,
    kdv_orani double precision,
    kdv_tutari double precision,
    lot_id bigint,
    maliyet_birim double precision,
    maliyet_toplam double precision,
    maliyet_para_birimi text,
    maliyet_eur double precision,
    maliyet_kaynagi text,
    is_test bigint,
    test_batch_id text,
    urun_adi_override text
);
CREATE TABLE public.satislar (
    id bigint NOT NULL,
    musteri_id bigint,
    tarih text,
    toplam double precision,
    para_birimi text,
    aciklama text,
    fatura_no text,
    ara_toplam double precision,
    iskonto_toplam double precision,
    kdv_toplam double precision,
    matbu_fatura_no text,
    durum text,
    iptal_tarihi text,
    iptal_aciklama text,
    kaynak text,
    stok_etkiledi bigint,
    aktarim_dosyasi text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.tahsilatlar (
    id bigint NOT NULL,
    musteri_id bigint NOT NULL,
    satis_id bigint,
    tarih text NOT NULL,
    tutar double precision NOT NULL,
    para_birimi text NOT NULL,
    odeme_tipi text,
    aciklama text,
    grup_no text,
    makbuz_no text,
    banka_hesap text,
    referans_no text,
    makbuz_tarihi text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.tedarikci_odemeleri (
    id bigint NOT NULL,
    tedarikci_id bigint NOT NULL,
    alis_id bigint,
    tarih text NOT NULL,
    tutar double precision NOT NULL,
    para_birimi text NOT NULL,
    odeme_tipi text,
    banka_hesap text,
    referans_no text,
    aciklama text,
    is_test bigint,
    test_batch_id text
);
CREATE TABLE public.tedarikciler (
    id bigint NOT NULL,
    firma_adi text NOT NULL,
    telefon text,
    email text,
    vergi_no text,
    adres text,
    aciklama text
);
CREATE TABLE public.urunler (
    id bigint NOT NULL,
    stok_kodu text,
    urun_adi text NOT NULL,
    marka text,
    birim text,
    alis_fiyati double precision,
    satis_fiyati double precision,
    para_birimi text,
    stok double precision,
    min_stok double precision,
    kdv_orani double precision,
    kutu_icerigi double precision
);

INSERT INTO public.musteriler (id, firma_adi, telefon, email, adres, vergi_no) VALUES
    (1, 'ALFA KLİNİK', NULL, NULL, NULL, NULL),
    (2, 'BETA HASTANESİ', '0392 000 00 00', NULL, 'Lefkoşa', NULL),
    (3, 'GAMA TÜP BEBEK', NULL, 'gama@example.com', NULL, 'MS-12345');

INSERT INTO public.tedarikciler (id, firma_adi, telefon, email, vergi_no, adres, aciklama) VALUES
    (1, 'DELTA MEDİKAL LTD.', NULL, NULL, NULL, NULL, NULL),
    (2, 'EPSİLON TRADING', NULL, NULL, '987654', 'Girne', NULL),
    (3, 'GAMA TÜP BEBEK', NULL, NULL, NULL, NULL, 'müşteri de');

-- 1–2: aynı ad ve marka, farklı kod; 3: kodsuz; 4: kodu "None"; 5: toplu stok; 6: TL hizmet.
INSERT INTO public.urunler (id, stok_kodu, urun_adi, marka, birim, alis_fiyati, satis_fiyati,
                            para_birimi, stok, min_stok, kdv_orani, kutu_icerigi) VALUES
    (1, 'P-100', 'Petri Kabı', 'FALCON', 'adet', 0.5, 1.2, 'EUR', 110, 10, 5, 10),
    (2, 'P-100B', 'Petri Kabı', 'FALCON', 'adet', 0, 0, 'EUR', 31, 0, 5, 1),
    (3, NULL, 'Eldiven No 7', NULL, 'kutu', 0, 0, 'EUR', -5, 0, 5, 1),
    (4, 'None', 'Eldiven No 8', '', 'kutu', 0, 3.5, 'EUR', 35, 0, 5, 1),
    (5, NULL, 'toplu stok', NULL, 'adet', 0, 0, 'EUR', -114, 0, 0, 1),
    (6, 'S-1', 'Montaj Tamir', NULL, 'adet', 0, 0, 'TRY', 0, 0, 16, 1);

INSERT INTO public.satislar (id, musteri_id, tarih, toplam, para_birimi, aciklama, fatura_no,
                             ara_toplam, iskonto_toplam, kdv_toplam, matbu_fatura_no, durum,
                             iptal_tarihi, iptal_aciklama, kaynak, stok_etkiledi) VALUES
    (1, 1, '2026-07-14 00:00:00', 1000, 'EUR', NULL, 'GEC-20260714-0001', 1000, 0, 0, '101', 'AKTİF', NULL, NULL, 'GECMIS_FATURA_EXCEL', 0),
    (2, 1, '2026-10-01 10:00:00', 630, 'EUR', E'not\tsekmeli', 'KM-2026-00002', 600, 0, 30, '102', '', NULL, NULL, 'PROGRAM', 1),
    (3, 2, '2026-10-05 11:00:00', 210, 'EUR', NULL, 'KM-2026-00003', 200, 0, 10, '103', 'İPTAL', '2026-10-06 09:00:00', 'yanlış adet', 'PROGRAM', 1),
    (4, 2, '2026-10-06 12:00:00', 420.00000000000006, 'EUR', NULL, 'KM-2026-00004', 400, 0, 20.000000000000004, '104', 'AKTİF', NULL, NULL, 'NORMAL', 1),
    (5, 3, '2026-11-02 15:30:00', 11600, 'TRY', NULL, 'KM-2026-00005', 10000, 0, 1600, '105', '', NULL, NULL, 'PROGRAM', 1),
    (6, 1, '2026-11-20 16:00:00', 105, 'EUR', NULL, 'KM-2026-00006', 100, 0, 5, 'test1', '', NULL, NULL, 'PROGRAM', 1);

INSERT INTO public.satis_detaylari (id, satis_id, urun_id, miktar, birim_fiyat, toplam, ara_toplam,
                                    iskonto_orani, iskonto_tutari, kdv_orani, kdv_tutari,
                                    urun_adi_override) VALUES
    (1, 2, 1, 300, 1.5, 315, 300, 0, 0, 5, 15, 'Petri Kabı 35 mm'),
    (2, 2, 4, 100, 3, 315, 300, 0, 0, 5, 15, NULL),
    (3, 3, 1, 200, 1, 210, 200, 0, 0, 5, 10, NULL),
    (4, 4, 1, 200, 2, 420, 400, 0, 0, 5, 20, NULL),
    (5, 5, 6, 1, 10000, 11600, 10000, 0, 0, 16, 1600, 'Montaj ve tamir'),
    (6, 6, 2, 50, 2, 105, 100, 0, 0, 5, 5, NULL);

-- 1: GEC faturası kapandı; 2: kısmi; 3: faturasız (en eski açık faturaya); 4: TL kısmi.
INSERT INTO public.tahsilatlar (id, musteri_id, satis_id, tarih, tutar, para_birimi, odeme_tipi,
                                aciklama, banka_hesap) VALUES
    (1, 1, 1, '2026-08-01 10:00:00', 1000, 'EUR', 'Banka', NULL, 'EUR Hesabı'),
    (2, 1, 2, '2026-10-15 10:00:00', 300, 'EUR', 'Banka', NULL, 'EUR Hesabı'),
    (3, 2, NULL, '2026-10-20 10:00:00', 100, 'EUR', 'Nakit', NULL, NULL),
    (4, 3, 5, '2026-11-10 10:00:00', 5000, 'TRY', 'Banka', NULL, 'TL Hesabı');

INSERT INTO public.alislar (id, tedarikci_id, tarih, belge_no, toplam, para_birimi, durum, aciklama) VALUES
    (1, 1, '2026-09-01', 'F-1', 500, 'EUR', 'AKTİF', 'Yerel alış faturası'),
    (2, 1, '2026-10-01', 'F-2', 200, 'EUR', 'İPTAL', 'Yerel alış faturası'),
    (3, 2, '2026-11-01', 'F-3', 3000, 'TRY', 'AKTİF', 'İthalat dosyası IMP-20261101-0001');

INSERT INTO public.ithalat_dosyalari (id, dosya_no, tedarikci_id, fatura_no, fatura_tarihi,
                                      fatura_dovizi, durum, toplam_maliyet_eur) VALUES
    (1, 'IMP-20261101-0001', 2, 'F-3', '2026-11-01', 'TRY', 'STOĞA AKTARILDI', 60.5);

INSERT INTO public.tedarikci_odemeleri (id, tedarikci_id, alis_id, tarih, tutar, para_birimi,
                                        odeme_tipi) VALUES
    (1, 1, 1, '2026-09-10 10:00:00', 200, 'EUR', 'Banka');

-- 1: ilk stok (maliyetsiz, SKT'li); 2: yerel alış (maliyetli, SKT'siz); 3: bitmiş;
-- 4: ilk stok (ürün stoğu 35, parti 40); 6: ithalat (maliyetli). Eski program yerel alışta kuru
-- hep 1 aldı: 7: EUR kalem, maliyet 55 kat düşük; 8: TL yazılı ama EUR fiyat. 9: kalanı eksi
-- (en eski parti 7'den düşülür); 10: ürünün bütün stoğu eksi.
INSERT INTO public.lotlar (id, urun_id, lot_no, skt, giris_tarihi, miktar, kalan_miktar, aciklama,
                           gercek_birim_maliyet, maliyet_para_birimi, maliyet_tl, maliyet_eur,
                           kaynak_tipi, kaynak_id) VALUES
    (1, 1, 'LOT-YOK', '2028-01-31', '2026-08-29 19:28:08', 100, 60, NULL, 0, 'EUR', 0, 0, NULL, NULL),
    (2, 1, 'AUTO-20260901100000-1', NULL, '2026-09-01 10:00:00', 50, 50, NULL, 0.55, 'EUR', 27.5, 0.55, 'YEREL_ALIŞ', 1),
    (3, 3, 'LOT-YOK', '2027-06-30', '2026-08-29 19:28:08', 20, 0, NULL, 0, 'EUR', 0, 0, NULL, NULL),
    (4, 4, 'LOT-YOK', '2027-12-31', '2026-08-29 19:28:08', 40, 40, NULL, 0, 'EUR', 0, 0, NULL, NULL),
    (6, 2, 'AUTO-20261101100000-2', NULL, '2026-11-01 10:00:00', 10, 10, NULL, 1.1, 'EUR', 55, 1.1, 'İTHALAT', 1),
    (7, 2, 'AUTO-20260901100000-2', NULL, '2026-09-01 10:00:00', 20, 20, NULL, 0.024, 'EUR', 1.2, 0.024, 'YEREL_ALIŞ', 1),
    (8, 2, 'AUTO-20260902100000-2', NULL, '2026-09-02 10:00:00', 5, 5, NULL, 0.03, 'EUR', 1.5, 0.03, 'YEREL_ALIŞ', 1),
    (9, 2, 'LOT-YOK', NULL, '2026-08-29 19:28:08', 10, -4, NULL, 0, 'EUR', 0, 0, NULL, NULL),
    (10, 3, 'LOT-YOK', NULL, '2026-08-29 19:28:08', 10, -5, NULL, 0, 'EUR', 0, 0, NULL, NULL);

-- Partiye bağlı alış kalemleri (lot_id); eski program kuru hep 1 yazdı.
INSERT INTO public.alis_fatura_detaylari (id, alis_id, urun_id, miktar, birim_fiyat, kdv_orani,
                                          para_birimi, stoga_ekle, kdv_maliyete_dahil,
                                          doviz_tl_kuru, eur_tl_kuru, maliyet_tl, maliyet_eur,
                                          lot_id, birim_fiyat_kdv_dahil) VALUES
    (1, 1, 1, 50, 27.5, 5, 'TRY', 1, 0, 1, 50, 27.5, 0.55, 2, 0),
    (2, 1, 2, 20, 1.2, 5, 'EUR', 1, 0, 1, 50, 1.2, 0.024, 7, 0),
    (3, 1, 2, 5, 1.575, 5, 'TRY', 1, 0, 1, 50, 1.5, 0.03, 8, 1);

INSERT INTO public.banka_hesaplari (id, banka_adi, hesap_adi, para_birimi, iban, swift, aciklama) VALUES
    (1, 'GARANTİ BANKASI', 'DİRHEM DENEME', 'EUR', 'TR40 0006 2000 0000 0000 0000 01', NULL, NULL),
    (2, 'ZİRAAT BANKASI', 'DİRHEM DENEME', 'TRY', 'TR15 0001 0000 0000 0000 0000 02', NULL, NULL);

INSERT INTO public.demirbaslar (id, tarih, kategori, demirbas_adi, marka_model, seri_no, adet,
                                birim_fiyat, toplam, para_birimi, tedarikci, belge_no, konum,
                                durum, notlar, kaynak_turu) VALUES
    (1, '2026-04-17 00:00:00', 'Küçük Demirbaşlar', 'DEMİRBAŞ KAYDI', NULL, NULL, 1, 7413.79, 7413.79, 'TRY', 'DELTA MEDİKAL LTD.', 'B-1', NULL, 'AKTİF', NULL, 'SATIN_ALMA'),
    (2, '2026-08-18', 'Demirbaş', 'Otomatik bahçe kapısı', 'X-200', NULL, 1, 907.63, 907.63, 'EUR', NULL, NULL, 'Depo', 'AKTİF', 'kurulum dahil', 'SATIN_ALMA');

INSERT INTO public.personeller (id, ad_soyad, tc_kimlik, personel_no, gorev, departman,
                                ise_giris_tarihi, isten_cikis_tarihi, telefon, email, adres,
                                banka_adi, iban, maas, para_birimi, durum) VALUES
    (1, 'AYŞE DENEME', NULL, NULL, 'Satış', NULL, '2026-04-01', NULL, '0533 000 00 00', NULL, NULL,
     'GARANTİ', 'TR40 0006 2000 0000 0000 0000 01', 1000, 'EUR', 'AKTİF');

INSERT INTO public.doviz_kurlari (tarih, para_birimi, tl_kuru, kullanilan_tarih, kaynak, kayit_tarihi) VALUES
    ('2026-04-17', 'EUR', 49.5, '2026-04-16', 'TCMB', '2026-04-17 09:00:00'),
    ('2026-08-01', 'GBP', 60, '2026-07-31', 'TCMB', '2026-08-01 09:00:00'),
    ('2026-08-18', 'EUR', 50.1, '2026-08-17', 'TCMB', '2026-08-18 09:00:00');

-- Geçiş öncesi maaşlar: dönem "2026-9" biçiminde de yazılır; ödenmemiş ay aktarılmaz.
INSERT INTO public.personel_maaslari (id, personel_id, donem, brut_maas, prim, fazla_mesai, ek_odeme,
                                      kesinti, avans, net_maas, para_birimi, odeme_tarihi,
                                      banka_hesap, referans_no, durum, aciklama) VALUES
    (1, 1, '2026-08', 30000, 0, 0, 0, 0, 0, 30000, 'TRY', '2026-08-30', 'ELDEN', '', 'ÖDENDİ', ''),
    (2, 1, '2026-9', 30000, 0, 0, 0, 0, 0, 30000, 'TRY', '2026-09-30', 'ELDEN', '', 'ÖDENDİ', NULL),
    (3, 1, '2026-10', 32000, 0, 0, 0, 0, 0, 32000, 'TRY', NULL, NULL, NULL, 'BEKLİYOR', NULL);

-- Primler: aynı ayın aynı kurumu iki kez yazılmış (4 ve 5); 3 ödenmemiş.
INSERT INTO public.personel_sigorta (id, personel_id, donem, kurum, calisan_payi, isveren_payi,
                                     toplam, para_birimi, odeme_tarihi, referans_no, durum,
                                     aciklama) VALUES
    (1, 1, '2026-08', 'Sosyal Sigorta', 0, 5000, 5000, 'TRY', '2026-08-30 00:00:00', '', 'ÖDENDİ', ''),
    (2, 1, '2026-08', 'İhtiyat Sandığı', 0, 1500.0001, 1500.0001, 'TRY', '2026-08-30 00:00:00', '', 'ÖDENDİ', ''),
    (3, 1, '2026-9', 'Sosyal Sigorta', 0, 5000, 5000, 'TRY', '', '', 'BEKLİYOR', NULL),
    (4, 1, '2026-09', 'Sosyal Sigorta', 0, 5000, 5000, 'TRY', '2026-09-30', '', 'ÖDENDİ', NULL),
    (5, 1, '2026-09', 'Sosyal Sigorta', 0, 5000, 5000, 'TRY', '2026-09-30', '', 'ÖDENDİ', NULL);

-- Giderler: GBP kira (eski programın kuruyla TL'ye), ödenmemiş müşavir kaydı, iptal ve test.
INSERT INTO public.giderler (id, tarih, kategori, firma_kisi, belge_no, aciklama, tutar, para_birimi,
                             odeme_tipi, banka_hesap, notlar, is_test, durum, donemsel_mi,
                             donem_ay_sayisi) VALUES
    (1, '2026-08-01', 'Kira', 'EV SAHİBİ', 'K-1', 'Yıllık kira', 1000, 'GBP', 'Nakit', 'ELDEN', NULL, 0, 'AKTİF', 1, 12),
    (2, '2026-08-10 00:00:00', 'Benzin / Yakıt', 'PETROL LTD', 'B-2', NULL, 2000, 'TRY', 'Nakit', NULL, NULL, 0, 'AKTİF', NULL, NULL),
    (3, '2026-08-11 00:00:00', 'Bina Bakım ve Onarım Giderleri', NULL, 'M-3', 'Kaynak sıra: 1 | KDV %16: 160.00 TRY; Genel Toplam: 1160.00 TRY', 1000, 'TRY', NULL, NULL, NULL, NULL, NULL, NULL, NULL),
    (4, '2026-08-12 00:00:00', 'Ofis Giderleri', 'KIRTASİYECİ', 'O-4', NULL, 300, 'TRY', 'Banka', NULL, NULL, 0, 'İPTAL', NULL, NULL),
    (5, '2026-09-01 00:00:00', 'Yemek', 'LOKANTA', 'Y-5', NULL, 50, 'EUR', 'Nakit', NULL, NULL, 0, 'AKTİF', NULL, NULL),
    (6, '2026-09-02 00:00:00', 'Yemek', 'TEST', 'T-6', NULL, 10, 'TRY', 'Nakit', NULL, NULL, 1, 'AKTİF', NULL, NULL);

INSERT INTO public.gider_odemeleri (id, gider_id, tarih, tutar, para_birimi, odeme_tipi, is_test) VALUES
    (1, 1, '2026-08-01', 1000, 'GBP', 'Nakit', 0),
    (2, 2, '2026-08-10', 2000, 'TRY', 'Nakit', 0),
    (3, 5, '2026-09-01', 50, 'EUR', 'Nakit', 0),
    (4, 6, '2026-09-02', 10, 'TRY', 'Nakit', 1);
