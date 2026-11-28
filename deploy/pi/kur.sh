#!/usr/bin/env bash
# Güncelleme paketinin kurucusu. Paketin içinde gelir (pi/kur.sh); güncelleyici
# (dirhem-guncelle) paketin imzasını doğruladıktan sonra root olarak çağırır:
#
#   kur.sh <açılmış paket dizini> <ortam>...     ortam: dirhem (canlı)
#
# Önce sistem dosyaları (servis tanımları, betikler, güncelleyicinin kendisi) yenilenir, sonra
# sürüm her ortama sırayla kurulur. Bir ortamda bozulursa o ortam eski hâline döner ve sonraki
# ortama geçilmez.
#
# Sözleşme (Pi'deki eski güncelleyici yeni paketleri de kurabilsin diye değişmez):
#   - çıkış kodu 0: istenen bütün ortamlar yeni sürümde; başka kod: kurulamadı
#   - DIRHEM_SONUC tanımlıysa o dosyaya kullanıcıya gösterilecek tek satırlık sonuç yazılır
set -euo pipefail

[[ $EUID -eq 0 ]] || { echo "root olarak çalıştırın" >&2; exit 1; }
[[ $# -ge 2 ]] || { echo "kullanım: kur.sh <paket dizini> <ortam>..." >&2; exit 2; }
paket="$(cd "$1" && pwd)"
shift
here="$paket/pi"
# shellcheck source=deploy/pi/ortak.sh
. "$here/ortak.sh"
cd /

surum="$(head -n 1 "$paket/SURUM")"
sonuc() {
    if [[ -n "${DIRHEM_SONUC:-}" ]]; then
        printf '%s\n' "$1" > "$DIRHEM_SONUC"
    fi
}

step "Boş yer"
for yer in /opt /var/lib/postgresql /var/backups; do
    bos="$(df --output=avail -BM "$yer" | tail -n 1 | tr -dc '0-9')"
    echo "$yer: $bos MB"
    if (( bos < 1024 )); then
        sonuc "Diskte yeterli boş yer yok ($yer: $bos MB); sürüm değişmedi."
        exit 1
    fi
done

step "Sistem dosyaları"
if ! bash "$here/setup.sh"; then
    sonuc "Sistem dosyaları kurulamadı; sürüm değişmedi."
    exit 1
fi

kurulan=()
for ortam in "$@"; do
    if ortam_kur "$ortam" "$paket" "$surum"; then
        kurulan+=("$(ortam_adi "$ortam")")
        continue
    fi
    if [[ -f "$yarim" ]]; then
        # Geri alma da bozuldu; iz duruyor: açılışta ve bir sonraki çalışmada yeniden denenir.
        sonuc "Yeni sürüm $(ortam_adi "$ortam") ortamında açılmadı ve eski sürüme dönülemedi. Cihazı kapatıp açın; düzelmezse destek isteyin."
    elif [[ "$ortam" == dirhem ]]; then
        sonuc "Yeni sürüm canlı ortamda açılmadı; eski sürüme ve güncelleme öncesi kayıtlara dönüldü."
    else
        sonuc "Yeni sürüm $(ortam_adi "$ortam") ortamında açılmadı; canlıya dokunulmadı."
    fi
    exit 1
done

ortamlar="$(printf '%s, ' "${kurulan[@]}")"
sonuc "Yeni sürüm kuruldu (${ortamlar%, })."
