#!/usr/bin/env bash
# Uçtan uca (tarayıcı) testleri: ayrı bir veritabanında, sabit kurlarla, ayrı bir portta.
#   e2e/run.sh                 bütün e2e/*.test.cjs
#   e2e/run.sh sales           yalnızca e2e/sales.test.cjs
#
# Gerekenler: yerel PostgreSQL (docker compose), trunk, Node ve Playwright.
# Playwright bir kez: (cd e2e && npm install && npx playwright install chromium)
# Ya da var olan kurulumla: PLAYWRIGHT=<modül yolu> PLAYWRIGHT_CHROMIUM=<tarayıcı yolu> e2e/run.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# Aynı anda birden çok çalıştırma için: E2E_PORT=18100 E2E_DB=dirhem_e2e_2 e2e/run.sh …
port="${E2E_PORT:-18099}"
db="${E2E_DB:-dirhem_e2e}"
suffix=""
[[ "$port" != 18099 ]] && suffix="-$port"
export E2E_BASE="http://127.0.0.1:$port"
export E2E_SHOTS="$PWD/target/e2e-shots$suffix"
dist="$PWD/target/e2e-dist$suffix"
files="$PWD/target/e2e-files$suffix"
log="$PWD/target/e2e-server$suffix.log"
# Sunucu Maliye'nin e-Fatura servisine değil bu adrese bağlanır. Adreste yalnız e-Fatura
# senaryosu bir sunucu açar (e2e/maliye.cjs); öteki senaryolarda kimse dinlemez.
export E2E_MINISTRY_PORT="$((port + 1000))"
export DIRHEM_E_INVOICE_URL="http://127.0.0.1:$E2E_MINISTRY_PORT"
export DATABASE_URL="postgres://dirhem:dirhem@127.0.0.1:54317/$db"
if [[ -z "${PLAYWRIGHT:-}" && -d e2e/node_modules/playwright ]]; then
    export PLAYWRIGHT="$PWD/e2e/node_modules/playwright"
fi

docker compose up -d --wait > /dev/null
psql() { docker compose exec -T db psql -U dirhem -v ON_ERROR_STOP=1 -q "$@"; }

echo "== Derleme"
cargo build -q -p dirhem-server
(cd crates/web && trunk build --dist "$dist" > /dev/null)
server=target/debug/dirhem-server

# Her senaryo kendi temiz veritabanında ve kendi sunucusuyla koşar: birinin açılışı ya da
# dönem kilidi ötekini etkilemez.
pid=""
cleanup() {
    if [[ -n "$pid" ]]; then
        kill "$pid" 2> /dev/null || true
        wait "$pid" 2> /dev/null || true
        pid=""
    fi
    psql -d dirhem -c "DROP DATABASE IF EXISTS $db" > /dev/null 2>&1 || true
}
trap cleanup EXIT

prepare() {
    cleanup
    psql -d dirhem -c "CREATE DATABASE $db"
    $server migrate > /dev/null
    # İlk kurulum senaryosu (onboarding) boş kurulumla başlar: yönetici ve deneme verisi yok.
    local fresh=""
    [[ "$1" == onboarding ]] && fresh=1
    if [[ -z "$fresh" ]]; then
        echo 'deneme-parola-1' | $server create-admin ali "Ali Yılmaz" > /dev/null
    fi
    # Sabit kurlar: testler KKTC Merkez Bankası'na bağlanmaz.
    psql -d "$db" -c "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
                      SELECT d, c, k, CASE c WHEN 'EUR' THEN 50 ELSE 42 END, 'kktcmb'
                        FROM generate_series(current_date - 90, current_date + 30, '1 day') d,
                             (VALUES ('EUR'), ('USD')) AS cur(c), (VALUES ('buying'), ('selling')) AS kind(k)"
    if [[ -z "$fresh" ]]; then
        psql -d "$db" < e2e/seed.sql
    fi
    # Senaryonun kendi verisi (API'si olmayan tablolar için): e2e/<ad>.seed.sql.
    if [[ -f "e2e/$1.seed.sql" ]]; then
        psql -d "$db" < "e2e/$1.seed.sql"
    fi
    rm -rf "$files" && mkdir -p "$files"
    DIRHEM_BIND="127.0.0.1:$port" DIRHEM_WEB_DIR="$dist" DIRHEM_FILES_DIR="$files" \
        DIRHEM_SECRET_DIR="$files/gizli" \
        $server serve >> "$log" 2>&1 &
    pid=$!
    for _ in $(seq 1 40); do curl -fs "$E2E_BASE/api/v1/health" > /dev/null && break; sleep 0.25; done
}

rm -rf "$E2E_SHOTS" "$log" && mkdir -p "$E2E_SHOTS"
status=0
pattern="${1:-*}"
for test in e2e/$pattern.test.cjs; do
    name="$(basename "$test" .test.cjs)"
    echo "== $name"
    prepare "$name"
    node "$test" || { status=1; echo "!! $name başarısız"; }
done
echo "ekran görüntüleri: $E2E_SHOTS"
exit "$status"
