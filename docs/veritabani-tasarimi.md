# Veritabanı Tasarımı

**Durum: onaylandı (24.11.2026).** Şema `migrations/` altında sqlx göçleri olarak duruyor.

- Tablolar: [migrations/](../migrations/). 61 tablo, 5 görünüm, 34 tetikleyici. İlk sekiz dosya şema, dokuzuncu başlangıç verisi, onuncu oturum tablosu.
- Kural testleri: [crates/server/tests/schema_rules.sql](../crates/server/tests/schema_rules.sql). `cargo test` çalıştırır.

Testler göçleri PostgreSQL 17'de boş bir veritabanına uygular ve 61 yasak işlemin gerçekten reddedildiğini doğrular (dengesiz fiş, eksiye düşen parti, kesinleşmiş faturayı değiştirme vb.).

## 1. Genel bakış

| Alan | Tablolar | Ne tutar |
|---|---|---|
| Kullanıcılar | `users`, `roles`, `role_permissions`, `sessions` | Giriş, roller, izinler, oturumlar |
| Tanımlar | `currencies`, `exchange_rates`, `tax_rates`, `accounts`, `posting_rules`, `document_series`, `company_settings`, `print_layouts` | Para birimleri, günlük kurlar, KDV oranları, hesap planı, belge → hesap eşlemeleri, numara sayaçları, ayarlar |
| Cariler | `parties`, `party_credit_limits`, `employee_details` | Müşteri, tedarikçi ve personel |
| Ürünler | `products`, `customer_prices` | Ürün kartı, müşteriye özel fiyat |
| Stok | `lots`, `lot_balances`, `stock_movements`, `stock_counts` (+satır), `stock_loans` (+satır, +kapanış), `production_entries` (+girdi), `stock_issues` (+satır) | Partiler, hareketler, sayım, ödünç, üretim, hediye/imha |
| Satış | `quotes` (+satır), `sales_invoices` (+satır, +parti), `pending_sale_lines`, `void_forms` | Teklif, fatura, stoğu bekleyen satış, boşa giden form |
| Alış | `purchase_invoices` (+satır, +parti), `import_files`, `import_costs`, `import_cost_allocations` | Alış faturası, ithalat dosyası, masraf dağıtımı |
| Para | `money_accounts`, `payments`, `payment_allocations`, `cheques`, `opening_items`, `money_transfers`, `owner_movements` | Kasa/banka, tahsilat/tediye, eşleştirme, çek, açılış kalemleri, virman |
| Gider | `expense_categories`, `expenses`, `fixed_assets`, `payroll_accruals` | Masraf, demirbaş, maaş tahakkuku |
| Muhasebe | `journal_entries`, `journal_lines` | Yevmiye |
| Sistem | `audit_log`, `attachments`, `weekly_reports` | Denetim izi, ekler, haftalık özet |
| Geçiş | `legacy_invoices` (+satır), `legacy_import_log` | Eski programdan gelen arşiv |

## 2. Ana ilişkiler

```mermaid
erDiagram
    parties ||--o{ sales_invoices : "müşteri"
    parties ||--o{ purchase_invoices : "tedarikçi"
    parties ||--o{ payments : ""
    parties ||--o{ customer_prices : ""
    products ||--o{ customer_prices : ""
    products ||--o{ lots : "partiler"
    lots ||--|| lot_balances : "anlık miktar"
    lots ||--o{ stock_movements : "hareketler"

    sales_invoices ||--|{ sales_invoice_lines : ""
    sales_invoice_lines }o--|| products : ""
    sales_invoice_lines ||--o{ sales_invoice_line_lots : "düştüğü partiler"
    sales_invoice_line_lots }o--|| lots : ""
    sales_invoice_lines ||--o| pending_sale_lines : "stoğu bekliyor"
    quotes ||--o| sales_invoices : "faturaya döndü"

    import_files ||--o{ purchase_invoices : ""
    import_files ||--o{ import_costs : "masraflar"
    purchase_invoices ||--|{ purchase_invoice_lines : ""
    purchase_invoice_lines ||--o| purchase_line_lots : "oluşan parti"
    purchase_line_lots ||--|| lots : ""
    import_costs ||--o{ import_cost_allocations : "dağıtım"
    import_cost_allocations }o--|| purchase_invoice_lines : ""

    payments ||--o{ payment_allocations : "kapattığı belgeler"
    payment_allocations }o--o| sales_invoices : ""
    payment_allocations }o--o| purchase_invoices : ""
    payment_allocations }o--o| opening_items : ""
    payments }o--o| money_accounts : "kasa / banka"
    payments ||--o| cheques : "çekle ödeme"

    journal_entries ||--|{ journal_lines : ""
    journal_lines }o--|| accounts : ""
    journal_lines }o--o| parties : "cari"
    journal_lines }o--o| lots : "parti"
```

Her belge (fatura, ödeme, masraf, sayım…) kesinleşirken bir `journal_entries` kaydı üretir. Bu bağlantı `source_type` + `source_id` sütunlarıyla kurulur, şemada çizilmedi.

## 3. Tasarım kararları

### 3.1 Kimlikler uygulamada üretilir (UUIDv7)

Belge kimliğini arayüz üretir. Bağlantı kopup istek iki kez gelirse aynı kimlik ikinci kez yazılamaz, yani belge çift oluşmaz. UUIDv7 zamana göre sıralı olduğu için indeksler dağılmaz. PostgreSQL 17'de `uuidv7()` fonksiyonu yok; bu yüzden sütunlarda varsayılan değer tanımlı değil.

### 3.2 Her belge üç tutar taşır

Belgenin kendi para birimindeki tutarı, TRY karşılığı (resmi defter) ve EUR karşılığı (yönetim raporları). Belgede iki kur saklanır:

- `rate_try`: belgenin para birimi → TRY
- `eur_rate_try`: o günkü EUR/TRY kuru

Kur tablosu sonradan düzeltilse de kesilmiş belge değişmez. Parti maliyeti de üç değerle durur: alışın para birimi, TRY ve EUR. EUR ile alınıp EUR ile satılan malın kârı böylece kur çevirisi olmadan hesaplanır.

### 3.3 Müşteri, tedarikçi ve personel tek tabloda

`parties` tablosunda `is_customer`, `is_supplier`, `is_employee` işaretleri var. Bir firma hem müşteri hem ödünç mal alınan firma olabilir; tek kayıtla tek ekstresi olur. Personele özgü alanlar `employee_details` tablosunda.

### 3.4 Her belge türü kendi tablosunda, yaşam döngüsü ortak

Satış faturası, alış faturası, ödeme, masraf, sayım, ödünç, üretim ve stok çıkışı ayrı tablolardır. Hepsi aynı döngüyü izler:

```
taslak ──► kesinleşmiş ──► iptal
(düzenlenir,   (değişmez;       (hiçbir şey
 silinir)       yalnızca iptal    değişmez)
                edilebilir)
```

İptal için iptal eden kişi ve neden zorunludur. İptal, belgeyi silmez; ters stok hareketi ve ters yevmiye fişi üretir.

### 3.5 Kurallar veritabanında zorlanır

Değişmezlik, fiş dengesi, eksi stok ve dönem kilidi yalnızca uygulama kodunda değil veritabanında da denetlenir. Kodda bir hata olsa ya da biri veritabanına elle bağlansa bile kayıtlar bozulamaz. Kullanıcının mevcut programdaki şikâyeti tam olarak buydu: kayıtların arkadan değiştirilebilmesi. Kuralların listesi bölüm 5'te.

### 3.6 Stok: parti, hareket, bakiye

- `lots`: Her stok girişi bir partidir (ürün, SKT, maliyet).
- Miktarlar tam sayıdır (adet).
- `stock_movements`: Yalnızca ekleme yapılır. Giriş artı, çıkış eksi miktarla yazılır. Hareket, o anki maliyeti de taşır; partinin maliyeti sonradan güncellense de geçmiş satışın maliyeti değişmez.
- `lot_balances`: Partinin anlık miktarı. Uygulama bu tabloya yazamaz; miktarı yalnızca stok hareketi tetikleyicisi değiştirir. `quantity >= 0` kısıtı eksi stoğu imkânsız kılar.

Stokta olmayan mal satılırsa parti bakiyesi eksiye düşmez. Satırın stoksuz kısmı `pending_sale_lines`'a yazılır ve mal gelince partiye eşlenir.

### 3.7 Yevmiye belgeden üretilir

Kullanıcı elle fiş girmez. Fişler değiştirilemez ve silinemez; düzeltme ters fişle yapılır (`reverses_id`). Satırda TRY borç/alacak, işlemin kendi para birimi ve tutarı, EUR karşılığı ve gerekiyorsa cari ile parti bulunur. Denge yalnızca TRY üzerinden zorlanır; EUR sütunu rapor içindir.

### 3.8 Bakiyeler saklanmaz, hesaplanır

Cari bakiyesi, faturanın kalan tutarı, eldeki stok değeri, açık ödünçler ve stoğu bekleyen satışlar görünümdür (view). Ayda 25 fatura hacminde bunları ayrı tablolarda biriktirmek gereksizdir ve iki kaynağın birbirinden sapma riskini getirir. Tek istisna `lot_balances`: eksi stok kısıtı için tablo olması gerekir.

### 3.9 Sabit seçenekler `text` + `CHECK`

Durum, tür, yön gibi alanlar PostgreSQL `ENUM` tipi yerine `text` ve `CHECK` kısıtıyla tutulur. Yeni bir seçenek eklemek tek satırlık göçtür; `ENUM`'dan değer çıkarmak ise zordur.

### 3.10 Çok türlü bağlantılarda yabancı anahtar yok

`stock_movements`, `journal_entries`, `audit_log` ve `attachments` farklı türde belgelere bağlanır (`source_type` + `source_id`). Bu sütunlarda yabancı anahtar kısıtı kurulamaz. Belgeler silinemediği için bağlantının kopma riski düşüktür; bilinçli bir ödünleşmedir.

### 3.11 Numaralar

- **Program numarası:** `document_series` tablosundaki sayaçtan, belge kesinleşirken aynı transaction içinde alınır. İşlem geri alınırsa numara da geri gelir; boşluk oluşmaz.
- **Matbu numara:** Kesinleşmiş faturalar arasında tekrar edemez. Sıradaki numara saklanmaz; kullanılan en büyük numaradan hesaplanır. Boşa giden formlar `void_forms`'a yazılır.

### 3.12 Geçiş

- Eski faturalar `legacy_invoices` tablosunda salt okunur arşiv olarak durur; stok ve yevmiye kaydı üretmez. Müşteriye son fiyat önerisi buradan da beslenir.
- Geçiş günü ödenmemiş olan faturalar ve borçlar `opening_items`'a yazılır. Yeni tahsilatlar bunlara eşlenebilir, vade takibi ilk günden çalışır.
- Aktarımın her satırı `legacy_import_log`'a düşer.

### 3.13 Adlandırma

Tablo ve sütun adları İngilizce, açıklamalar Türkçe.

### 3.15 Oturumlar kendi tablomuzda

Hazır bir oturum kütüphanesi yerine `sessions` tablosu kullanılır. Çerezde 256 bitlik rastgele bir anahtar durur; tabloda yalnızca SHA-256 özeti saklanır, yani veritabanını ya da yedeğini okuyan biri oturum açamaz. Satırda kullanıcı, cihazın adresi ve tarayıcısı, son kullanım ve bitiş zamanı bulunur. Böylece "kim, hangi cihazdan bağlı" görülebilir ve kaybolan bir telefonun oturumu kapatılabilir.

### 3.14 Yerel ayar: evrensel harf dönüşümü, Türkçe sıra sorguda

Veritabanı PostgreSQL'in kendi `C.UTF-8` yerel ayarıyla kurulur; Türkçe yerel ayarla değil. Nedeni, ürün adlarının çoğunun İngilizce olması:

| | `C.UTF-8` (seçilen) | Türkçe (`tr-TR`) |
|---|---|---|
| `lower('ICSI PIPETS')` | `icsi pipets` | `ıcsı pıpets` |
| `ADMIN` ile `admin` aynı kullanıcı mı | evet | hayır (`admın`) |
| Varsayılan sıra | Türkçe harfler `z`'den sonra | Türkçe alfabe |

Türkçe yerel ayarda "icsi" yazan kullanıcı "ICSI PIPETS" ürününü bulamazdı. Bu yüzden:

- Varsayılan harf dönüşümü evrenseldir.
- Ekranda alfabetik liste gereken sorgular Türkçe sırayı açıkça ister: `ORDER BY name COLLATE "tr-x-icu"`. Sonuç: cam < çay < dal < ılık < irmik < İzmir < şal < zar.
- `C.UTF-8` işletim sisteminden bağımsızdır: Pi'de ve geliştirme makinesinde aynı davranır, sistem güncellemesiyle indeksler bozulmaz.

## 4. Bir satış faturası kesinleşirken ne olur

Plandaki örnek: 1.000 EUR + %5 KDV, kur 50, satılan partinin maliyeti 600 EUR. Hepsi tek transaction içinde yazılır:

| Adım | Tablo | Yazılan |
|---|---|---|
| 1 | `document_series` | Sayaç bir artar → `KM-2026-00236` |
| 2 | `sales_invoices` | Durum taslak → kesinleşmiş; numara, matbu numara, kesinleştiren |
| 3 | `sales_invoice_line_lots` | Satırın FEFO ile seçilen partileri |
| 4 | `stock_movements` | Her parti için eksi miktarlı satış hareketi |
| 5 | `lot_balances` | Tetikleyici miktarı düşürür. Stok yetmezse kısıt ihlal olur, tüm işlem geri alınır. |
| 6 | `journal_entries` | Fiş başlığı |
| 7 | `journal_lines` | 120 B 52.500 · 600 A 50.000 · 391 A 2.500 · 621 B 29.400 · 153 A 29.400 |
| 8 | `audit_log` | "KM-2026-00236 kesildi" |
| 9 | COMMIT | Denge tetikleyicisi borç = alacak eşitliğini denetler |

Fatura iptal edilirse 2. adımda durum iptale döner ve neden yazılır; 4 ve 7. adımların tersi yeni satırlar olarak eklenir. Eski satırlara dokunulmaz.

## 5. Veritabanının zorladığı kurallar

| Kural | Nasıl | Hata kodu |
|---|---|---|
| Yevmiye fişi dengelidir ve en az iki satırlıdır | Ertelenmiş kısıt tetikleyicisi (commit anında) | `DH002` |
| Yevmiye, stok hareketi, ödünç kapanışı ve denetim izi değiştirilemez, silinemez | `UPDATE` / `DELETE` / `TRUNCATE` tetikleyicisi | `DH001` |
| Kesinleşmiş belge ve satırları değiştirilemez, silinemez | Tetikleyici; yalnızca iptal ve teslim alanları değişebilir | `DH001` |
| İptal edilmiş belge hiç değişmez | Tetikleyici | `DH001` |
| İptal için iptal eden ve neden zorunlu | `CHECK` | `23514` |
| Parti bakiyesi eksiye düşmez | `CHECK (quantity >= 0)` | `23514` |
| Saklanan miktar her zaman tam sayıdır | `integer` sütun. Ondalıklı girişi API reddeder; veritabanı tek başına yuvarlar. | – |
| Parti bakiyesine doğrudan yazılamaz | Tetikleyici | `DH001` |
| Kilitli döneme fiş ve stok hareketi atılamaz | Tetikleyici | `DH003` |
| Matbu numara kesinleşmiş faturalar arasında tekrar edemez | Kısmi tekil indeks | `23505` |
| Fatura matbu numarasız kesinleşemez | `CHECK` | `23514` |
| Aynı tedarikçi faturası iki kez girilemez | Kısmi tekil indeks | `23505` |
| 120 / 320 / 335 satırlarında cari zorunlu | Tetikleyici | `DH002` |
| Bir satırda ya borç ya alacak vardır | `CHECK` | `23514` |
| Ödünç alınandan fazlası kapatılamaz | Tetikleyici | `DH004` |
| Çekle ödemede çek, diğerlerinde kasa/banka zorunlu | `CHECK` | `23514` |
| Stok kodu, kullanıcı adı, hesap kodu tekildir | Tekil indeks | `23505` |

`DH…` kodları bize özeldir; sunucu bunları kullanıcıya gösterilecek Türkçe mesaja çevirir.

Veritabanının **zorlamadığı**, uygulamanın denetlediği kurallar:
- SKT'si geçmiş partiden satış yapılamaz.
- SKT takibi açık üründe partinin SKT'si zorunludur.
- Fatura toplamları satırların toplamına eşittir.
- İthalat masrafı dağıtımının toplamı masrafın tutarına eşittir.
- Yetkiler (kim iptal edebilir, kim stoksuz satışa izin verir).

## 6. Bu taslakta olmayanlar

- **Başlangıç verisi:** Hesap planı, KDV oranları, roller ve izinler, gider kategorileri. Ayrı bir göç olacak.
- **Arama indeksleri:** Ürün ve cari aramada yazım hatasına dayanıklı arama (`pg_trgm`) ihtiyaç olunca eklenir.
- **Arama anahtarı:** I/ı/İ/i ve Ç/Ş/Ğ/Ö/Ü harflerini tek biçime indiren arama (ör. "isik" yazınca "IŞIK" bulunsun) Faz 1'de ürün ve cari ekranlarıyla birlikte eklenecek (bölüm 3.14).
- **Ertelenen kapsam:** Verilen çekler, ikinci depo, lot izleme.

## 7. Alınan kararlar (24.11.2026)

1. **Matbu numaranın yeniden kullanımı:** İptal edilen faturanın matbu numarası yeni faturada kullanılabilir. Mevcut veride 174, 177 ve 195 ikişer kez geçiyor; bununla uyumlu. Kullanımda yanlış çıkarsa tek bir indeks değişir.
2. **Miktarlar tam sayı.** Mevcut verideki stok hareketlerinin ve ürünlerin hiçbirinde ondalıklı miktar yok. İleride ml ya da metreyle satılan ürün çıkarsa sütun tipi bir göçle genişletilir.
3. **Marka zorunlu değil.** Mevcut ürünlerin bir kısmında marka yok. Stok kodu zorunlu ve tekil; kodsuz ürünlere geçişte kod verilir.
4. **Kurallar veritabanında zorlanır** (bölüm 3.5).
5. **Müşteri, tedarikçi ve personel tek tabloda** (bölüm 3.3).
