#!/usr/bin/env bash
# Cihazın belleğine göre seçilen PostgreSQL ayarını dener (deploy/pi/ortak.sh: postgres_ayari).
# Yanlış bir seçim 4 GB'lık cihazda belleği tüketir; check.sh çalıştırır.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=deploy/pi/ortak.sh
. deploy/pi/ortak.sh

hata=0
bekle() {    # beklenen dosya, toplam bellek (kB)
    local sonuc
    sonuc="$(postgres_ayari "$2")"
    if [[ "$sonuc" != "$1" ]]; then
        echo "!! bellek '$2': $sonuc (beklenen $1)" >&2
        hata=1
    fi
}

for bellek in "" abc 0 2000000 3800000 4147000 5999999; do
    bekle postgresql-4gb.conf "$bellek"
done
for bellek in 6000000 7600000 8245000 16300000; do
    bekle postgresql.conf "$bellek"
done
[[ "$(toplam_bellek)" =~ ^[0-9]+$ ]] || { echo "!! toplam bellek okunamadı" >&2; hata=1; }

# İki dosya yalnızca bellek değerlerinde ayrılır: birine eklenen ayar ötekinde unutulmasın.
ortak_ayarlar() {
    sed -E 's/[[:space:]]*#.*//; /^$/d' "deploy/pi/$1" \
        | sed -E 's/^(shared_buffers|effective_cache_size|work_mem|maintenance_work_mem) = .*/\1/'
}
if ! diff <(ortak_ayarlar postgresql.conf) <(ortak_ayarlar postgresql-4gb.conf); then
    echo "!! iki PostgreSQL ayar dosyası bellek dışında da ayrılıyor" >&2
    hata=1
fi

if (( hata )); then
    exit 1
fi
echo "PostgreSQL ayar seçimi doğru"
