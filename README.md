# Dirhem

KKTC'deki ticaret işletmeleri için muhasebe ve stok programı.

- Satış ve alış faturaları, teklif, ithalat dosyası, iade
- Cari hesaplar, tahsilat ve ödeme, çek, vade hatırlatmaları
- Partili stok: son kullanma tarihi (SKT) ve maliyet
- Kasa, banka, kredi, giderler, personel maaşları, demirbaşlar
- KKTC Tek Düzen Hesap Planı ile çift taraflı defter, mizan, KDV listesi
- Mali müşavire aylık Excel paketi
- TL, EUR ve diğer dövizler; kurlar TCMB'den

Ofisteki bir Raspberry Pi ya da mini PC'de çalışır. Ofis ağındaki bilgisayar ve telefondan tarayıcıyla kullanılır. Rust (Axum + sqlx), PostgreSQL, Leptos.

**Durum:** Program bir işletmede canlı kullanılıyor. Başka şirketler için genelleştirme sürüyor: [docs/acik-kaynak-plani.md](docs/acik-kaynak-plani.md).

- Plan: [PLAN.md](PLAN.md)
- Fazlar ve iş listeleri: [docs/fazlar/README.md](docs/fazlar/README.md)
- Veritabanı tasarımı: [docs/veritabani-tasarimi.md](docs/veritabani-tasarimi.md)

## Geliştirme

Gerekenler: Rust (1.88 ya da yenisi) ve Docker.

```sh
cp .env.example .env          # yerel ayarlar
docker compose up -d --wait   # PostgreSQL 17, 127.0.0.1:54317
scripts/check.sh              # biçim, clippy ve testler; testler her biri kendi boş veritabanını açar
```

Sunucuyu ve arayüzü çalıştırmak (iki ayrı terminal):

```sh
cargo run -p dirhem-server -- migrate                # bekleyen göçleri uygular
cargo run -p dirhem-server -- create-admin deneme    # ilk kullanıcı; parolayı sorar (ya da tarayıcıdaki "Hoş geldiniz" formu)
cargo run -p dirhem-server -- fetch-rates           # TCMB kurlarını çeker (Pi'de timer çağırır)
cargo run -p dirhem-server -- weekly-report         # haftalık özeti hazırlar (Pi'de pazartesi 07:00 timer çağırır)
cargo run -p dirhem-server                           # API: http://127.0.0.1:8080

cd crates/web && trunk serve                         # arayüz: http://127.0.0.1:5173
```

Arayüz için bir kez: `cargo install trunk --locked` ve `rustup target add wasm32-unknown-unknown`. `trunk serve`, `/api` isteklerini 8080'deki sunucuya aktarır.

Sunucu, uygulanmamış göç varsa başlamaz. Göçler yalnızca ileri yönlüdür: uygulanmış bir dosya değiştirilmez, yenisi eklenir.

Kontroller (biçim, clippy, testler) tek betikte. CI olmadığı için kapı budur; `deploy/deploy.sh` kurmadan önce kendisi çalıştırır:

```sh
scripts/check.sh
```

Uçtan uca (tarayıcı) testleri `e2e/` altındadır: satış, alış ve stok, tahsilat ve para, açılış ve ay sonu, eski faturalar. Her senaryo kendi boş veritabanında, sabit kurlarla ve ayrı bir portta koşar; API'si olmayan veri `e2e/<ad>.seed.sql`'den gelir. Ekran görüntüleri `target/e2e-shots`'a düşer.

```sh
(cd e2e && npm install && npx playwright install chromium)   # bir kez
e2e/run.sh            # hepsi
e2e/run.sh sales      # yalnızca e2e/sales.test.cjs
```

### Sayfa içi yardım

Her sayfanın üst çubuğundaki "Yardım" düğmesi o sayfanın yardımını açar: ne işe yarar, nasıl kullanılır, ekrandaki düğme ve durumların anlamı, bilinmesi gerekenler. Metinler `crates/web/src/help_text.rs` içindedir ve adrese göre seçilir (`help.rs`). Metinler ASD-STE100'ün (Simplified Technical English) Türkçe uyarlamasıyla yazılır: kurallar ve talimat fiilleri dosyanın başındadır, ölçülebilen kuralları (cümle uzunluğu, tek talimat, noktalı virgül ve parantez yok, uyarılar başta) `cargo test -p dirhem-web` denetler. Yeni bir sayfa eklenince oraya bir konu da eklenir; sayfanın davranışı değişince metni de güncellenir. `cargo test -p dirhem-web` menüdeki her adresin kendi konusu olduğunu, `e2e/help.test.cjs` düğmenin her sayfada o sayfanın yardımını açtığını dener.

## Pi'ye kurulum ve dağıtım

Sunucu `dirhem.local` adresindeki Raspberry Pi'dir. Başka adres için `DIRHEM_HOST` değişkeni verilir.

```sh
deploy/setup-pi.sh       # ilk kurulum; tekrar çalıştırılabilir
deploy/release.sh        # sürümü GitHub'da yayımlar; Pi gece ya da "Şimdi denetle" ile kendisi kurar
deploy/deploy.sh         # derler ve ağdaki Pi'ye doğrudan kurar
```

Pi derlemesi için `clang` kurulu olmalıdır (ayarı `.cargo/config.toml` içinde). `deploy.sh` sırasıyla şunları yapar: Pi için statik ikiliyi ve arayüzü derler, yükler, göçten önce veritabanının yedeğini alır, göçleri uygular, sürümü değiştirir, servisi yeniden başlatır ve sağlık ucunu kontrol eder. İlk kullanımda derleme hedefi eklenmelidir: `rustup target add aarch64-unknown-linux-musl`.

Pi'de tek ortam vardır; test ortamı 25.11.2026'da kaldırıldı (`setup.sh` eski kurulumda kalanını siler).

| | |
|---|---|
| Kullanıcı ve veritabanı | `dirhem` |
| Servis | `dirhem.service` |
| Ofis ağından adres | `https://dirhem.local` |
| Pi'nin içinden | `127.0.0.1:8080` |
| Sürümler | `/opt/dirhem/releases` |
| Ayarlar | `/etc/dirhem/dirhem.env` |

- **İlk yönetici ve kurulum:** Yeni kurulumda hiç kullanıcı yoktur. `https://dirhem.local` ilk açılışta giriş ekranı yerine "Hoş geldiniz" formunu gösterir: ilk yönetici buradan açılır, sonra kurulum sihirbazı (`/kurulum`) firma bilgilerini, logoyu, kuralları, fatura önekini ve kasa-banka hesaplarını sorar. İlk kullanıcı açılınca form kapanır. Ofis ağındaki herkes formu görebilir: kurulumdan hemen sonra ilk yöneticiyi açın.
- **Kullanıcı açmak:** Yönetici arayüzden açar (Ayarlar → Kullanıcılar). Komut satırından: `ssh -t dirhem.local sudo dirhem-yonetici-ekle ali "Ali Veli"`. Parolayı iki kez sorar; en az 10 karakter.
- **Yedek:** Her gece 02:30'da `/var/backups/dirhem` altına alınır, 30 gün saklanır. Elle almak için: `sudo systemctl start dirhem-backup`.
- **Geri yükleme testi (ayda bir):** `ssh -t dirhem.local sudo dirhem-geri-yukleme-testi`. En yeni gece yedeğini geçici bir veritabanına (`dirhem_geri_yukleme`) açar; mizan toplamlarını, hesap, cari ve parti (stok) bakiyelerini canlıyla karşılaştırır ve geçici veritabanını siler. Canlıda yedekten sonra girilen kayıtlar karşılaştırmaya girmez: iki taraf da yedeğin alındığı ana kadarki kayıtlarla özetlenir (`dirhem-server check-totals "2026-11-24 02:30:00"`). Belirli bir yedek için dosya yolu verilir. Fark çıkarsa betik farkı yazar ve hatayla biter.
- **Günlük:** `sudo journalctl -u dirhem -f`

### Cihazlara kök sertifika kurulumu

HTTPS sertifikasını Pi'deki Caddy üretir. Tarayıcının uyarı vermemesi için kök sertifika her cihaza bir kez kurulur. Sertifika `http://dirhem.local/sertifika` adresinden iner.

- **Windows:** Dosyayı açın → Sertifika Yükle → Yerel Makine → "Güvenilen Kök Sertifika Yetkilileri".
- **macOS:** Dosyayı açıp Anahtar Zinciri'ne ekleyin → sertifikayı açın → Güven → "Her Zaman Güven".
- **Android:** Ayarlar → Güvenlik → Şifreleme ve kimlik bilgileri → Sertifika yükle → CA sertifikası.
- **iPhone:** İndirin → Ayarlar → Profil İndirildi → Yükle. Sonra Ayarlar → Genel → Hakkında → Sertifika Güven Ayarları'ndan açın.

- **Firefox** (her işletim sisteminde): kendi sertifika deposunu kullanır. Ayarlar → Gizlilik ve Güvenlik → Sertifikalar → Sertifikaları Göster → Yetkililer → İçe Aktar; "web sitelerini tanımlarken güven" kutusunu işaretleyin.

Menü adları sürüme göre değişebilir.

### Baskı denemesi

Giriş yaptıktan sonra soldaki menüde "Baskı denemesi" sayfasından örnek faturalar PDF olarak açılır. Düz A4 kâğıda **%100 ölçekte** ("sayfaya sığdır" kapalı) basıp boş matbu formun üstüne tutun. Cetvelli sürümde sağ kenardaki cetvel kâğıdın üst kenarından, ortadaki cetvel sol kenarından milimetreyi gösterir.

Aynı dosyalar sunucu olmadan da üretilebilir: `cargo run -p dirhem-print --bin dirhem-print-sample -- <dizin>`.

### Mevcut programdan geçiş

`dirhem-migrate-legacy`, mevcut programın dört dışa aktarımını (`Musteriler_*`, `Stok_Listesi_*`, `Satislar_*`, `Stok_Hareketleri_*.xlsx`) okur. Dizinde aynı türden birkaç dosya varsa adı en büyük (en yeni) olanı kullanılır.

```sh
cargo run -p dirhem-migrate-legacy -- report documents                    # temizlik listesi ve özet; veritabanına bağlanmaz
cargo run -p dirhem-migrate-legacy -- import documents --as ali          # kuru çalıştırma: ne yazılacağını söyler
cargo run -p dirhem-migrate-legacy -- import documents --as ali --apply  # tek transaction'da yazar
```

- Bağlantı `DATABASE_URL` ile (`.env` okunur). Önce geliştirme veritabanında denenir; Pi'ye `deploy/legacy-import.sh live …` aktarır.
- Ürünler, müşteriler ve geçmiş faturaların salt okunur arşivi aktarılır (programda "Satış → Eski faturalar"). Kodsuz ürüne `ESK-0001` gibi kod verilir; "toplu stok" kalemi aktarılmaz. Arşiv kalemleri satış hareketlerinden gelir ve fiyatsızdır (dosyalarda kalem fiyatı yok).
- Program fatura numarası dosyadaki en büyük `KM-yıl-sıra`'dan devam eder. En büyük matbu numara raporlanır; sıradakini yazıcıdaki formla karşılaştırıp onaylayın.
- Tekrar çalıştırmak güvenlidir: var olan ürün (aynı kod; kodsuzda aynı ad ve marka), müşteri (aynı ad) ve arşiv faturası (aynı numara) atlanır.
- Her satırın sonucu `legacy_import_log` tablosuna, eklenen her kart kendi değişiklik geçmişine (`import`) yazılır.

## Dizinler

| Dizin | İçerik |
|---|---|
| `crates/domain` | İş mantığı: para, kur, KDV. IO içermez. |
| `crates/api-types` | API'nin istek ve cevap tipleri; sunucu ve arayüz paylaşır. |
| `crates/print` | Baskı çıktıları: matbu fatura düzeninde PDF (Typst). |
| `crates/server` | API sunucusu; arayüzün dosyalarını da sunar. |
| `crates/web` | Arayüz (Leptos, tarayıcıda wasm olarak çalışır). |
| `crates/migrate-legacy` | Mevcut programdan geçiş aracı: rapor ve aktarım. |
| `migrations` | Veritabanı şeması ve başlangıç verisi. |
| `deploy` | Pi kurulum ve dağıtım betikleri, systemd servisleri. |
| `docs` | Tasarım belgeleri. |
| `documents` | Müşteri verisi; depoya girmez. |

## Lisans

GNU Affero General Public License, sürüm 3 ya da sonraki bir sürüm (AGPL-3.0-or-later). Metin: [LICENSE](LICENSE).

Program hiçbir garanti vermez. Vergi beyanından önce kayıtları mali müşaviriniz denetler.
