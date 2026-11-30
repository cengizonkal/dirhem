#!/usr/bin/env bash
# Sürüm yayımlar: paketi üretir ve GitHub'da "release" olarak yükler. Pi her gece 03:15'te
# (ve "Güncelleme" sayfasındaki "Şimdi denetle" ile) son sürüme bakar; yenisini kurar. Pi'ye
# ağdan ulaşmak gerekmez.
#
#   deploy/release.sh
#
# Sürüm commit edilmiş ve GitHub'a gönderilmiş koddan çıkar: çalışma dizini temiz olmalıdır.
# Aynı paket dosya olarak da kurulabilir ("Güncelleme" sayfası → "Dosyadan güncelle"); yolu
# sonunda yazılır.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v gh > /dev/null || { echo "gh (GitHub CLI) gerekli" >&2; exit 1; }
if [[ -n "$(git status --porcelain)" ]]; then
    echo "çalışma dizininde commit edilmemiş değişiklik var; sürüm commit edilmiş koddan çıkar" >&2
    exit 1
fi
commit="$(git rev-parse HEAD)"
git fetch --quiet --tags origin
if [[ -z "$(git branch -r --contains "$commit")" ]]; then
    echo "bu commit GitHub'da yok; önce gönderin: git push" >&2
    exit 1
fi

paket="$(deploy/paket.sh)"
ad="$(basename "$paket" .tar)"
surum="${ad#dirhem-}"

# Sürüm notu: bir önceki sürümden bu yana commit başlıkları.
onceki="$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2> /dev/null || true)"
if [[ -n "$onceki" ]]; then
    notlar="$(git log --format='- %s' "$onceki..$commit")"
else
    notlar="İlk yayımlanan sürüm."
fi

echo "== GitHub: v$surum"
# Pi "son sürüm" olarak GitHub'ın "Latest" işaretli sürümünü alır; işaret açıkça verilir.
gh release create "v$surum" "$paket" --target "$commit" --title "$surum" --latest \
    --notes "${notlar:-Değişiklik yok.}"
git fetch --quiet --tags origin
echo "yayımlandı: v$surum"
echo "dosyadan kurmak için paket: $paket"
