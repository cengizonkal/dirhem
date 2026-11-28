# Faz 2: Ofis işlemleri ve geçiş

**Durum (24.11.2026): yazılım tamam, geçiş bekliyor.** Satış, alış ve ithalat, tahsilat ve ödeme, çek, kasa-banka, gider ve personel, sayım, açılış, ay sonu ekranları ve hesap kuralları hazır; birim, entegrasyon, "bir ay" senaryosu ve uçtan uca testleri geçiyor. Açık kalanlar: iade faturası (müşavirin 5. cevabı), ödünç mal (6. cevap) ve Pi'de prova ile canlıya geçiş (3.14, [gecis-el-kitabi.md](../gecis-el-kitabi.md)). Müşavirin cevapları gelmeden ayar ve varsayılanla ilerlendi (bkz. bölüm 6).

Kaynak: [PLAN.md](../../PLAN.md) bölüm 4.4, 6.1–6.9, 9, 10.

## 1. Amaç

Program mevcut programın yerini alır (MVP). Faz bitince kullanıcı fatura keser ve matbu forma basar, alış ve ithalat girer, tahsilat ve ödeme işler, stoğu sayar, gider ve maaşları kaydeder. Eski veriler aktarılmış, canlıya geçilmiştir.

## 2. Ön koşullar

- Faz 1 tamam: kartlar, kur tablosu, yetkiler, denetim izi, muhasebeleştirme çatısı.
- **Mali müşavir. Başlamadan önce cevabı gerekenler** (PLAN.md 11):
  - Soru 1: TCMB'nin hangi kuru, hangi günün kuru.
  - Soru 2: kur farkı nasıl kaydedilir, kur farkı faturası gerekir mi.
  - Soru 3: ithalatta ödenen KDV indirilebilir mi; KDV beyannamesi için hangi döküm gerekir.
- **Mali müşavir. İlgili iş paketinden önce cevabı gerekenler:**
  - Soru 5 (iade): iptal ve iade kuralı (3.3).
  - Soru 6 (ödünç mal): ödüncün muhasebe kaydı (3.8).
  - Soru 7 (hediye, kongre destekleri): gider kategorilerinin hesapları (3.9).
  - Soru 8 (ithalat maliyeti): hangi masraflar maliyete girer (3.5).
  - Soru 4 (hesap planı): cevap gelmediyse başlangıç planıyla devam edilir.
- **Canlıya geçmeden önce gerekenler** (geliştirmeyi durdurmaz):
  - Mevcut programın verileri: `documents/` altındaki dört dosya. Ek çıktı beklenmiyor; eksik kalanlar elle girilir (PLAN.md 13.2).
  - RTC pili takılı; NVMe SSD ve UPS tercihen takılı.
  - Ofis dışı yedek çalışıyor (Faz 0).
  - Müşterilerin adresleri ve eldeki vergi numaraları.

## 3. İşler

### 3.1 Satış faturası: çekirdek

- [x] Taslak fatura: oluşturma, düzenleme, silme. Kimlik arayüzde üretilir; aynı istek iki kez gelirse tek fatura oluşur (`server::sales`).
- [x] Kesinleştirme, tek transaction: program numarası (`document_series`), matbu numara, parti eşlemesi, stok hareketleri, yevmiye fişi, denetim izi (`server::sales`, `server::ledger`). Reddedilen kesinleştirme numara harcamaz.
- [x] Program numarasının mevcut numaralamadan devam etmesi (`KM-yıl-sıra`): geçiş aracı ya da `PUT /api/v1/opening/series`.
- [x] Vadenin müşteri kartındaki vade gününden hesaplanması; faturada değiştirilebilmesi.
- [x] Kurun fatura tarihindeki günlük kurdan gelmesi (kur türü ve gün kuralı ayardan); TRY ve EUR karşılıklarının belgede saklanması.
- [x] Stok yetmezse kesinleştirmenin reddi (yönetici izni yoksa); hata mesajı hangi üründe kaç adet eksik olduğunu söyler.
- [x] SKT'si geçmiş partiden satışın reddi (`server`, `domain`): FEFO geçmiş partiyi seçmez, elle seçilirse reddedilir.
- [x] Bir faturada en çok 15 kalem (`company_settings.invoice_max_lines`); aşan satış ikinci faturayla sürer.

### 3.2 Satış ekranı

- [x] Müşteri seçimi: para birimi, vade ve iskonto karttan gelir, değiştirilebilir (`web`).
- [x] Ürün arama (ad ya da kod) ve çoklu seçim: listede birden fazla ürün işaretlenip tek seferde eklenir.
- [x] Satır editörü: miktar (adet), fiyat, iskonto %, KDV oranı (üründen gelir); klavyeyle hızlı giriş.
- [x] Fiyat önerisi: anlaşmalı fiyat → son fatura fiyatı (tarihiyle) → liste fiyatı; fiyat geçmişine tek tıkla erişim.
- [x] Parti önerisi (FEFO) ve bölme; kullanıcı başka parti seçebilir.
- [x] Toplamlar: net, iskonto, KDV (oran bazında), genel toplam; TRY karşılığı.
- [x] Kalem sayacı: 15'e yaklaşınca ve aşınca uyarı.
- [x] Anlaşmalı fiyat: bir fiyatı "anlaşmalı" olarak sabitleme (`customer_prices`).
- [x] Müşteri fiyat listesi ekranı: bir müşterinin tüm ürün fiyatları bir arada.
- [x] Fatura listesi: tarih, müşteri, durum ve numaraya göre süzme. Genel aramaya fatura ve matbu numarası eklenir.

### 3.3 İptal, yeniden kesme ve iade

- [x] Fatura iptali: neden zorunlu; stok aynı partilere geri döner; ters yevmiye fişi; yalnızca yönetici (`invoice.cancel`). Tahsilat eşlenmiş fatura önce eşleştirme geri alınmadan iptal edilmez.
- [x] "İptal et ve düzelterek yeniden kes": iptal edilen faturanın kopyası taslak olarak açılır (`sales_invoices.replaces_id`).
- [x] Dönem kilidi: yönetici kilit tarihini belirler (`PUT /api/v1/settings/period-lock`, `period.lock`); kilitli döneme kayıt atılamaz (`company_settings.period_lock_date`; veritabanı da denetler).
- [x] Kilitli dönemdeki faturanın iptal edilememesi.
- [ ] İade faturası: kilitli dönem ve kısmi iade için. Kural müşavirin 5. cevabına göre kesinleşir; bkz. bölüm 6.

### 3.4 Matbu forma baskı

- [x] Yazıyla tutar: "bin elli Euro"; EUR, TRY, USD; kuruşlu ve sıfırlı tutarlar (`domain::words`, Faz 0).
- [x] Fatura PDF'i: A4, iki yarıya aynı içerik (`GET /api/v1/sales-invoices/{id}/pdf`, `crates/print`).
- [x] Karışık KDV oranlı faturada KDV satırının her oran için ayrı yazılması.
- [x] Baskı düzeni ayarları: kenar boşlukları, ikinci yarının başlangıcı, satır ve sütun ölçüleri (`print_layouts`; "Baskı denemesi" sayfasında). Örnek PDF'ler ve kesilen faturalar kayıtlı düzenle basılır.
- [x] Matbu numara: program sıradaki numarayı önerir (eski arşivin en büyüğü dahil); kullanıcı yazıcıdaki formla aynı olduğunu onaylar; numara tekrar edemez.
- [x] Boşa giden form: numara ve neden kaydı (`void_forms`; "Matbu formlar").
- [x] Matbu numara kontrol raporu: tekrarlar ve açıklanmayan boşluklar ("Matbu formlar"; boşluğa tıklayınca boşa giden form olarak kaydedilir).

### 3.5 Alış ve ithalat

- [x] Yerel alış faturası (KKTC): tedarikçi, fatura no, tarih, para birimi; kalemlerde ürün, miktar, birim fiyat, KDV, SKT. Her kalem bir parti oluşturur (`purchase_invoices`, `purchase_invoice_lines`, `purchase_line_lots`, `lots`). (`server::purchases`).
- [x] Kutuyla giriş: "5 kutu × 100" yazılınca adede çevrilir (`products.units_per_box`).
- [x] Alışta girilen KDV oranı karttakinden farklıysa uyarı ve kartı güncelleme önerisi.
- [x] Belge eki: faturanın fotoğrafı ya da PDF'i (`attachments`). Sunucu tamam (`/api/v1/attachments`, dosyalar `DIRHEM_FILES_DIR`'de, gece yedeğine girer); ekran kaldı.
- [x] İthalat dosyası (yurt dışı ve Türkiye): dosya, tedarikçi faturası, durumlar (açık → ödendi → mal geldi → kapandı) (`import_files`). (`server::imports`).
- [x] Ön ödeme: ödeme mal gelmeden yapılır (159 Verilen Sipariş Avansları); mal gelince stok girer ve avans kapanır. Avansın defter değeriyle kapanır, fark 646/656 (müşavire sorulacak: bkz. bölüm 6).
- [x] İthalat masrafları: kalem kalem (navlun, gümrük, nakliye, gümrükçü hizmet bedeli) ya da tek toplam satır; farklı para biriminde olabilir (`import_costs`). Mal gelmeden girilen masraf taslak kalır, mal girişinde dağıtılır.
- [x] Masraf dağıtımı: değere göre (varsayılan) ya da miktara göre; toplam masrafa kuruşu kuruşuna eşit (`domain`, `import_cost_allocations`). En büyük küsurat yöntemi (`domain::distribution`).
- [x] Parti maliyeti = mal bedeli + dağıtılan masraf payı; TRY, EUR ve alış para biriminde.
- [x] Masraf sonradan gelirse dosyanın yeniden hesaplanması; satılmamış partilerin maliyetinin güncellenmesi. Satılmamış kısmın payı partiye (153), satılmış kısmınki satılan malın maliyetine (621) gider.
- [ ] Alış iadesi ve alış iptali. İptal tamam (partilerden çıkış yoksa); iade faturası kuralı domain'de hazır, belge akışı kaldı (iade faturasıyla birlikte, müşavirin 5. cevabı).
- [x] Muhasebeleştirme kuralları: ithalat (avans, mal girişi, masraflar), alış iadesi (`domain`).

### 3.6 Tahsilat, ödeme ve çek

- [x] Tahsilat ve tediye fişi: havale/EFT, nakit, çek; EUR, TRY, USD (`payments`). (`server::payments`, `server::cheques`).
- [x] Farklı para biriminde ödeme (ör. EUR fatura TL ile): çevirme kuru fişe elle yazılır. (`server::payments`, `server::cheques`).
- [x] Belge eşleştirme: ödemenin kapattığı faturalar; kısmi ödeme; kur farkı eşleştirme sırasında hesaplanır (646 / 656) (`payment_allocations`). (`server::payments`, `server::cheques`).
- [x] Eşleştirmenin geri alınması: satır silinmez, geri alındı olarak işaretlenir. (`server::payments`, `server::cheques`).
- [x] Alınan çek: çek no, banka, keşideci, vade, tutar, para birimi (`cheques`). (`server::payments`, `server::cheques`).
- [x] Çek durumları: portföyde → tahsil edildi | tedarikçiye ciro edildi | karşılıksız çıktı / iade edildi. Karşılıksız çıkınca müşterinin borcu geri açılır. (`server::payments`, `server::cheques`).
- [x] Muhasebeleştirme kuralları: çekle tahsilat (101), çekin tahsili, ciro, karşılıksız çek (`domain`).
- [x] Vade takibi: vadesi gelen ve geçen alacaklar ve borçlar, para birimi bazında; vadesi yaklaşan çekler. (`server::payments`, `server::cheques`).
- [x] Cari ekstre: para birimi bazında, devir bakiyeli; PDF ("Vade ve bakiyeler → Cari ekstresi"; PDF düz A4, çok sayfalı). Eşleştirme ve geri alınması ekstreye girmez (bakiyeyi değiştirmez).
- [x] Bakiye listesi: para birimi bazında; toplam güncel kurla EUR karşılığı. (`server::payments`, `server::cheques`).

### 3.7 Kasa ve banka

- [x] Kasa ve banka hareket listesi. (`server::cash`).
- [x] Virman: hesaplar arası aktarım (`money_transfers`). (`server::cash`).
- [x] Döviz bozdurma: tek işlem; kur farkı kendiliğinden oluşur. (`server::cash`).
- [x] İşletme sahibinin kasadan aldığı ve koyduğu para; gider sayılmaz (`owner_movements`). (`server::cash`).

### 3.8 Ödünç mal ve stoğu bekleyen satış

- [x] Stoğu bekleyen satış: yönetici izniyle, nedenle; satırın stoksuz kısmı listede bekler (`pending_sale_lines`, izin `stock.pending_sale`).
- [x] Bekleyen satırın gelen mala eşlenmesi (alış, ödünç ya da üretimle gelince). Partiye eşleme ve maliyet (621/153) tamam (`/api/v1/pending-sales`).
- [ ] Ödünç giriş: firma, ürün, miktar, SKT; mal stoğa girer, firmaya miktar bazında borç oluşur (`stock_loans`, `stock_loan_lines`). Müşavirin 6. cevabını bekliyor.
- [ ] Ödünç kapanışı: aynı maldan geri verme ya da faturaya dönüşme (`stock_loan_settlements`). Müşavirin 6. cevabını bekliyor.
- [ ] Ödünç maliyeti: parti son alış maliyetiyle geçici değerlenir; kapanışta gerçek maliyetle düzeltilir. Muhasebe kaydı müşavirin 6. cevabına göre. Müşavirin 6. cevabını bekliyor.
- [x] Stoğu bekleyen satışlar listesi ("Bekleyen satışlar"). Ödünç durumu listesi ödünçle birlikte (müşavirin 6. cevabı).

### 3.9 Gider ve personel

- [x] Gider kategorileri ve hesap eşlemeleri: kira, elektrik, su, yemek, ofis, araç, tamir ve bakım, müşterilere verilen hediyeler, kongre destekleri, banka masrafları (`expense_categories`, yeni göç). Göç 0017; varsayılan 631/632, ayarlardan değişir.
- [x] Masraf fişi: kategori, tutar, para birimi, KDV, ödeme şekli (peşin ya da veresiye), belge numarası, ek (`expenses`). (`server::expenses`, `server::payroll`; izin `payroll.manage`).
- [x] Hediye: stoktan bedelsiz çıkış; kime verildiği yazılır; maliyeti hediye giderine gider (`stock_issues`). (`server::stock_ops`).
- [x] İmha: SKT'si geçmiş partinin stoktan çıkarılması (`stock_issues`). (`server::stock_ops`).
- [x] Personel kartı: ad soyad, kimlik no, telefon, işe giriş, görev, net maaş (TL), IBAN (`parties`, `employee_details`). (`server::expenses`, `server::payroll`; izin `payroll.manage`).
- [x] Aylık maaş tahakkuku: net maaş personelin alacağına yazılır; prim ve fazla mesai elle eklenir (`payroll_accruals`). (`server::expenses`, `server::payroll`; izin `payroll.manage`).
- [x] Maaş ödemesi (kasadan ya da bankadan) ve personel ekstresi. (`server::expenses`, `server::payroll`; izin `payroll.manage`).
- [x] Sosyal sigorta ve vergi ödemelerinin gider olarak işlenmesi: "Sosyal sigorta primleri" ve "Vergi, resim ve harçlar" gider kategorileriyle masraf fişi (`server::expenses`).
- [x] Muhasebeleştirme kuralları: masraf, hediye, imha, maaş tahakkuku ve ödemesi (`domain`).

### 3.10 Stok

- [x] Stok listesi: parti bazında, SKT ile; kritik stok (ana sayfada kritik seviyenin altındaki ürünler).
- [x] SKT uyarıları: SKT'sine 6 ay ve 3 ay kalan partiler; eşikler ayardan (`company_settings.expiry_warn_days`). Stok ekranında ve ana sayfada.
- [x] Stok sayımı (bilgisayarda): ürün ve SKT bazında; fark çıkarsa düzeltme hareketi ve 197 / 397 kaydı (`stock_counts`, `stock_count_lines`). (`server::stock_ops`).
- [x] Muhasebeleştirme kuralı: sayım farkı (`domain`).

### 3.11 Ay sonu

- [x] KDV dökümü: hesaplanan ve indirilecek KDV, oran bazında ("KDV dökümü"; yevmiyedeki 391/191 ile tutar).
- [x] Dönem kilidinin ay sonu akışına bağlanması: müşavire veri verildikten sonra kilit ("KDV dökümü" sayfasında, `period.lock` izni).

### 3.12 Geçiş: araç

- [x] `crates/migrate-legacy`: komut satırı aracı. İlk adım: mevcut dört dosyayı okuyup sorunlu satırları raporlar (PLAN.md 14.10).
- [x] Temizlik listesi: kodsuz ürünler, eksi stoklu ürünler, "toplu stok" kalemi, tekrar eden ürün adları, yazım hataları, test faturaları, boş müşteri bilgileri.
- [x] Ürün aktarımı: kodsuz ürünlere kod verilir; para birimi ve KDV oranı eşlenir.
- [ ] Müşteri ve tedarikçi aktarımı; adreslerin ve eldeki vergi numaralarının girilmesi. Aktarım tamam (tedarikçiler 27.11.2026'dan beri eski programın yedeğinden); adresler ve vergi numaraları kullanıcıdan (Cariler ekranı).
- [x] Geçmiş faturaların arşive aktarımı: 13 aylık, salt okunur; kalem fiyatları geldiyse onlarla (`legacy_invoices`, `legacy_invoice_lines`). "Satış → Eski faturalar" ekranında, cari kartından ve genel aramadan (eski numara, matbu numara) açılır.
- [x] Geçmiş kalem fiyatlarından müşteri fiyatlarının beslenmesi. Excel dışa aktarımlarında kalem fiyatı yoktu; eski programın yedeğinde var. Eski faturaların kalemleri fiyatlarıyla aktarılır ve fiyat önerisi ("son fatura") onları da kullanır (27.11.2026).
- [x] Eski programın yedeğinden aktarım ("Ayarlar → Eski programdan aktarım", `server::old_program`): eski program yedeğini `pg_dump --format=custom` ile verir; Dirhem dosyayı kendisi okur (Pi'deki `pg_restore` gerekmez). Ön izleme ne yazılacağını ve kontrol edilecekleri gösterir; aktarım ürün, müşteri, tedarikçi, personel, eski fatura (kalem ve fiyatlarıyla), banka hesabı ve demirbaşları alır, var olanın yalnızca boş alanlarını doldurur ve tekrar yüklenebilir (`legacy_links`). Açılış önerisi (ödenmemiş fatura ve alışlar, SKT'li ve maliyetli stok, bakiyesi girilecek hesaplar) açılış sayfasındaki "Eski programdan doldur" düğmeleriyle forma gelir; kullanıcı düzeltip onaylar (27.11.2026).
- [x] Aktarımın satır satır kaydı: neyin, hangi sorunla geldiği ya da gelmediği (`legacy_import_log`).

### 3.13 Geçiş: açılış

- [x] Açılış stoğu: geçiş günü sayımı, ürün ve SKT bazında (`stock_counts`, tür: açılış; "Açılış (geçiş)" ekranı, dağıtım ön izlemeli).
- [x] Açılış maliyeti dağıtımı: toplu bedel, ürünlere "miktar × tipik satış fiyatı" oranında; partiler "tahmini maliyet" olarak işaretlenir (`domain`, PLAN.md 4.4). Tipik fiyat girilmezse EUR liste fiyatı.
- [x] Açık kalemler: geçiş günü ödenmemiş faturalar ve borçlar, vadeleriyle (`opening_items`). Tahsilat ve ödemeyle kapanır.
- [x] Cari açılış bakiyeleri (açık kalemlerle), para birimi bazında; kasa ve banka açılış bakiyeleri.
- [x] Açılış yevmiye fişi. Her açılış adımı kendi fişini yazar; karşı hesap `opening.equity` (500).
- [x] Sıradaki program numarası ve matbu numaranın devralınması. Geçiş aracı numarayı devralır; matbu öneri eski arşivi de dikkate alır.

### 3.14 Geçiş: canlıya alma

Adımlar ve komutlar: [gecis-el-kitabi.md](../gecis-el-kitabi.md). Aktarım Pi'de `deploy/legacy-import.sh test|live` ile yapılır: araç Pi için derlenir, dosyalarla geçici olarak kopyalanır, iş bitince müşteri verisi Pi'den silinir. Bu bölümün maddeleri kullanıcıyla birlikte yapılır.

- [ ] Test ortamında prova: en az iki kez, baştan sona.
- [ ] Prova sonuçlarının kaynakla karşılaştırılması: müşteri ve ürün sayısı, para birimi bazında fatura toplamları.
- [ ] Kullanıcı eğitimi test ortamında.
- [ ] Gerçek geçiş: bir hafta sonu, aylık sayımla aynı gün. Mevcut programdan son veri alınır, aktarılır, depo sayılır.
- [ ] İki hafta paralel çalışma: her akşam fatura ve stok toplamları mevcut programla karşılaştırılır.
- [ ] Mevcut programın kapatılması.

## 4. Kabul ölçütleri

- EUR fatura kesilip farklı kurla tahsil edilince müşterinin EUR bakiyesi sıfırdır ve kur farkı fişi PLAN.md 4.2'deki rakamları verir.
- Fatura matbu forma iki yarıya da aynı içerikle basılır; 15 kalemli ve karışık KDV'li fatura taşmaz; tutar yazıyla da görünür.
- Aynı matbu numara ikinci bir kesinleşmiş faturada kullanılamaz; boşa giden form nedeniyle kaydedilir.
- İptal edilen faturanın stoğu aynı partilere döner; iptal nedensiz yapılamaz; çalışan iptal edemez.
- Kesinleşmiş fatura ekrandan ve veritabanından değiştirilemez.
- Stokta olmayan mal yalnızca yönetici izniyle satılır, bekleyenler listesinde görünür ve mal gelince eşlenir. Hiçbir partinin miktarı eksiye düşmez.
- İthalat dosyasında masraf dağıtımının toplamı masrafa eşittir; partinin birim maliyeti mal bedeli ile masraf payının toplamıdır.
- Ön ödemeli ithalatta avans mal gelince kapanır.
- Çek karşılıksız çıkınca müşterinin borcu geri açılır.
- Kısmi ödenen faturanın kalan tutarı vade listesinde doğru görünür.
- Sayım farkı düzeltme hareketi ve 197 / 397 kaydı üretir.
- Kilitli döneme fatura, tahsilat ya da stok hareketi atılamaz.
- Geçiş provasında aktarılan müşteri sayısı, ürün sayısı ve para birimi bazında fatura toplamları kaynakla eşleşir; aktarılamayan her satır günlükte nedeniyle durur.
- "Bir ay" senaryo testi elle hesaplanan kâr, KDV, cari bakiye ve parti stoklarını verir.
- İki haftalık paralel çalışmada akşam toplamları mevcut programla tutar.

## 5. Testler

PLAN.md bölüm 10'dan bu faza düşenler:

- **`domain`:**
  - İthalat masraf dağıtımının ve açılış maliyeti dağıtımının toplamı dağıtılan tutara kuruşu kuruşuna eşittir; yuvarlama farkı son kaleme yazılır.
  - Yazıyla tutar: 1.050,00 EUR → "bin elli Euro"; kuruşlu ve sıfırlı tutarlar.
  - Bu fazda eklenen her muhasebeleştirme kuralı dengeli fiş üretir.
- **Entegrasyon:** kesinleştirme tek transaction'dır (stok yetmezse hiçbir şey yazılmaz). Aynı UUID ile iki kez gönderilen belge bir kez yazılır. Tekrar eden matbu numara ve kilitli döneme kayıt reddedilir.
- **Yetki:** çalışan rolü fatura iptal edemez, stoğu bekleyen satışa izin veremez. Her yazma işlemi `audit_log`'a düşer.
- **Geçiş:** `migrate-legacy` mevcut veriler üzerinde çalıştırılır; sayılar ve toplamlar kaynakla karşılaştırılır.
- **Senaryo testi ("bir ay"):** açılış, ön ödemeli ithalat (masraflarıyla), EUR ve TL satış, çekle ve kısmi tahsilat, kur farkı, iptal ve yeniden kesme, ödünç giriş ve kapanış, SKT'si geçen parti, sayım.
- **Baskı testi:** gerçek faturalarla; 1 kalem, 15 kalem, karışık KDV.
- **Uçtan uca (Playwright):** fatura kesme, ithalat dosyası ve tahsilat akışları. `e2e/` altında dört senaryo (satış; alış, ithalat ve sayım; tahsilat, çek, kasa, gider ve personel; açılış ve ay sonu), her biri kendi boş veritabanında, sabit kurlarla: `e2e/run.sh`.

## 6. Riskler ve açık noktalar

- **Müşavirin cevapları:** Kullanıcının kararıyla (24.11.2026) cevaplar beklenmeden ayar ve varsayılanla ilerlendi: kur türü ve günü ayardır; kur farkı 646/656'ya kendiliğinden yazılır; ithalat KDV'si varsayılan olarak indirilir (`import_vat_deductible`). Cevap gelince ayar değişir.
- **İthalat avansının kur farkı (müşavire sorulacak):** Şimdiki kural: mal fatura kuruyla girer, avans ödendiği günün kuruyla kapanır, fark 646/656'ya gider. TMS 21 / IFRIC 22'ye göre avans parasal olmayan kalemdir ve mal avans kuruyla girer (kur farkı çıkmaz). Müşavir ikincisini isterse tek bir parametre eklenir.
- **"Bir ay" senaryosu:** `crates/server/tests/scenario.rs` açılış, ön ödemeli ithalat ve masraf, EUR ve TL satış, iptal ve yeniden kesme, havale ve çekle tahsilat, kur farkı, imha ve sayımı gerçek uçlarla yapar; hesap bakiyeleri, EUR kârı, cari bakiyeler, KDV ve parti stokları elle hesaplananla tutar.
- **İade faturası faza atanmamış:** PLAN.md 6.5 iade faturasını tanımlıyor ama bölüm 9'daki yol haritasında adı geçmiyor; şemada da ayrı tablosu yok. Burada Faz 2'ye konuldu. Müşavir "iptal yeterli" derse bu iş küçülür ya da ertelenir; "iade faturası gerekir" derse yeni bir göç gerekir.
- **Kasa ve banka işlemleri faza atanmamış:** Virman, döviz bozdurma ve işletme sahibi hareketleri PLAN.md 6.4'te var, yol haritasında adı geçmiyor. Günlük iş için gerekli olduğundan Faz 2'ye konuldu.
- **Geçiş verisi eksik ve kirli:** Fatura kalem fiyatları, tahsilatlar ve bakiyeler mevcut çıktılarda yok. Gelmezse müşteri fiyatları boş başlar, cari açılış bakiyeleri elle girilir.
- **Açılış maliyeti tahmini:** Toplu bedelin ilk stoğun bedeli olduğu varsayılıyor. Yanlışsa dağıtım yeniden hesaplanır.
- **Ödünç mal ve üretim akışı belirsiz:** Basit belgelerle başlanır, kullanımda uyarlanır (PLAN.md 6.7).
- **Matbu numaranın yeniden kullanımı:** İptal edilen faturanın numarası yeni faturada kullanılabiliyor. Kullanımda yanlış çıkarsa tek bir indeks değişir.
- **Geçiş sırasında işin durması:** Prova, hafta sonu geçişi, iki hafta paralel çalışma.
- **Donanım:** RTC pili olmadan canlıya geçilmez.

## 7. Bu fazda yok

- Teklif ve proforma: Faz 3.
- Telefon için sade ekranlar (bakiye, tahsilat, stok sorgu, sayım): Faz 3. Bu fazdaki ekranlar bilgisayar içindir.
- Hazırlık listesi ve teslim durumu: Faz 3.
- Haftalık otomatik özet: Faz 3.
- Üretim girişi ve demirbaş listesi: Faz 3.
- Yönetim raporları, pano, yaşlandırma, mizan, müşavir paketi: Faz 4. Bu fazda yalnızca ekstre, bakiye, vade, stok, SKT, matbu numara ve KDV dökümü vardır.
- Tekrarlayan giderler, vade hatırlatmaları, kur değerlemesi, yıl sonu kapanışı: Faz 5.
- Verilen çekler, barkod, lot izleme: Faz 6.
