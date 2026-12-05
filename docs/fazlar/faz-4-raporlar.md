# Faz 4: Raporlar

**Durum (24.11.2026): yazılım tamam.** Program henüz canlıda değil; raporlar "bir ay" senaryosunun verisiyle elle hesaplanan değerlere karşı test edildi. Müşavirin 9. sorusu (paketin biçimi) beklenmeden Excel ile başlandı; cevap gelince paketin sayfaları değişir. Gerçek veriyle ilk aydan sonra raporlar kullanıcıyla gözden geçirilir.

Kaynak: [PLAN.md](../../PLAN.md) bölüm 4.1, 6.10, 9.

## 1. Amaç

Yönetim raporları ve müşavir paketi. Faz bitince yönetici ciroyu, kârlılığı, nakit durumunu ve stok değerini EUR ile görür; ana ekranda günün özetini bulur; müşavire her ay verilecek dökümleri tek adımda hazırlar.

## 2. Ön koşullar

- Faz 2 tamam ve program canlıda. Raporlar gerçek veriyle anlamlıdır; en az bir aylık kullanım önerilir.
- **Mali müşavir:**
  - Soru 9: firma ödemeleri ve aylık firma durumu dışında hangi dökümleri, hangi biçimde istiyor (müşavir paketi).
  - Soru 4: hesap planı ve kodlar (mizan müşavirin planıyla okunabilmeli).
- Faz 3 gerekmez. Pano telefonda da açılacağı için telefonlardan erişim çalışıyor olmalıdır.

## 3. İşler

Tutarlar EUR ile gösterilir; istenirse TL'ye çevrilir. Her rapor istenildiği an alınır.

### 3.1 Ortak altyapı

- [x] Rapor çatısı: tarih aralığı, para birimi (EUR / TRY), kırılım ve süzgeç seçimi (`server::reports`, `web::reports_page`). Her rapor aynı tablo biçimini (`ReportTable`) döndürür; arayüz ve Excel bu tablodan çizilir.
- [x] Excel'e aktarma: `rust_xlsxwriter` (`server::reports::excel`); ekrandaki tablonun aynısı, çok sayfalı dosya müşavir paketi için.
- [x] Yazdırma: tarayıcının yazdırma düzeni (print CSS, yatay A4; menü ve seçenekler gizlenir).
- [x] Rapor izinleri: maliyet ve kâr içeren raporlar izin ister. Ayrı bir `report.profit` yerine var olan `cost.view` ("maliyet ve kârı görme") kullanılır; çalışan rolünde yok.
- [x] Basit grafik bileşenleri (`web`): tablonun yanında yatay çubuk grafik.

### 3.2 Satış raporları

- [x] Ciro: EUR toplam ve para birimi bazında; ay, müşteri, ürün ve marka kırılımlı. (`turnover`; belge para birimi kırılımı da var; kalem tutarları faturanın yevmiye tutarından kuruşu kuruşuna dağıtılır.)
- [x] Müşteri yoğunlaşması: cironun müşterilere dağılımı. (`customer-concentration`: pay ve birikimli pay, ilk 5/10/20.)
- [x] En çok satan ürünler. (`top-products`: ciroya ya da adede göre.)

### 3.3 Kârlılık

- [x] Kâr/zarar: satışlar − satılan malın maliyeti − giderler. (`profit-loss`: gelir tablosu düzeninde, EUR ve TL.)
- [x] Brüt kâr marjı: ürün, müşteri ve marka bazında. (`gross-margin`; EUR kârı partinin EUR maliyetiyle, kurdan etkilenmez.)
- [x] Tahmini maliyetli açılış stoğundan yapılan satışların ayrı gösterilmesi (`lots.cost_is_estimated`). Açılış ve ödünç partileri "tahmini maliyetli" alt satırda.
- [x] Gider dağılımı: kategori bazında. (`expense-breakdown`: kategori, hesap ya da ay.)
- [x] Gider dökümü: gider dağılımındaki tutarların belgeleri. (`expense-detail`: dağılımdaki her satırın adı dökümü o satırın süzgeciyle açar; `category`, `account`; toplam dağılımdaki tutara eşit. Kişi bazında maaş `payroll.manage` izniyle.)
- [x] Personel maliyeti. (`personnel-cost`: maaş tahakkukları ve "personel maliyetine sayılır" işaretli gider kategorileri; başlangıçta sosyal sigorta primleri.)

### 3.4 Kur ve nakit

- [x] Kur farkı raporu: kambiyo kârı ve zararı, belge bazında. (`fx-differences`; belge, cari ya da ay.)
- [x] Nakit akışı: kasa ve banka giriş çıkışları. (`cash-flow`: hesap, ay ya da tür; açılış ve kapanış bakiyesiyle.)
- [x] Tahsilat projeksiyonu: vadeye göre, para birimi bazında. (`collection-forecast`: hafta ya da ay.)
- [x] Yaşlandırma: 0–30, 31–60, 61–90 ve 90+ gün dilimleri. (`aging` alacak, `payables-aging` borç; toplam açık kalemlere eşit.)

### 3.5 Stok raporları

- [x] Stok değeri: parti maliyetiyle, EUR ve TRY. (`stock-value`: gün itibarıyla; toplam 153 bakiyesine eşit.)
- [x] Stok devir hızı. (`stock-turnover`: varsayılan tanım dönemin satılan malın maliyeti ÷ (dönem başı + dönem sonu stok) / 2; gün cinsinden de.)
- [x] Ölü stok: uzun süredir hareket görmeyen ürünler. (`dead-stock`: 90/180/365 gündür çıkışı olmayan, elde stoğu olan ürünler; varsayılan 180.)

### 3.6 Muhasebe

- [x] Mizan: hesap bazında borç, alacak ve bakiye (TRY). (`trial-balance`: devir, dönem borç/alacak, bakiye; ana hesaplar alt hesaplarıyla.)
- [x] KDV dökümünün rapor çatısına alınması (Faz 2'de yazıldı): Excel ve yazdırma. (`vat-list`.)

### 3.7 Ana ekran panosu

- [x] Pano: bu ayın cirosu, vadesi geçen alacaklar, SKT'si yaklaşanlar, kritik stok, bugünkü kur, son yedeğin durumu. (`/api/v1/dashboard`; ana sayfanın üstündeki kutular.)
- [x] Yedek başarısızsa panoda kırmızı uyarı (PLAN.md 8.4). Yedek eskiyse (36 saat) ya da hiç yoksa kırmızı.
- [x] Panonun telefonda okunabilir olması (PLAN.md 5.2).
- [x] Panoda role göre içerik: çalışan kâr ve maliyet görmez.

### 3.8 Müşavir paketi

- [x] Aylık paket, TRY ile: firma bazında ödemeler ve aylık firma durumu (cari bakiyeler). (`/musavir-paketi`; `party-payments`, `party-balances`.)
- [x] Ek dökümler: fatura listesi, KDV listesi, alış ve ithalat listesi, gider listesi. (`invoice-list`, `vat-list`, `purchase-list`, `expense-list`; ayrıca mizan.)
- [x] Paketin tek adımda Excel olarak üretilmesi. Tek Excel, içindekiler sayfasıyla sekiz sayfa (`/api/v1/accountant-package?month=`).
- [x] Paket verildikten sonra dönem kilidi önerisi (Faz 2'deki kilit).
- [x] Aylık geri yükleme testine mizan ve parti bakiyesi karşılaştırmasının eklenmesi (PLAN.md 8.4). `dirhem-server check-totals` ve `deploy/pi/dirhem-geri-yukleme-testi` (en yeni yedeği geçici veritabanına açar, iki tarafın özetini karşılaştırır). Pi'de henüz çalıştırılmadı.

## 4. Kabul ölçütleri

- Bir ayın cirosu raporda, o ayın kesinleşmiş ve iptal edilmemiş faturalarının toplamına eşittir (EUR ve para birimi bazında).
- EUR ile alınıp EUR ile satılan bir ürünün brüt kârı, alış ve satış arasındaki kur değişiminden etkilenmez.
- Tahmini maliyetli partilerden yapılan satışlar kâr raporunda ayrı satırda görünür.
- Mizanda borç toplamı alacak toplamına eşittir.
- Stok değeri raporu, parti miktarı × parti maliyeti toplamına eşittir.
- Yaşlandırmadaki toplam, açık alacakların toplamına eşittir.
- Her rapor Excel'e aktarılır ve aktarılan dosyadaki toplamlar ekrandakiyle aynıdır.
- Çalışan rolü kâr ve maliyet raporlarını açamaz.
- Pano son yedeğin zamanını gösterir; yedek alınamadıysa kırmızı uyarı çıkar.
- Müşavir paketi tek adımda üretilir ve müşavirin istediği dökümleri içerir.

## 5. Testler

- **Rapor testleri:** "bir ay" senaryosunun verisi üzerinde her raporun toplamı elle hesaplanan değerle karşılaştırılır (PLAN.md 10, senaryo testi).
- **Tutarlılık:** ciro = fatura toplamı; mizan dengeli; stok değeri = parti toplamı; yaşlandırma toplamı = açık alacak.
- **Yetki:** `report.profit` izni olmayan kullanıcı kâr ve maliyet raporlarından reddedilir.
- **Excel:** aktarılan dosya açılır; satır sayısı ve toplamlar ekrandakiyle aynıdır.
- **Geri yükleme testi:** yedek test ortamına açılır; mizan toplamları ve parti bakiyeleri canlıyla aynıdır.

## 6. Riskler ve açık noktalar

- **Müşavir paketinin biçimi belli değil:** Müşavirin 9. cevabı gelene kadar kullanıcının söylediği içerikle (firma ödemeleri, aylık firma durumu) ve Excel biçimiyle başlanır.
- **EUR raporlar ikinci bir defter değildir:** Denge yalnızca TRY'de zorlanır (PLAN.md 4.1). TRY ile yapılan işlemlerin EUR karşılığı işlem günündeki kurla sabitlenir; EUR toplamlar bu yüzden TRY mizanın güncel kurla çevrilmiş haliyle birebir tutmaz. Raporlarda bu not düşülür.
- **Açılış maliyeti tahmini:** Geçişten sonraki ilk ayların kârlılığı tahmini maliyete dayanır.
- **Stok devir hızı ve ölü stok tanımları:** Planda hesap yöntemi ve eşik verilmemiş; yazılmadan önce kullanıcıyla netleştirilir.
- **Varsayılan tanımlar (kullanımda gözden geçirilecek):** stok devir hızı ve ölü stok tanımları yukarıda; kur farkı raporu maliyet iznine bağlı (kâr/zarar kalemi sayıldı); portföydeki çekler tahsilat projeksiyonuna girmez; borç yaşlandırması alış faturaları ve açılış kalemleriyle sınırlı (ithalat masrafları ve veresiye giderler belge olarak izlenmiyor).
- **Yedek uyarısının gecikmesi:** gece yedeği başarısız olursa panodaki kırmızı uyarı 36 saat dolunca çıkar. Yedek betiği hata dosyası yazarsa daha erken çıkabilir.
- **Az veri:** Geçişten hemen sonra raporlar yalnızca yeni dönemi kapsar. Geçmiş faturalar arşivdedir; maliyet bilgisi taşımaz.

## 7. Bu fazda yok

- Haftalık otomatik özet: Faz 3.
- Operasyonel listeler (ekstre, bakiye, vade, stok, SKT, matbu numara kontrolü, ödünç durumu): Faz 2.
- Dönem sonu kur değerlemesi, yıl sonu kapanışı: Faz 5.
- Amortisman ve bordro raporları: kapsam dışı (PLAN.md 12).
- Lot izleme raporu: Faz 6.
