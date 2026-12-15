# Dirhem: Proje Planı

KKTC'de KDV mükellefi ticaret işletmeleri için muhasebe ve stok programı. İlk sürüm, medikal sarf malzemesi dağıtan bir işletmenin ihtiyaçlarına göre yazıldı. İki parçadan oluşuyor:

- **Sunucu:** Ofiste duran monitörsüz bir Raspberry Pi. Rust API ve PostgreSQL burada çalışır.
- **Arayüz:** Leptos ile yazılmış tek bir web uygulaması. Ofis ağındaki bilgisayardan ve telefondan (Android ve iPhone) tarayıcıyla kullanılır. Ofis dışından erişim yoktur.

İlgili belgeler:

- Fazlara bölünmüş iş listeleri: [docs/fazlar/README.md](docs/fazlar/README.md)
- Açık kaynak ve servis planı (Faz 7–14): [docs/acik-kaynak-plani.md](docs/acik-kaynak-plani.md)

*Taslak v6 · 24 Kasım 2026*

### v6'da ne değişti

Programı kullanacak kişinin 52 soruya verdiği cevaplara göre:

| Konu | v5 | v6 |
|---|---|---|
| Saha satışı | Android'de çevrimdışı uygulama, akşam senkronizasyon | **Plandan çıkarıldı.** Tüm satışlar ofiste hazırlanıyor, araçta stok taşınmıyor, telefonlar hem Android hem iPhone. Yerine telefona uyumlu web ekranları geldi (bölüm 5). |
| Erişim | Yalnızca ofis ağı | Yalnızca ofis ağı: bilgisayar ve telefon. VPN ve evden erişim yok (24.11.2026 kararı). |
| Lot | Her partide lot + SKT | Lot gerekmiyor. SKT takibi kalıyor; uyarı 6 ay ve 3 ay kala. |
| Birim ve depo | Kutu + adet, iki depo | Yalnızca adet, tek depo |
| Barkod | GS1 okuma çekirdekte | Ertelendi; kutularda barkod olup olmadığı belli değil |
| Fiyat | Son fiyat önerisi | Müşteriye özel fiyat ve iskonto çekirdekte |
| Yeni kapsam | – | Teklif/proforma, çek, ödünç mal, üretim girişi, haftalık otomatik rapor, değişiklik geçmişi ekranı |
| Açılış stoğunun maliyeti | Açık soru | Toplu alımın tahmini bedeli, satış değerine göre dağıtılacak |
| Ofis dışı yedek | Açık soru | Bulut |
| Rapor para birimi | Belirtilmemişti | Yönetim raporları EUR ile. Resmi defter TL, kur kaynağı KKTC Merkez Bankası (09.12.2026'ya kadar TCMB). |
| Fatura baskısı | A4 ya da matbu form | A4 boyutunda PDF, yazıcı modelinden bağımsız. Matbu form için şablon matbaanın formuna uyarlanır. |

---

## 1. Alınan kararlar

| Konu | Karar |
|---|---|
| İşletme | KKTC'de medikal sarf malzemesi dağıtımı (kurumsal müşteriler). Tek ofis ve depo. |
| Kullanıcılar | Yönetici ve çalışan. |
| Mevcut durum | Başkasının Python ile yazdığı bir program kullanılıyor. Müşteri borçları da orada izleniyor. Veriler o programdan aktarılacak. |
| Ülke ve vergi | **KKTC, KDV mükellefi.** Faturalarda %5 (çoğunluk), %16 ve %0 KDV var. |
| Para birimi | **Satışların ana para birimi EUR.** TL ve USD faturalar da var. Resmi defter TL ile tutulur; kullanıcı raporlarına EUR ile bakar. Kur kaynağı KKTC Merkez Bankası (09.12.2026 kararı; önce TCMB'ydi). |
| Muhasebe kapsamı | Kullanıcı ön muhasebe ekranlarıyla çalışır. Arka planda her işlem çift taraflı kayda dönüşür. Resmi defterler mali müşavirde kalır. Program müşavire her ay firma bazında ödemeleri ve cari durumu hazırlar. |
| Satış akışı | Sipariş telefonla gelir → ofiste fatura kesilir ve mal hazırlanır → müşteriye fatura ve ürünler teslim edilir. Her satış faturalıdır. İrsaliye kullanılmıyor. Teklif ve proforma PDF olarak gönderilir. |
| Fiyat | Fiyat müşteriye göre değişir. Program o müşterinin anlaşmalı fiyatını ya da son fatura fiyatını önerir. İskonto da müşteriye göredir. |
| İade | Müşteri mal iade ettiğinde fatura iptal ediliyor. |
| Stok | Partiye göre izlenir: son kullanma tarihi (SKT) ve maliyet. Lot numarası zorunlu değil. Stok ve satış adetle tutulur. Tek depo. Sayım ayda bir. İthalat masrafları ürün maliyetine dağıtılır. |
| Stokta olmayan mal | Müşteri stokta olmayan ürün istediğinde ürün başka firmadan ödünç alınıyor ya da işletme kendi üretiyor. İkisi de kayıt altına alınır. |
| Fatura | Matbu form A4 boyutunda, iki eş yarılı ve gövdesi boş. Program gövdeyi PDF olarak iki yarıya da basar; yazıcı modeli fark etmez. Bir formda en çok 15 kalem. Programın fatura numarası ve matbu fatura numarası birlikte tutulur. |
| Ödeme | Cari hesap üzerinden: havale/EFT, çek, nakit. Vade müşteriye göre 30, 60 ya da 90 gün. Teslimatta bazen nakit alınıyor. EUR faturanın TL ile ödenmesi çok nadir. Kart POS yok. |
| Alış | Yurt dışından, Türkiye'den ve KKTC'den. Yurt dışı ve Türkiye alımlarında ödeme mal gelmeden, fatura çıkınca yapılır. İthalat masrafları: navlun, gümrük, nakliye, gümrükçü hizmet bedeli. |
| Personel ve gider | Maaşlar TL, avans yok. Bordro hesabı mali müşavirde kalır. Giderler: kira, elektrik, su, yemek, ofis, araç, tamir, müşterilere verilen hediyeler (stoktaki ürünlerden), kongre destekleri. Demirbaşlar ayrıca listelenir. |
| Raporlar | Yönetim raporları EUR ile. Haftada bir otomatik özet, program içinde. Her rapor istenince anında alınır. Ürün bazında kâr görülür. |
| Arayüz | Leptos (CSR). Tek web uygulaması: veri girişi bilgisayarda, sık kullanılan işler telefonda da rahat. |
| Backend | Rust: Axum + sqlx, REST/JSON API. |
| Veritabanı | PostgreSQL 17 |
| Sunucu donanımı | Raspberry Pi 5, 8 GB (mevcut). Monitör bağlanmaz. NVMe SSD ve UPS alınacak. |
| Erişim | Yalnızca ofis ağından: bilgisayar ve ofis WiFi'ına bağlı telefonlar. Ofis dışından erişim ve VPN yok; internete açık port yok. Ofiste internet ve WiFi var. |
| Yedek | Gece yedeği ve şifreli bulut kopyası. |
| Ürünler | Varyant matrisi yok. |

### 1.1 Muhasebe soruları

Bu sorular mali müşavir için hazırlanmıştı. Bir kısmını kullanıcı cevapladı; kalanlar müşavire sorulacak. Programda bunların hepsi ayar ya da tablo olarak durur, koda gömülmez.

**Kullanıcının cevapladıkları:**

| Konu | Cevap |
|---|---|
| Defter para birimi | Müşavir defterleri TL ile tutuyor. Kullanıcı kendi raporlarını EUR ile yapıyor. |
| Kur kaynağı | İlk cevap TCMB'ydi. 09.12.2026'dan beri KKTC Merkez Bankası kuru: KKTC vergi mevzuatı dövizli işlemin matrahında KKTC Merkez Bankası kurunu esas alır. |
| KDV oranı | Ürünün oranı ithalat belgelerinden ve alış faturasından belli oluyor. |
| Fatura biçimi | Matbu form. Baskı, matbaanın verdiği şablona uyarlanacak. |
| İthalat masrafları | Masraf kalemleri tek tek ya da toplu girilebilmeli. |
| Müşavire verilecek veri | Her ay: firmaların ödemeleri ve aylık firma durumu. |
| Belge saklama süresi | 5 yıl. |

**Müşavire sorulacaklar:**

1. **Kur:** KKTC Merkez Bankası'nın hangi kuru (döviz alış / döviz satış / efektif satış) ve hangi günün kuru (fatura günü / bir önceki gün) kullanılır? Bir eski Bakanlar Kurulu kararnamesi "işlemin yapıldığı günkü KKTC Merkez Bankası'nın açıkladığı efektif satış kuru" diyor; program şimdilik döviz alış kullanıyor.
2. **Kur farkı:** EUR alacak tahsil edilirken oluşan kur farkı nasıl kaydedilir? Kur farkı faturası gerekir mi? Dönem sonunda dövizli bakiyeler değerlenir mi?
3. **KDV:** İthalatta ödenen KDV indirilebiliyor mu? KDV beyannamesi için hangi döküm gerekiyor?
4. **Hesap planı:** Müşavirin kullandığı hesap planı ve kodlar.
5. **İade:** Müşteri mal iade ettiğinde fatura iptali yeterli mi, iade faturası mı gerekir? KDV beyanı verilmiş bir aya ait fatura iptal edilebilir mi?
6. **Ödünç mal:** Başka firmadan ödünç alınan ve sonra aynı malla geri verilen ürünler nasıl kaydedilmeli?
7. **Demirbaş, hediye ve kongre destekleri:** Hangi hesaplarda izlenmeli? KDV'leri indirilebilir mi?
8. **İthalat maliyeti:** Girilen masrafların hepsi ürün maliyetine eklenir mi, gider yazılması gereken var mı?
9. **Müşavire veri:** Firma ödemeleri ve aylık firma durumu dışında istediği döküm var mı (fatura listesi, KDV listesi)? Hangi formatta?

---

## 2. Temel tasarım ilkeleri

Bu kurallar ilk günden hem kodda hem veritabanında zorlanacak.

1. **Para asla float ile tutulmaz ve her tutar para birimini taşır.**
   - Rust'ta `Money { amount: Decimal, currency: Currency }` kullanılır; farklı para birimleri tür sistemi yüzünden toplanamaz.
   - Veritabanında tutarlar `NUMERIC(18,2)`, birim fiyat ve maliyetler `NUMERIC(18,4)`, kurlar `NUMERIC(18,6)` olur. Miktarlar tam sayıdır (adet).
   - Mevcut programdaki `5714.299999999999` gibi küsurat hataları bu yüzden oluşmaz.
2. **Her belge kendi para biriminde kalır ve üç tutar taşır.** Kendi para birimindeki tutar, TL karşılığı (resmi defter için) ve EUR karşılığı (yönetim raporları için). Karşılıklar belge tarihindeki kurla hesaplanır ve belgeyle birlikte saklanır. Kur sonradan değişse de kesilmiş belge değişmez.
3. **Her iş belgesi sunucuda tek transaction içinde yazılır.** Örneğin satış faturası = belge + parti bazında stok hareketleri + yevmiye fişi. Ya hepsi yazılır ya hiçbiri.
4. **Yevmiye fişi her zaman dengelidir.** Borç = alacak kuralını hem domain kodu hem veritabanı (deferred constraint trigger) denetler. Denge TL üzerinden kurulur.
5. **Kesinleşmiş kayıt değiştirilmez ve silinmez.**
   - Düzeltme için belge iptal edilir (ters kayıt atılır) ve yenisi kesilir. İptal için neden yazmak zorunludur.
   - Yönetici şifresiyle arkadan düzeltme yolu yoktur. Kullanıcının mevcut programdaki en büyük şikâyeti budur: hatalar yönetici şifresiyle düzeltiliyor ve kimin neyi değiştirdiği izlenemiyor.
6. **Dönem kilidi vardır.** Kilit tarihinden önceye kayıt atılamaz (ör. müşavire veri teslim edildikten sonra).
7. **Numaralar denetlenir.**
   - Program fatura numarası seri başına boşluksuz sayaçla üretilir. Postgres `SEQUENCE` boşluk bıraktığı için kullanılmaz.
   - Matbu fatura numarası benzersizdir; tekrar girilemez. Boşluklar raporlanır. (Mevcut sistemde tekrarlar ve boşluklar var.)
8. **Stok partiye göre tutulur.** Her stok girişi bir partidir: ürün, SKT, maliyet. Satış hangi partiden düştüğünü bilir. SKT'si geçmiş parti satılamaz.
9. **Stok eksiye düşmez.** Stokta olmayan mal satılacaksa yönetici izin verir ve satır "stoğu bekleyen satış" olarak işaretlenir. Mal gelince (alış, ödünç ya da üretim) eşlenir; o zamana kadar raporda bekler. Mevcut sistemde satış satırlarının %20'si eksi stok onayıyla geçmiş.
10. **Her belgenin kimliği arayüzde üretilir.** Kimlik UUIDv7'dir. Bağlantı koptuğunda ya da düğmeye iki kez basıldığında aynı belge sunucuya bir kez yazılır.
11. **İş mantığı saf bir Rust crate'inde durur.** Döviz çevirisi, KDV hesabı, muhasebeleştirme kuralları, maliyet hesabı, parti seçimi (FEFO), fiyat önerisi, yazıyla tutar IO içermeyen `domain` crate'indedir. Bu kodu hem sunucu hem arayüz (WASM) çalıştırır.
12. **Denemeler canlı sistemde yapılmaz.** Pi'de ayrı bir test ortamı (ayrı veritabanı ve servis) bulunur. Mevcut sistemde 9 test faturası canlıda kesilip iptal edilmiş.
13. **Denetim izi tutulur ve görünürdür.** Her yazma işlemi (kim, hangi cihazdan, ne zaman, neyi değiştirdi) append-only `audit_log` tablosuna düşer. Yönetici bunu "Değişiklik geçmişi" ekranından izler (bölüm 6.11).
14. **Zaman kuralları.** Zaman damgaları `timestamptz`, belge tarihleri `date` tipindedir. Saat dilimi `Europe/Nicosia`'dır: kışın UTC+2, yazın UTC+3. Türkiye'nin sabit UTC+3 saatinden farklıdır; `Europe/Istanbul` kullanılırsa kış aylarında belge saatleri 1 saat kayar.

---

## 3. Mimari

```
 OFİS AĞI (WiFi / LAN)
 ┌─────────────────────────────────────────────────────────────────┐
 │  Raspberry Pi 5 (monitörsüz sunucu, sabit IP)                   │
 │    Caddy: HTTPS                                                 │
 │      ├─ dirhem-server (Axum)            canlı ortam             │
 │      │    ├─ /api/v1/*        REST API                          │
 │      │    ├─ /*               arayüz (Leptos WASM)              │
 │      │    └─ domain crate                                       │
 │      └─ dirhem-server (test)            ayrı port, ayrı veritabanı
 │    PostgreSQL 17 ── gece yedeği ──► USB disk + şifreli bulut kopyası
 │    Zamanlanmış işler: günlük kur, haftalık özet, yedek          │
 │                                                                 │
 │  Ofis bilgisayarı / ofisteki telefon ──► arayüz                 │
 └─────────────────────────────────────────────────────────────────┘
 Ofis dışından erişim yok: internete açık port yok, VPN yok.
```

**Neden SSR değil de CSR?** Böylece API tek ve net bir sınır olur. Sunucu sayfa render etmekle uğraşmaz, arayüz statik dosya olarak sunulur.

**Neden ayrı bir mobil uygulama yok?** Gerekçesi bölüm 5.3'te. Kısaca: satışların tamamı ofiste hazırlanıyor, telefonlar iki ayrı platformda ve tek bir web uygulaması hepsinde çalışıyor.

### 3.1 Depo yapısı (Cargo workspace)

```
dirhem/
├── Cargo.toml              # workspace
├── crates/
│   ├── domain/             # saf iş mantığı: Money + Currency, kur çevirisi, KDV, muhasebeleştirme
│   │                       #   kuralları, parti seçimi (FEFO), maliyet dağıtımı, fiyat önerisi, yazıyla tutar.
│   │                       #   IO yok; sunucuda ve WASM'da çalışır.
│   ├── api-types/          # REST DTO'ları (serde); sunucu ve arayüz paylaşır
│   ├── server/             # Axum: route'lar, auth, servisler, repository'ler (sqlx), PDF,
│   │                       #   zamanlanmış işler (kur, haftalık rapor)
│   ├── migrate-legacy/     # mevcut programdan veri aktarımı (CLI)
│   └── web/                # arayüz (Leptos CSR, Trunk)
├── migrations/             # sqlx migrate, yalnızca ileri yönlü
├── compose.yaml            # geliştirme ve testler için yerel PostgreSQL
├── deploy/                 # systemd unit ve timer'ları (canlı + test), Caddyfile, kurulum / dağıtım / yedek betikleri
├── templates/              # baskı şablonları (matbu fatura, teklif, ekstre), içe aktarma Excel şablonları
├── documents/              # mevcut programın dışa aktarımları (müşteri verisi, repoya girmez)
└── docs/
```

`documents/` müşteri verisi içerdiği için `.gitignore`'a eklenir.

### 3.2 Kütüphaneler

| İhtiyaç | Seçim |
|---|---|
| HTTP | `axum`, `tower-http` (statik dosya, sıkıştırma, trace) |
| Veritabanı | `sqlx` (derleme zamanında kontrol edilen sorgular, `rust_decimal`, `chrono`, `uuid` özellikleri açık) |
| Para / tarih / kimlik | `rust_decimal`, `chrono` + `chrono-tz`, `uuid` (v7) |
| Döviz kuru | Günlük kur KKTC Merkez Bankası'nın XML bülteninden `curl` ile çekilir; bülten geçerli olduğu her güne yazılır. Elle giriş ve düzeltme her zaman mümkündür. |
| Oturum | Kendi `sessions` tablomuz: çerezde rastgele anahtar, veritabanında özeti. Kimin, hangi cihazdan bağlı olduğu görülür ve bir kullanıcının oturumları kapatılabilir. Cookie: HttpOnly, Secure, SameSite=Strict |
| Parola | `argon2` (Argon2id) |
| Doğrulama | `garde` (domain crate'inde durur) |
| Hata | `thiserror`, HTTP'ye RFC 9457 `problem+json` olarak döner |
| API dokümanı | `utoipa` (OpenAPI) |
| Log | `tracing`, çıktı journald'a gider |
| Excel | `calamine` (okuma: içe aktarım ve geçiş), `rust_xlsxwriter` (rapor çıktısı) |
| PDF | Typst, kütüphane olarak sunucunun içinde (`crates/print`). Şablonlar ve yazı tipi (Liberation Sans) ikiliye gömülüdür; Pi'de ayrı bir program gerekmez ve çıktı her makinede bayt bayt aynıdır. |
| Zamanlanmış işler | systemd timer'ları sunucunun CLI alt komutlarını çağırır: kur çekme, haftalık rapor, yedek |
| Test | `sqlx::test` (gerçek Postgres), `proptest` |

### 3.3 Arayüz (Leptos)

- Leptos CSR + `leptos_router`, Trunk ile derleme, Tailwind CSS.
- API istemcisi `gloo-net` kullanır ve `api-types` tiplerini paylaşır. API sözleşmesi bozulursa derleme hata verir.
- **Yerleşim:** Solda menü, üstte kullanıcı çubuğu, ortada sayfa. Telefonda menü düğmeyle açılır. Henüz yazılmamış bölümler menüde "yakında" olarak görünür.
- **Duyarlı tasarım.** Veri girişi ekranları (fatura, alış, ithalat) bilgisayar için tasarlanır. Bölüm 5.2'deki işler telefonda tek elle yapılabilecek kadar sadedir.
- **Bilgiye hızlı erişim.** Kullanıcının mevcut programda beğendiği şey bu. Her ekranda genel arama bulunur: müşteri, ürün, fatura numarası, matbu numara.
- **Ekosistem dar olduğu için bazı bileşenleri kendimiz yazacağız ve buna baştan zaman ayıracağız:** veri tablosu (sıralama, sayfalama, filtre), tarih seçici, para birimli tutar girişi (`1.234,56 €`), fatura satır editörü (parti ve fiyat önerisiyle), modal ve toast.
- **Ürün seçimi:** Aynı adlı farklı ürünler olduğu için (ör. üç farklı "100 MM DISH") listelerde ürün her zaman "ad · marka · kod" olarak gösterilir.
- Grafikler için basit SVG bileşenleri ya da `charming` (ECharts) kullanılır.
- Veri girişi klavyeyle hızlı yapılabilmeli: Tab ve Enter ile satır ekleme, kısayollar.
- **Yazdırma:**
  - Matbu fatura, teklif/proforma ve ekstre sunucunun ürettiği PDF'ten basılır. Tarayıcının kendi yazdırması ölçek ve kenar boşluğu ayarlarına duyarlıdır; iki yarılı matbu formda içeriğin kaymasına yol açar.
  - Bütün PDF'ler A4 boyutundadır. Yazıcı modeline bağlı ayar yoktur.
  - Raporlar tarayıcının print CSS'iyle basılır.

---

## 4. Muhasebe çekirdeği

### 4.1 Nasıl çalışır

Kullanıcı yevmiye fişi görmez. Fatura, alış, ithalat, tahsilat, masraf gibi belgelerle çalışır. Belge sunucuda kaydedilince `domain::posting` modülü o belgeden yevmiye satırlarını üretir. Bu saf bir fonksiyondur: `(Belge, Kur) → Vec<YevmiyeSatırı>`.

**Döviz:**
- Defter para birimi TL'dir. Her yevmiye satırı TL tutarını ve ayrıca orijinal para birimini, orijinal tutarı ve kuru taşır.
- **Rapor para birimi EUR'dur.** Kullanıcı raporlarına EUR ile bakıyor. Bunun için her yevmiye satırı ve her parti maliyeti EUR karşılığını da taşır.
  - EUR ile alınan malın EUR maliyeti alış belgesindeki tutardır, araya kur çevirisi girmez. EUR ile alınıp EUR ile satılan malın kârı kur dalgalanmasından etkilenmeden görülür.
  - TL ve USD işlemler belge tarihindeki kurla EUR'ya çevrilir.
  - EUR karşılıkları yönetim raporları içindir, ikinci bir resmi defter değildir. Denge kuralı yalnızca TL'de zorlanır.
- Cari bakiyeler para birimi bazında izlenir: bir müşterinin hem EUR hem TL bakiyesi olabilir. Ekstre kendi para biriminde basılır.
- **Kur farkı:** Dövizli alacak, kesildiği günden farklı bir kurla tahsil edilince oluşur ve otomatik kaydedilir (646 Kambiyo Kârları / 656 Kambiyo Zararları). Dönem sonu değerleme, müşavirin cevabına göre açılır.

**Cari hesaplar:** Her müşteri için ayrı alt hesap açılmaz. Tek bir 120 / 320 kontrol hesabı vardır, yevmiye satırında `party_id` alanı tutulur. Bir carinin ekstresi, o `party_id`'ye ait satırlardan oluşur.

**Stok ve maliyet:**
- Sürekli envanter yöntemi kullanılır. Maliyet parti bazında tutulur: her partinin kendi birim maliyeti vardır (ithalat masrafları dahil).
- Satılan malın maliyeti (SMM) satışın düştüğü partilerin maliyetinden hesaplanır. Böylece FEFO ile seçilen parti, maliyet hesabının da kaynağı olur.
- Açılış stoğunun maliyeti tahmini olarak hesaplanır (bölüm 4.4).

### 4.2 Örnek kayıtlar

Kurlar yalnızca örnek amaçlıdır.

**EUR satış faturası:** 1.000 EUR + %5 KDV = 1.050 EUR. Fatura günü kuru 50,00 TL. Satılan partinin maliyeti 600 EUR (açılışta 29.400 TL olarak kaydedilmiş).

| Hesap | Borç (TL) | Alacak (TL) | Orijinal |
|---|---:|---:|---|
| 120 Alıcılar (cari: X Tüp Bebek) | 52.500,00 | | 1.050,00 EUR |
| 600 Yurt İçi Satışlar | | 50.000,00 | 1.000,00 EUR |
| 391 Hesaplanan KDV | | 2.500,00 | 50,00 EUR |
| 621 Satılan Ticari Mallar Maliyeti | 29.400,00 | | |
| 153 Ticari Mallar (parti: SKT 03/2028) | | 29.400,00 | |

Bu satışın TL defterindeki brüt kârı 50.000 − 29.400 = 20.600 TL'dir. EUR raporunda brüt kâr 1.000 − 600 = 400 EUR görünür. 400 EUR fatura günü kuruyla 20.000 TL eder; aradaki 600 TL, malın alındığı günden bu yana kurun artmasından gelir.

**Tahsilat:** Müşteri 1.050 EUR'yu havaleyle ödüyor. Tahsilat günü kuru 51,00 TL.

| Hesap | Borç (TL) | Alacak (TL) | Orijinal |
|---|---:|---:|---|
| 102 Bankalar (EUR hesabı) | 53.550,00 | | 1.050,00 EUR |
| 120 Alıcılar (cari: X Tüp Bebek) | | 52.500,00 | 1.050,00 EUR |
| 646 Kambiyo Kârları | | 1.050,00 | |

Müşterinin EUR bakiyesi sıfırlanır; kur farkı otomatik oluşur.

**Çekle tahsilat:** Çek alınınca 101 Alınan Çekler borçlanır, 120 Alıcılar alacaklanır. Çek bankada tahsil edilince 102 Bankalar borçlanır, 101 alacaklanır. Kur farkı çekin tahsil edildiği gün hesaplanır.

**İthalat:** Yurt dışı ve Türkiye alımlarında ödeme mal gelmeden yapılır.
1. Ödeme: 159 Verilen Sipariş Avansları borç, 102 Bankalar alacak.
2. Mal gelince: mallar partileriyle 153'e girer, avans kapanır.
3. Navlun, gümrük, nakliye ve gümrükçü hizmet bedeli ithalat dosyasına bağlanır ve kalemlere dağıtılır (bölüm 6.6).

İthalatta ödenen KDV'nin indirilip indirilemeyeceği müşavirle netleşecek.

### 4.3 Başlangıç hesap planı (seed)

Tekdüzen Hesap Planı yapısında, işletmeye gereken alt küme. Kodlar müşavirin kullandığı plana göre eşlenecek. Kaynak KKTC Gelir ve Vergi Dairesi'nin Tek Düzen Hesap Planı Kılavuzu'dur; uyum ve açık konular [docs/kktc-tekduzen-uyumu.md](docs/kktc-tekduzen-uyumu.md) belgesinde.

- **Hazır değerler:** 100 Kasa (TL, EUR, USD) · 101 Alınan Çekler · 102 Bankalar (para birimi bazında hesaplar)
- **Ticari alacak ve borçlar:** 120 Alıcılar · 320 Satıcılar · 159 Verilen Sipariş Avansları (ithalat ön ödemeleri)
- **Personel:** 335 Personele Borçlar
- **Stok:** 153 Ticari Mallar · 197 Sayım ve Tesellüm Noksanları · 397 Sayım ve Tesellüm Fazlaları
- **Duran varlık:** 255 Demirbaşlar
- **Vergi:** 191 İndirilecek KDV · 391 Hesaplanan KDV · 360 Ödenecek Vergi ve Fonlar
- **Özkaynak:** 500 Sermaye
- **Gelir tablosu:** 600 Yurt İçi Satışlar · 601 Yurt Dışı Satışlar · 610 Satıştan İadeler · 621 Satılan Ticari Mallar Maliyeti · 646 Kambiyo Kârları · 656 Kambiyo Zararları
- **Giderler (7/A seçeneği):** 760 Pazarlama Satış ve Dağıtım · 770 Genel Yönetim · 780 Finansman Giderleri. Yıl sonunda 761 / 771 / 781 yansıtma hesaplarıyla 631 / 632 / 660'a aktarılır. Kredinin kur zararı 780'e yazılır. Müşavir 7/B isterse eşleme değiştirilir.
- **Yıl sonu:** 690 Dönem Kârı veya Zararı · 692 Dönem Net Kârı veya Zararı · 590 / 591.
- **Ödünç mal:** Hangi hesapta izleneceği müşavirle netleşecek.

Hesap planı ve belge türü → hesap eşlemeleri kodda sabit durmaz, ayar tablolarında tutulur.

### 4.4 Açılış ve dönem işlemleri

**Açılış (mevcut programdan geçiş):**
- **Ürünler, müşteriler ve tedarikçiler** mevcut programdan aktarılır. Bu sırada veri temizlenir (bölüm 9, Faz 2).
- **Açılış stoğu sayımla girilir:** ürün, miktar (adet), SKT. Kullanıcı zaten ayda bir sayım yapıyor; geçiş günü yapılan sayım açılış stoğu olur.
- **Açılış stoğunun maliyeti:** Mallar toplu alındığı için ürün bazında maliyet yok. Toplu alımın toplam bedeli kullanıcıdan alınır. Yöntem:
  1. Toplu alımdaki her ürün için "miktar × tipik satış fiyatı" hesaplanır. Tipik satış fiyatı geçmiş fatura kalemlerinin ortalamasıdır.
  2. Toplam bedel ürünlere bu değerlerin oranında dağıtılır. Her ürünün payı miktarına bölünerek birim maliyet bulunur.
  3. Geçiş günü elde kalan miktarlar bu birim maliyetle açılır.
  4. Bu partiler "tahmini maliyet" olarak işaretlenir; kâr raporunda bu partilerden yapılan satışlar ayrı gösterilir.

  Toplu alımın 29.08.2026'da programa Excel ile girilen ilk stok olduğu varsayılıyor. Varsayım yanlış çıkarsa dağıtım yeniden hesaplanır. Toplu alımdan sonra programa girilen alışlarda fiyat varsa o partiler gerçek maliyetle açılır.
- **Cari açılış bakiyeleri** para birimi bazında girilir (ör. müşteri X: 4.200 EUR + 0 TL). Borçlar mevcut programda izleniyor; tahsilat ve bakiye dökümü oradan alınacak.
- **Geçmiş faturalar** (13 aylık) salt okunur arşiv olarak aktarılır. Kalem fiyatları da gelirse müşteriye özel fiyatlar ilk günden dolu olur.

**Dönem işlemleri:**
- **Ay sonu:** Stok sayımı, KDV dökümü, müşavire veri teslimi, isteğe bağlı dönem kilidi.
- **Yıl sonu:** Kur değerlemesi (müşavirin cevabına göre), kapanış ve açılış fişleri (Faz 5).

---

## 5. Erişim ve telefondan kullanım

### 5.1 Erişim

Program yalnızca ofis ağından kullanılır: ofis bilgisayarı ve ofis WiFi'ına bağlı telefonlar. Ofis dışından erişim ve VPN yoktur (24.11.2026 kararı).

- **Pi internete port açmaz.** İnternete yalnızca dışarıya giden bağlantılar çıkar.
- **Adres:** `https://dirhem.local`. Test ortamı aynı adreste ayrı porttadır.
- **HTTPS:** Caddy kendi sertifika otoritesiyle sertifika üretir. Kök sertifika her cihaza bir kez kurulur; kurulmazsa tarayıcı uyarı gösterir.
- **Güvenlik:** Her kullanıcı kendi parolasıyla girer. Oturum zaman aşımı ve başarısız giriş kilidi vardır. Kaybolan telefonun oturumları yönetici tarafından kapatılır.
- Kullanıcı akşamları evden fatura girdiğini söylemişti; bu kararla evden giriş yapılamaz. İhtiyaç doğarsa VPN sonradan eklenebilir (bölüm 12).
- Karar 24.11.2026'da yeniden onaylandı: sistem kapalı kalır. Ofis dışından erişim gerekirse sunucu barındırmaya (host) taşınır ya da VPN eklenir; internetsiz telefon satışı ve eşitleme yine plana girmez (bölüm 5.3).

### 5.2 Telefon ekranları

Telefonda en çok yapılacak işler için sade ekranlar hazırlanır:

- Müşteri bakiyesi ve ekstre
- Tahsilat girişi (teslimatta alınan nakit ya da çek)
- Fatura ve teklif görüntüleme, PDF'i WhatsApp ya da e-postayla paylaşma
- Faturayı "teslim edildi" olarak işaretleme
- Stok sorgulama (ürün, miktar, SKT)
- Stok sayımı (raf başında)
- Pano: ciro, vadesi geçen alacaklar, SKT uyarıları

Fatura kesme telefonda da çalışır ama asıl olarak bilgisayar için tasarlanır. Uygulama telefonun ana ekranına kısayol olarak eklenebilir (PWA). İnternetsiz çalışmaz.

**Karar (25.11.2026):** Telefona özel ekran yoktur; web arayüzünün mobil uyumlu (duyarlı) olması yeterlidir. Faz 3'te yazılan ayrı telefon ekranları (`/telefon`) kaldırıldı; yukarıdaki işler normal sayfalarla (cari, tahsilat, stok, sayım, teslimat) telefonda da yapılır. Gerçek cihaz denemesi beklenmez. Bütün sayfaların telefon genişliğine sığdığı `e2e/responsive.test.cjs` ile denenir.

### 5.3 Neden çevrimdışı saha uygulaması yok

v5'te Android'de internetsiz çalışan bir satış uygulaması ve akşam senkronizasyonu vardı. Kullanıcının cevapları bunu gereksiz kılıyor:

- Satışların tamamı ofiste başlıyor: sipariş telefonla geliyor, fatura ve mal ofiste hazırlanıyor, sonra teslim ediliyor.
- Araçta stok taşınmıyor. Mallar tek yerde duruyor.
- Telefonlar hem Android hem iPhone. Yalnızca Android'e yazılan uygulama bir telefonda çalışmaz.
- Ofiste ve evde internet var.

Tek web uygulamasının kazandırdıkları:
- Senkronizasyon yok. Çakışma, eşitlenmemiş satışın telefonda kaybolması ve araç stoğu mutabakatı gibi sorunlar baştan oluşmaz.
- Tek kod tabanı; telefona uygulama dağıtımı ve güncellemesi yok.

Çevrimdışı uygulamanın ayrıntılı tasarımı (senkronizasyon, araç stoğu, cihaz eşleştirme) önceki plan sürümünde (v5) vardı. İleride araçtan satış başlarsa oradan devam edilir (Faz 6).

---

## 6. Modüller

### 6.1 Stok ve partiler

- **Ürün kartı:**
  - Zorunlu alanlar: stok kodu ve ad. Marka varsa girilir; mevcut ürünlerin bir kısmında marka yok.
  - Diğer alanlar: tür (stoklu mal / hizmet), kategori, KDV oranı, varsayılan para birimi, isteğe bağlı liste fiyatı, kritik stok seviyesi, kutu içi adet, aktif/pasif.
  - "SKT takibi" ürün bazında açılıp kapatılır (ör. cihazda ve hizmette yok).
  - Hizmet türündeki kalemler (ör. montaj, tamir) stok tutmaz.
  - KDV oranı alış ya da ithalat belgesinden gelir. Alışta girilen oran karttakinden farklıysa program uyarır ve kartı güncellemeyi önerir.
- **Birim:** Stok ve satış adetle tutulur. Kutuyla gelen mal alış girişinde "5 kutu × 100" yazılarak adede çevrilir.
- **Parti:** ürün + SKT + birim maliyet + giriş belgesi. Lot numarası isteğe bağlı bir not alanıdır.
- **Hareketler:** `stock_movements` tablosuna yalnızca ekleme yapılır (append-only). Her hareket bir partiye bağlıdır. Anlık bakiyeler `lot_balances` tablosunda aynı transaction içinde güncellenir.
- **Hareket türleri:** açılış, yerel alış, ithalat, satış, satış iptali, satış iadesi, alış iadesi, ödünç giriş, ödünç iade, üretim girişi, bedelsiz çıkış (hediye/numune), sayım farkı, imha (SKT geçmiş).
- **FEFO:** Satışta ilk olarak SKT'si en yakın parti önerilir. Kullanıcı başka parti seçebilir.
- **SKT uyarıları:** SKT'sine 6 ay ve 3 ay kalan partiler ana ekranda ve haftalık raporda listelenir. Eşikler ayardan değişir. SKT'si geçmiş parti satılamaz, imha ya da iade hareketiyle stoktan çıkarılır.
- **Stok sayımı:** Ayda bir, telefondan raf başında yapılır. Ürün ve SKT bazında sayılır. Fark çıkarsa düzeltme hareketi ve 197 / 397 kaydı oluşur.
- **Tek depo.** İkinci bir yer açılırsa şemaya depo alanı eklenir.

### 6.2 Cari hesaplar

- **Müşteri kartı:** unvan, vergi no, vergi dairesi, adres, telefon, e-posta, varsayılan para birimi, vade günü (30 / 60 / 90), varsayılan iskonto oranı, risk limiti (para birimi bazında), notlar.
  - Mevcut müşteri listesinde yalnızca unvan dolu. Adresler kullanıcıda var. Vergi numarası bazı müşterilerde var, bazılarında yok; bu yüzden zorunlu alan değildir.
  - Fatura için hangi alanların zorunlu olduğu müşavirle netleşir.
- **Tedarikçi kartı:** yurt dışı / Türkiye / KKTC, para birimi, IBAN/SWIFT, ödeme koşulu (ön ödemeli / vadeli).
- **Ekstre:** Para birimi bazında, devir bakiyeli. EUR ve TL hareketleri ayrı sütunlarda gösterilir. PDF olarak basılır ya da WhatsApp/e-posta ile gönderilir.
- **Bakiye listesi:** Para birimi bazında; toplam, güncel kurla EUR karşılığı olarak gösterilir.

### 6.3 Borç / alacak

- **Tahsilat ve tediye (ödeme) fişleri:** Havale/EFT, nakit ya da çek; EUR, TL ya da USD.
  - Tahsilat para birimi faturanınkinden farklıysa (ör. EUR fatura TL ile ödendi) çevirme kuru tahsilat fişine elle yazılır. Bu çok nadir olduğu için ayrı bir akış kurulmaz.
- **Alınan çekler:**
  - Çek kartı: çek no, banka, keşideci, vade tarihi, tutar, para birimi.
  - Durumlar: portföyde → tahsil edildi | tedarikçiye ciro edildi | karşılıksız çıktı / iade edildi.
  - Çek alınınca müşterinin borcu kapanır. Çek karşılıksız çıkarsa borç geri açılır.
  - Vadesi yaklaşan çekler ana ekranda ve haftalık raporda görünür.
  - İşletmenin kendi verdiği çekler v1'de yok; ihtiyaç olursa eklenir.
- **Belge eşleştirme (kapatma):** Bir ödemenin hangi faturaları kapattığı tutulur. Kısmi ödeme desteklenir. Kur farkı eşleştirme sırasında hesaplanır.
- **Vade takibi:** Faturanın vadesi müşteri kartındaki vade gününden hesaplanır, faturada değiştirilebilir. Vadesi gelen ve geçen alacaklar/borçlar para birimi bazında listelenir, ana ekranda uyarı çıkar.
- **Yaşlandırma raporu:** 0–30, 31–60, 61–90 ve 90+ gün dilimleri.

### 6.4 Kasa, banka ve döviz

- Kasa ve banka hesapları para birimi bazında açılır (ör. "İş Bankası EUR", "Kasa TL"). Aralarında virman yapılabilir.
- Döviz bozdurma (EUR → TL) tek işlem olarak girilir, kur farkı otomatik oluşur.
- **Günlük kur tablosu:**
  - Kurlar her gün KKTC Merkez Bankası'ndan otomatik çekilir (09.12.2026'ya kadar TCMB). Hangi kur türünün (döviz alış / döviz satış) ve hangi günün kurunun kullanılacağı ayardır; müşavirle netleşecek.
  - İnternet yoksa ya da kaynak cevap vermezse son kur kullanılır ve uyarı verilir.
  - Kur elle girilip düzeltilebilir. Kesilmiş belgelerin kuru değişmez.
- İşletme sahibinin kasadan para alması ya da koyması ayrı bir işlem türüdür, gider sayılmaz.

### 6.5 Satış: siparişten teslimata

**Akış:** sipariş (telefonla) → gerekirse teklif/proforma → fatura (ofiste) → hazırlık → teslimat.

- **Teklif / proforma:**
  - Müşteri, kalemler, fiyatlar, para birimi, geçerlilik tarihi.
  - Stok düşmez, muhasebe kaydı oluşmaz. Ayrı numara serisi kullanılır.
  - PDF olarak hazırlanır; müşteriye WhatsApp ya da e-postayla gönderilir, istenirse basılır.
  - Onaylanınca tek adımda faturaya dönüşür.
- **Satış ekranı:**
  - Müşteri seçilir. Para birimi, vade ve iskonto müşteri kartından gelir, değiştirilebilir.
  - Ürün adla ya da kodla bulunur. **Çoklu seçim:** Listede birden fazla ürün işaretlenip tek seferde eklenir.
  - **Parti seçimi:** Program FEFO ile partiyi önerir. Miktar bir partiyi aşarsa satır partilere bölünür. Faturada tek kalem olarak basılır; hangi partiden kaç adet alınacağı hazırlık listesinde görünür.
  - Satırda miktar (adet), fiyat, iskonto ve KDV oranı (üründen gelir) düzenlenir. KDV kalem bazında hesaplanır, toplamda oranlara göre ayrılır.
  - Kur, fatura tarihindeki günlük kurdan gelir. TL karşılığı faturada gösterilir (müşavirin cevabına göre).
- **Müşteriye özel fiyat:**
  - Her satırda fiyat şu sırayla önerilir: müşterinin anlaşmalı fiyatı → o müşteriye son fatura fiyatı (tarihiyle) → liste fiyatı.
  - Fatura kesildikçe müşterinin fiyatları kendiliğinden oluşur. İstenirse bir fiyat "anlaşmalı fiyat" olarak sabitlenir.
  - "Müşteri fiyat listesi" ekranı bir müşterinin tüm ürün fiyatlarını bir arada gösterir.
  - Mevcut faturalarda iskonto sütunu hiç kullanılmamış; indirim fiyata yansıtılıyor. Program ikisini de destekler.
- **Fatura:**
  - Program numarası seriden boşluksuz verilir (ör. `KM-2026-00236`). Mevcut numaralamaya devam edilir.
  - Stok fatura kesinleşince düşer.
- **Matbu form** (örnekler: `documents/matbu-fatura-ornegi.png` ve mevcut baskı şablonu `documents/matbu bos.xlsx`):
  - Form A4 boyutundadır ve alt alta iki eş yarıdan oluşur. İki yarıda da aynı fatura numarası basılıdır: biri müşteriye verilir, diğeri işletmede kalır.
  - Her yarının üstündeki yaklaşık 30 mm'lik başlık hazır basılıdır: logo, unvan, adres, vergi sicil numarası, pul vergisi ve vergi dairesi onay damgaları, "FATURA (Invoice) No". Gövde boştur.
  - Program gövdeyi iki yarıya da aynı içerikle basar. Mevcut Excel şablonunun düzeni korunur:
    - Üstte: para birimi, tarih, müşteri (unvan, adres, vergi dairesi, vergi no).
    - Kalemler: kod, açıklama, miktar, birim fiyat, iskonto %, KDV %, tutar.
    - Altta: toplam, indirim, ara toplam, KDV, genel toplam, yazıyla tutar, teslim alan ve imza alanları.
  - **Bir forma en çok 15 kalem sığar.** Mevcut faturaların en kalabalığı 11 kalem. 15'i aşan satış ikinci bir faturayla sürer; ekran bunu kalem eklenirken söyler.
  - Karışık KDV oranlı faturada KDV satırı her oran için ayrı yazılır.
  - **Matbu numara:** Program sıradaki numarayı önerir (şu an 228). Kullanıcı yazıcıdaki formla aynı olduğunu onaylar. Numara tekrar edemez.
  - **Boşa giden form:** Baskı hatası gibi durumlarda formun numarası nedeniyle birlikte "kullanılamaz" olarak kaydedilir. Böylece numara boşlukları açıklanmış olur; açıklanmayan boşluklar raporlanır.
  - Gövde boş olduğu için milimetrik hizalama gerekmez; yazının başlığa ve diğer yarıya taşmaması yeterlidir. Kenar boşlukları ve ikinci yarının başlangıcı (örnekte üstten yaklaşık 150 mm) ayardır.
- **Hazırlık ve teslimat:**
  - Hazırlık listesi: faturanın kalemleri, hangi partiden (SKT) kaç adet alınacağıyla. Kâğıda basılır ya da telefonda açılır.
  - Fatura durumu: hazırlanıyor → teslim edildi (tarih ve teslim eden).
  - Teslimatta nakit ya da çek alınırsa tahsilat telefondan girilir.
- **İptal ve iade:**
  - İptal için neden zorunludur. Stok aynı partilere geri döner. İptal yetkisi yöneticidedir.
  - Kullanıcı bugün iadede faturayı iptal ediyor. "İptal et ve düzelterek yeniden kes" tek adımdır: iptal edilen faturanın kopyası taslak olarak açılır.
  - Kilitli dönemdeki fatura iptal edilemez; iade faturası kesilir. Kısmi iade de iade faturasıyla yapılır. Kural müşavirin cevabına göre kesinleşir.

### 6.6 Alış ve ithalat

- **Yerel alış faturası (KKTC):**
  - Tedarikçi, fatura no, tarih, para birimi.
  - Kalemlerde ürün, miktar, birim fiyat, KDV ve SKT. Her kalem bir parti oluşturur.
  - Birim fiyatlar faturadaki gibi yazılır: KDV hariç (varsayılan) ya da KDV dahil. KDV dahilde KDV kalemin tutarının içinden çıkar; genel toplam faturadakiyle kuruşu kuruşuna aynıdır, stok KDV hariç maliyetle girer.
  - Faturanın fotoğrafı ya da PDF'i eklenebilir.
- **İthalat dosyası (yurt dışı ve Türkiye):**
  - Tek bir sevkiyatı bir arada tutar: tedarikçi faturası, kalemler, partiler.
  - **Ön ödeme:** Ödeme mal gelmeden, fatura çıkınca yapılır. Dosya "ödendi, mal bekleniyor" durumunda bekler; mal gelince stok girer ve avans kapanır.
  - Masraflar kalem kalem (navlun, gümrük, nakliye, gümrükçü hizmet bedeli) ya da tek toplam satır olarak girilir. Masrafların para birimi farklı olabilir.
  - Masraflar kalemlere dağıtılır. Dağıtım ölçüsü seçilebilir: değere göre (varsayılan) ya da miktara göre.
  - Partilerin birim maliyeti mal bedeli ile dağıtılan masraf payının toplamı olur.
  - Masraflar sonradan gelirse dosya yeniden hesaplanır ve satılmamış partilerin maliyeti güncellenir.
- **Alış iadesi ve alış iptali.**

### 6.7 Ödünç mal ve üretim

Müşteri stokta olmayan bir ürün istediğinde işletme ürünü başka firmadan ödünç alıyor ya da kendi üretiyor. Mevcut programdaki eksi stokların kaynağı bu. Aşağıdaki tasarım başlangıç varsayımıdır; ayrıntılar kullanımda netleştikçe uyarlanır.

- **Ödünç giriş:** Firma, ürün, miktar, SKT. Mal stoğa girer, firmaya miktar bazında "mal borcu" oluşur.
- **Ödünç kapanışı:**
  - Aynı maldan geri verilirse: ödünç iade çıkışı.
  - Firma fatura keserse: ödünç kaydı alış faturasına dönüşür.
- **Ödünç maliyeti:** Parti, ürünün son alış maliyetiyle geçici olarak değerlenir; kapanışta gerçek maliyetle düzeltilir. Muhasebe kaydı müşavirle netleşecek.
- **Ödünç durumu raporu:** Hangi firmaya hangi üründen kaç adet borç var.
- **Üretim girişi:** Ürün, miktar, SKT ve birim maliyet. İstenirse kullanılan malzemeler stoktan düşülür ve maliyet onlardan hesaplanır. Reçete (ürün ağacı) tutulmaz.
- **Stoğu bekleyen satışlar:** Mal gelmeden fatura kesildiyse (yönetici izniyle) satır bu listede bekler. Mal ödünç, alış ya da üretimle gelince eşlenir.

### 6.8 Personel

- **Personel kartı:** ad soyad, kimlik no, telefon, işe giriş tarihi, görevi, net maaş (TL), IBAN, notlar. Personel cari altyapısını kullanır.
- **Maaş tahakkuku:** Her ay net maaş personelin alacağına otomatik yazılır (ücret gideri ↔ 335 Personele Borçlar). Prim ve fazla mesai elle eklenir.
- **Ödeme:** Kasadan ya da bankadan.
- **Personel ekstresi:** Hak ediş, ödeme ve kalan bakiye.
- **Sosyal sigorta ve vergi ödemeleri:** Müşavirin hesapladığı tutarlar gider olarak işlenir. Bordro hesaplanmaz.
- Avans verilmiyor; avans ekranı v1'de yok.

### 6.9 Giderler ve demirbaşlar

- **Masraf fişi:** kategori, tutar, para birimi, KDV, ödeme şekli, belge numarası ve ek (fotoğraf/PDF).
- **Başlangıç kategorileri:** kira, elektrik, su, yemek, ofis giderleri, araç giderleri (yakıt, bakım, sigorta), tamir ve bakım, müşterilere verilen hediyeler, kongre destekleri, banka masrafları.
- Kategoriler gider hesaplarına eşlenir. İthalata ait masraflar gider olarak değil ithalat dosyasına girilir.
- **Demirbaşlar:** Gider değil varlıktır. Ayrı bir listede tutulur: ad, alış tarihi, bedel, belge. Amortisman müşavirde kalır.
- **Hediyeler stoktan verilir.** Hediye edilen ürün "bedelsiz çıkış" hareketiyle stoktan düşer, kime verildiği yazılır. Maliyeti "müşterilere verilen hediyeler" giderine yazılır; ayrıca masraf fişi girilmez.
- Tekrarlayan giderler (ör. aylık kira) için şablon ve hatırlatma.

### 6.10 Raporlar

**Haftalık otomatik özet:** Her pazartesi sabahı hazırlanır ve program içinde gösterilir. Yönetici girişte yeni raporu görür; eski haftalar listeden açılır. E-posta gönderilmez. Taslak içerik:
- Geçen haftanın cirosu ve tahsilatları (EUR toplam ve para birimi bazında)
- Vadesi geçen alacaklar; bu hafta vadesi dolacak alacaklar ve çekler
- SKT'sine 6 ay ve 3 ay kalan partiler, kritik stok
- İptal edilen faturalar ve nedenleri
- Stoğu bekleyen satışlar ve açık ödünçler

**Operasyonel raporlar** ilgili modülle birlikte gelir:
- Stok listesi (parti bazında, SKT ile), kritik stok
- SKT'si yaklaşan ve geçmiş partiler
- Cari ekstre ve bakiye listesi (para birimi bazında)
- Kasa, banka ve çek hareketleri
- Matbu fatura numarası kontrolü (tekrar ve boşluk)
- Ödünç durumu, stoğu bekleyen satışlar

**Yönetim raporları** (Faz 4). Tutarlar EUR ile gösterilir; istenirse TL'ye çevrilir.
- **Satış:** Ciro (EUR toplam ve para birimi bazında; ay, müşteri, ürün, marka kırılımlı). Müşteri yoğunlaşması.
- **Kâr/zarar:** Satışlar − SMM − giderler. Ürün, müşteri ve marka bazında brüt kâr marjı; tahmini maliyetli açılış stoğundan yapılan satışlar ayrı gösterilir.
- **KDV dökümü:** Hesaplanan ve indirilecek KDV, oran bazında. Beyanname hazırlığına yardımcı olur.
- **Kur farkı raporu.**
- **Nakit:** Nakit akışı ve vadeye göre tahsilat projeksiyonu (para birimi bazında).
- **Stok:** Stok değeri (parti maliyetiyle), stok devir hızı, ölü stok, en çok satanlar.
- **Diğer:** Gider dağılımı, personel maliyeti, yaşlandırma, mizan.
- **Ana ekran panosu:** Bu ayın cirosu, vadesi geçen alacaklar, SKT'si yaklaşanlar, kritik stok, bugünkü kur, son yedeğin durumu.
- Tüm raporlar istenildiği an alınır, Excel'e aktarılır ve yazdırılır.

**Müşavir paketi:** Her ay TL ile hazırlanır. Kullanıcının istediği içerik: firma bazında ödemeler ve aylık firma durumu (cari bakiyeler). Yanına fatura listesi, KDV listesi, alış ve ithalat listesi ve gider listesi eklenir.

### 6.11 Kullanıcılar, yetkiler ve değişiklik geçmişi

- **Roller:** Yönetici ve Çalışan. Yetkiler izin bazlıdır (ör. `invoice.cancel`, `report.profit`, `stock.pending_sale`), her rol bir izin kümesidir.
- **Çalışan:** Fatura keser, alış ve tahsilat girer, sayım yapar.
- **Yalnızca yönetici:** Fatura iptali, stoğu bekleyen satış izni, kur düzeltmesi, dönem kilidi, kullanıcı yönetimi. Başlangıçta çalışan maliyet ve kârı görmez. Hangi rolün neyi yapabildiğini yönetici ayarlardan değiştirir.
- **Değişiklik geçmişi ekranı:**
  - Her belgenin altında: kim oluşturdu, kim iptal etti, ne zaman ve neden.
  - Genel akış: tüm işlemler; kullanıcıya, tarihe ve işlem türüne göre süzülür.
  - İptaller ayrıca haftalık raporda yer alır.
- Oturum zaman aşımı ve başarısız giriş sınırı vardır.

---

## 7. Veritabanı

Tasarım ayrı belgede: [docs/veritabani-tasarimi.md](docs/veritabani-tasarimi.md). Şema `migrations/` altında sqlx göçleri olarak duruyor; kuralları `cargo test` PostgreSQL 17 üzerinde deniyor. Tasarım 24.11.2026'da onaylandı.

Özet:

- 60 tablo: kullanıcılar, tanımlar, cariler, ürünler, stok, satış, alış, para, gider, muhasebe, sistem, geçiş.
- Her belge taslak → kesinleşmiş → iptal döngüsünü izler. Kesinleşmiş belge değişmez; iptal için neden zorunludur.
- Her belge üç tutar taşır: kendi para birimi, TRY (defter) ve EUR (rapor).
- Stok: parti (`lots`), yalnızca ekleme yapılan hareketler (`stock_movements`) ve eksiye düşemeyen bakiye (`lot_balances`).
- Yevmiye belgeden üretilir, dengelidir, değiştirilemez; düzeltme ters fişle yapılır.
- Bakiyeler saklanmaz, görünümlerle hesaplanır.
- Kurallar veritabanında tetikleyici ve kısıtlarla zorlanır: fiş dengesi, değişmezlik, eksi stok, dönem kilidi, tekil matbu numara.

---

## 8. Raspberry Pi: kurulum ve işletim

### 8.1 Donanım

**Mevcut:** Raspberry Pi 5, 8 GB. Ofiste internet, WiFi ve Canon renkli yazıcı var.

**Pi'nin durumu (24.11.2026, `dirhem.local` üzerinde yerinde bakıldı):**

| Konu | Durum |
|---|---|
| Model ve sistem | Pi 5 Rev 1.1, 8 GB. Debian 13 (trixie), 64 bit, monitörsüz kurulum. Temiz: başarısız servis yok. |
| Disk | 64 GB SD kart; NVMe SSD takılı değil. |
| Güç ve soğutma | Giriş gerilimi 5,17 V, düşük gerilim uyarısı yok. Fan çalışıyor. UPS yok. |
| Saat | İnternetten eşitleniyor. **RTC pili takılı değil:** açılışta saat eski bir tarihte başlıyor, internet gelince düzeliyor. |
| Ağ | Yalnızca WiFi, adresini modemden otomatik alıyor (sabit değil). Ethernet takılı değil. |
| Saat dilimi | `Europe/Nicosia` (kurulumda ayarlandı). |
| Kurulu yazılım | 24.11.2026'da kuruldu: PostgreSQL 17.12, Caddy 2.6.2, otomatik güvenlik güncellemeleri, Dirhem servisleri (canlı ve test), gece yedeği. Güvenlik duvarı kuralı yok. |
| SSH | Anahtarla giriş çalışıyor. Parolayla giriş de açık; kapatılması kullanıcı onayı bekliyor. |

**Alınacaklar:**

| Parça | Not |
|---|---|
| NVMe SSD + M.2 HAT | 256 GB yeter. SD kart veritabanı için güvenilir değil. |
| Resmi 27 W güç adaptörü | Düşük güçlü adaptörde SSD sorun çıkarabilir. |
| UPS | Elektrik kesilirse sistem düzgün kapanır. Modem de UPS'e bağlanırsa ofis ağı kısa kesintilerde ayakta kalır. |
| RTC pili | İnternet yokken de tarih ve saat doğru kalır. |
| Aktif soğutucu (kasa ile) | Sürekli açık çalışacak. |
| Yedek için USB disk | Gece yedekleri için. |

### 8.2 Yazılım

- **İşletim sistemi:** Raspberry Pi OS Lite 64-bit, Debian 13 tabanlı. PostgreSQL 17 Debian deposundan kurulur.
- **İki ortam** (25.11.2026: test ortamı kaldırıldı, Pi'de yalnızca canlı var): canlı (`dirhem`) ve test (`dirhem_test`). Her birinin ayrı sistem kullanıcısı, aynı adlı veritabanı, ayrı systemd servisi ve ayrı portu (8080 / 8081) vardır. Veritabanına parolasız, unix soketi üzerinden bağlanılır; her kullanıcı yalnızca kendi veritabanına girebilir. Test ortamı canlının dün geceki yedeğinden istendiğinde yenilenebilir. Eğitim ve deneme burada yapılır.
- **Ağ:** Modemde Pi'ye sabit IP verilir. Port yönlendirme yapılmaz. İnternete yalnızca dışarıya giden bağlantılar çıkar: güncellemeler, saat, kur, bulut yedeği.
- **HTTPS:** Caddy sunar; kendi sertifika otoritesiyle `dirhem.local` için sertifika üretir. Canlı 443, test 8443 portunda. Kök sertifika `http://dirhem.local/sertifika` adresinden indirilip her cihaza bir kez kurulur.
- **Postgres başlangıç ayarları (8 GB, makine Postgres'e ayrılmış):**
  - `shared_buffers=2GB`, `effective_cache_size=5GB`
  - `work_mem=16MB`, `maintenance_work_mem=256MB`
  - 4 GB'lık cihazda: `shared_buffers=512MB`, `effective_cache_size=2GB`, `maintenance_work_mem=128MB`. `setup.sh` cihazın belleğini okur ve uygun dosyayı seçer (sınır 6 GB).
  - `random_page_cost=1.1` (SD kart ve SSD), `wal_compression=on`
  - Sayfa sağlama toplamları açık: diskte bozulan veri okunurken fark edilir.
  - Veritabanı yerel ayarı `C.UTF-8`; Türkçe sıra sorguda istenir (gerekçe: [veritabanı tasarımı](docs/veritabani-tasarimi.md) 3.14).
  - `synchronous_commit` açık kalır.
  - Postgres yalnızca unix socket ve localhost'u dinler.
- Saat `systemd-timesyncd` ile eşitlenir; güvenlik güncellemeleri `unattended-upgrades` ile kendiliğinden kurulur.

### 8.3 Derleme ve dağıtım

- **Sunucu:** Geliştirme makinesinde `aarch64-unknown-linux-musl` hedefine statik olarak derlenir. Tek dosyadır ve Pi'deki sistem kütüphanelerine bağlı değildir; ayrı bir çapraz derleyici gerekmez. WASM mimariden bağımsızdır.
- **sqlx:** `cargo sqlx prepare` ile `.sqlx/` dizini repoya eklenir, derleme `SQLX_OFFLINE=true` ile yapılır.
- **Dağıtım betiği:** derle → önce test ortamına kur → kontrol → canlıya: **migration öncesi otomatik `pg_dump`** → migrate → `current` symlink'ini değiştir → servisi yeniden başlat → sağlık ucunu denetle. Betikler: `deploy/setup-pi.sh` (ilk kurulum, tekrar çalıştırılabilir) ve `deploy/deploy.sh test|live`.
- Güncellemeler mesai dışında yapılır. Geliştirici Pi'ye ofis ağından SSH ile bağlanır.

### 8.4 Yedekleme (ilk günden)

- Her gece 02:30'da `pg_dump -Fc` alınır ve 30 gün saklanır. Yedek okunabildiği denetlenerek kaydedilir.
- **Yedek şimdilik Pi'nin kendi SD kartında** (`/var/backups/dirhem`). USB disk ve bulut kopyası eklenene kadar kart arızasına karşı koruma sağlamaz.
- Ekler dizini de yedeğe dahil edilecek.
- **Saklama süresi 5 yıl.** Canlı veritabanından kayıt silinmez. Ayrıca her yıl sonu yedeği en az 5 yıl saklanır.
- **Ofis dışı kopya:** restic ile şifrelenmiş olarak bir bulut depolama servisine gönderilir. Şifre anahtarı yalnızca işletmede ve geliştiricide durur; servis veriyi okuyamaz.
- Caddy'nin kök sertifika anahtarı ve yedek şifre anahtarı ayrıca saklanır.
- **Aylık geri yükleme testi (betikli):** Yedek test ortamına açılır, mizan toplamları ve parti bakiyeleri canlıyla karşılaştırılır.
- Yedek başarısız olursa ana ekranda kırmızı uyarı çıkar ve haftalık rapora yazılır.

---

## 9. Yol haritası

Her fazın iş listesi, kabul ölçütleri ve güncel durumu: [docs/fazlar/](docs/fazlar/README.md).

| Faz | İçerik | Sonuç |
|---|---|---|
| **0. Altyapı ve denemeler** | Workspace, CI (fmt, clippy, test). Pi kurulumu: SSD, Postgres, Caddy, canlı + test ortamı. Çapraz derleme ve dağıtım betiği, yedekleme (USB + bulut), migration altyapısı, giriş ve oturum, Leptos iskeleti. **Deneme 1:** Ofis ağında bilgisayardan, Android'den ve iPhone'dan HTTPS ile erişim. **Deneme 2:** Matbu form düzeninde PDF baskı (önce düz kâğıda, sonra gerçek forma). | Pi'de çalışan boş arayüz, ofis ağından erişim, gece yedekleri. En riskli iki parça doğrulanmış. |
| **1. Çekirdek** | `domain`: Money + Currency, kur çevirisi, KDV, posting kuralları, parti seçimi (FEFO), fiyat önerisi. Hesap planı, kur tablosu ve otomatik kur çekme, yevmiye tabloları ve DB kısıtları. Ürün, parti, cari, kasa/banka kartları, roller, audit log ve değişiklik geçmişi. | Kartlar girilebiliyor, muhasebe motoru testli |
| **2. Ofis işlemleri ve geçiş** | Satış ve fatura (çoklu seçim, müşteriye özel fiyat, iskonto, parti seçimi, matbu baskı, iptal ve yeniden kesme). Yerel alış ve ithalat dosyası (ön ödeme, masraf dağıtımı). Tahsilat/tediye (havale, nakit, çek; kur farkıyla), cari ekstre, vade takibi. Ödünç mal, stoğu bekleyen satışlar. Gider, personel, stok sayımı, SKT uyarıları, KDV dökümü. **Geçiş:** ürün, müşteri ve geçmiş faturaların aktarımı; açılış stoğu sayımla, açılış maliyeti dağıtımla, cari açılış bakiyeleri; veri temizliği. | **MVP: Mevcut programın yerini alıyor** |
| **3. Teklif, telefon ve haftalık rapor** | Teklif/proforma ve faturaya dönüştürme. Telefondan kullanım (bakiye, tahsilat, stok sorgu, sayım, teslim işaretleme, PDF paylaşma; 25.11.2026'dan beri ayrı ekran yok, normal sayfalar mobil uyumlu). Hazırlık listesi ve teslim durumu. Haftalık otomatik özet. Üretim girişi, demirbaş listesi. | Günlük işlerin tamamı programda |
| **4. Raporlar** | Ciro ve kârlılık (ürün/müşteri/marka), kur farkı, nakit akışı, stok değeri ve devir hızı, yaşlandırma, mizan, pano, müşavir döküm paketi | Yönetim raporları |
| **5. Borç/alacak+** | Vade hatırlatmaları, dönem sonu kur değerlemesi, kredi ve taksit takibi, tekrarlayan giderler, yıl sonu kapanışı | |
| **6. İhtiyaç olursa** | Çevrimdışı saha uygulaması (v5 tasarımı), barkod okuma (GS1), lot izleme, ikinci depo, verilen çekler, KKTC'de e-fatura zorunlu olursa entegrasyon | |

Stok sayımı Faz 2'de bilgisayarda çalışır; telefondaki sade sayım ekranı Faz 3'te gelir.

**Geçiş önerisi:**
1. Geçiş önce test ortamında birkaç kez prova edilir.
2. Gerçek geçiş bir hafta sonu, aylık sayımla aynı güne denk getirilir: mevcut programdan son veri alınır, aktarılır, depo sayılır.
3. İlk 2 hafta mevcut programla paralel çalışılır, her akşam fatura ve stok toplamları karşılaştırılır.

---

## 10. Test stratejisi

- **`domain` birim testleri ve proptest ile değişmezler:**
  - Her belgeden üretilen yevmiye dengelidir (TL).
  - Dövizli fatura + farklı kurla tahsilat → cari bakiye orijinal para biriminde sıfırlanır, kur farkı doğru hesaplanır.
  - EUR ile alınıp EUR ile satılan malın EUR kârı, aradaki kur değişiminden etkilenmez.
  - Farklı para birimindeki tutarlar toplanamaz (derleme zamanı testi).
  - FEFO her zaman SKT'si en yakın ve geçmemiş partiyi seçer. Bölünmüş satırların toplamı istenen miktara eşittir.
  - İthalat masraf dağıtımının ve açılış maliyeti dağıtımının toplamı, dağıtılan tutara kuruşu kuruşuna eşittir (yuvarlama farkı son kaleme yazılır).
  - Fiyat önerisi sırası: anlaşmalı fiyat → son fatura fiyatı → liste fiyatı.
  - Yazıyla tutar: 1.050,00 EUR → "bin elli Euro". Kuruşlu ve sıfırlı tutarlar da denenir.
- **Entegrasyon testleri:** `sqlx::test` ile gerçek Postgres'te. DB kısıtları da test edilir: dengesiz fiş, tekrar eden matbu numara, eksiye düşen parti, kilitli döneme kayıt reddedilmeli. Aynı UUID ile iki kez gönderilen belge bir kez yazılmalı.
- **Yetki testleri:** Çalışan rolü fatura iptal edememeli, stoğu bekleyen satışa izin verememeli. Her yazma işlemi `audit_log`'a düşmeli.
- **Geçiş testleri:** `migrate-legacy` mevcut veriler üzerinde çalıştırılır. Aktarılan müşteri sayısı, ürün sayısı ve fatura toplamları (para birimi bazında) kaynakla karşılaştırılır. Aktarılamayan her satır `legacy_import_log`'a nedeniyle düşer.
- **Senaryo testi ("bir ay"):** Açılış, ön ödemeli ithalat (masraflarıyla), EUR ve TL satış, çekle ve kısmi tahsilat, kur farkı, iptal ve yeniden kesme, ödünç giriş ve kapanış, SKT'si geçen parti, sayım. Kâr, KDV, cari bakiyeler ve parti stokları elle hesaplanmış değerlerle karşılaştırılır.
- **Baskı testi:** Matbu fatura düzeni önce düz kâğıda basılıp boş formun üstüne tutularak kontrol edilir. Numaralı form harcamamak için gerçek forma en son basılır. 1 kalemli, 15 kalemli ve karışık KDV'li faturalar denenir.
- **Erişim testi:** Ofis ağında bilgisayardan, Android ve iPhone'dan giriş. Sunucuya internetten ulaşılamadığı doğrulanır.
- **Uçtan uca testler:** Fatura kesme, ithalat dosyası ve tahsilat akışları için Playwright testleri (Faz 2'den itibaren); telefon ekran boyutunda da çalıştırılır.

---

## 11. Riskler

| Risk | Önlem |
|---|---|
| Döviz ve kur farkı kurallarının yanlış kurgulanması | Kurallar ayarda; Faz 1 sonunda örnek kayıtlar müşavirle gözden geçirilir |
| Müşavir sorularının cevapsız kalması | Cevap beklenen her konu ayar olarak tasarlanır. Faz 2 başlamadan en az kur, kur farkı ve KDV soruları (1–3) cevaplanmış olmalı. |
| Geçiş verisinin eksik ve kirli olması (boş müşteri bilgileri, 0 fiyatlar, eksi stoklar, fatura kalem fiyatları yok) | Eksik veriler mevcut programdan istenir; mümkünse veritabanı dosyası alınır. Temizlik listesi geçişten önce tamamlanır. Açılış stoğu sayımla girilir. Aktarım her satırı kayıt altına alır. |
| Açılış stoğu maliyetinin tahmini olması | Bölüm 4.4'teki dağıtım. Raporlarda bu partilerden yapılan satışlar ayrı gösterilir. |
| Geçiş sırasında işin durması | Test ortamında prova, hafta sonu geçişi, 2 hafta paralel çalışma |
| Ofis ağındaki bir cihazın sunucuya izinsiz erişmesi | İnternete açık port yok. HTTPS, kişisel parola, oturum zaman aşımı, başarısız giriş kilidi. Ofis WiFi parolası güçlü tutulur. |
| Elektrik kesilince programın kullanılamaması | UPS (Pi + modem). Kabul edilen risk. |
| Matbu forma baskının kayması | Formun gövdesi boş, hassas hizalama gerekmiyor. Kenar boşlukları ve ikinci yarının konumu ayardır. Faz 0'da önce düz kâğıtla, sonra gerçek formla denenir. |
| Ödünç mal ve üretim akışının belirsiz olması | Basit belgelerle başlanır, kullanımda uyarlanır. Muhasebe kaydı müşavirle netleşir. |
| Kur kaynağının erişilemez olması | Son kurla devam edilir ve uyarı verilir, elle giriş her zaman mümkün |
| Veri kaybı (disk arızası, elektrik, hırsızlık, yangın) | NVMe SSD, UPS, gece yedeği + şifreli bulut kopyası, aylık geri yükleme testi |
| Pi'nin tek arıza noktası olması | Yedekten kurulum prosedürü ve betikleri repoda |
| Leptos ekosisteminin dar olması | Sürüm sabitlenir, tablo ve form bileşenlerine baştan zaman ayrılır, mantık `domain` crate'inde toplanır |
| Kapsamın büyümesi | MVP = Faz 0–2. Kapsam dışı listesine uyulur. |

---

## 12. Kapsam dışı ve ertelenenler

**Ertelenenler** (ihtiyaç doğarsa Faz 6):
- Çevrimdışı saha uygulaması ve senkronizasyon (tasarımı v5 planında)
- Barkod okuma (GS1 DataMatrix / GS1-128)
- Zorunlu lot takibi ve lot izleme raporu
- İkinci depo, araç stoğu
- İşletmenin verdiği çekler, senet takibi
- Ofis dışından erişim (VPN)
- KKTC'de zorunlu olursa e-fatura entegrasyonu

**Kapsam dışı:**
- Telefon için ayrı (native) uygulama
- Kart POS, yazarkasa, Bluetooth yazıcı
- İrsaliye
- Varyant matrisi
- Bordro hesaplaması ve amortisman (müşavirde kalır)
- Reçeteli üretim (ürün ağacı)
- Personel avansı

---

## 13. Açık noktalar

1. **Mali müşavire sorulacaklar:** Bölüm 1.1'deki 9 soru. En önemlileri kur türü ve tarihi, kur farkı, ithalat KDV'si ve iade.
2. **Mevcut programın verileri:** Geçiş `documents/` altındaki dört dosyayla yapılacak (müşteriler, stok listesi, satışlar, stok hareketleri); ek çıktı beklenmiyor (24.11.2026). Bu dosyalarda olmayanlar ve karşılıkları:
   - Fatura kalemlerinin birim fiyatları yok. Müşteriye özel fiyatlar yeni faturalar kesildikçe oluşur. Açılış maliyeti dağıtımı için ürünlerin tipik satış fiyatı kullanıcıdan alınır.
   - Tedarikçi listesi yok; kartlar elle açılır.
   - Tahsilatlar ve cari bakiyeler yok; açılış bakiyeleri ve açık faturalar elle girilir.
   - İthalat dosyalarının masrafları yok; geçmiş ithalatlar aktarılmaz.
   - SKT'ye göre güncel stok yok; açılış stoğu sayımla girilir.
3. **Sonraya bırakılan konular:** Aşağıdakiler varsayılanla başlar ve program kullanılmaya başladıktan sonra değiştirilebilir. Bu yüzden hepsi ayar ya da izin olarak tasarlanır.
   - Üretim: basit üretim girişi; malzeme düşümü isteğe bağlı.
   - Ödünç mal: yalnızca ödünç alma; iadeyle ya da faturayla kapanır.
   - Çek: yalnızca alınan çekler.
   - Çalışanın yetkileri: maliyet ve kârı görmez, fatura iptal edemez.
   - Açılış maliyeti: toplu bedelin ilk stoğun bedeli olduğu varsayılır.
4. **Canlıya geçmeden önce gereken girdiler:** Bunlar geliştirmeyi durdurmaz ama geçişten önce lazım.
   - Mevcut programın verileri (madde 2).
   - Logonun özgün dosyası (teklif ve ekstre başlığı için).
5. **Bulut yedek servisi:** Hangi servis kullanılacak, hesap kimin adına açılacak?

---

## 14. İlk adımlar

**Durum (24.11.2026):** Pi kuruldu; giriş ve oturum, arayüz iskeleti ve HTTPS çalışıyor: `https://dirhem.local` ofis ağından açılıyor. Kalanlar: canlıda ilk yöneticinin açılması, cihazlara kök sertifika, matbu baskı denemesi, CI, ofis dışı yedek. Güncel iş listesi: [docs/fazlar/faz-0-altyapi.md](docs/fazlar/faz-0-altyapi.md).

1. `git init` (`documents/` `.gitignore`'da), workspace iskeleti, CI.
2. Bölüm 1.1'deki soruları mali müşavire iletmek.
3. Mevcut programın sahibinden bölüm 13.2'deki verileri (mümkünse veritabanı dosyasını) istemek.
4. Logonun özgün dosyasını almak (teklif ve ekstre başlığı için).
5. Donanım alımı: SSD + M.2 HAT, adaptör, UPS, RTC pili, USB disk.
6. Pi kurulumu: Raspberry Pi OS Lite, SSD'den açılış, sabit IP, Postgres, Caddy, canlı + test ortamı, yedek betiği (USB + bulut).
7. **Erişim denemesi:** Ofis ağında bilgisayardan, Android'den ve iPhone'dan Pi'deki arayüze HTTPS ile giriş.
8. **Baskı denemesi:** Sunucuda üretilen PDF'in matbu forma hizalı basılması.
9. `domain` crate'i: Money + Currency, kur çevirisi, KDV hesabı, fiyat önerisi, ilk posting kuralları (EUR satış faturası, tahsilat + kur farkı, yerel alış) ve proptest testleri.
10. `migrate-legacy` prototipi: mevcut dört dosyayı okuyup sorunlu satırları raporlayan bir CLI. Temizlik listesi buradan çıkar.
