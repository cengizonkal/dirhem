#!/usr/bin/env bash
# Sürümü derler, paketler ve ağdaki Pi'ye doğrudan kurar (geliştirme sırasında).
#   deploy/deploy.sh
#
# Kurulumu Pi'deki güncelleyici yapar (deploy/pi/dirhem-guncelle): yedek → göç → sürüm
# değişimi → sağlık denetimi; bozulursa eski sürüme döner. Pi'ye ulaşılamayan yerde (teslimden
# sonra) aynı paket GitHub üzerinden gider: deploy/release.sh.
set -euo pipefail

if (( $# > 0 )); then
    echo "kullanım: deploy/deploy.sh (test ortamı yok; sürüm doğrudan kurulur)" >&2
    exit 2
fi

host="${DIRHEM_HOST:-dirhem.local}"
cd "$(dirname "$0")/.."

paket="$(deploy/paket.sh)"
ad="$(basename "$paket")"

echo "== Yükleme: $ad → $host"
scp -4 -q "$paket" "$host:/tmp/$ad"
# shellcheck disable=SC2029
ssh -4 -o BatchMode=yes "$host" "
    durum=0
    sudo dirhem-guncelle dosya /tmp/$ad || durum=\$?
    rm -f /tmp/$ad
    exit \$durum
"
