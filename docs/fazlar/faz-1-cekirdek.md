# Faz 1: Çekirdek

**Durum (24.11.2026): tamamlandı.** Açık kalanlar kullanıcıya bağlı: müşavirin örnek kayıtları gözden geçirmesi (3.10) ve gider hesapları (müşavirin 4. cevabı; varsayılanla Faz 2'ye taşındı). Pi'ye kurulmadı: Pi kapalı, açılınca kurulacak. İki madde gerekçesiyle Faz 6'ya taşındı (3.9).

Kaynak: [PLAN.md](../../PLAN.md) bölüm 2, 4, 6.1, 6.2, 6.4, 6.11, 9.

## 1. Amaç

Kartlar girilebilir, muhasebe motoru testlidir. Faz bitince kullanıcı ürün, cari ve kasa/banka kartlarını girer; yönetici kullanıcıları ve yetkileri yönetir, kimin neyi değiştirdiğini görür. Belge kesme henüz yoktur; belgeden yevmiye üreten kurallar yazılmış ve denenmiştir.

## 2. Ön koşullar

- Faz 0 tamam: giriş ve oturum, arayüz iskeleti, Pi'ye dağıtım.
- **Mali müşavir:**
  - Soru 1 (kur türü ve hangi günün kuru): beklenmez. Kur türü ve gün kuralı ayardır (`company_settings.rate_kind`, `rate_date_rule`); varsayılanla başlanır.
  - Soru 4 (hesap planı ve kodlar): beklenmez. Başlangıç hesap planıyla ilerlenir; kodlar veridir, sonradan eşlenir. Gider hesapları (631/632 ya da 7 grubu) cevap gelince eklenir.
  - Faz sonunda örnek kayıtlar müşavirle gözden geçirilir (PLAN.md 11).

## 3. İşler

### 3.1 `domain`: hesap

- [x] `Currency`: TRY, EUR, USD; ISO kodlarıyla (`domain`).
- [x] `Money`: iki basamak, `+` tanımlı değil, denetimli toplama/çıkarma, JSON'da metin (`domain`).
- [x] `ExchangeRate`: iki yönlü çeviri, altı basamak (`domain`).
- [x] `VatRate`: kalem bazında KDV, iki basamağa yuvarlama (`domain`).
- [x] Miktar tipi: tam sayı (adet); ondalıklı girişi reddeder (`domain::Quantity`; JSON'da düz sayı, belgeler Faz 2'de doğrudan kullanır).
- [x] Birim fiyat tipi: dört basamak (`domain::UnitPrice`).
- [x] Satır hesabı: miktar × fiyat − iskonto → net; KDV kalem bazında; toplamların KDV oranına göre ayrılması (`domain::invoice`).
- [x] Belgenin üç tutarı: kendi para birimi, TRY (defter) ve EUR (rapor) karşılıkları; `rate_try` ve `eur_rate_try` ile (`domain::amounts`). TL karşılığı kuruşa yuvarlanır; EUR karşılığı EUR belgede tutarın kendisi, diğerlerinde yuvarlanmış TL ÷ `eur_rate_try`.

### 3.2 `domain`: muhasebeleştirme

- [x] Yevmiye satırı ve fiş tipleri; fişin TRY'de dengeli olması tipin kuralıdır (`domain::posting`: `JournalLine`, `JournalEntry`).
- [x] Muhasebeleştirme çatısı: `(Belge, Kur) → Vec<YevmiyeSatırı>`; hesaplar kural anahtarlarıyla (`sales.receivable`, `vat.output` …) seçilir (`domain::posting`, `trait Post`, `RuleKey`). Kasa/banka satırı doğrudan o hesabın kendisine yazılır (`AccountRef::MoneyAccount`).
- [x] Kural: EUR satış faturası (120 / 600 / 391 ve 621 / 153). PLAN.md 4.2'deki rakamlarla test. 600 ve her KDV oranındaki 391 ayrı çevrilir; kuruş farkı 120'de toplanır.
- [x] Kural: tahsilat ve kur farkı (102 / 120 / 646 ya da 656). PLAN.md 4.2'deki rakamlarla test. Kısmi kapatmada açık değerin orantılı payı; son parça kalanın tamamını alır, kuruş kalmaz.
- [x] Kural: yerel alış faturası (153 / 191 / 320).
- [x] İptal: bir fişin ters fişini üreten fonksiyon (`JournalEntry::reversal`).
- [x] proptest: üretilen her fiş dengelidir (satış, alış, tahsilat).

### 3.3 `domain`: stok ve fiyat

- [x] Parti seçimi (FEFO): SKT'si en yakın ve geçmemiş parti; miktar bir partiyi aşarsa satırın partilere bölünmesi (`domain::stock::allocate_fefo`). SKT günü dahil satılabilir; SKT'siz partiler en sonda.
- [x] Fiyat önerisi: anlaşmalı fiyat → o müşteriye son fatura fiyatı → liste fiyatı (`domain::price::suggest_price`). Yalnızca fatura para birimindeki fiyat önerilir.
- [x] proptest: bölünmüş satırların toplamı istenen miktara eşittir; SKT'si geçmiş parti seçilmez.

### 3.4 Veritabanı ve tanımlar

- [x] Şema: 60 tablo, 5 görünüm, 34 tetikleyici (`migrations/0001`–`0008`). Yevmiye tabloları ve kısıtları dahil: fiş dengesi, değişmezlik, dönem kilidi, eksi stok.
- [x] Başlangıç verisi: para birimleri, KDV oranları (%0, %5, %16), iki rol, başlangıç hesap planı (`migrations/0009`).
- [x] Hesap eşlemelerinin başlangıç verisi (`posting_rules`, `migrations/0012`). Koddaki her kural anahtarının eşlendiğini bir test denetler. Ek olarak `money.cash` → 100, `money.bank` → 102.
- [-] Gider hesapları: müşavirin tercihine göre. **Faz 2'ye taşındı (3.9, gider kategorileri):** varsayılan 631 / 632 ile açılır, müşavirin 4. cevabıyla eşleme değişir.
- [x] Firma ayarları ekranı: unvan, vergi no, adres, kur türü ve gün kuralı, SKT uyarı eşikleri, fatura kalem sınırı (`company_settings`, `server::settings`, `web`, `/ayarlar`). İzni olmayan salt okunur görür.

### 3.5 Kur tablosu

- [x] TCMB'nin günlük kur dosyasından EUR ve USD kurlarını çekme (`server::rates`, `dirhem-server fetch-rates [tarih]`). 09.12.2026'dan beri kaynak KKTC Merkez Bankası (göç 0040). Dosya `curl` ile alınır: Pi'de kurulu, sunucuya TLS kütüphanesi gerekmez. Elle girilen kur sonraki çekmede ezilmez.
- [x] Zamanlama: systemd timer sunucunun komut satırı alt komutunu çağırır (`deploy/pi/dirhem-rates@.timer`; 09.12.2026'dan beri her gün 09:00, 16:00 ve 18:30, Kıbrıs saati).
- [x] Kaynak cevap vermezse son kurla devam ve uyarı (`job_runs`, `migrations/0013`; `GET /api/v1/rates/status`).
- [x] Kur ekranı: günlük kurlar, elle giriş ve düzeltme (`rate.edit` izni; `/kurlar`). Çekme durumu ve uyarı görünür; elle girilen kur işaretlidir. Kesilmiş belgelerin kuru değişmez.
- [x] Belge tarihine göre kur seçimi: kur türü ve gün kuralı ayardan (`domain::rates`, `GET /api/v1/rates/for`). Hafta sonu ve tatil kendiliğinden atlanır; 4 günden eski kur kullanılır ama "eski" diye işaretlenir.

### 3.6 Yetkiler ve denetim izi

- [x] İzin kataloğu kodda: `card.write`, `cost.view`, `invoice.cancel`, `stock.pending_sale`, `rate.edit`, `period.lock`, `user.manage`, `audit.view`, `settings.edit` (`api-types`, `Permission`). Kâr raporu `cost.view` altındadır.
- [x] Rollere izin ataması: Yönetici ve Çalışan (`role_permissions`, `migrations/0011`). Başlangıçta çalışan yalnızca kart girer; maliyet ve kârı görmez, fatura iptal edemez.
- [x] Yetki denetimi: her uç gereken izni ister (`server`, `authz::require`). Okuma oturum ister; yazma ve yönetim uçları izin ister, her biri testli.
- [x] Kullanıcı yönetimi ekranı: kullanıcı ekleme, pasife alma, parola sıfırlama, rol atama (`user.manage`; `/kullanicilar`). Parola sıfırlama kilidi açar ve kullanıcının açık oturumlarını kapatır; son yönetici kendini kilitleyemez.
- [x] Rol–izin ekranı: hangi rolün neyi yapabildiğini yönetici değiştirir (`/roller`). Yeni rol eklenebilir; hazır rollerin adı değişmez. Değişiklik yeniden giriş gerektirmeden geçerlidir.
- [x] Denetim izi: her yazma işlemi aynı transaction içinde `audit_log`'a düşer (kim, hangi cihazdan, ne zaman, neyi). Değişen alanlar `[eski, yeni]` olarak yazılır, değişiklik yoksa iz yazılmaz; parola hiçbir biçimde ize girmez. Cihaz: Caddy'nin ilettiği istemci adresi (`audit_log.ip`).
- [x] Değişiklik geçmişi ekranı: genel akış; kullanıcıya, tarihe, kayıt ve işlem türüne göre süzme, sayfalama (`audit.view`; `/gecmis`).
- [x] Belge ve kart altında geçmiş: kim oluşturdu, kim değiştirdi, ne zaman; değişen alanlar "eski → yeni" (ürün, cari, kasa/banka penceresinde). Belgeler Faz 2'de aynı bileşeni kullanır.

### 3.7 Arayüz bileşenleri

PLAN.md 3.3: ekosistem dar olduğu için bunlar bizim yazacağımız bileşenlerdir.

- [x] Veri tablosu: sıralama (sütun başlığına tıklayarak, Türkçe alfabe sırasıyla: `ui::SortHeader`, `format::turkish_cmp`), süzme (arama, rol, aktif/pasif), sayfalama (geçmiş akışı). Kart listeleri en çok 500 satır gösterir; ürün ve cari sayısı için yeterli.
- [x] Tarih seçici: tarayıcının kendi `<input type="date">` kutusu. Telefonda ve bilgisayarda yerel takvimi açar; ayrı bileşen yazmak bir şey kazandırmıyor.
- [x] Para birimli tutar girişi: `1.234,56 €` — tutar kutusu ve yanında para birimi seçimi (ürün kartında); Türkçe yazım okunur, nokta ondalık sanılmaz.
- [x] Modal ve bildirim (toast) (`web`, `ui.rs`).
- [x] Türkçe sayı ve tarih biçimlendirme: yazma `format::decimal`, `format::unit_price`, `format::date` (`24.11.2026`); okuma `format::parse_decimal` (`1.234,56`; `42.5` belirsiz olduğu için reddedilir).
- [x] Klavyeyle hızlı giriş: formlar Tab ile ilerler, Enter kaydeder, Esc pencereyi kapatır; pencere açılınca ilk alan seçilir. `/` genel aramaya gider, oklarla sonuçlarda gezilir. Fatura satırındaki Tab/Enter akışı satır editörüyle Faz 2'de.

### 3.8 Kartlar

- [x] Ürün kartı: stok kodu ve ad zorunlu; marka, tür (mal / hizmet), kategori, KDV oranı, varsayılan para birimi, liste fiyatı, kritik stok, kutu içi adet, SKT takibi, aktif/pasif (`products`, `server`, `web`). Menüde "Ürünler".
- [x] Ürün listesi ve seçimi: ürün her yerde "ad · marka · kod" olarak görünür (liste, arama sonuçları, stok). Belgelerdeki ürün seçici, kullanıldığı fatura satır editörüyle birlikte Faz 2'de (3.2).
- [x] Müşteri kartı: unvan, vergi no, vergi dairesi, adres, telefon, e-posta, varsayılan para birimi, vade günü, varsayılan iskonto, risk limiti (para birimi bazında), notlar (`parties`, `party_credit_limits`; `/cariler`).
- [x] Tedarikçi kartı: yurt dışı / Türkiye / KKTC, para birimi, IBAN/SWIFT, ödeme koşulu (`parties`, `supplier_payment_terms` `migrations/0012`). IBAN denetim basamağıyla doğrulanır. Bir cari hem müşteri hem tedarikçi olabilir.
- [x] Kasa ve banka hesapları: para birimi bazında, hesap planındaki hesabıyla (`money_accounts`; `/kasa-banka`). Kart açılınca hesap planında `100.NN` / `102.NN` alt hesabı kendiliğinden açılır, üst hesap ana hesap olur; tür ve para birimi sonradan değişmez.
- [x] Parti ve stok listesi: parti bazında miktar, SKT ve maliyet; salt okunur (`/stok`). SKT uyarısı ayardaki eşiklerle; maliyet yalnızca `cost.view` izniyle.
- [x] Kullanılmış kart silinemez, pasife alınır. Kartları silen uç yoktur; her kart pasife alınır.
- [x] Arama: ürün ve cari adında Türkçe harflere (İ/ı, Ç, Ş, Ö, Ü) ve büyük/küçük harfe duyarsız arama ([veritabani-tasarimi.md](../veritabani-tasarimi.md) bölüm 6). `search_fold`; caride vergi no ve telefonda da aranır.
- [x] Genel arama kutusu: müşteri ve ürün (üst çubuk; `GET /api/v1/search`). Sonuç kartın penceresini doğrudan açar (`/urunler/{id}`, `/cariler/{id}`). Fatura ve matbu numarası Faz 2'de eklenir.

### 3.9 API temeli

- [-] API dokümanı: `utoipa` ile OpenAPI. **Faz 6'ya taşındı (24.11.2026):** API'nin tek istemcisi kendi arayüzümüz; sözleşme ortak Rust tipleriyle (`api-types`) derleme anında korunuyor. Dışarıdan bir program bağlanacaksa açılır.
- [-] Doğrulama: `garde` ile. **Faz 6'ya taşındı (24.11.2026):** doğrulama alan bazında Türkçe mesajlarla elle yazıldı (`server::input::Errors`, her kartın `validate` fonksiyonu) ve testli; tutar, miktar ve kur kuralları `domain` tiplerindedir. Kütüphane bugün bir şey kazandırmıyor.
- [x] Kimlikler arayüzde üretilir (UUIDv7); aynı kimlikle ikinci istek ikinci kayıt oluşturmaz (`web`, `server`). Ürün kartında; diğer kartlar aynı kalıbı izler (`PUT /api/v1/<kart>/{id}`).

### 3.10 Faz sonu

- [ ] Örnek kayıtların (EUR satış, tahsilat + kur farkı, yerel alış) müşavirle gözden geçirilmesi. **(kullanıcı aracılığıyla)**

## 4. Kabul ölçütleri

- PLAN.md 4.2'deki EUR satış örneği `domain`'de aynı fişi üretir: 120 B 52.500, 600 A 50.000, 391 A 2.500, 621 B 29.400, 153 A 29.400.
- Aynı alacak 51 kurla tahsil edilince müşterinin EUR bakiyesi sıfırlanır ve 646'ya 1.050 TL yazılır.
- Farklı para birimindeki iki tutarı toplayan kod derlenmez.
- FEFO, SKT'si geçmiş partiyi seçmez; 8 adetlik satır 6 + 2 olarak iki partiye bölünür.
- Kur her gün kendiliğinden gelir. Kaynak kapalıyken son kurla devam edilir ve uyarı görünür.
- Ürün, müşteri, tedarikçi ve kasa/banka kartları girilir, düzenlenir, pasife alınır.
- "ISIL" ve "ısıl", "ICSI" ve "icsi" aramaları aynı kayıtları bulur.
- Çalışan rolü kullanıcı yönetimi ve kur düzeltme ekranlarına giremez.
- Bir kartta yapılan her değişiklik değişiklik geçmişinde kim ve ne zaman bilgisiyle görünür.

## 5. Testler

PLAN.md bölüm 10'dan bu faza düşenler:

- **`domain` birim testleri ve proptest:**
  - Her belgeden üretilen yevmiye dengelidir (TRY).
  - Dövizli fatura + farklı kurla tahsilat: cari bakiye kendi para biriminde sıfırlanır, kur farkı doğrudur.
  - EUR ile alınıp EUR ile satılan malın EUR kârı kur değişiminden etkilenmez.
  - Farklı para birimindeki tutarlar toplanamaz (derleme zamanı testi; yazıldı).
  - FEFO: SKT'si en yakın ve geçmemiş parti; bölünmüş satırların toplamı istenen miktara eşit.
  - Fiyat önerisi sırası.
- **Entegrasyon testleri:** veritabanı kısıtları (yazıldı: `schema_rules.sql`). Aynı UUID ile iki kez gönderilen kart bir kez yazılır.
- **Yetki testleri:** çalışan rolü yöneticiye ait uçlardan reddedilir. Her yazma işlemi `audit_log`'a düşer.
- **Kur testleri:** TCMB dosyasının örnek kopyasıyla ayrıştırma; kaynak cevap vermediğinde son kurla devam.

## 6. Riskler ve açık noktalar

- **Kur kuralı:** Müşavirin 1. cevabı gelmeden kur türü ve gün kuralı varsayılanla çalışır. Faz 2 başlamadan kesinleşmelidir.
- **Hesap planı:** Kodlar müşavirin planına göre değişebilir. Kod anahtar değildir; eşleme tablosu değişir, kod değişmez.
- **Rapor para birimi:** EUR karşılıkları yönetim raporu içindir; denge yalnızca TRY'de zorlanır (PLAN.md 4.1).
- **Türkçe arama:** Seçildi: arama `search_fold()` ile (büyük/küçük harf ve Türkçe harf farkı kaldırılır, `migrations/0011`), sıralama ICU Türkçe harmanlamasıyla (`COLLATE "tr-x-icu"`). Veritabanının yerel ayarına bağlı değildir.
- **Arayüz bileşenleri:** Tablo ve form bileşenleri beklenenden uzun sürebilir (PLAN.md 11).

## 7. Bu fazda yok

- Belge kesme (satış, alış, tahsilat, masraf): Faz 2. Bu fazda yalnızca kuralları ve testleri yazılır.
- İthalat masrafı ve açılış maliyeti dağıtımı, yazıyla tutar: Faz 2.
- Stok hareketi doğuran ekranlar (sayım, ödünç, üretim): Faz 2 ve 3.
- Personel kartı ve maaş: Faz 2.
- Fatura ve matbu numarasıyla arama: Faz 2.
- Raporlar ve pano: Faz 4.
