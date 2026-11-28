# Faz 0: Altyapı ve denemeler

**Durum (24.11.2026): sürüyor.** Depo, şema ve sunucu iskeleti tamam. Pi kurulumu sürüyor. Arayüz iskeleti, giriş ve iki deneme yapılmadı.

Kaynak: [PLAN.md](../../PLAN.md) bölüm 3, 5.1, 8, 9.

## 1. Amaç

Pi'de çalışan boş bir arayüz, ofis ağından erişim ve gece yedekleri. Planın en riskli iki parçası gerçek cihazlarla denenmiş olur: telefonlardan HTTPS ile erişim ve matbu forma baskı.

Faz bitince kullanıcı ofis ağındaki bilgisayardan ve telefondan programa girip boş ana sayfayı görür.

## 2. Ön koşullar

- Raspberry Pi 5 ağda ve SSH ile erişilebilir. (Hazır: `dirhem.local`.)
- Geliştirme makinesinde Rust ve Docker.
- Boş matbu fatura örneği ve mevcut Excel baskı şablonu. (Alındı: `documents/`.)
- Bulut yedek servisi seçimi (PLAN.md 13.6). Seçilene kadar yedek yalnızca Pi'de durur.

Mali müşavirin cevapları bu fazı bekletmez.

**Donanım (kullanıcı alacak).** Faz 0'ı durdurmaz; canlıya geçmeden (Faz 2) önce gerekir.

- RTC pili: pil yokken Pi açılışta eski bir tarihte başlıyor. İnternet yoksa belgeler yanlış tarih alır.
- NVMe SSD + M.2 HAT: SD kart veritabanı için güvenilir değil.
- UPS: elektrik kesilince düzgün kapanış.
- Yedek için USB disk.

## 3. İşler

### 3.1 Depo ve araçlar

- [x] Git deposu ve `.gitignore`; `documents/` depoya girmez.
- [x] Cargo workspace: `crates/domain`, `crates/api-types`, `crates/server`. Ortak lint kuralları: `unsafe` yasak, kayan nokta aritmetiği yasak.
- [x] Yerel geliştirme veritabanı: `compose.yaml` (PostgreSQL 17), `.env.example`, `README.md`.
- [ ] CI: şimdilik yok (kullanıcı kararı, 24.11.2026). Yerine `scripts/check.sh` (biçim, clippy, testler) var ve `deploy/deploy.sh` kurmadan önce onu çalıştırır; kontroller geçmeyen sürüm Pi'ye kurulmaz. Uzak depo ve CI gelince aynı betik orada koşar.
- [ ] sqlx çevrimdışı derleme: ilk `query!` makrosuyla birlikte `cargo sqlx prepare`, `.sqlx/` depoya eklenir, CI `SQLX_OFFLINE=true` ile derler (PLAN.md 8.3).

### 3.2 Göç altyapısı ve sunucu iskeleti

- [x] `migrations/`: sqlx göçleri, yalnızca ileri yönlü (`0001`–`0009`).
- [x] `dirhem-server migrate`: bekleyen göçleri uygular (`server`).
- [x] `dirhem-server serve`: bekleyen göç varsa başlamaz (`server`).
- [x] `GET /api/v1/health`: veritabanı cevap vermezse 503 (`server`, `api-types`).
- [x] Testler her biri kendi boş veritabanında çalışır (`sqlx::test`). Şema kuralları `crates/server/tests/schema_rules.sql` ile PostgreSQL 17'de denenir.

Şemanın tamamı (60 tablo, 5 görünüm, 34 tetikleyici, başlangıç verisi) bu fazda erken yazıldı ve onaylandı. Ayrıntı: [veritabani-tasarimi.md](../veritabani-tasarimi.md). Plana göre Faz 1'e ait olan parçalar [Faz 1](faz-1-cekirdek.md) belgesinde tamamlanmış olarak işaretli.

### 3.3 Pi kurulumu

- [x] Pi'nin incelenmesi: donanım, disk, ağ, saat, kurulu yazılım (PLAN.md 8.1'deki tablo).
- [x] Sistem güncellemesi ve otomatik güvenlik güncellemeleri (`unattended-upgrades`). Çekirdek 6.18.60; yeniden başlatma sonrası servisler kendiliğinden açılıyor.
- [x] Saat dilimi `Europe/Nicosia`.
- [x] PostgreSQL 17.12: canlı (`dirhem`) ve test (`dirhem_test`) veritabanları, başlangıç ayarları (PLAN.md 8.2). Yalnızca unix socket ve localhost. Sayfa sağlama toplamları açık, yerel ayar `C.UTF-8`.
- [x] Servis kullanıcıları ve systemd servisleri: canlı ve test, ayrı kullanıcı, ayrı port (8080 / 8081), ayrı veritabanı (`deploy`).
- [x] Pi için derleme (aarch64, musl, statik) ve dağıtım betiği: derle → test ortamı → kontrol → canlı; göçten önce otomatik `pg_dump`; `current` bağlantısını değiştir; servisi yeniden başlat; sağlık ucunu denetle (`deploy/deploy.sh`). İki ortama da kuruldu; şema kuralları Pi'nin kendi PostgreSQL'inde de denendi.
- [x] Gece yedeği: her gece 02:30, `pg_dump -Fc`, 30 gün saklama, yedeğin okunabildiğinin denetimi (`deploy`). Bir kez elle alınıp geçici veritabanına geri yüklendi: tablolar, tetikleyiciler ve veriler canlıyla aynı. **Yedek şimdilik SD kartın kendisinde;** USB disk ve bulut kopyası aşağıda.
- [x] Kurulum betiğinin depoda durması ve tekrar çalıştırılabilmesi: `deploy/setup-pi.sh` iki kez çalıştırıldı, ikincisinde yapılmış adımları atladı.
- [ ] Modemde Pi'ye sabit IP ayrılması; mümkünse Ethernet. **(kullanıcı)**
- [ ] SSH'ta parolayla girişin kapatılması. **Kullanıcı onayı bekliyor.**
- [ ] Güvenlik duvarı: yalnızca SSH ve HTTPS açık. **Kullanıcı onayı bekliyor.**

### 3.4 Giriş ve oturum

Bu fazda yalnızca giriş vardır. İzinler, kullanıcı yönetimi ve denetim izi Faz 1'dedir.

- [x] Hata cevabı biçimi: RFC 9457 `problem+json`; bilinmeyen API yolu ve okunamayan istek gövdesi dahil (`server`, `api-types`).
- [x] Parola özeti: Argon2id (`server`, `users.password_hash`).
- [x] Oturum: kendi `sessions` tablomuz (göç 0010); `tower-sessions` kullanılmadı. Çerezde rastgele anahtar, veritabanında yalnızca özeti; cihazın adresi ve tarayıcısı kaydedilir. Çerez `HttpOnly`, `Secure`, `SameSite=Strict` (`server`).
- [x] Giriş, çıkış ve "ben kimim" uçları: `POST /api/v1/auth/login`, `POST /api/v1/auth/logout`, `GET /api/v1/auth/me` (`server`, `api-types`).
- [x] Başarısız giriş sınırı ve geçici kilit: art arda 5 hatalı denemede 15 dakika (`users.failed_logins`, `users.locked_until`).
- [x] Oturum zaman aşımı: 12 saat kullanılmazsa düşer; kullanılsa da 30 günde sona erer.
- [x] İlk yönetici kullanıcısının oluşturulması: `dirhem-server create-admin`; Pi'de `sudo dirhem-yonetici-ekle` (`server`, `deploy`). **Canlıda kullanıcı henüz açılmadı (kullanıcı).**
- [x] Oturumsuz isteklerin reddi: sağlık ucu ve giriş dışındaki her uç oturum ister.

### 3.5 Arayüz iskeleti

- [x] `trunk` kurulumu (geliştirme makinesi): 0.22.2.
- [x] `crates/web`: Leptos CSR, `leptos_router`, Trunk, Tailwind CSS. API istemcisi `gloo-net` ile `api-types` tiplerini paylaşır.
- [x] Giriş ekranı; giriş sonrası ana sayfa; çıkış. Solda menü: yazılmış bölümler bağlantı, yazılmamışlar "yakında" olarak gri. Telefonda menü düğmeyle açılır. Test ortamında uyarı şeridi. Başsız Chrome ile yerelde ve Pi'de denendi (25 kontrol).
- [x] Sunucunun arayüzü statik dosya olarak sunması (`server`, `tower-http`).
- [x] Dağıtım betiğine arayüzün eklenmesi (`deploy/deploy.sh`).

### 3.6 HTTPS

- [x] Caddy kurulumu; canlı (443) ve test (8443) ortamlarının önüne alınması; wasm dahil sıkıştırma (`deploy`).
- [x] `dirhem.local` için Caddy'nin kendi sertifika otoritesi. Kök sertifika `http://dirhem.local/sertifika` adresinden iner; cihazlara kurulumu Deneme 1'de.
- [x] Caddy'nin kök sertifika anahtarının yedeğe alınması: gece yedeğiyle birlikte (PLAN.md 8.4).

### 3.7 Deneme 1: ofis ağından erişim

VPN ve ofis dışından erişim plandan çıkarıldı (24.11.2026 kararı, PLAN.md 5.1).

- [ ] Kök sertifikanın ofis bilgisayarına, Android telefona ve iPhone'a kurulması. **(kullanıcı)**
- [ ] Üç cihazdan `https://dirhem.local` adresinin uyarısız açılması ve giriş.
- [ ] Sunucuya internetten ulaşılamadığının doğrulanması (modemde port yönlendirme yok).
- [ ] İnternet yokken ofis içinden yerel adresle erişimin doğrulanması.

### 3.8 Deneme 2: matbu forma baskı

- [x] PDF üretimi (Typst, kütüphane olarak; `crates/print`) Pi'de çalışıyor: dört örnek 0,17 saniyede üretildi, dosyalar geliştirme makinesindekilerle bayt bayt aynı.
- [x] Matbu form düzeninde örnek PDF: A4, alt alta iki eş yarı, başlığın altında gövde, 15 kalem (`crates/print/templates/invoice-form.typ`). Form fotoğrafının üstüne bindirilerek kontrol edildi.
- [x] Kenar boşlukları ve ikinci yarının başlangıcı ayar olarak (`print_layouts`; "Baskı denemesi" sayfasında, Faz 2).
- [ ] Düz kâğıda basıp boş formun üstüne tutarak kontrol: yazı başlığa ve diğer yarıya taşmıyor. Örnekler ana sayfadaki "Baskı denemesi" bölümünde; cetvelli sürümleri kaymayı milimetreyle okutur. **(kullanıcı)**
- [x] 1 kalemli, 15 kalemli, karışık KDV'li ve uzun metinli örnekler üretildi; tutarlar elle hesapla karşılaştırıldı. Kâğıda basılması kullanıcıda.
- [ ] Gerçek forma baskı. Numaralı form harcandığı için en son yapılır; harcanan numara not edilir.

### 3.9 Ofis dışı yedek

- [ ] Bulut yedek servisinin seçimi ve hesabın açılması (PLAN.md 13.6). **(kullanıcı)**
- [ ] restic ile şifreli ofis dışı kopya; şifre anahtarının işletmede ve geliştiricide saklanması (`deploy`).
- [ ] USB diske gece yedeği (disk alınınca).
- [ ] Geri yükleme testi betiği: son yedek test ortamına açılır, açıldığı denetlenir (`deploy`). Betik yazıldı (`deploy/pi/dirhem-geri-yukleme-testi`, Faz 4: mizan ve parti bakiyelerini karşılaştırır); Pi'de çalıştırılmadı.

## 4. Kabul ölçütleri

- Pi yeniden başlatıldığında canlı ve test servisleri kendiliğinden ayağa kalkar.
- Ofis bilgisayarı, Android ve iPhone'dan giriş ekranı HTTPS ile uyarısız açılır ve giriş yapılır.
- Aynı adres ofis ağı dışından açılmaz.
- Yanlış parolayla art arda denemede hesap geçici olarak kilitlenir.
- Dağıtım betiği tek komutla çalışır: önce test ortamı, sonra canlı. Göçten önce yedek alınmıştır.
- Gece yedeği oluşur; geri yükleme betiği yedeği test ortamına açar.
- Ofis dışı kopya bulutta durur ve şifre anahtarı olmadan okunamaz.
- Matbu form düzenindeki PDF düz kâğıda basılıp boş formun üstüne tutulduğunda iki yarıda da gövde başlığın altına oturur.
- CI her gönderimde `fmt`, `clippy` ve testleri çalıştırır.

## 5. Testler

- **Birim ve entegrasyon:** mevcut 50 test (`cargo test --workspace`); şema kuralları PostgreSQL 17'de.
- **Giriş testleri:** doğru ve yanlış parola, kilitlenme, oturum zaman aşımı, oturumsuz isteğin reddi.
- **Erişim testi** (PLAN.md 10): ofis ağında bilgisayardan, Android ve iPhone'dan giriş; sunucuya internetten ulaşılamadığı doğrulanır.
- **Baskı testi** (PLAN.md 10): önce düz kâğıt, en son gerçek form; 1 kalem, 15 kalem, karışık KDV.
- **Geri yükleme testi:** yedek test ortamına açılır.

## 6. Riskler ve açık noktalar

- **Kök sertifika:** Sertifika kurulmayan cihazda tarayıcı uyarı gösterir. iPhone'da kurulumdan sonra ayarlardan ayrıca güvenilir işaretlemek gerekir.
- **SD kart ve RTC pili:** SSD ve pil gelene kadar Pi yalnızca geliştirme ve deneme içindir.
- **WiFi ve değişken adres:** Pi adresini modemden otomatik alıyor. Sabit adres ayrılmadan yerel adresle erişim güvenilir değildir.
- **Yedek aynı kartta:** Bulut ve USB kopyası kurulana kadar gece yedeği veritabanıyla aynı SD kartta durur; disk arızasına karşı korumaz.
- **PDF aracı:** Typst adaydır. Pi'de çalışmazsa ya da düzeni tutturamazsa başka araç seçilir.
- **Leptos ekosistemi dar:** Sürüm sabitlenir (PLAN.md 11).
- **Erişimi etkileyen ayarlar:** SSH parola girişinin kapatılması ve güvenlik duvarı kullanıcı onayından sonra, anahtarla girişin çalıştığı doğrulanarak yapılır.

## 7. Bu fazda yok

- İzinler, kullanıcı yönetimi ekranı, denetim izi ve değişiklik geçmişi: Faz 1.
- Ürün, cari, kasa/banka kartları: Faz 1.
- Gerçek fatura baskısı, yazıyla tutar, matbu numara takibi: Faz 2. Bu fazdaki baskı yalnızca düzen denemesidir.
- Ana ekran panosu ve "yedek başarısız" uyarısı: Faz 4.
- Aylık geri yükleme testinde mizan ve parti bakiyesi karşılaştırması: veri oluşunca, Faz 2'den sonra.
