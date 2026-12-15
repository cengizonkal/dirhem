# İşletim el kitabı

Pi'nin kurulumu, günlük işletimi, bakım komutları ve geliştirme ayrıntıları. Kısa özet: [README](../README.md).

## Dağıtım

Sunucu `dirhem.local` adresindeki Raspberry Pi'dir. Başka adres için `DIRHEM_HOST` değişkeni verilir.

```sh
deploy/setup-pi.sh       # ilk kurulum; tekrar çalıştırılabilir
deploy/release.sh        # sürümü GitHub'da yayımlar; Pi gece ya da "Şimdi denetle" ile kendisi kurar
deploy/deploy.sh         # derler ve ağdaki Pi'ye doğrudan kurar
```

- İki betik de paketi `deploy/paket.sh` ile hazırlar. Paketlemeden önce `scripts/check.sh` çalışır; CI olmadığı için kapı budur.
- Derleme için `clang` kurulu olmalıdır (ayarı `.cargo/config.toml` içinde). Bir kez: `rustup target add aarch64-unknown-linux-musl`.
- Kurulumu Pi'deki güncelleyici (`dirhem-guncelle`) yapar: göçten önce yedek, göçler, sürüm değişimi, servisin yeniden başlaması, sağlık denetimi. Bozulursa eski sürüme döner.

### Sürümler

Sürümler [semver](https://semver.org/lang/tr/) biçimindedir: `1.4.2`, etiketi `v1.4.2`. Sürümün tek kaynağı `Cargo.toml`'daki çalışma alanı sürümüdür.

```sh
deploy/surum.sh            # sürümü yazar
deploy/surum.sh patch      # 1.4.2 → 1.4.3: hata düzeltmesi, küçük değişiklik
deploy/surum.sh minor      # 1.4.2 → 1.5.0: yeni özellik
deploy/surum.sh major      # 1.4.2 → 2.0.0: geriye uyumsuz değişiklik
```

Yayımlamak için: sürümü artırın, commit edip gönderin, sonra `deploy/release.sh`. Aynı sürüm iki kez yayımlanmaz. Pi, kurulu olandan yeni olmayan sürümü kurmaz.

30.11.2026'dan önceki sürümlerin adı paketlendiği andır (`20261130-150747`). Güncelleyici iki biçimi de tanır. Her semver sürümü bu eski sürümlerden yenidir.

Geçiş iki adımdır. Pi'deki eski güncelleyici yalnız tarih biçimini tanır. Semver'i `v20261130-164903` sürümüyle öğrenir (köprü sürümü). `release.sh`, Pi köprü sürümünü indirmeden ilk semver sürümünü yayımlamaz. Pi takılırsa ("Son sürümün etiketi tanınmadı"), köprü sürümünü yeniden "Latest" yapın: `gh release edit v20261130-164903 --latest`. Pi onu kurduktan sonra semver sürümünü yeniden "Latest" yapın.

## Pi'deki düzen

Pi'de tek ortam vardır; test ortamı 25.11.2026'da kaldırıldı (`setup.sh` eski kurulumda kalanını siler).

| | |
|---|---|
| Kullanıcı ve veritabanı | `dirhem` |
| Servis | `dirhem.service` |
| Ofis ağından adres | `https://dirhem.local` |
| Pi'nin içinden | `127.0.0.1:8080` |
| Sürümler | `/opt/dirhem/releases` |
| Ayarlar | `/etc/dirhem/dirhem.env` |
| Günlük | `sudo journalctl -u dirhem -f` |
| PostgreSQL ayarları | `/etc/postgresql/17/main/conf.d/dirhem.conf` |

PostgreSQL ayar dosyasını `setup.sh` cihazın belleğine göre seçer: 6 GB ve üstünde `deploy/pi/postgresql.conf`, altında `deploy/pi/postgresql-4gb.conf`. Pi'deki dosyayı elle değiştirmeyin: her güncelleme onu yeniden yazar. Seçilen dosya kurulum çıktısında görünür.

## İlk yönetici ve kullanıcılar

- Yeni kurulumda hiç kullanıcı yoktur. `https://dirhem.local` ilk açılışta giriş ekranı yerine "Hoş geldiniz" formunu gösterir: ilk yönetici buradan açılır. Sonra kurulum sihirbazı (`/kurulum`) firma bilgilerini, logoyu, kuralları, fatura önekini ve kasa-banka hesaplarını sorar.
- İlk kullanıcı açılınca form kapanır. Ofis ağındaki herkes formu görebilir: kurulumdan hemen sonra ilk yöneticiyi açın.
- Yeni kullanıcıyı yönetici arayüzden açar (Ayarlar → Kullanıcılar). Komut satırından: `ssh -t dirhem.local sudo dirhem-yonetici-ekle ali "Ali Veli"`. Parolayı iki kez sorar; en az 10 karakter.

## Yedek ve geri yükleme

- **Yedek:** her gece 02:30'da `/var/backups/dirhem` altına alınır, 30 gün saklanır. Elle almak için: `sudo systemctl start dirhem-backup`.
- **Geri yükleme testi (ayda bir):** `ssh -t dirhem.local sudo dirhem-geri-yukleme-testi`. En yeni gece yedeğini geçici bir veritabanına (`dirhem_geri_yukleme`) açar. Mizan toplamlarını, hesap, cari ve parti (stok) bakiyelerini canlıyla karşılaştırır, sonra geçici veritabanını siler. Yedekten sonra girilen kayıtlar karşılaştırmaya girmez: iki taraf da yedeğin alındığı ana kadarki kayıtlarla özetlenir (`dirhem-server check-totals "2026-11-24 02:30:00"`). Belirli bir yedek için dosya yolu verilir. Fark çıkarsa betik farkı yazar ve hatayla biter.

## Cihazlara kök sertifika

HTTPS sertifikasını Pi'deki Caddy üretir. Tarayıcının uyarı vermemesi için kök sertifika her cihaza bir kez kurulur. Sertifika `http://dirhem.local/sertifika` adresinden iner.

- **Windows:** Dosyayı açın → Sertifika Yükle → Yerel Makine → "Güvenilen Kök Sertifika Yetkilileri".
- **macOS:** Dosyayı açıp Anahtar Zinciri'ne ekleyin → sertifikayı açın → Güven → "Her Zaman Güven".
- **Android:** Ayarlar → Güvenlik → Şifreleme ve kimlik bilgileri → Sertifika yükle → CA sertifikası.
- **iPhone:** İndirin → Ayarlar → Profil İndirildi → Yükle. Sonra Ayarlar → Genel → Hakkında → Sertifika Güven Ayarları'ndan açın.
- **Firefox** (her işletim sisteminde) kendi deposunu kullanır: Ayarlar → Gizlilik ve Güvenlik → Sertifikalar → Sertifikaları Göster → Yetkililer → İçe Aktar; "web sitelerini tanımlarken güven" kutusunu işaretleyin.

Menü adları sürüme göre değişebilir.

## Baskı denemesi

Soldaki menüde "Baskı denemesi" sayfası örnek faturaları PDF olarak açar. Düz A4 kâğıda **%100 ölçekte** ("sayfaya sığdır" kapalı) basıp boş matbu formun üstüne tutun. Cetvelli sürümde sağ kenardaki cetvel kâğıdın üst kenarından, ortadaki cetvel sol kenarından milimetreyi gösterir.

Sunucu olmadan: `cargo run -p dirhem-print --bin dirhem-print-sample -- <dizin>`.

## Eski programın Excel dışa aktarımlarından geçiş

Bugünkü yol tek aktarım dosyasıdır ([aktarim-dosyasi.md](aktarim-dosyasi.md)). `dirhem-migrate-legacy` eski programın dört dışa aktarımını (`Musteriler_*`, `Stok_Listesi_*`, `Satislar_*`, `Stok_Hareketleri_*.xlsx`) okur. Aynı türden birkaç dosya varsa adı en büyük (en yeni) olanı kullanılır.

```sh
cargo run -p dirhem-migrate-legacy -- report documents                    # temizlik listesi ve özet; veritabanına bağlanmaz
cargo run -p dirhem-migrate-legacy -- import documents --as ali          # kuru çalıştırma: ne yazılacağını söyler
cargo run -p dirhem-migrate-legacy -- import documents --as ali --apply  # tek transaction'da yazar
```

- Bağlantı `DATABASE_URL` ile (`.env` okunur). Önce geliştirme veritabanında denenir; Pi'ye `deploy/legacy-import.sh live …` aktarır.
- Ürünler, müşteriler ve geçmiş faturaların salt okunur arşivi aktarılır ("Satış → Eski faturalar"). Kodsuz ürüne `ESK-0001` gibi kod verilir; "toplu stok" kalemi aktarılmaz. Arşiv kalemleri satış hareketlerinden gelir ve fiyatsızdır.
- Fatura numarası dosyadaki en büyük `KM-yıl-sıra`'dan devam eder. En büyük matbu numara raporlanır; sıradakini yazıcıdaki formla karşılaştırıp onaylayın.
- Tekrar çalıştırmak güvenlidir: var olan ürün (aynı kod; kodsuzda aynı ad ve marka), müşteri (aynı ad) ve arşiv faturası (aynı numara) atlanır.
- Her satırın sonucu `legacy_import_log` tablosuna, eklenen her kart kendi değişiklik geçmişine (`import`) yazılır.

## Sunucu komutları

```sh
cargo run -p dirhem-server -- migrate                # bekleyen göçleri uygular
cargo run -p dirhem-server -- create-admin deneme    # ilk kullanıcı; parolayı sorar
cargo run -p dirhem-server -- fetch-rates            # KKTC Merkez Bankası kurlarını çeker (Pi'de timer çağırır)
cargo run -p dirhem-server -- weekly-report          # haftalık özet (Pi'de pazartesi 07:00 timer çağırır)
```

Sunucu, uygulanmamış göç varsa başlamaz. Göçler yalnız ileri yönlüdür: uygulanmış dosya değiştirilmez, yenisi eklenir.

## Uçtan uca testler

`e2e/` altındaki her senaryo kendi boş veritabanında, sabit kurlarla ve ayrı bir portta koşar. API'si olmayan veri `e2e/<ad>.seed.sql`'den gelir. Ekran görüntüleri `target/e2e-shots`'a düşer.

```sh
(cd e2e && npm install && npx playwright install chromium)   # bir kez
e2e/run.sh            # hepsi
e2e/run.sh sales      # yalnız e2e/sales.test.cjs
```

## Sayfa içi yardım

Her sayfanın üst çubuğundaki "Yardım" düğmesi o sayfanın yardımını açar. Metinler `crates/web/src/help_text.rs` içindedir ve adrese göre seçilir (`help.rs`).

- Metinler ASD-STE100'ün Türkçe uyarlamasıyla yazılır. Kurallar ve talimat fiilleri dosyanın başındadır.
- `cargo test -p dirhem-web` ölçülebilen kuralları (cümle uzunluğu, tek talimat, noktalı virgül ve parantez yok, uyarılar başta) ve menüdeki her adresin kendi konusu olduğunu denetler. `e2e/help.test.cjs` düğmenin her sayfada doğru yardımı açtığını dener.
- Yeni sayfaya bir konu eklenir; sayfanın davranışı değişince metin de güncellenir.
