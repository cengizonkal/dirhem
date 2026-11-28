#!/usr/bin/env bash
# Mevcut programın dışa aktarımlarını Pi'deki bir ortama aktarır (Faz 2 3.12).
#   deploy/legacy-import.sh live documents ali             kuru çalıştırma: ne yazılacağını söyler
#   deploy/legacy-import.sh live documents ali --apply     canlıya yazar
# İlk değer (live) yazılmak zorundadır: nereye yazıldığı komutta görünsün. Test ortamı yok.
#
# Araç Pi için derlenir, dosyalarla birlikte geçici bir dizine kopyalanır, ortamın servis
# kullanıcısıyla çalıştırılır ve iş bitince dosyalar Pi'den silinir (müşteri verisi kalmaz).
set -euo pipefail

case "${1:-}" in
    live) user=dirhem ;;
    *) echo "kullanım: deploy/legacy-import.sh live <dizin> <kullanıcı adı> [--apply]" >&2; exit 2 ;;
esac
source_dir="${2:?dışa aktarım dizini}"
as_user="${3:?işlemi yapan kullanıcı adı}"
apply="${4:-}"
if [[ -n "$apply" && "$apply" != "--apply" ]]; then
    echo "dördüncü değer yalnızca --apply olabilir" >&2
    exit 2
fi

host="${DIRHEM_HOST:-dirhem.local}"
target=aarch64-unknown-linux-musl
cd "$(dirname "$0")/.."

shopt -s nullglob
files=("$source_dir"/Musteriler_*.xlsx "$source_dir"/Stok_Listesi_*.xlsx "$source_dir"/Satislar_*.xlsx "$source_dir"/Stok_Hareketleri_*.xlsx)
if (( ${#files[@]} < 4 )); then
    echo "$source_dir içinde dört dışa aktarım dosyası bulunamadı" >&2
    exit 1
fi

echo "== Derleme ($target)"
cargo build --release --locked --config 'profile.release.strip=true' --target "$target" -p dirhem-migrate-legacy
target_dir="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
binary="$target_dir/$target/release/dirhem-migrate-legacy"

work="/tmp/dirhem-legacy.$$"
echo "== Yükleme → $host:$work ($1)"
ssh -4 -o BatchMode=yes "$host" "install -d -m 700 $work"
# Pi'de iş bitince (hata olsa da) dosyalar silinir.
trap 'ssh -4 -o BatchMode=yes "$host" "sudo rm -rf $work" || true' EXIT
scp -4 -q "$binary" "${files[@]}" "$host:$work/"

echo "== Aktarım ${apply:-(kuru çalıştırma)}"
ssh -4 -o BatchMode=yes "$host" sudo bash -s -- "$user" "$work" "$as_user" "$apply" <<'REMOTE'
set -euo pipefail
# ssh boş değeri iletmez: kuru çalıştırmada dördüncü değer hiç gelmez.
user="$1"; work="$2"; as_user="$3"; apply="${4:-}"
chown -R "$user:$user" "$work"
cd "$work"
runuser -u "$user" -- env $(grep -v '^#' "/etc/dirhem/$user.env" | xargs) \
    ./dirhem-migrate-legacy report .
runuser -u "$user" -- env $(grep -v '^#' "/etc/dirhem/$user.env" | xargs) \
    ./dirhem-migrate-legacy import . --as "$as_user" $apply
REMOTE
