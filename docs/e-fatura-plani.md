# KKTC e-Fatura planı

**Durum (15.12.2026): Beş aşamanın kodu yazıldı.** Maliye'nin test ortamında denendi: kesme, cevabı kaybolan gönderim, iptal, baskı ve gelen fatura çalıştı (bölüm 10). Gerçek ortam denenmedi; işletmenin başvurusu gerekir (bölüm 3). "e-Fatura kesmeyi aç" düğmesine basılana kadar fatura kesme sayfası değişmez.

Amaç: Kullanıcı bir satış faturasını isterse matbu forma, isterse e-Fatura olarak keser. Program e-Fatura'yı Maliye'nin sistemine kendisi gönderir.

## 1. Kaynaklar

Hepsi 15.12.2026'da okundu.

| Kaynak | Adres |
|---|---|
| Sıkça sorulan sorular | <https://efatura.maliye.gov.ct.tr/sss> |
| Tüzük (14.06.2021, A.E. 432; son değişiklik 26.05.2026, A.E. 468) | <https://efatura.maliye.gov.ct.tr/dokumanlar> |
| REST API kılavuzu | <https://efatura.maliye.gov.ct.tr/dokumanlar/api> |
| API şeması (okunan sürüm v2.6.1) | <https://efatura.maliye.gov.ct.tr/api/public/swagger-ui> |
| Yönlendirme kılavuzu ve taahhütname | <https://efatura.maliye.gov.ct.tr/dokumanlar> |
| Teknik destek | yazilim.destek@maliye.gov.ct.tr |

Site bir WebAssembly uygulamasıdır. Şema dosyası: `/api/public/openapi-mukellef`.

## 2. Programı etkileyen kurallar

"m." tüzüğün maddesidir.

| Kural | Dayanak | Programdaki sonucu |
|---|---|---|
| Yükümlü e-Fatura ile kâğıt fatura arasında seçim yapar. | m.5(3)(A), m.9(1) | Seçim her faturada yapılır. |
| 2025 cirosu 2 milyar TL ve üzeri olan işletmeye 31.05.2026'dan beri zorunludur. | m.5(3)(B) | Daha küçük işletmede isteğe bağlıdır. |
| Aynı satışa iki fatura kesilmez. | m.5(4) | Bir fatura ya matbudur ya e-Fatura'dır. |
| İki taraf da e-Fatura kullanıcısıysa fatura e-Fatura olur. | m.5(11) | Müşteri kartına "e-Fatura kullanıcısı" işareti gelir. Matbu seçilirse program uyarır. |
| Arıza için onaylı kâğıt fatura bulundurulur. | m.9(2) | Matbu fatura yolu aynen kalır. |
| Kendi programıyla bağlanan işletme Daire'ye başvurur; önce test ortamında dener. | m.13 | Bölüm 3. |
| Baskıda Daire amblemi, "Maliye Bakanlığı" ibaresi ve karekod bulunur. Kâğıt çıktıda imza ve kaşe zorunludur. | m.8(1)(E), m.19 | Yeni baskı şablonu. Daire şablonu onaylamadan gerçek ortam açılmaz. |
| Düzenleme saati ve dakikası yazılır. | m.8(3) | Bugün yalnız tarih tutuluyor. Saat gönderim anından gelir. |
| Kesilen e-Fatura değişmez, yalnız iptal edilir. | m.5(8), m.16 | Programın bugünkü kuralıyla aynı. |
| İptalin son günü, izleyen ayın 20'sidir. | m.16(2)(B), API 12.6 | Süre geçince program iptal ettirmez. |
| İade kâğıt borç ya da alacak fişiyle yapılabilir. | m.15(3) | API yalnız `SATIS` türünü kabul ediyor. İade kâğıtta kalır. |
| e-Fatura elektronik olarak saklanır. | m.17 | UBL (XML) dosyası programda ve gece yedeğinde durur. |

**API'nin kuralları:**

- **Giriş:** Keycloak, kullanıcı adı ve parola (`grant_type=password`). Hesap kişiye aittir.
- **Numara:** `VKN-YIL-SUBE-00000000001`. VKN 9 hane, şube kodu en çok 9 karakter, sıra 11 hane. Sıra her yıl 1'den başlar.
- **Doğrulama kodu:** UUIDv7'yi program üretir. Program bu türü zaten kullanıyor.
- **Tarih:** En çok 14 gün geriye gider. İleri tarih kabul edilmez.
- **Satıcı bilgisi:** Unvan, belge no ve belge tipi Daire'deki kayıtla harfi harfine aynı olur.
- **Tutarlar:** Sistem toplamları kendisi de hesaplar ve karşılaştırır. Yuvarlama kuralı `domain::invoice` ile aynıdır: satır satır, 2 basamak, yarım yukarı.
- **Fiyat:** Sıfır fiyatlı satır reddedilir. Bedelsiz mal %100 iskontolu satırla yazılabilir (test ortamında denendi, kabul edildi).
- **Pul:** Her fatura için ücret alınır. Bakiye yetmezse fatura reddedilir.

## 3. Başvuru (işletme yapar)

Bu iş kodu beklemez. Gerçek ortamın açılma günü buna bağlıdır; Daire'nin cevap süresi bilinmiyor.

1. Taahhütname indirilir, doldurulur ve imzalanır. E-posta ve cep telefonu eksiksiz yazılır.
2. Yetki belgesi ve kimlik fotokopisi eklenir.
3. Başvuru Gelir ve Vergi Dairesi'ne elden yapılır: 3. kat, 307–308 numaralı odalar.
4. Başvuruda "kendi programımızla bağlanacağız (doğrudan entegrasyon)" denir.
5. Daire test ortamının şifresini gönderir.
6. Program test ortamına deneme faturası gönderir. Baskı örneği Daire'ye onaya verilir.
7. Daire onaylar ve gerçek ortamın şifresini gönderir.
8. İşletme portaldan pul satın alır.

## 4. Tasarım kararları

### 4.1 Kullanıcı ne görür

- **Fatura kesme:** "Kes" bölümünde iki seçenek çıkar: **Matbu form** ve **e-Fatura**. e-Fatura seçilince matbu no alanı kalkar; pul ücreti ve kalan bakiye görünür.
- **Varsayılan seçim:** Müşteri kartından gelir. İşaret yoksa matbu formdur.
- **e-Fatura kurulmadıysa** sayfa bugünkü gibi kalır.
- **Kesilmiş e-Fatura:** e-Fatura numarası, durum, "PDF", "Doğrulama bağlantısını paylaş" ve son iptal günü görünür.
- **Kalem sınırı:** 15 kalem sınırı matbu form içindir. e-Fatura'da uygulanmaz.

### 4.2 Gönderme sırası

En büyük risk şudur: fatura Maliye'de kesilir, ama programda kesilmez ya da tersi olur. Sıra bunu önler:

1. Program bütün denetimleri yapar: stok, dönem kilidi, VKN, 14 gün, sıfır fiyat, saat.
2. Numarayı, doğrulama kodunu ve gönderilecek metni ayrı bir işlemle kaydeder. Elektrik kesilse bile deneme kaydı kalır.
3. Stok, yevmiye ve fatura kaydını hazırlar, ama henüz kesinleştirmez.
4. Faturayı gönderir (en çok 20 saniye).
5. Sonuca göre davranır:

| Sonuç | Program ne yapar | Kullanıcı ne görür |
|---|---|---|
| Kabul edildi | Kaydı kesinleştirir, UBL dosyasını indirir. | "e-Fatura kesildi." |
| Reddedildi | Her şeyi geri alır. Fatura taslak kalır, numara harcanmaz. | Nedeni ve düzeltme düğmesi. |
| Bağlantı hiç kurulamadı | Her şeyi geri alır. | "Maliye'ye ulaşılamadı." Seçenekler: yeniden dene, matbu forma kes. |
| Gönderildi, cevap gelmedi | Kaydı kesinleştirir, "Onay bekliyor" durumuna alır. | Program aynı numara ve kodla kendisi yeniden dener. |

Aynı kodla yeniden gönderme güvenlidir: sistem ikinci kaydı açmaz, "zaten kullanılmış" der. Program o zaman faturayı koduyla sorgular ve durumu tamamlar.

"Onay bekliyor" durumundaki faturanın PDF'i verilmez; ana sayfada uyarı çıkar.

### 4.3 İptal

1. Program önce kendi koşullarını denetler: tahsilat eşlemesi, dönem kilidi, iptal süresi.
2. Sonra Maliye'de iptal eder. "Zaten iptal edilmiş" cevabı başarı sayılır.
3. En son kendi kaydını iptal eder: stok döner, ters yevmiye yazılır.

Maliye'ye ulaşılamazsa programda da iptal edilmez.

### 4.4 Numara ve şube

Program için ayrı bir şube kodu açılır (örnek: `DIRHEM`). Portaldan elle kesilen fatura başka şube kodu kullanır. Böylece iki taraf aynı sıra numarasını almaz.

Programın kendi numarası (`KM-2026-00236`) iç numara olarak kalır. Müşteriye giden belgede e-Fatura numarası yazılır.

### 4.5 Şifre

- Şifre arayüzden girilir. Sonra gösterilmez, yalnız değiştirilir.
- Veritabanında şifreli durur. Anahtar ayrı bir dizindedir ve gece yedeğine girmez. `files` dizini yedeğe girdiği için anahtar oraya konmaz. Yedek başka makineye kurulursa şifre yeniden girilir.
- Bağlantı `curl` ile kurulur (`rates.rs` ile aynı yol). Şifre ve token komut satırına değil standart girdiye yazılır; süreç listesinde görünmez.
- Günlüğe şifre ve token yazılmaz.
- Yeni izin: `invoice.e_invoice`. Taahhütnamenin 4. maddesi hesabın yetkisiz kişilerce kullanılmasını yasaklar. Her gönderimin kullanıcısı geçmişe yazılır.

### 4.6 Test ortamı

Test ortamı satışta seçilen bir kip değildir. Ayarlar sayfasında **"Deneme faturası gönder"** düğmesi olur. Seçilen faturanın kopyası test ortamına gider; stok ve muhasebe değişmez. Böylece gerçek satış yanlışlıkla test ortamına kesilmez.

### 4.7 Veri modeli (göç 0045)

- `sales_invoices.kind`: `printed` (varsayılan) ya da `e_invoice`. "Kesilmiş faturada matbu no zorunlu" kısıtı yalnız `printed` için geçerli olur.
- `e_invoices`: fatura, doğrulama kodu (tekil), e-Fatura no (tekil), durum, gönderilen metin, gönderim ve iptal zamanı, pul ücreti, son hata.
- `e_invoice_accounts`: ortam başına bir hesap (gerçek, test). Kullanıcı adı, şifreli parola, VKN, şube, Daire'den alınan unvan, belge no ve belge tipi, kod listeleri, pul durumu.
- `e_invoice_emblem`: baskıdaki Daire amblemi. Maliye'nin sitesinden bir kez indirilir.
- `parties.is_e_invoice_user`.
- Numara: kesilmiş ve bekleyen faturaların en büyük sırasının bir fazlası. Maliye "numara kullanılmış" derse program Maliye'deki son sırayı `document_series`'e yazar ve oradan devam eder.

Matbu numarayı kullanan yerler gözden geçirilir: matbu numara boşlukları, teslim listesi, arama, ödeme eşleme, ekstre, müşavir paketi, Excel aktarımı. Yeni fatura türü bu listelerde e-Fatura numarasıyla görünür.

## 5. İşler

Kod bu iki yerdedir: `crates/server/src/e_invoice/` ve `crates/domain/src/e_invoice.rs`. Testlerin sahte sunucusu: `crates/server/tests/common/ministry.rs` ve `e2e/maliye.cjs`.

### Aşama 1: Bağlantı ve deneme

- [x] `server::e_invoice::client`: giriş, mükellef, şubeler, pul, fatura gönderme, sorgulama, iptal, UBL. Testte sahte sunucu.
- [x] `domain::e_invoice`: faturadan API metnine çevirme. Toplamların API formülüyle eşitliği özellik testiyle denetlenir.
- [x] Ayarlar → "e-Fatura" sayfası: hesap, "Bağlantıyı dene", satıcı bilgisinin Daire'den alınması, şube seçimi ya da açılması, pul bakiyesi.
- [x] "Deneme faturası gönder".
- [x] Kod listeleri "Bağlantıyı dene" ile okunur: vergi (KDV kodu), birim (`C62` adet), para birimi. Program en uygun kodu önerir, kullanıcı değiştirebilir.
- [x] Maliye'nin test ortamında deneme: TL, EUR, USD, iskontolu, %0 KDV'li ve bedelsiz satırlı fatura. Hepsi kabul edildi (15.12.2026).

### Aşama 2: Baskı

- [x] Typst şablonu: amblem, "Maliye Bakanlığı", karekod, VKN ve sicil no, saat, e-Fatura no, doğrulama kodu, imza ve kaşe yeri. Çok kalemde ikinci sayfa.
- [x] Örnek PDF'ler: TL, dövizli, iskontolu, çok sayfalı. `dirhem-print-sample` üretir.
- [ ] Örneklerin Daire'ye onaya verilmesi (işletme yapar).

### Aşama 3: Kesme

- [x] Göç 0045 ve `post_invoice`'in gönderme sırasına göre bölünmesi (4.2).
- [x] Arka planda yeniden deneme. Göndermeden önce saat denetimi: program saatini Maliye sunucusunun `Date` başlığıyla karşılaştırır (Pi'de RTC pili yok).
- [x] Kes bölümündeki seçim, müşteri kartındaki işaret, hata metinleri, yardım metinleri.
- [x] Ana sayfa uyarıları: onay bekleyen fatura, azalan pul bakiyesi.
- [x] Matbu numara kullanan listelerin uyarlanması.

### Aşama 4: İptal

- [x] Maliye'de iptal, son iptal gününün gösterilmesi, "düzelterek yeniden kes" (14 günden eski tarihte bugünün tarihi önerilir).

### Aşama 5: Gelen faturalar

e-Fatura kesmek için gerekmez; yalnız Aşama 1'e dayanır. Maliye hesabı yazılıp denenince çalışır, "e-Fatura kesmeyi aç" gerekmez.

**Akış:** Program gelen faturaları indirir ve "Gelen e-Faturalar" sayfasında listeler (`/gelen-faturalar`; bağlantısı menüde "Alış" altında, alış listesinde ve ana sayfa uyarısındadır; kayıt bekleyen fatura sayısı menüde rozet olarak görünür). Kullanıcı her fatura için bir yol seçer: alış, masraf ya da "Kaydetme" (nedeniyle). Program hiçbir faturayı kendiliğinden kaydetmez.

- [x] **İndirme:** 6 saatte bir çalışan iş (sunucu açılınca bir kez de hemen) ve "Şimdi denetle" düğmesi. `gelen-faturalar` listesi `sort=olusturmaTarihi&direction=Descending` ile okunur; geriye tarihli fatura böyle kaçmaz. Her denetim son 55 güne bakar. Ayrıntı ve UBL, doğrulama koduyla açık servisten alınır.
- [x] **Saklama:** `incoming_e_invoices` (doğrulama kodu tekil, fatura no, tedarikçi VKN'si, tutarlar, ayrıntı, UBL, bağlı alış). Bağlı masraf fişleri `incoming_e_invoice_expenses` tablosundadır. UBL ek dosyada değil bu tablodadır (m.17 adımıza kesilen faturayı da kapsar).
- [x] **Tedarikçi eşleme:** VKN ile. Bulunmazsa kullanıcı var olan tedarikçiyi seçer ya da faturadaki bilgiyle kart açar. Kartın vergi no'su boşsa VKN yazılır; başka bir no varsa kayıt reddedilir.
- [x] **Satır eşleme:** `supplier_items` (tedarikçi, tedarikçinin ürün kodu ya da satır adı; ürün ve bir birimdeki adet ya da gider kategorisi). İlk faturada kullanıcı seçer, sonraki faturada program doldurur. Eşi bilinmeyen satırda tedarikçinin kodu Dirhem'deki bir ürünün koduyla aynıysa program o ürünü önerir ve "kod aynı, kontrol edin" yazar. Aynı koda iki ürün uyarsa önermez.
- [x] **Alış:** Taslak yok; form faturanın kendisidir ve "Alışı kaydet" tek işlemde kesinleştirir. SKT ve lot API'de yok; kullanıcı yazar. Bir satır birden çok SKT'ye bölünebilir.
- [x] **Karışık fatura:** Mal ile nakliye aynı faturadaysa mal alışa, hizmet satırı masraf fişine yazılır.
- [x] **Tutarlar faturadan alınır, yeniden hesaplanmaz.** Adet çevirisi ve iskonto yalnız birim maliyeti değiştirir. Kayıtların toplamı e-Fatura'nın toplamıdır; bölünen satırın kuruşu son parçaya değil, en büyük kalana göre dağılır.
- [x] **Masraf:** Kategori seçilir. Masraf fişinde tek KDV oranı var; her kategori ve oran için bir fiş kesilir. Veresiye ya da peşin olabilir.
- [x] **Çift kayıt:** Aynı numara ya da aynı tarih ve toplam varsa program "Bu fatura zaten kayıtlı olabilir" der. Kullanıcı o kayda bağlar ya da ayrı fatura olduğunu işaretler.
- [x] **Tedarikçinin iptali:** Kaydedilmiş fatura Maliye'de iptal edilirse ana sayfada uyarı çıkar; alışı ya da masrafı kullanıcı iptal eder. 55 günlük pencere, iptalin son gününü (izleyen ayın 20'si) kapsar.

Sınırlar: Tedarikçi işletmenin VKN'sini yazmadıysa fatura listede görünmez. Yurt dışı alışları ve kâğıt faturalar elle girilir. Sistemde kabul ya da ret işlemi yoktur.

## 6. Kabul ölçütleri

- Test ortamı TL, EUR, iskontolu ve %0 KDV'li faturayı kabul eder.
- Gönderim herhangi bir anda kesilirse program ile Maliye aynı sonuca gelir. Test her adımda bağlantıyı keser.
- Reddedilen fatura stok, yevmiye ve numara serisinde iz bırakmaz.
- Matbu fatura kesme akışı değişmez; bugünkü testler aynen geçer.
- Karekod telefonda doğrulama sayfasını açar.
- Yedekte, günlükte ve süreç listesinde şifre bulunmaz.

## 7. Açık sorular

Hiçbiri Aşama 1'i bekletmez.

**Gelir ve Vergi Dairesi'ne (başvuruda sorulur):**

1. Müşteri de e-Fatura kullanıyorsa ona kâğıt fatura kesebilir miyiz? (Varsayılan: hayır, program uyarır.)
2. VKN'si olmayan müşteriye e-Fatura kesebilir miyiz? (Varsayılan: evet; API müşteri VKN'sini zorunlu tutmuyor.)
3. KDV oranı %0 olan satırda muafiyet kodu gerekir mi?
4. Karekoda ne yazılır? Doğrulama sayfasının adresi yeter mi? Örnek baskı var mı?
5. Müşteri de e-Fatura kullanıyorsa iptali onaylaması gerekir mi? Tüzükte var (m.16), sistemde onay ekranı yok.
6. Program için ayrı bir şube kodu açabilir miyiz?
7. Çalışanlar faturayı programdan tek hesapla kesebilir mi, yoksa her biri ayrı yetkili mi olmalı?
8. Fatura başına pul ücreti ne kadar?

**Müşavire:**

1. Dövizli e-Fatura'da hangi kuru yazalım? ([Uyum belgesindeki](kktc-tekduzen-uyumu.md) 6. soruyla aynı. Varsayılan: programın bugünkü kuru.)
2. Pul yüklemesini hangi gidere yazalım? (Varsayılan: "Vergi, resim ve harçlar".)
3. Gelen dövizli e-Fatura'da tedarikçinin yazdığı kuru mu, kendi kurumuzu mu kullanalım? (Varsayılan: programın bugünkü kuru; fark gösterilir.)

## 8. Riskler

- **API değişebilir.** Okunan sürüm v2.6.1. Program hataları metne göre değil `kod` alanına göre ayırır; kılavuz bu kodların değişmeyeceğini söylüyor.
- **Şablon onayı gecikebilir.** Bu yüzden baskı Aşama 2'dedir.
- **Müşterilerin VKN'si eksik olabilir.** VKN'siz fatura müşterinin "Gelen Faturalar" listesinde görünmez. Müşteri kartı 9 haneyi denetler.
- **Maliye sistemi kapanabilir.** O gün matbu fatura kesilir.

## 9. Bu planda yok

- Elektronik borç ve alacak fişi: API'de yok.
- Pul satın alma: portaldan yapılır; program bağlantıyı gösterir.
- Geçmiş faturaların e-Fatura'ya çevrilmesi: 14 günden eski tarih kabul edilmiyor.

## 10. Test ortamında öğrenilenler (15.12.2026)

- **Kodlar doğru:** KDV `0002`, adet `C62`. Para birimleri: TRY, EUR, USD, GBP.
- **Belge no şarttır.** Maliye'deki mükellef kaydında belge no ya da belge tipi boşsa API fatura kabul etmez. Alan boş bırakılınca da, faturaya elle bir numara yazılınca da ret gelir. Ayar sayfası eksik olanı söyler; işletme eksiği Vergi Dairesi'ne yazdırır. **Başvuruda bu kaydı da denetletin.**
- **Doğrulama kodu UUIDv7 olmalıdır.** Program bunu üretiyor.
- **Tutarlar:** Maliye'nin sakladığı toplamlar programınkiyle aynıdır (iskontolu ve üç ondalıklı fiyatlarda da). `malHizmetTutari` iskontodan önceki tutardır.
- **Çakışan numara:** Maliye ret döndürür. Program sırayı düzeltir ve kullanıcıdan yeniden kesmesini ister.
- **Kaybolan cevap:** Program faturayı doğrulama koduyla bulur ve kesilmiş sayar.
- **İptal:** İkinci iptal `FATURA_ZATEN_IPTAL` döndürür; program bunu başarı sayar. İptal pulu geri vermez.
- **Gelen fatura:** Yeni fatura hemen listeye düşer. Tedarikçinin iptali bir sonraki denetimde görülür.
- **Hesapta birden çok mükellef olabilir.** Program seçtirir, kendisi seçmez.
- **Ücret:** Test ortamında fatura başına 5 TL. Gerçek ortamın ücreti ayar sayfasında görünür.

Denenmedi: 14 günden eski tarih, biten pul, süresi geçen iptal. Bunlar sahte Maliye'yle sınanıyor.
