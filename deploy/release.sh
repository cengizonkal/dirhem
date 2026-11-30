#!/usr/bin/env bash
# Sürüm yayımlar: paketi üretir ve GitHub'da "release" olarak yükler. Pi her gece 03:15'te
# (ve "Güncelleme" sayfasındaki "Şimdi denetle" ile) son sürüme bakar; yenisini kurar. Pi'ye
# ağdan ulaşmak gerekmez.
#
#   deploy/release.sh
#
# Sürüm commit edilmiş ve GitHub'a gönderilmiş koddan çıkar: çalışma dizini temiz olmalıdır.
# Sürümün adı Cargo.toml'daki sürümdür (semver); yayımlamadan önce deploy/surum.sh ile artırılır.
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

surum="$(deploy/surum.sh)"
if git rev-parse -q --verify "refs/tags/v$surum" > /dev/null; then
    echo "v$surum daha önce yayımlandı. Önce sürümü artırın (deploy/surum.sh patch|minor|major), commit edip gönderin." >&2
    exit 1
fi

# Semver'e geçiş (30.11.2026). Pi'deki güncelleyici semver etiketini v20261130-164903 ile
# öğrendi. Pi o sürümü almadan semver etiketli bir sürüm "Latest" olursa eski güncelleyici
# etiketi tanımaz; Pi güncellenemez. Bu yüzden ilk semver sürümü, Pi köprü sürümünü indirene
# kadar yayımlanmaz. Takılırsa: gh release edit v20261130-164903 --latest
kopru=v20261130-164903
if ! git tag --list 'v*' | grep -qE '^v[0-9]+\.[0-9]+\.[0-9]+$'; then
    indirme="$(gh release view "$kopru" --json assets --jq '[.assets[].downloadCount] | add // 0')"
    if (( indirme == 0 )) && [[ "${DIRHEM_KOPRUYU_ATLA:-}" != 1 ]]; then
        cat >&2 <<MESAJ
Bu, ilk semver sürümü. Pi köprü sürümünü ($kopru) henüz indirmedi.
Pi gece kendisi indirir; hemen olması için ofiste Ayarlar → Güncelleme → "Şimdi denetle".
Pi'nin indirmeden önce bu sürümü yayımlarsanız Pi güncellenemez.
MESAJ
        exit 1
    fi
fi

paket="$(deploy/paket.sh)"
if [[ "$(basename "$paket")" != "dirhem-$surum.tar" ]]; then
    echo "paketin sürümü beklenen değil: $paket (beklenen $surum)" >&2
    exit 1
fi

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
