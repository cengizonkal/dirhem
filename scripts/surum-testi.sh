#!/usr/bin/env bash
# Pi'deki güncelleyicinin sürüm kurallarını dener (deploy/pi/ortak.sh: surum_gecerli, surum_yeni).
# Yanlış bir kural Pi'yi eski sürümde bırakır ya da eski paketi kurdurur; check.sh çalıştırır.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=deploy/pi/ortak.sh
. deploy/pi/ortak.sh

hata=0
bekle() {    # beklenen (evet|hayır), açıklama, komut…
    local beklenen="$1" aciklama="$2" sonuc=hayır
    shift 2
    if "$@"; then
        sonuc=evet
    fi
    if [[ "$sonuc" != "$beklenen" ]]; then
        echo "!! $aciklama: $sonuc (beklenen $beklenen)" >&2
        hata=1
    fi
}

for surum in 1.0.0 0.0.0 1.10.0 10.2.33 20261130-150747; do
    bekle evet "$surum geçerli" surum_gecerli "$surum"
done
for surum in "" 1.0 1.0.0.0 01.0.0 1.00.0 1..0 1.0.0-rc.1 v1.0.0 1.0.a 1234567890.0.0 \
    20261130-15074 2026113-0150747 "1.0.0 " $'1.0.0\n'; do
    bekle hayır "'$surum' geçerli" surum_gecerli "$surum"
done

bekle evet "1.0.1 > 1.0.0" surum_yeni 1.0.1 1.0.0
bekle evet "1.10.0 > 1.9.0" surum_yeni 1.10.0 1.9.0
bekle evet "2.0.0 > 1.99.99" surum_yeni 2.0.0 1.99.99
bekle evet "1.0.0 > 20261130-150747" surum_yeni 1.0.0 20261130-150747
bekle evet "0.0.1 > 20991231-235959" surum_yeni 0.0.1 20991231-235959
bekle evet "20261130-150747 > 20261130-143336" surum_yeni 20261130-150747 20261130-143336
bekle hayır "1.0.0 > 1.0.0" surum_yeni 1.0.0 1.0.0
bekle hayır "1.9.0 > 1.10.0" surum_yeni 1.9.0 1.10.0
bekle hayır "20261130-150747 > 1.0.0" surum_yeni 20261130-150747 1.0.0
bekle hayır "20261130-150747 > 20261130-150747" surum_yeni 20261130-150747 20261130-150747

if (( hata )); then
    exit 1
fi
echo "sürüm kuralları doğru"
