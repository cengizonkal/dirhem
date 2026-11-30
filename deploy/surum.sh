#!/usr/bin/env bash
# Dirhem'in sürümü (semver). Tek kaynağı Cargo.toml'daki çalışma alanı sürümüdür; paket.sh ve
# release.sh sürümü buradan okur.
#
#   deploy/surum.sh            sürümü yazar
#   deploy/surum.sh patch      1.4.2 → 1.4.3   hata düzeltmesi, küçük değişiklik
#   deploy/surum.sh minor      1.4.2 → 1.5.0   yeni özellik
#   deploy/surum.sh major      1.4.2 → 2.0.0   geriye uyumsuz değişiklik (ör. kaldırılan özellik,
#                                              Pi'de elle iş isteyen kurulum)
#   deploy/surum.sh 1.6.0      sürümü doğrudan verir (yalnız ileri)
#
# Artırınca Cargo.toml ve Cargo.lock değişir. Sonra: commit, git push, deploy/release.sh.
# Aynı sürüm iki kez yayımlanmaz; Pi kurulu olandan yeni olmayan sürümü kurmaz.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=deploy/pi/ortak.sh
. deploy/pi/ortak.sh

simdiki="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
if ! surum_gecerli "$simdiki" || [[ "$simdiki" != *.* ]]; then
    echo "Cargo.toml'daki sürüm semver değil: ${simdiki:-yok}" >&2
    exit 1
fi

if (( $# == 0 )); then
    echo "$simdiki"
    exit 0
fi
(( $# == 1 )) || { sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0" >&2; exit 2; }

IFS=. read -r major minor patch <<< "$simdiki"
case "$1" in
    patch) yeni="$major.$minor.$((patch + 1))" ;;
    minor) yeni="$major.$((minor + 1)).0" ;;
    major) yeni="$((major + 1)).0.0" ;;
    *) yeni="$1" ;;
esac
if ! surum_gecerli "$yeni" || [[ "$yeni" != *.* ]]; then
    echo "sürüm tanınmadı: $1 (patch, minor, major ya da 1.2.3 biçiminde)" >&2
    exit 2
fi
if ! surum_yeni "$yeni" "$simdiki"; then
    echo "yeni sürüm ($yeni) şimdikinden ($simdiki) büyük olmalı" >&2
    exit 1
fi

sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \"$simdiki\"$/version = \"$yeni\"/" Cargo.toml
cargo update --workspace --offline --quiet
echo "$simdiki → $yeni"
