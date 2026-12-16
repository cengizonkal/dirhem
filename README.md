# Dirhem

KKTC'deki ticaret işletmeleri için muhasebe ve stok programı.

- Satış, alış, teklif, ithalat, iade
- Cari hesap, tahsilat, ödeme, çek, vade hatırlatması
- Partili stok: son kullanma tarihi (SKT) ve maliyet
- Kasa, banka, kredi, gider, maaş, demirbaş
- KKTC Tek Düzen Hesap Planı ile çift taraflı defter, mizan, KDV listesi
- Mali müşavire aylık Excel paketi
- TL ve dövizler; kurlar KKTC Merkez Bankası'ndan

Ofisteki bir Raspberry Pi ya da mini PC'de çalışır. Ofis ağından tarayıcıyla kullanılır. Rust (Axum, sqlx, Leptos) ve PostgreSQL.

**Durum:** Bir işletmede canlı kullanılıyor. Başka şirketler için genelleştirme sürüyor: [docs/acik-kaynak-plani.md](docs/acik-kaynak-plani.md).

## Geliştirme

Gerekenler: Rust 1.88+, Docker. Arayüz için bir kez: `cargo install trunk --locked` ve `rustup target add wasm32-unknown-unknown`.

```sh
cp .env.example .env
docker compose up -d --wait        # PostgreSQL 17, 127.0.0.1:54317
cargo run -p dirhem-server -- migrate
cargo run -p dirhem-server         # API: http://127.0.0.1:8080
cd crates/web && trunk serve       # arayüz: http://127.0.0.1:5173 (ayrı terminalde)
```

İlk açılışta "Hoş geldiniz" formu ilk yöneticiyi açar.

Bu adımların hepsi tek komutla: `./dev.sh` (ayrı bir veritabanında, `dirhem_yerel`). Bir yedekle denemek için: `./dev.sh yedek <dosya>`. Ayrıntı: `./dev.sh --help`.

```sh
scripts/check.sh      # biçim, clippy, testler (CI yok; dağıtımdan önce de çalışır)
e2e/run.sh [ad]       # tarayıcı testleri
```

Kurallar:

- Göçler yalnız ileri yönlüdür: uygulanmış dosya değiştirilmez, yenisi eklenir.
- Her sayfanın yardım metni `crates/web/src/help_text.rs` içindedir (ASD-STE100 Türkçe). Yeni sayfaya konu eklenir; testler denetler.
- `documents/` müşteri verisidir, depoya girmez.

## Dağıtım

```sh
deploy/setup-pi.sh    # Pi'nin ilk kurulumu; tekrar çalıştırılabilir
deploy/release.sh     # sürümü GitHub'da yayımlar; Pi kendisi kurar
deploy/deploy.sh      # derler ve ağdaki Pi'ye doğrudan kurar
```

Yedek, geri yükleme testi, kök sertifika, baskı denemesi ve diğer ayrıntılar: [docs/isletim.md](docs/isletim.md).

## Belgeler

- [PLAN.md](PLAN.md): genel plan
- [docs/fazlar](docs/fazlar/README.md): fazlar ve iş listeleri
- [docs/veritabani-tasarimi.md](docs/veritabani-tasarimi.md): veritabanı
- [docs/arayuz-standardi.md](docs/arayuz-standardi.md): arayüz kuralları (WCAG 2.2 AA, GOV.UK ve MoJ tasarım sistemleri)
- [docs/aktarim-dosyasi.md](docs/aktarim-dosyasi.md): tek Excel ile geçiş

## Dizinler

| Dizin | İçerik |
|---|---|
| `crates/domain` | İş mantığı (para, kur, KDV); IO yok |
| `crates/api-types` | Sunucu ve arayüzün paylaştığı API tipleri |
| `crates/server` | API sunucusu; arayüz dosyalarını da sunar |
| `crates/web` | Arayüz (Leptos, wasm) |
| `crates/print` | Matbu fatura düzeninde PDF (Typst) |
| `crates/migrate-legacy` | Eski programın Excel dışa aktarımlarından geçiş |
| `migrations` | Şema ve başlangıç verisi |
| `deploy` | Pi betikleri ve systemd servisleri |

## Lisans

AGPL-3.0-or-later ([LICENSE](LICENSE)). Garanti yoktur. Vergi beyanından önce kayıtları mali müşaviriniz denetler.
