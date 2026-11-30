#!/usr/bin/env bash
# Güncelleme paketi üretir: kontroller → derleme → paket → imza. Pi'ye giden her sürüm bu
# paketle gider; deploy.sh (doğrudan kurulum) ve release.sh (GitHub'da yayımlama) bunu çağırır.
#
#   deploy/paket.sh
#
# Paket: target/paket/dirhem-<sürüm>.tar = paket.tar.gz + paket.tar.gz.sig
#   paket.tar.gz: SURUM, HEDEF (hep canli), dirhem-server (Pi için statik ikili), web/ (arayüz),
#                 pi/ (deploy/pi: sistem dosyaları ve paketin kurucusu kur.sh)
# Pi'deki güncelleyici imzayı deploy/pi/guncelleme-imzacilar'daki anahtarla doğrular; gizli
# anahtar bu makinededir (DIRHEM_IMZA_ANAHTARI, varsayılan ~/.config/dirhem/paket-imza-anahtari).
#
# Sürüm: Cargo.toml'daki çalışma alanı sürümü (deploy/surum.sh).
#
# İlerleme standart hataya, paketin yolu standart çıktıya (tek satır) yazılır.
set -euo pipefail
exec 3>&1 1>&2

# Paketin kurulacağı ortam. Test ortamı 25.11.2026'da kaldırıldı; değer, Pi'deki eski
# güncelleyiciler yeni paketi okuyabilsin diye pakette kalır.
hedef=canli

target=aarch64-unknown-linux-musl
anahtar="${DIRHEM_IMZA_ANAHTARI:-$HOME/.config/dirhem/paket-imza-anahtari}"
cd "$(dirname "$0")/.."

if [[ ! -f "$anahtar" ]]; then
    cat >&2 <<MESAJ
imza anahtarı yok: $anahtar
Yeni anahtar üretmek için (açık anahtarı deploy/pi/guncelleme-imzacilar'a yazın; Pi'ler yalnızca
orada yazan anahtarla imzalanmış paketi kurar):
  ssh-keygen -t ed25519 -N '' -C 'dirhem paket imzası' -f $anahtar
MESAJ
    exit 1
fi

# CI yok: kontroller burada koşar. Geçmeyen sürüm paketlenmez.
# Acil durumda atlamak için: DIRHEM_SKIP_CHECKS=1 deploy/...
if [[ "${DIRHEM_SKIP_CHECKS:-}" != 1 ]]; then
    scripts/check.sh
fi

# Sürüm Cargo.toml'dan okunur (semver); artırmak için deploy/surum.sh. Pi kurulu olandan yeni
# olmayan sürümü kurmaz: aynı sürümle ikinci paket kurulmaz.
surum="$(deploy/surum.sh)"

echo "== Derleme ($target, statik)"
# Statik musl ikilisi: Pi'deki glibc sürümünden bağımsız, tek dosya.
# Bağlayıcı ve derleyici ayarları .cargo/config.toml içinde.
# Simgeler yalnızca bu derlemede atılır (ikili küçülür). Ayar genel yapılırsa tarayıcı paketini de
# etkiler ve wasm-opt, wasm dosyasındaki özellik bilgisini bulamayıp hata verir.
# Derlendiği commit sunucuya gömülür; arayüzün alt bilgisinde görünür. Commit edilmemiş
# değişiklikle derlenen sürümde sonuna `+` eklenir.
DIRHEM_COMMIT="$(git rev-parse --short=7 HEAD)"
if [[ -n "$(git status --porcelain)" ]]; then
    DIRHEM_COMMIT+="+"
fi
export DIRHEM_COMMIT
cargo build --release --locked --config 'profile.release.strip=true' --target "$target" -p dirhem-server
target_dir="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"

echo "== Arayüz derlemesi (wasm)"
(cd crates/web && trunk build --release)

echo "== Paket: $surum"
is="$(mktemp -d)"
trap 'rm -rf "$is"' EXIT
mkdir "$is/paket"
echo "$surum" > "$is/paket/SURUM"
echo "$hedef" > "$is/paket/HEDEF"
install -m 755 "$target_dir/$target/release/dirhem-server" "$is/paket/dirhem-server"
mkdir "$is/paket/web"
tar -C crates/web/dist -cf - --exclude=.trunk-lock . | tar -C "$is/paket/web" -xf -
mkdir "$is/paket/pi"
cp deploy/pi/* "$is/paket/pi/"
tar -C "$is/paket" --owner=0 --group=0 --numeric-owner -czf "$is/paket.tar.gz" .

ssh-keygen -q -Y sign -f "$anahtar" -n dirhem-paket "$is/paket.tar.gz"
# İmza Pi'nin tanıdığı anahtarla mı atıldı? Tanınmayan imzalı paket Pi'de kurulmaz.
if ! ssh-keygen -q -Y verify -f deploy/pi/guncelleme-imzacilar -I dirhem -n dirhem-paket \
    -s "$is/paket.tar.gz.sig" < "$is/paket.tar.gz"; then
    echo "imza deploy/pi/guncelleme-imzacilar'daki anahtarla doğrulanmadı: $anahtar" >&2
    exit 1
fi

mkdir -p "$target_dir/paket"
cikti="$target_dir/paket/dirhem-$surum.tar"
tar -C "$is" -cf "$cikti" paket.tar.gz paket.tar.gz.sig
# Eski paketler: son beşi kalır.
# shellcheck disable=SC2012
ls -1t "$target_dir/paket"/dirhem-*.tar | tail -n +6 | xargs -r rm -f --
echo "paket: $cikti ($(du -h "$cikti" | cut -f1))"
echo "$cikti" >&3
