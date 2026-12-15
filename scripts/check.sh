#!/usr/bin/env bash
# Kontroller: biçim, clippy, testler. CI olmadığı için kapı budur; deploy.sh kurmadan önce çalıştırır.
set -euo pipefail
cd "$(dirname "$0")/.."

docker compose up -d --wait > /dev/null    # testler yerel PostgreSQL ister

echo "== Sürüm kuralları (Pi güncelleyicisi)"
scripts/surum-testi.sh
echo "== PostgreSQL ayar seçimi (Pi kurulumu)"
scripts/postgres-ayari-testi.sh
echo "== Biçim"
cargo fmt --all --check
echo "== Clippy"
cargo clippy --quiet --workspace --all-targets -- -D warnings
cargo clippy --quiet -p dirhem-web --target wasm32-unknown-unknown -- -D warnings
echo "== Testler"
# sqlx testleri her test için geçici bir veritabanı açar; kayıtlarını DATABASE_URL'deki
# veritabanında tutar. Geliştirme veritabanına (`.env`) dokunmasın diye ayrı bir veritabanı.
# Aynı anda iki koşu (ayrı çalışma kopyaları) aynı kayıt veritabanını paylaşmamalı: biri
# ötekinin geçici veritabanlarını siler. İkinci koşu için: DIRHEM_TESTS_DB=dirhem_tests_2
tests_db="${DIRHEM_TESTS_DB:-dirhem_tests}"
tests_url="postgres://dirhem:dirhem@127.0.0.1:54317/$tests_db"
docker compose exec -T db psql -U dirhem -d postgres -tAc \
    "SELECT 1 FROM pg_database WHERE datname = '$tests_db'" | grep -q 1 ||
    docker compose exec -T db psql -U dirhem -d postgres -qc "CREATE DATABASE $tests_db"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
# Aynı anda en çok 9 test: sqlx bütün testlere toplam 20 bağlantı verir. Bir istek işlem
# (transaction) açıkken ikinci bağlantı ister (dönem kilidi, kur); 20 test aynı anda birer
# bağlantı tutup ikinciyi beklerse hepsi 30 sn sonra "pool timed out" ile düşer.
if ! DATABASE_URL="$tests_url" cargo test --workspace -- --test-threads=9 > "$log" 2>&1; then
    cat "$log"
    exit 1
fi
grep -E "^test result" "$log" | awk '{passed += $4} END {print passed " test geçti"}'
echo "== Kontroller geçti"
