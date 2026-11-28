# Faz 5: Borç/alacak+

**Durum (24.11.2026): yazılım tamam.** Kapsamı belirsiz iki iş (3.1 hatırlatmanın kanalı, 3.4 kredinin ne olduğu) varsayılanla yapıldı; kullanıcıya teyit ettirilecek. Kur değerlemesi ve kapanış kuralları müşavirin cevabını bekliyor (bölüm 6).

Kaynak: [PLAN.md](../../PLAN.md) bölüm 4.1, 4.4, 6.3, 6.9, 9.

## 1. Amaç

Borç ve alacak takibinin kalan parçaları ve dönem sonu işlemleri. Faz bitince program vadesi yaklaşan alacakları hatırlatır, tekrarlayan giderleri kendiliğinden önerir, dönem sonunda dövizli bakiyeleri değerler ve yıl sonu kapanışını yapar.

Planda bu fazın maddeleri birer satırla geçer. Her iş paketine başlamadan önce kapsamı kullanıcıyla netleştirilir.

## 2. Ön koşullar

- Faz 2 tamam ve program canlıda.
- **Mali müşavir:**
  - Soru 2: dönem sonunda dövizli bakiyeler değerlenir mi, nasıl kaydedilir (kur değerlemesi).
  - Soru 4: hesap planı; yıl sonu kapanış ve açılış fişlerinin hesapları.
- Yıl sonu kapanışı için en az bir mali yılın programda tamamlanmış olması.
- Faz 3 ve 4 gerekmez.

## 3. İşler

### 3.1 Vade hatırlatmaları

- [x] Kapsam (varsayılan, 24.11.2026): hatırlatma program içinde kullanıcıya (yönetici ve çalışan) gösterilir; müşteriye kendiliğinden mesaj gitmez. Müşteriye elle ulaşmak için hazır mesaj metni, WhatsApp bağlantısı, arama ve ekstre PDF'ini paylaşma. Kullanıcıya teyit ettirilecek.
- [x] Vadesi yaklaşan ve geçen alacaklar için hatırlatma kuralı (firma ayarı): vadeye 7 gün kala, sonra vade günü ve her 7 günde bir. "Hatırlatıldı" ve "Ertele" kaydı (`reminder_log`).
- [x] Hatırlatmanın program içinde gösterilmesi: "Hatırlatmalar" sayfası (menüde Ana sayfa'nın altında), ana sayfa kartı, telefon girişinde kutucuk. Kredi taksitleri de burada (yalnızca maliyet izniyle).
- [x] Vadesi yaklaşan çekler için aynı kural (varsayılan 3 gün kala).

### 3.2 Tekrarlayan giderler

- [x] Gider şablonu: kategori, tutar, para birimi, KDV, peşin ya da veresiye, dönem (aylık, üç aylık, yıllık) (PLAN.md 6.9).
- [x] Dönemi gelen şablon için hatırlatma ve tek adımda masraf fişi (tutar düzeltilebilir; aynı döneme ikinci fiş açılmaz).
- [x] Şablon listesi: ekleme, durdurma (Giderler → "Tekrarlayan" sekmesi).

### 3.3 Dönem sonu kur değerlemesi

- [ ] Kuralın müşavirin 2. cevabına göre kesinleştirilmesi. Müşavir "değerlenmez" derse ekran kullanılmaz. Varsayılanla yapıldı (aşağıda); müşavire soruldu (bölüm 6).
- [x] Değerleme hesabı: dövizli cari, kasa, banka, çek ve kredi bakiyelerinin dönem sonu kuruyla TRY karşılığı ve defterdeki TRY değeri arasındaki fark (`domain::posting::period_end`). Değerlenen hesap grupları ayardan (varsayılan 10, 12, 13, 22, 23, 30, 32, 33, 40, 42, 43); avanslar (159, 340) değerlenmez.
- [x] Değerleme fişi: farkın 646 / 656'ya yazılması; ters kayıt değerlemeyle birlikte ertesi güne yazılır (zorunlu: tahsilat, ödeme, çek ve kredi kur farkını belgenin kendi defter değerinden hesaplar; ters kayıt olmasa fark iki kez yazılırdı).
- [x] Değerleme ekranı: dönem seçimi, önizleme, kesinleştirme, iptal ("Dönem sonu", `period.lock` izni).

### 3.4 Kredi ve taksit takibi

- [x] Kapsam (varsayılan, 24.11.2026): işletmenin bankadan aldığı kredi. Kullanıcıya teyit ettirilecek.
- [x] Tasarım ve göç (0024): kredi kartı, taksit planı (eşit taksit ya da eşit anapara üretilir, elle düzeltilir), kullandırım (300), taksit ödemesi (anapara 300, faiz ve masraf 780), dövizli kredide kur farkı, erken kapama, iptal; "Krediler" sayfası (maliyet izni).

### 3.5 Yıl sonu kapanışı

- [x] Kapanış fişi: gelir ve gider hesapları 690'a, 690 da 590 (kâr) ya da 591'e (zarar) kapanır (`domain`). Hesaplar ayardan.
- [x] Bilanço hesaplarının yeni yıla devri: yevmiyeye ayrı bir kapanış/açılış fişi çifti yazılmaz; bakiyeler yevmiyeden birikimli hesaplandığı için yeni yılın devri kapanış sonrası bakiyenin kendisidir (çift yazılsaydı 31.12 tarihli bütün bakiye görünümleri sıfır çıkardı). Devreden bakiyeler önizlemede listelenir; açık kalemler, ekstre devri ve parti maliyetleri etkilenmez. Müşavire soruldu.
- [x] Yeni yılın numara serileri (`document_series`): yeni yılda ilk fatura 1 numarayla başlar (test: KM-2027-00001).
- [x] Yıl sonu dönem kilidi: kapanınca kilit 31.12'ye çekilir, geri alınamaz; veritabanı da kapanan yıla kaydı reddeder.
- [x] Yıl sonu yedeğinin ayrıca saklanması (`deploy/pi/dirhem-backup`: `yil-sonu/` dizini; Ocak'ın ilk gecesi ve kapanıştan sonraki ilk gece; 6 yıl). Pi'de henüz çalıştırılmadı.

## 4. Kabul ölçütleri

- Vadesi yaklaşan alacak ve çek, ayardaki gün kadar önce hatırlatmalarda görünür.
- Aylık kira şablonu her ay hatırlatma üretir; onaylanınca masraf fişi doğru kategori ve tutarla oluşur.
- Kur değerlemesi sonrası dövizli bakiyelerin defterdeki TRY değeri, dönem sonu kuruyla hesaplanan değere eşittir; yabancı para bakiyeleri değişmez.
- Kapanış fişinden sonra gelir ve gider hesaplarının bakiyesi sıfırdır; açılış fişi bilanço hesaplarını aynı bakiyelerle devreder.
- Yeni yılda ilk fatura yeni yılın serisinden 1 numarayla başlar.
- Kapanan yıla kayıt atılamaz.

## 5. Testler

- **`domain`:** değerleme ve kapanış fişleri dengelidir. Değerleme iki kez çalıştırılırsa ikinci çalıştırma fark üretmez.
- **Entegrasyon:** kapanıştan sonra kilitli yıla kayıt reddedilir. Yeni yılın serisi boşluksuz başlar.
- **Senaryo:** "bir ay" senaryosu yıl sonuna uzatılır; değerleme ve kapanış sonrası mizan elle hesaplanan değerlerle karşılaştırılır.
- **Yetki:** değerleme ve kapanış yalnızca yöneticidedir; ikisi de denetim izine düşer.

## 6. Riskler ve açık noktalar

- **Müşavire sorulacaklar (sade dille):**
  1. Ay ve yıl sonunda dövizli bakiyeler (kasa, banka, cari, çek, kredi) kurla değerlensin mi? Program farkı ertesi gün ters kayıtla geri alıyor; uygun mu? Alış kuru mu, alacak ve borç için ayrı kur mu?
  2. Yıl sonunda 7 grubu (760, 770, 780) 761 / 771 / 781 üzerinden 631 / 632 / 660'a yansıtılıyor; gelir ve gider hesapları 690'a, 690 692'ye, oradan 590/591'e kapatılıyor (KKTC Tek Düzen Hesap Planı Kılavuzu, 25.11.2026; bkz. [kktc-tekduzen-uyumu.md](../kktc-tekduzen-uyumu.md)). Uygun mu? Vergi karşılığını (691) siz mi ayıracaksınız?
  3. Programın yevmiyesine bilanço kapanış ve açılış fişi yazılmıyor; bunları kendi defterinizde ayrıca yapıyorsunuz. Uygun mu?
  4. Kredi: tamamı 300'de mi kalsın, bir yıldan uzun vadeli kısım 400'e mi ayrılsın? Faiz ödendiği gün mü gider yazılsın, dönem sonunda tahakkuk mu? Bankanın kestiği BSMV ve masraflar da 780'e mi? (Kredinin kur zararı kılavuz gereği 656'ya değil 780'e yazılıyor.)
- **Kapsam ince tanımlı:** Vade hatırlatmalarının kanalı ve kredi/taksit takibinin ne olduğu planda yazmıyor. Netleşmeden işe başlanmaz.
- **Kur değerlemesi müşavire bağlı:** Cevaba göre bu iş hiç yapılmayabilir.
- **Yıl sonu kuralları KKTC'ye özgü olabilir:** Kapanış hesapları ve sırası müşavirle birlikte belirlenir.
- **Geri alınamaz işlemler:** Kapanış ve değerleme fişleri de değiştirilemez; hata ters fişle düzeltilir. Bu yüzden ikisi de önizlemeyle çalışır ve önce test ortamında denenir.

## 7. Bu fazda yok

- Vade takibi listesi ve yaşlandırma raporu: Faz 2 ve Faz 4.
- İşletmenin verdiği çekler ve senet takibi: Faz 6.
- Personel avansı, bordro, amortisman: kapsam dışı (PLAN.md 12).
- Müşteriye otomatik mesaj gönderimi: planda yok; 3.1'de kapsam netleşirken ele alınır.
