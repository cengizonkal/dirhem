# Açık kaynak ve servis planı

**Durum (28.11.2026):** Faz 7 sürüyor. Kod 28.11.2026'da temiz geçmişle açıldı (Faz 14'ün bir kısmı öne alındı).

Dirhem'in kodu açılır. KKTC'deki orta ölçekli şirketler programı ücretsiz kullanır. Gelir kurulumdan, veri aktarımından, yedek ve servis hizmetinden gelir.

Fazların numarası projenin yol haritasından devam eder ([docs/fazlar/README.md](fazlar/README.md), Faz 0–6).

## Kararlar (28.11.2026)

| Konu | Karar |
|---|---|
| Kod | Açık. Herkes kendisi kurabilir. |
| Ücret | Program ücretsiz. Kurulum, aktarım, yedek ve servis ücretli. |
| Hedef | Orta ölçekli şirketler. |
| Donanım | Şirket seçer: Raspberry Pi ya da mini PC. |
| Ağ | Her kurulum ofis ağında kapalı kalır. Uzaktan destek yalnız müşteri açınca çalışır (Faz 12). |
| Muhasip | Dışarıdaki muhasip aylık Excel paketini alır. Ofisteki muhasip salt okunur bir kullanıcıyla girer. |
| Aktarım | Logo Tiger, Go ve Netsis'ten tam aktarım. İçe ve dışa aktarım kolay olmalı. Ana gelir kaynağı budur. |
| İmza anahtarı | Ana anahtar geliştirme bilgisayarında kalır. Çevrimdışı bir yedek anahtar eklenir (Faz 7). |
| Lisans (öneri) | AGPL-3.0. "Dirhem" adı ve logosu geliştiricide kalır. |

## Sıra

```
Faz 7 (güvenlik temeli)
 ├──► Faz 8 (firmadan bağımsız) ──► Faz 10 (içe/dışa aktarım) ──┐
 ├──► Faz 9 (kurulum, donanım) ───► Faz 11 (yedek) ──────────────┼──► Faz 13 (pilot) ──► Faz 14 (kodu açma)
 └──────────────────────────────► Faz 12 (uzaktan destek) ──────┘
```

- Faz 7 önce gelir. Yeni bir cihaz kurulmadan biter.
- Logo örneklerini toplamak (10.1) hemen başlar; geliştirme gerektirmez.
- Pilot için en az: Faz 7, 8, 9, 10 (bir Logo ürünü) ve Faz 11'den bir cihaz dışı yedek. Faz 12 isteğe bağlı.
- Kod açıktır (28.11.2026). Pilot şirkete kurulumu geliştirici yapar.

---

## Faz 7: Güvenlik temeli

**Amaç:** Güncelleme kanalı, yeni cihazlar gelmeden güvenli olur. Anahtar kaybolsa ya da çalınsa da cihazlar güncellenebilir.

**Ön koşul:** Yok.

**İşler**

- [ ] Ana imza anahtarının korunmasını gözden geçirmek (parola).
- [x] Yedek anahtar üretmek (28.11.2026). Gizli kısmı çevrimdışı saklanır; geliştirme bilgisayarında yok.
- [x] Yedek anahtarın açık kısmını `deploy/pi/guncelleme-imzacilar`'a eklemek (82a8283). İki anahtarla atılan imza bu listeyle doğrulandı.
- [x] Güncelleyici imzacı listesini paketle yeniler. Bunu zaten yapıyor: her paket `kur.sh` ile `setup.sh`'ı çalıştırır, `setup.sh` listeyi `/etc/dirhem/guncelleme-imzacilar`'a yazar. Liste yalnız tanınan bir anahtarla imzalı pakette gelir; `deploy/paket.sh` paketi listeyle doğrulamadan çıkarmaz.
- [ ] Yedek anahtarlı listeyi içeren bir sürüm yayımlamak ve ilk müşterinin cihazına kurmak. Cihazdaki listenin iki anahtarı içerdiğini denetlemek.
- [ ] Anahtar değiştirme provası: bir deneme cihazına yalnız yedek anahtarla imzalı bir paket kurulur. Sonra eski anahtar listeden çıkarılır.
- [x] Sürüm paketleri token gerektirmeyen bir yerde: repo herkese açık (28.11.2026). Cihazlardaki GitHub token'ı artık gerekmiyor; silinmesi ayrı bir iş (aşağıda).
- [x] Güncelleyici token olmadan çalışır (token yalnız varsa gönderilir). Cihazdaki token, sonraki güncellemede `setup.sh` tarafından silinir (yalnız açık depo kullanan kurulumda).
- [ ] Cihazda token'ın silindiği görülünce token GitHub'da iptal edilir. (kullanıcı) Önce iptal edilirse güncelleyici 401 alır ve durur.
- [x] GitHub hesabında iki adımlı doğrulama (zaten açık, 28.11.2026).
- [ ] Kısa el kitabı: anahtar kaybolursa ya da çalınırsa ne yapılır (README, "Güncelleme").

**Kabul ölçütleri**

- İlk müşterinin cihazı iki anahtarı tanır.
- Yalnız yedek anahtarla imzalı paket deneme cihazına kurulur.
- Hiçbir cihazda GitHub token'ı yoktur.

**Riskler**

- Bozuk bir liste yayımlanırsa cihaz sonraki paketleri tanımaz. `deploy/paket.sh` paketi listeyle doğruladığı için liste en az imzalayan anahtarı içerir. Bir anahtarı listeden çıkarmadan önce prova yapılır.
- Test ortamı 25.11.2026'da silindi. Prova için bir deneme cihazı gerekir (boş bir Pi ya da sanal makine). Faz 9'da da gerekecek.

---

## Faz 8: Firmadan bağımsız Dirhem

**Amaç:** Program her orta ölçekli şirkete uyar. Bir firmaya özgü bilgi kodda kalmaz.

**Ön koşul:** Faz 7.

**İşler**

- [ ] Tarama: kodda, yardım metinlerinde ve varsayılanlarda firmaya özgü ne var? Örnek: firma adı, logo, belge seri öneki, eski programın adı, medikal örnekler.
- [x] İlk kurulum sihirbazı (28.11.2026, `/kurulum`): firma bilgileri (unvan, kısa ad, vergi, adres, telefon, e-posta), logo, kurallar (kur, ithalat KDV'si, kalem sınırı, SKT), satış faturası öneki ve ilk matbu no, kasa ve banka hesapları. İlk yönetici tarayıcıdan açılır: hiç kullanıcı yokken giriş ekranının yerinde "Hoş geldiniz" formu durur, ilk kullanıcı açılınca kapanır.
  - Logo veritabanında durur (gece yedeğine girer); teklif, hesap bildirisi, fatura sureti ve ekstrenin başında, menüde ve giriş ekranında görünür. Logo yoksa çıktılar bugünkü gibi Dirhem'in logosunu basar.
  - Fatura öneki ayardadır (`company_settings.invoice_prefix`); bu yıl fatura kesildiyse yıl içinde değişmez. Var olan kurulumda göç öneki son yılın serisinden alır (KM).
  - [ ] Kalan: para birimleri (bugün TRY, EUR, USD) ve KDV oranları sihirbazda yok; hesap planı KKTC Tek Düzen ile gelir. Koddaki varsayılan önek hâlâ "KM" (testler bu numaralarla yazılı); sihirbaz her firmaya kendi önekini sorar.
- [ ] Özellik anahtarları: SKT takibi, ithalat dosyası, ödünç mal, üretim girişi, teklif, telefon ekranları. Kapalı özellik menüde görünmez.
- [ ] Matbu fatura formu: alan yerleri ayardan girilir; deneme baskısı sayfası. Her firmanın formu başkadır.
- [ ] Muhasip rolü: salt okunur. Raporları, yevmiyeyi, mizanı ve müşavir paketini görür. Kayıt giremez.
- [ ] Yük denemesi: 20 kullanıcı aynı anda, 5 yıllık veri. Pi'de ve mini PC'de denenir. Sınırlar kurulum anlatımına yazılır.
- [ ] Çok şube ve çok depo: açık soru 2'nin cevabına göre.
- [ ] Eski program sihirbazı aktarım kaynaklarından biri olur (Faz 10). Başka firmalarda menüde görünmez.

**Kabul ölçütleri**

- Boş bir kurulumda sihirbaz bitince ilk fatura kesilir. Kodda bir firmanın adı geçmez.
- Muhasip kullanıcısı hiçbir kayıt giremez (test).
- Yük denemesinin sonuçları belgede yazılıdır.

**Riskler**

- İlk müşterinin canlı sistemi etkilenmemeli. Göç bugünkü değerleri ayara taşır; görünüm değişmez.
- Özellik anahtarları test sayısını artırır. Her anahtarın açık ve kapalı hali test edilir.

---

## Faz 9: Kurulum ve donanım

**Amaç:** Program Pi'ye ve mini PC'ye kolay kurulur. Kendisi kuran biri anlatıma bakarak kurulumu yapar.

**Ön koşul:** Faz 7.

**İşler**

- [ ] Mini PC için ikinci paket: `x86_64-unknown-linux-musl`. Bugün yalnız `aarch64` derleniyor. Güncelleyici cihaza uygun paketi seçer. (`deploy/paket.sh`, `deploy/release.sh`, `dirhem-guncelle`)
- [ ] Mini PC kurulumu: Debian ya da Ubuntu Server üzerine tek komut. `setup.sh` iki donanımda da çalışır.
- [ ] Pi için hazır imaj: karta ya da SSD'ye yazılır. Cihaz açılınca ilk kurulum sihirbazı (Faz 8) gelir.
- [ ] Donanım önerisi: SD kart yerine SSD'li Pi 5 ya da mini PC. En az RAM ve disk. Kesintisiz güç kaynağı önerisi. Denenmiş 1–2 mini PC modeli.
- [ ] Güncelleme kanalları: "kararlı" ve "deneme". Müşteri cihazları kararlı kanaldadır. Deneme kanalı pilot ve geliştirici cihazı içindir.
- [ ] Kurulum denetim sayfası: sürüm, disk, yedek, saat, kur çekme, güncelleme durumu.
- [ ] Ofis ağında HTTPS ve ad (`dirhem.local`): Pi'de çalışan yöntem mini PC'de de denenir.
- [ ] Kurulum anlatımı (Türkçe): gerekenler, adımlar, ilk giriş, sorun giderme.

**Kabul ölçütleri**

- Boş bir mini PC ve boş bir Pi, anlatıma bakarak bir saatten kısa sürede kurulur.
- İki cihaz da kendi paketini indirip güncellenir.

**Riskler**

- Mini PC'lerin ağ kartı ve BIOS ayarları farklıdır. Önerilen modeller listesi bunu azaltır.
- Kendisi kuranlar destek ister. Anlatım ve denetim sayfası bu yükü azaltır.

---

## Faz 10: İçe ve dışa aktarım

**Amaç:** Şirket eski programından tam olarak geçer. Muhasip veriyi yeniden yazmaz. Müşteri verisinin tamamını her an dışarı alabilir.

**Ön koşul:** Faz 8 (firma ayarları, özellik anahtarları). 10.1 hemen başlar.

### 10.1 Örnekler

- [ ] Logo Tiger, Go ve Netsis'ten örnek dışa aktarım. (kullanıcı) Mümkünse hem Excel listeleri hem veritabanı yedeği alınır (açık soru 3).
- [ ] Örnekler gerçek firma verisidir. İzinle alınır, `documents/` içinde kalır, repoya girmez. Testler için sahte veriyle küçük kopyalar yapılır (eski program örneğindeki gibi).
- [ ] Bir muhasibe hangi programı kullandığını sormak. (kullanıcı)

### 10.2 Dirhem aktarım dosyası

Ayrıntılı plan: [aktarim-dosyasi.md](aktarim-dosyasi.md) (30.11.2026). Tek Excel dosyası, tek onay; açılış dosyadan yazılır. Çeviriciler (10.3) bu dosyayı üretir.

- [x] 7.1 Şablon, örnek dosya ve okuyucu: dosya yüklenir, satır hataları gösterilir (yazma yok). (30.11.2026, `/aktarim`)
- [x] 7.2 Kartlar, geçmiş faturalar, numara devri, Kurlar sayfası (30.11.2026). Eski program yedeği kendi sayfasında kaldı (bkz. aktarim-dosyasi.md, Durum).
- [x] 7.3 Açılış: kasa/banka bakiyesi, açık kalemler, stok; yeniden yüklemede değiştirme; Kontrol sayfası. (30.11.2026)
- [x] 7.4 Yeni açılışlar: çek, kredi, diğer bakiyeler. (30.11.2026)
- [x] 7.5 Geçmiş satışlar ve giderler. (30.11.2026)
- [x] 7.6 Sihirbaz `/aktarim`, hataları işaretli dosya, yardım, e2e. (30.11.2026)
- [x] 7.7 "Tüm verimi indir" aynı biçimde (10.4 ile ortak). (30.11.2026)
- [x] 7.8 Cari geçmişi: ekstrede ve cari sayfasında geçiş öncesi faturalar ve tahsilatlar. (30.11.2026)

### 10.3 Logo çeviricileri

- [ ] Tiger ve Go: tablo yapıları büyük ölçüde aynıdır (örnekle doğrulanacak). Tek çevirici.
- [ ] Netsis: yapısı farklıdır. Ayrı çevirici.
- [ ] Çevirici Logo verisini Dirhem aktarım dosyasına çevirir. Dirhem sunucusu yalnız aktarım dosyasını okur.
- [ ] Veritabanı yedeğinden okumak gerekirse araç geliştiricinin bilgisayarında, SQL Server ile çalışır. Pi'de çalışmaz.
- [ ] Geçiş tarihi: varsayılan yıl başı. Yıl ortasında geçilirse o yılın hareketleri de aktarılır (KDV ve mizan sürekliliği için).
- [ ] Denetim: aktarımdan sonra cari bakiyeler, stok ve mizan Logo'nun raporlarıyla karşılaştırılır. Farklar listelenir.

### 10.4 Dışa aktarım

- [ ] "Tüm verimi indir": her tablo bir Excel sayfası, yanında veritabanı yedeği.
- [ ] Yevmiyeyi muhasibin programına aktarmak. Önce Logo (XML ile fiş aktarımı; doğrulanacak), sonra muhasibin cevabına göre.
- [ ] Müşavir paketinin biçimini muhasiplerle gözden geçirmek.

**Kabul ölçütleri**

- Bir Logo Tiger ya da Go örneği aktarılır. Cari, stok ve mizan toplamları Logo raporlarıyla aynıdır.
- Dirhem'den alınan yevmiye muhasibin programına elle yazılmadan girer.
- "Tüm verimi indir" dosyası boş bir kuruluma yüklenince aynı mizan çıkar.

**Riskler**

- Logo sürümleri arasında tablo farkı olabilir. Her sürüm için örnek gerekir.
- Logo'daki veri kirli olabilir (eski programda olduğu gibi: yanlış para birimi, eksik maliyet). Sihirbaz sorunları gösterir, ofis düzeltir.
- Aktarım en çok emek isteyen hizmettir. Pilotta harcanan süre ölçülür ve fiyat buna göre konur.

---

## Faz 11: Yedek paketleri

**Amaç:** Her müşterinin yedeği cihazın dışında da durur. Geri yükleme denenmiştir.

**Ön koşul:** Faz 9.

**Bugün var:** cihazda gece otomatik yedek, aylık geri yükleme testi (`dirhem-geri-yukleme-testi`), Ayarlar → Yedek'ten indirme.

**İşler**

- [ ] Yedek durumu: Ayarlar → Yedek'te ve ana sayfada son yedeğin zamanı ve yeri. Cihaz dışındaki son yedek 7 günden eskiyse uyarı.
- [ ] USB disk: takılı diske gece kopyası. Disk dolarsa en eski kopyalar silinir.
- [ ] Ağ diski (NAS ya da paylaşılan klasör): aynı kopya.
- [ ] Dış yedek: şifreli, cihazdan dışarı doğru gönderilir. Hedef geliştiricinin sunucusu ya da bir bulut deposu (açık soru 4). Şifre müşteride kalır; geliştirici veriyi açamaz.
- [ ] Arayüzden geri yükleme: yedek dosyası yüklenir, önce denetlenir, sonra kurulur. Önceki hal saklanır. Yeni cihaza taşıma da bu yolla yapılır.
- [ ] Aylık geri yükleme testinin sonucu yedek sayfasında görünür.
- [ ] Hizmet paketleri: temel, USB disk, dış yedek. (kullanıcı)

**Kabul ölçütleri**

- USB diskten ve dış yedekten başka bir cihaza geri yükleme yapılır. Mizan aynıdır.
- Cihaz dışına 7 gün yedek alınmazsa uyarı çıkar.

**Riskler**

- Dış yedeğin şifresi kaybolursa yedek açılmaz. Şifre müşteriye kâğıtta da verilir.
- Dış yedek kişisel veri taşır. Sözleşmede yazılır.

---

## Faz 12: Uzaktan destek

**Amaç:** Geliştirici, müşterinin izniyle cihaza uzaktan bağlanır. Her arıza için ofise gitmek gerekmez.

**Ön koşul:** Faz 9.

**İşler**

- [ ] Destek sunucusu: küçük bir sanal sunucu, WireGuard. (kullanıcı: sunucu kirası)
- [ ] Her cihazın kendi anahtarı. Bağlantıyı cihaz dışarı doğru açar. Ofiste port açılmaz; bağlantı ofis modeminin arkasında da çalışır.
- [ ] Ayarlar → Uzaktan destek: müşteri açar ve süre seçer (varsayılan 4 saat). Süre dolunca bağlantı kapanır. Açılış ve kapanış denetim izine yazılır.
- [ ] Bağlantı açıkken arayüzde görünür bir uyarı durur.
- [ ] Sunucu kuralları: yalnız geliştiriciden cihaza bağlantı. Cihazlar birbirini görmez. Sunucuya yalnız anahtarla ve iki adımlı doğrulamayla girilir.
- [ ] Servis sözleşmesine uzaktan erişim maddesi. (kullanıcı)

**Kabul ölçütleri**

- Anahtar kapalıyken cihaza dışarıdan hiçbir yol yoktur.
- Anahtar açıkken geliştirici SSH ile bağlanır. Süre dolunca bağlantı kopar.

**Riskler**

- Destek sunucusu ele geçirilirse o an açık olan cihazlara yol açılır. Varsayılan kapalı ve kısa süreli olması bunu sınırlar.
- Bazı ofis ağları dışarı giden UDP'yi kapatır. Gerekirse TCP üzerinden ikinci bir yol eklenir.

---

## Faz 13: Pilot

**Amaç:** Program 1–2 orta ölçekli şirkette çalışır. Sorunlar kod açılmadan düzelir.

**Ön koşul:** Faz 7–10 ve Faz 11'den bir cihaz dışı yedek. Müşavir soruları cevaplanmıştır ([docs/fazlar/README.md](fazlar/README.md)). Faz 12 isteğe bağlı.

**İşler**

- [ ] Logo kullanan, farklı sektörden 1–2 şirket bulmak. (kullanıcı)
- [ ] Kurulum, aktarım ve eğitim. Her işte harcanan süre not edilir (hizmet fiyatı için).
- [ ] İlk ay haftalık görüşme. Sorunlar ve istekler listelenir.
- [ ] İlk ayın beyanını muhasip Dirhem'deki veriyle yapar.
- [ ] İlk müşteriden referans izni. (kullanıcı)

**Kabul ölçütleri**

- Pilot şirketin bir aylık beyanı Dirhem'deki veriyle yapılmıştır.
- Kurulum ve aktarım süreleri ölçülmüştür.

---

## Faz 14: Kodu açma

**Amaç:** Kod herkese açıktır. İsteyen kendisi kurar.

**Ön koşul:** Faz 13.

**İşler**

- [x] Kodu taramak: gizli bilgi (token, parola, anahtar) ve kişisel veri (müşteri, tedarikçi, çalışan ve firma adları, telefon, vergi no, IBAN). Gerçek verideki adlar ve numaralar kodda arandı (28.11.2026). İşletmeye ait belgeler çıkarıldı, adlar değiştirildi.
- [x] Açılan repo: aynı adla (`dirhem`), geçmişi olmayan yeni bir repo. Eski geçmiş özel bir arşiv reposunda kalır (28.11.2026).
- [x] LICENSE: AGPL-3.0-or-later (28.11.2026).
- [ ] Katkılar için CLA kararı (açık soru 5).
- [ ] Ad ve logo kuralı: kod serbesttir; "Dirhem" adı ve logosu izinle kullanılır. Adın tescili. (kullanıcı)
- [ ] README: program ne yapar, kimin içindir, ekran görüntüleri, kurulum (Faz 9), hizmet ve iletişim.
- [ ] Sorumluluk notu: program garanti vermez. Beyanı muhasip denetler.
- [ ] SECURITY.md (güvenlik açığı bildirimi), CONTRIBUTING.md, issue şablonları.
- [ ] PLAN.md ve faz belgeleri ilk müşterinin işine göre yazıldı. Arşive taşınır ya da firmadan bağımsız hale getirilir.
- [ ] Duyuru: muhasipler ve iş dünyası. (kullanıcı)

**Kabul ölçütleri**

- Tarama temizdir.
- Projeyi bilmeyen biri yalnız README'ye bakarak programı kurar.

**Riskler**

- Destek yükü: GitHub'daki sorulara kimin, ne zaman cevap vereceği README'de yazar.
- AGPL başkalarının da kurulum hizmeti satmasına izin verir. Avantaj geliştiricidedir: programı yazan odur, ad ve resmi sürümler ondadır.

---

## Açık sorular

Bloklamayan sorularda varsayılanla ilerlenir. Cevap gelince bu belge güncellenir.

| # | Soru | Varsayılan |
|---|---|---|
| 1 | Muhasipler hangi programı kullanıyor? | Logo (Tiger ya da Go) |
| 2 | Orta ölçek: kaç kullanıcı, kaç şube, kaç depo? | 20 kullanıcı, tek şube, tek depo |
| 3 | Logo'nun dışa aktarımı hangi biçimde: Excel listeleri mi, veritabanı yedeği mi? | İkisi de toplanır |
| 4 | Dış yedek nerede durur? | Geliştiricinin sunucusu |
| 5 | Katkı verenlerden CLA istenir mi? | Evet |
