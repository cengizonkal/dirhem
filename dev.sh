#!/usr/bin/env bash
# Yerelde deneme: veritabanı, sunucu ve arayüz tek komutla.
#   ./dev.sh                  başlatır; arayüz http://127.0.0.1:5173, durdurmak için Ctrl+C
#   ./dev.sh yedek <dosya>    deneme veritabanını siler ve bir yedekten yeniden kurar
#
# Veritabanı: compose.yaml'daki PostgreSQL'de `dirhem_yerel` (başka ad: DIRHEM_DEV_DB=ad ./dev.sh).
# Veritabanı yoksa boş kurulur; "Hoş geldiniz" formu ilk yöneticiyi açar.
# `yedek`, Dirhem'in yedeğini (pg_dump --format=custom) yükler ve yerel bir yönetici açar:
# deneme / yerel-deneme-1. Yedek gerçek veridir; depoya girmez (documents/).
#
# Bekleyen göçler başlarken uygulanır. Bugünün kuru yoksa KKTC Merkez Bankası'ndan çekilir.
# Arayüz kodu değişince sayfa kendisi yenilenir. Sunucu kodu değişince: Ctrl+C, sonra ./dev.sh.
# Gerekenler: Docker, Rust, trunk (README.md).
set -euo pipefail

die() {
    echo "dev.sh: $*" >&2
    exit 1
}

command="${1:-baslat}"
dump=""
case "$command" in
    baslat) [[ $# -le 1 ]] || die "kullanım: ./dev.sh [yedek <dosya>]" ;;
    yedek)
        [[ $# -eq 2 ]] || die "kullanım: ./dev.sh yedek <dosya>"
        [[ -f "$2" ]] || die "yedek dosyası yok: $2"
        dump="$(realpath -- "$2")"    # dizin değişmeden önce: yol, komutun yazıldığı yere göredir
        ;;
    -h | --help)
        awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"
        exit 0
        ;;
    *) die "bilinmeyen komut: $command (kullanım: ./dev.sh [yedek <dosya>])" ;;
esac
cd "$(dirname "$0")"

db="${DIRHEM_DEV_DB:-dirhem_yerel}"
[[ "$db" =~ ^[a-z_][a-z0-9_]*$ ]] || die "geçersiz veritabanı adı: $db"
api="127.0.0.1:8080"    # crates/web/Trunk.toml /api isteklerini buraya aktarır
ui="127.0.0.1:5173"
user="deneme"
password="yerel-deneme-1"
server=target/debug/dirhem-server
# `.env` içindeki değerlerin yerine geçer: sunucu, tanımlı değişkeni `.env`den okumaz.
export DATABASE_URL="postgres://dirhem:dirhem@127.0.0.1:54317/$db"
export DIRHEM_BIND="$api"
export DIRHEM_FILES_DIR="${DIRHEM_FILES_DIR:-$PWD/target/dev-files}"

for tool in docker cargo trunk curl; do
    command -v "$tool" > /dev/null || die "$tool kurulu değil (README.md, Geliştirme)"
done

psql() { docker compose exec -T db psql -U dirhem -v ON_ERROR_STOP=1 -q "$@"; }
has_row() { [[ -n "$(psql -d "$1" -tAc "$2")" ]]; }
port_busy() { (exec 3<> "/dev/tcp/${1%:*}/${1#*:}") 2> /dev/null; }

build() {
    echo "== Sunucu derleniyor"
    # Yeni göç dosyası sunucuyu kendiliğinden yeniden derletmez (sqlx::migrate!, build.rs yok).
    if [[ -x "$server" && -n "$(find migrations -newer "$server" -print -quit)" ]]; then
        touch crates/server/src/migrations.rs
    fi
    cargo build -p dirhem-server
}

restore() {
    echo "== $db siliniyor ve yedekten kuruluyor: $dump"
    psql -d postgres -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" -c "CREATE DATABASE $db"
    docker compose exec -T db pg_restore -U dirhem --no-owner --no-privileges --exit-on-error \
        --dbname="$db" < "$dump"
    "$server" migrate
    if ! has_row "$db" "SELECT 1 FROM users WHERE username = '$user'"; then
        printf '%s\n' "$password" | "$server" create-admin "$user" "Yerel Deneme"
    fi
    echo "== Hazır. Başlatmak için: ./dev.sh    Giriş: $user / $password"
}

start() {
    if ! has_row postgres "SELECT 1 FROM pg_database WHERE datname = '$db'"; then
        echo "== $db yok: boş veritabanı kuruluyor"
        psql -d postgres -c "CREATE DATABASE $db"
    fi
    "$server" migrate
    # Canlıda kurlar her gün çekilir. Çekilemezse deneme sürer; kur elle de girilir.
    if ! has_row "$db" "SELECT 1 FROM exchange_rates WHERE rate_date = current_date LIMIT 1"; then
        echo "== Kurlar çekiliyor (KKTC Merkez Bankası)"
        "$server" fetch-rates || echo "Kurlar alınamadı. Gerekirse Kurlar sayfasından elle girin."
    fi
    mkdir -p "$DIRHEM_FILES_DIR"

    pids=()
    trap 'trap - EXIT; kill "${pids[@]}" 2> /dev/null || true; wait || true' EXIT
    trap 'exit 130' INT TERM

    "$server" serve &
    pids+=($!)
    for _ in $(seq 1 80); do
        kill -0 "${pids[0]}" 2> /dev/null || die "sunucu başlamadı (yukarıdaki hataya bakın)"
        curl -fs "http://$api/api/v1/health" > /dev/null && break
        sleep 0.25
    done
    curl -fs "http://$api/api/v1/health" > /dev/null || die "sunucu 20 saniyede yanıt vermedi"

    echo "== Arayüz derleniyor. Hazır olunca: http://$ui    Durdurmak için: Ctrl+C"
    if has_row "$db" "SELECT 1 FROM users WHERE username = '$user'"; then
        echo "== Giriş: $user / $password"
    fi
    (cd crates/web && exec trunk serve) &
    pids+=($!)

    # Sunucu ya da arayüz durunca öteki de durdurulur.
    wait -n || true
    echo "== Durduruluyor"
}

if [[ "$command" == baslat ]]; then
    port_busy "$api" && die "$api kullanımda: çalışan bir sunucu var. Önce onu durdurun."
    port_busy "$ui" && die "$ui kullanımda: çalışan bir arayüz (trunk) var. Önce onu durdurun."
fi
docker compose up -d --wait &> /dev/null || die "veritabanı başlamadı: docker compose up -d --wait"
build
case "$command" in
    yedek) restore ;;
    *) start ;;
esac
