#!/usr/bin/env bash
# Raspberry Pi'nin sistem kurulumu: paketler, veritabanı, ortamlar, servis tanımları, betikler.
# Pi üzerinde root olarak çalışır.
# Tekrar çalıştırılabilir: var olan kullanıcıya, veritabanına ve ayar dosyasına dokunmaz.
# Her güncelleme paketi de bunu çalıştırır (kur.sh): yeni servis tanımı, zamanlayıcı ya da
# betik Pi'ye böyle ulaşır. O yüzden internet gerektirmeden bitebilmelidir.
#
#   setup.sh              eksik paketleri kurar, dosyaları yeniler
#   setup.sh --yukselt    ayrıca bütün sistem paketlerini yükseltir (ilk kurulumda)
#
# Bu betik SSH ayarlarını ve güvenlik duvarını DEĞİŞTİRMEZ.
set -euo pipefail

[[ $EUID -eq 0 ]] || { echo "root olarak çalıştırın (sudo)" >&2; exit 1; }
here="$(cd "$(dirname "$0")" && pwd)"
export DEBIAN_FRONTEND=noninteractive
# shellcheck source=deploy/pi/ortak.sh
. "$here/ortak.sh"
cd /

yukselt=0
if [[ "${1:-}" == --yukselt ]]; then
    yukselt=1
fi

step "Sistem paketleri"
# jq: güncelleyici GitHub'ın cevabını ve sağlık ucunu onunla okur.
gerekli=(unattended-upgrades postgresql-17 caddy curl jq openssh-client)
eksik=()
for paket in "${gerekli[@]}"; do
    if ! dpkg-query -W -f='${Status}' "$paket" 2> /dev/null | grep -q 'install ok installed'; then
        eksik+=("$paket")
    fi
done
if [[ "$yukselt" == 1 ]]; then
    apt-get update -q
    apt-get -y -q full-upgrade
fi
if (( ${#eksik[@]} > 0 )); then
    echo "kurulacak: ${eksik[*]}"
    if [[ "$yukselt" != 1 ]]; then
        apt-get update -q
    fi
    apt-get -y -q install "${eksik[@]}"
else
    echo "gerekli paketler kurulu"
fi
# Güvenlik güncellemelerini işletim sistemi kendisi kurar.
if ! cmp -s - /etc/apt/apt.conf.d/20auto-upgrades <<'CONF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
CONF
then
    cat > /etc/apt/apt.conf.d/20auto-upgrades <<'CONF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
CONF
fi

if [[ "$(timedatectl show -p Timezone --value)" != "$timezone" ]]; then
    step "Saat dilimi: $timezone"
    timedatectl set-timezone "$timezone"
fi

step "PostgreSQL ayarları"
# Bellek değerleri cihaza göre seçilir (ortak.sh: postgres_ayari). Dosya değişmediyse
# PostgreSQL yeniden başlatılmaz.
conf=/etc/postgresql/17/main/conf.d/dirhem.conf
bellek="$(toplam_bellek)"
ayar="$(postgres_ayari "$bellek")"
echo "bellek: $(( ${bellek:-0} / 1024 )) MB, ayar dosyası: $ayar"
if ! cmp -s "$here/$ayar" "$conf"; then
    install -m 644 "$here/$ayar" "$conf"
    systemctl restart postgresql@17-main
fi

# Sayfa sağlama toplamları: diskte sessizce bozulan veri okunurken fark edilir.
# PostgreSQL 17 bunu kendiliğinden açmaz; açmak için küme kısa süre durdurulur.
if [[ "$(as_postgres psql -tAc 'SHOW data_checksums')" != on ]]; then
    step "Sayfa sağlama toplamları açılıyor"
    systemctl stop postgresql@17-main
    as_postgres /usr/lib/postgresql/17/bin/pg_checksums --enable --pgdata /var/lib/postgresql/17/main
    systemctl start postgresql@17-main
fi

# Bir ortam: servis kullanıcısı, aynı adlı veritabanı rolü ve veritabanı, dizinler, ayar dosyası.
# Veritabanına parolasız, unix soketi üzerinden bağlanılır (peer): her kullanıcı yalnızca kendi rolüne girer.
ensure_setting() {   # dosya, anahtar, değer: anahtar yoksa ekler, varsa dokunmaz
    grep -q "^$2=" "$1" || echo "$2=$3" >> "$1"
}

create_environment() {
    local name="$1" port="$2" kind="$3"
    step "Ortam: $name (port $port, $kind)"

    if ! id -u "$name" > /dev/null 2>&1; then
        adduser --system --group --home "/var/lib/$name" --shell /usr/sbin/nologin "$name"
    fi
    if ! as_postgres psql -tAc "SELECT 1 FROM pg_roles WHERE rolname = '$name'" | grep -q 1; then
        as_postgres createuser "$name"
    fi
    if ! as_postgres psql -tAc "SELECT 1 FROM pg_database WHERE datname = '$name'" | grep -q 1; then
        # Yerel ayar: PostgreSQL'in kendi C.UTF-8'i. İşletim sisteminden bağımsızdır; büyük/küçük harf
        # dönüşümü Türkçe kurala göre değil evrensel kurala göre yapılır (lower('ICSI') = 'icsi').
        # Türkçe alfabetik sıra gereken sorgularda COLLATE "tr-x-icu" kullanılır.
        as_postgres psql -v ON_ERROR_STOP=1 -c \
            "CREATE DATABASE $name OWNER $name TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER builtin BUILTIN_LOCALE 'C.UTF-8'"
        as_postgres psql -v ON_ERROR_STOP=1 -c "ALTER DATABASE $name SET timezone = '$timezone'"
    fi

    install -d -m 755 "/opt/$name/releases"
    install -d -m 755 /etc/dirhem
    if [[ ! -f "/etc/dirhem/$name.env" ]]; then
        install -m 640 -o root -g "$name" /dev/null "/etc/dirhem/$name.env"
        cat > "/etc/dirhem/$name.env" <<CONF
DATABASE_URL=postgres://$name@localhost/$name?host=/var/run/postgresql
DIRHEM_BIND=127.0.0.1:$port
CONF
    fi
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_ENV "$kind"
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_WEB_DIR "/opt/$name/current/web"
    # Belge ekleri: servis yalnızca buraya yazabilir (ReadWritePaths); gece yedeğine girer.
    install -d -o "$name" -g "$name" -m 750 "/var/lib/$name/files"
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_FILES_DIR "/var/lib/$name/files"
    # Maliye parolasının anahtarı (e-Fatura): gece yedeğine girmez, yalnız servis okur.
    install -d -o "$name" -g "$name" -m 700 "/var/lib/$name/gizli"
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_SECRET_DIR "/var/lib/$name/gizli"
    # Haftalık özetteki "son yedek": yedek dizininin yalnızca dosya zamanları okunur.
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_BACKUP_DIR /var/backups/dirhem
    # Güncelleme: sunucu güncelleyicinin yazdığı durumu okur, isteklerini kendi dizinine bırakır
    # ("Şimdi denetle", yüklenen paket); güncelleyici (root) oradan alır.
    install -d -o "$name" -g "$name" -m 750 "/var/lib/$name/guncelleme"
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_UPDATE_DIR "$durum_dizini"
    ensure_setting "/etc/dirhem/$name.env" DIRHEM_UPDATE_REQUEST_DIR "/var/lib/$name/guncelleme"
}

create_environment dirhem 8080 live

# Test ortamı (dirhem_test) 25.11.2026'da kaldırıldı. Önceden kurulmuş Pi'de kalanı silinir:
# servis ve zamanlayıcılar, veritabanı ve rolü, kullanıcı, dizinler, ayar dosyası, yedekleri.
# Bir adım bozulursa güncelleme durmaz; kalan bir sonraki güncellemede yeniden denenir.
test_ortamini_kaldir() {
    local ad=dirhem_test hata=0 vt
    if ! id -u "$ad" > /dev/null 2>&1 && ! vt_var "$ad" \
        && [[ ! -e /etc/systemd/system/dirhem-test.service && ! -e "/opt/$ad" \
            && ! -e "/var/lib/$ad" && ! -e "/etc/dirhem/$ad.env" ]]; then
        return 0
    fi
    step "Test ortamı kaldırılıyor"
    systemctl disable --now dirhem-test.service "dirhem-rates@$ad.timer" "dirhem-weekly@$ad.timer" \
        > /dev/null 2>&1 || true
    systemctl stop "dirhem-rates@$ad.service" "dirhem-weekly@$ad.service" > /dev/null 2>&1 || true
    rm -f /etc/systemd/system/dirhem-test.service || hata=1
    systemctl daemon-reload || hata=1
    systemctl reset-failed dirhem-test.service "dirhem-rates@$ad.service" \
        "dirhem-weekly@$ad.service" > /dev/null 2>&1 || true
    for vt in "$ad" "${ad}_onceki" "${ad}_bozuk"; do
        vt_sql "DROP DATABASE IF EXISTS $vt WITH (FORCE)" || hata=1
    done
    vt_sql "DROP ROLE IF EXISTS $ad" || hata=1
    if id -u "$ad" > /dev/null 2>&1; then
        userdel "$ad" || hata=1
    fi
    if getent group "$ad" > /dev/null; then
        groupdel "$ad" || hata=1
    fi
    rm -rf -- "/opt/$ad" "/var/lib/$ad" "/etc/dirhem/$ad.env" || hata=1
    rm -f -- /var/backups/dirhem/"$ad"-*.dump || hata=1
    if [[ "$hata" == 1 ]]; then
        echo "!! test ortamı tam kaldırılamadı; bir sonraki güncellemede yeniden denenir"
    else
        echo "test ortamı kaldırıldı"
    fi
}
test_ortamini_kaldir

step "Güncelleyici"
# Ortak tanımlar, güncelleyici ve paket imzalayabilen anahtarlar. Güncelleyici çalışırken
# kendi dosyası değişebilir: install eskisini silip yenisini yazar, çalışan kopya etkilenmez.
install -D -m 644 "$here/ortak.sh" /usr/local/lib/dirhem/ortak.sh
install -m 755 "$here/dirhem-guncelle" /usr/local/bin/dirhem-guncelle
install -m 644 "$here/guncelleme-imzacilar" /etc/dirhem/guncelleme-imzacilar
# Durum, günlük ve iş dizini: herkes okur (sunucular durumu buradan gösterir), root yazar.
install -d -m 755 "$durum_dizini"
# Güncelleme deposu. Depo herkese açıktır (28.11.2026); erişim anahtarı yalnız özel bir depo
# için gerekir (`sudo dirhem-guncelle anahtar`).
if [[ ! -f /etc/dirhem/guncelleme.env ]]; then
    install -m 600 /dev/null /etc/dirhem/guncelleme.env
fi
ensure_setting /etc/dirhem/guncelleme.env DIRHEM_GUNCELLEME_DEPO cengizonkal/dirhem
# Depo açılmadan önce girilmiş anahtar silinir: GitHub'da iptal edilince güncelleyici onu
# göndermeye devam eder ve 401 alıp durur. Başka (özel) bir depo kullanan kurulumun anahtarına
# dokunulmaz.
if grep -qx 'DIRHEM_GUNCELLEME_DEPO=cengizonkal/dirhem' /etc/dirhem/guncelleme.env \
    && grep -q '^DIRHEM_GUNCELLEME_ANAHTAR=' /etc/dirhem/guncelleme.env; then
    sed -i '/^DIRHEM_GUNCELLEME_ANAHTAR=/d' /etc/dirhem/guncelleme.env
    echo "GitHub erişim anahtarı silindi: depo herkese açık, anahtar gerekmiyor"
fi

step "systemd servisleri"
# Yalnızca değişen tanım yazılır; değişen zamanlayıcı ve yol birimleri aşağıda yeniden
# başlatılır ki yeni ayar hemen geçerli olsun.
degisen=()
birim_kur() {
    local dosya ad
    for dosya in "$@"; do
        ad="$(basename "$dosya")"
        if ! cmp -s "$dosya" "/etc/systemd/system/$ad"; then
            install -m 644 "$dosya" "/etc/systemd/system/$ad"
            degisen+=("$ad")
        fi
    done
}
birim_kur "$here/dirhem.service"
birim_kur "$here/dirhem-backup.service" "$here/dirhem-backup.timer"
birim_kur "$here/dirhem-rates@.service" "$here/dirhem-rates@.timer"
birim_kur "$here/dirhem-weekly@.service" "$here/dirhem-weekly@.timer"
birim_kur "$here/dirhem-guncelle.service" "$here/dirhem-guncelle.timer"
birim_kur "$here/dirhem-guncelle-istek.service" "$here/dirhem-guncelle-istek.path"
birim_kur "$here/dirhem-kurtar.service"
install -m 755 "$here/dirhem-backup" "$here/dirhem-yonetici-ekle" "$here/dirhem-geri-yukleme-testi" \
    /usr/local/bin/
# Dizin listelenebilir (haftalık özet son yedeğin zamanını okur); dosyaların kendisi 600.
install -d -o postgres -g postgres -m 755 /var/backups/dirhem
find /var/backups/dirhem -type f -exec chmod 600 {} +
if (( ${#degisen[@]} > 0 )); then
    echo "değişen tanımlar: ${degisen[*]}"
    systemctl daemon-reload
    for birim in "${degisen[@]}"; do
        case "$birim" in
            # Servisler burada yeniden başlatılmaz: sunucular sürüm kurulurken, diğerleri bir
            # sonraki çalışmalarında yeni tanımı kullanır.
            *.timer | *.path) systemctl try-restart "${birim/@./@*.}" ;;
        esac
    done
fi
# Sunucu servisleri ilk dağıtımda başlar (deploy.sh); burada yalnızca açılışa eklenir.
systemctl enable dirhem.service
systemctl enable --now dirhem-backup.timer
# Kur çekme: ilk dağıtımdan önce ikili yoksa servis başarısız olur, sonraki tetiklemede düzelir.
systemctl enable --now dirhem-rates@dirhem.timer
# Haftalık özet: her pazartesi 07:00.
systemctl enable --now dirhem-weekly@dirhem.timer
# Güncelleme: gece denetimi, arayüzden gelen istekler, açılışta yarıda kalan işin geri alınması.
systemctl enable --now dirhem-guncelle.timer dirhem-guncelle-istek.path
systemctl enable dirhem-kurtar.service

step "Caddy (HTTPS)"
# Sunucu yalnızca Pi'nin içinden dinler; ağa açılan kapı Caddy'dir: 443 program, 80 yalnızca
# kök sertifika indirme ve HTTPS'e yönlendirme.
if ! cmp -s "$here/Caddyfile" /etc/caddy/Caddyfile; then
    caddy adapt --config "$here/Caddyfile" --adapter caddyfile > /dev/null    # yazım denetimi
    install -m 644 "$here/Caddyfile" /etc/caddy/Caddyfile
    systemctl enable caddy
    systemctl restart caddy
fi

step "Özet"
echo "saat dilimi : $(timedatectl show -p Timezone --value)"
echo "postgresql  : $(as_postgres psql -tAc 'SHOW server_version')"
echo "veritabanı  : $(as_postgres psql -tAc "SELECT string_agg(datname || ' (' || datlocprovider::text || ')', ', ' ORDER BY datname) FROM pg_database WHERE datname LIKE 'dirhem%'")"
echo "yedek saati : $(systemctl show dirhem-backup.timer -p NextElapseUSecRealtime --value)"
echo "kur çekme   : $(systemctl show dirhem-rates@dirhem.timer -p NextElapseUSecRealtime --value)"
echo "haftalık    : $(systemctl show dirhem-weekly@dirhem.timer -p NextElapseUSecRealtime --value)"
echo "güncelleme  : $(systemctl show dirhem-guncelle.timer -p NextElapseUSecRealtime --value)"
echo "caddy       : $(systemctl is-active caddy)"
if [[ -f /var/run/reboot-required ]]; then
    echo "DİKKAT: güncellemeler yeniden başlatma istiyor (sudo reboot)"
fi
