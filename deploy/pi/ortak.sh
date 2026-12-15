# Kurulumun (setup.sh), paket kurucusunun (kur.sh) ve güncelleyicinin (dirhem-guncelle) ortak
# tanımları. Çalıştırılmaz; kaynak olarak okunur. Pi'deki yeri: /usr/local/lib/dirhem/ortak.sh
#
# Bir sürümü ortama kurma ve geri alma adımları buradadır: paketin içinden (kur.sh) ve yarıda
# kalmış bir güncellemeyi toparlayan `dirhem-guncelle kurtar`dan aynı adımlar çağrılır.
#
# Buradaki işlevler hatayı dönüş koduyla bildirir (`|| return 1`); `set -e`'ye güvenmez. bash,
# sonucu sınanan bir işlevin (`if işlev`, `işlev ||`) içinde `set -e`'yi yok sayar.

timezone=Europe/Nicosia
durum_dizini=/var/lib/dirhem-guncelleme
# Yarıda kalan güncellemenin izi: ortam değişmeye başlamadan yazılır, iş bitince silinir.
yarim="$durum_dizini/yarim"

step() { printf '\n== %s\n' "$1"; }
as_postgres() { runuser -u postgres -- "$@"; }

# Cihazın toplam belleği (kB). Çekirdeğin ayırdığı pay düşülmüştür: 4 GB'lık cihazda
# 4 milyondan biraz az ya da çok, 8 GB'lıkta 8 milyon dolayında görünür.
toplam_bellek() { awk '$1 == "MemTotal:" { print $2 }' /proc/meminfo; }

# Belleğe uyan PostgreSQL ayar dosyasının adı. Sınır 4 ile 8 GB'ın ortasındadır. Bellek
# okunamazsa küçük ayar seçilir: o her cihazda çalışır.
postgres_ayari() {    # toplam bellek (kB)
    if [[ "$1" =~ ^[0-9]+$ ]] && (( $1 >= 6000000 )); then
        echo postgresql.conf
    else
        echo postgresql-4gb.conf
    fi
}

# Ortam: servis kullanıcısı, aynı adlı veritabanı ve /opt/<ad> dizini. Yalnızca canlı (dirhem)
# var; test ortamı (dirhem_test) 25.11.2026'da kaldırıldı.
ortam_birimi() {
    case "$1" in
        dirhem) echo dirhem ;;
        *) return 1 ;;
    esac
}
ortam_portu() {
    case "$1" in
        dirhem) echo 8080 ;;
        *) return 1 ;;
    esac
}
ortam_adi() {
    case "$1" in
        dirhem) echo canlı ;;
        *) echo "$1" ;;
    esac
}

# Sürüm adı iki biçimde olur:
#   - semver: 1.4.2 (30.11.2026'dan sonra)
#   - paketlendiği an: 20261130-150747 (önceki sürümler)
# Ön sürüm (1.0.0-rc.1) ya da başka biçim tanınmaz.
surum_gecerli() {    # sürüm
    [[ "$1" =~ ^(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})$ \
        || "$1" =~ ^[0-9]{8}-[0-9]{6}$ ]]
}

# Birinci sürüm ikinciden yeniyse 0 döner. Her semver sürümü, tarih biçimindeki bütün
# sürümlerden yenidir; semver sürümleri sayı sayı karşılaştırılır (1.10.0 > 1.9.0).
surum_yeni() {    # sürüm, sürüm
    local -a a b
    local i
    if [[ "$1" == *.* && "$2" == *.* ]]; then
        IFS=. read -ra a <<< "$1"
        IFS=. read -ra b <<< "$2"
        for i in 0 1 2; do
            if (( a[i] != b[i] )); then
                (( a[i] > b[i] ))
                return
            fi
        done
        return 1
    fi
    if [[ "$1" == *.* || "$2" == *.* ]]; then
        [[ "$1" == *.* ]]
        return
    fi
    [[ "$1" > "$2" ]]
}

# Ortamda kurulu sürüm (sürüm dizininin adı); kurulu değilse boş.
kurulu_surum() {
    local hedef
    hedef="$(readlink -f "/opt/$1/current" 2> /dev/null || true)"
    if [[ -n "$hedef" && -d "$hedef" ]]; then
        basename "$hedef"
    fi
}

# Komutu ortamın servis kullanıcısı olarak, servisin ayar dosyasındaki değişkenlerle çalıştırır.
ortam_olarak() {    # ad, komut…
    local ad="$1"
    shift
    # shellcheck disable=SC2046
    runuser -u "$ad" -- env $(grep -v '^#' "/etc/dirhem/$ad.env" | xargs) "$@"
}

vt_sql() { as_postgres psql -v ON_ERROR_STOP=1 -qAtX -c "$1"; }
vt_var() { [[ "$(vt_sql "SELECT 1 FROM pg_database WHERE datname = '$1'" 2> /dev/null)" == 1 ]]; }

# Kopyalama ve ad değiştirme, veritabanına bağlı kimse yokken çalışır. Servis durmuştur; o anda
# kur çekme gibi kısa bir iş bağlıysa bitmesi beklenir. Bağlantılar zorla kesilmez.
vt_dene() {    # SQL
    local deneme
    for deneme in 1 2 3 4 5 6 7 8 9 10; do
        if vt_sql "$1" 2> /dev/null; then
            return 0
        fi
        sleep 3
    done
    vt_sql "$1"
}

# Sağlık ucu "ok" diyene kadar bekler (en çok bir dakika kadar). Sürüm verilirse cevap veren
# sunucunun o sürüm olduğu da denenir: eski süreç ayakta kaldıysa yenisi çalışıyor sanılmaz.
saglik_bekle() {    # port, [beklenen sürüm]
    local port="$1" beklenen="${2:-}" cevap deneme
    for deneme in $(seq 1 80); do
        if cevap="$(curl -fs --max-time 3 "http://127.0.0.1:$port/api/v1/health" 2> /dev/null)" \
            && jq -e --arg s "$beklenen" '.status == "ok" and ($s == "" or .version == $s)' \
                <<< "$cevap" > /dev/null 2>&1; then
            return 0
        fi
        sleep 0.5
    done
    return 1
}

# `current` bağlantısını tek adımda (yarım hâli görünmeden) başka sürüme çevirir.
baglanti_cevir() {    # sürüm dizini, bağlantı
    ln -sfn "$1" "$2.yeni" && mv -T "$2.yeni" "$2"
}

yarim_yaz() {    # ortam, önceki sürüm dizini, yeni sürüm, kopya (yok|tamam)
    printf 'ortam=%s\nonceki=%s\nsurum=%s\nkopya=%s\n' "$1" "$2" "$3" "$4" > "$yarim.yeni" || return 1
    sync "$yarim.yeni" || return 1
    mv "$yarim.yeni" "$yarim" || return 1
    sync "$durum_dizini"
}
yarim_oku() {    # anahtar
    sed -n "s/^$1=//p" "$yarim" 2> /dev/null | head -n 1
}

# Ortamı güncellemeden önceki hâline döndürür: önceki sürüm, güncelleme öncesi veritabanı.
# Yarıda kesilse de baştan çalıştırılabilir. `servis` 0 ise servise dokunmaz (açılışta systemd
# servisi zaten başlatacaktır; o sırada durdurup başlatmak açılışı bozar).
geri_al() {    # ortam, önceki sürüm dizini, kopya (yok|tamam), [servis: 1|0]
    local ad="$1" onceki="$2" kopya="$3" servis="${4:-1}" birim port
    birim="$(ortam_birimi "$ad")" || return 1
    port="$(ortam_portu "$ad")" || return 1
    echo "-- $ad eski hâline döndürülüyor"
    if [[ "$servis" == 1 ]]; then
        systemctl stop "$birim" || true
    fi
    # Kopya tamamlanmadıysa göçler hiç başlamamıştır: veritabanı olduğu gibidir.
    if [[ "$kopya" == tamam ]] && vt_var "${ad}_onceki"; then
        if vt_var "$ad"; then
            vt_dene "DROP DATABASE IF EXISTS ${ad}_bozuk" || return 1
            vt_dene "ALTER DATABASE $ad RENAME TO ${ad}_bozuk" || return 1
        fi
        vt_dene "ALTER DATABASE ${ad}_onceki RENAME TO $ad" || return 1
        vt_sql "ALTER DATABASE $ad SET timezone = '$timezone'" || return 1
        echo "veritabanı güncelleme öncesine döndü (yarım kalan hâli: ${ad}_bozuk)"
    fi
    if [[ -n "$onceki" && -x "$onceki/dirhem-server" ]]; then
        baglanti_cevir "$onceki" "/opt/$ad/current" || return 1
        if [[ "$servis" == 1 ]]; then
            systemctl start "$birim" || return 1
            if ! saglik_bekle "$port"; then
                echo "!! $ad eski sürümle de açılmadı" >&2
                journalctl -u "$birim" -n 20 --no-pager >&2 || true
                return 1
            fi
            echo "$ad eski sürümle çalışıyor: $(basename "$onceki")"
        fi
    else
        echo "$ad: önceki sürüm yok; servis durduruldu"
    fi
}

# Ortamı yeni sürüme geçirir. Hata olursa 1 döner; geri almak çağıranın işidir (`ortam_kur`).
ortam_degistir() {    # ortam, yeni sürüm dizini, önceki sürüm dizini, sürüm
    local ad="$1" dizin="$2" onceki="$3" surum="$4" birim port yedek
    birim="$(ortam_birimi "$ad")" || return 1
    port="$(ortam_portu "$ad")" || return 1

    # Servis durur: yedekle sürüm değişimi arasında kayıt girilemez, geri dönüşte kayıt kaybolmaz.
    echo "-- servis durduruluyor"
    systemctl stop "$birim" || return 1

    if [[ "$(as_postgres psql -qAtX -d "$ad" \
        -c "SELECT to_regclass('_sqlx_migrations') IS NOT NULL" 2> /dev/null)" == t ]]; then
        yedek="/var/backups/dirhem/$ad-before-$surum.dump"
        echo "-- yedek: $yedek"
        # Dizin listelenebilir (755); yedeğin kendisini yalnızca sahibi okur, gece yedekleri gibi.
        (umask 077 && as_postgres pg_dump --format=custom --file="$yedek" "$ad") || return 1
        chmod 600 "$yedek" || return 1
    else
        echo "-- veritabanı boş, yedek alınmadı"
    fi

    # Geri dönüş kopyası: veritabanının birebir kopyası. Göç ya da yeni sürüm bozulursa kopya
    # asıl veritabanının yerine geçer (`geri_al`); yedekten geri yüklemek gerekmez.
    echo "-- geri dönüş kopyası: ${ad}_onceki"
    vt_dene "DROP DATABASE IF EXISTS ${ad}_onceki" || return 1
    vt_dene "CREATE DATABASE ${ad}_onceki TEMPLATE $ad OWNER $ad" || return 1
    # Veritabanı düzeyindeki ayarlar kopyaya geçmez (setup.sh'deki ile aynı).
    vt_sql "ALTER DATABASE ${ad}_onceki SET timezone = '$timezone'" || return 1
    yarim_yaz "$ad" "$onceki" "$surum" tamam || return 1

    echo "-- göçler"
    ortam_olarak "$ad" "$dizin/dirhem-server" migrate || return 1

    echo "-- sürüm değişimi"
    baglanti_cevir "$dizin" "/opt/$ad/current" || return 1
    systemctl start "$birim" || return 1
    if ! saglik_bekle "$port" "$surum"; then
        echo "!! $birim yeni sürümle sağlık denetimini geçemedi" >&2
        journalctl -u "$birim" -n 20 --no-pager >&2 || true
        return 1
    fi
}

# Paketteki sürümü bir ortama kurar: dosyalar → servis durur → yedek → geri dönüş kopyası →
# göçler → sürüm değişimi → sağlık denetimi. Hangi adımda bozulursa bozulsun ortam eski
# sürümüne ve güncelleme öncesi veritabanına döner. 0: yeni sürüm çalışıyor.
ortam_kur() {    # ortam, açılmış paket dizini, sürüm
    local ad="$1" paket="$2" surum="$3" birim dizin onceki
    birim="$(ortam_birimi "$ad")" || return 1
    dizin="/opt/$ad/releases/$surum"
    onceki="$(readlink -f "/opt/$ad/current" 2> /dev/null || true)"
    if [[ ! -d "$onceki" ]]; then
        onceki=
    fi
    step "Ortam: $ad ($(ortam_adi "$ad")) → $surum"

    # Dosyalar: ortama dokunmadan, yeni bir sürüm dizinine.
    if [[ "$dizin" == "$onceki" ]]; then
        echo "!! $surum zaten çalışan sürüm" >&2
        return 1
    fi
    rm -rf -- "$dizin" || return 1
    install -d -m 755 "/opt/$ad/releases" "$dizin" || return 1
    install -m 755 "$paket/dirhem-server" "$dizin/dirhem-server" || return 1
    cp -R "$paket/web" "$dizin/web" || return 1
    chown -R root:root "$dizin" || return 1
    chmod -R u=rwX,go=rX "$dizin/web" || return 1

    yarim_yaz "$ad" "$onceki" "$surum" yok || return 1
    if ! ortam_degistir "$ad" "$dizin" "$onceki" "$surum"; then
        echo "!! $ad: $surum kurulamadı" >&2
        if ! geri_al "$ad" "$onceki" "$(yarim_oku kopya)"; then
            # İz silinmez: bir sonraki çalışmada ve açılışta geri alma yeniden denenir.
            echo "!! $ad geri alınamadı" >&2
            return 1
        fi
        rm -f "$yarim"
        rm -rf -- "$dizin"
        return 1
    fi
    rm -f "$yarim"
    echo "== $birim çalışıyor ($surum)"

    # Temizlik: geri dönüş kopyaları, eski sürümler (son beşi kalır), güncelleme öncesi
    # yedekler (son onu kalır). Buradaki bir hata kurulumu başarısız saymaz.
    vt_dene "DROP DATABASE IF EXISTS ${ad}_onceki" > /dev/null 2>&1 || true
    vt_dene "DROP DATABASE IF EXISTS ${ad}_bozuk" > /dev/null 2>&1 || true
    # shellcheck disable=SC2012
    ls -1dt "/opt/$ad/releases"/*/ 2> /dev/null | tail -n +6 | xargs -r rm -rf -- || true
    # shellcheck disable=SC2012
    ls -1t "/var/backups/dirhem/$ad-before-"*.dump 2> /dev/null | tail -n +11 | xargs -r rm -f -- || true
    return 0
}

# Yarıda kalmış bir güncelleme varsa (elektrik kesildi, Pi yeniden başladı) ortamı eski hâline
# döndürür. İz yoksa bir şey yapmaz. Geri alınan sürümü yazar (çağıran durumu kaydeder).
kurtar() {    # [servis: 1|0]
    local servis="${1:-1}" ad onceki surum kopya
    [[ -f "$yarim" ]] || return 0
    ad="$(yarim_oku ortam)"
    onceki="$(yarim_oku onceki)"
    surum="$(yarim_oku surum)"
    kopya="$(yarim_oku kopya)"
    step "Yarıda kalan güncelleme geri alınıyor: $ad ($surum)" >&2
    geri_al "$ad" "$onceki" "$kopya" "$servis" >&2 || return 1
    rm -f "$yarim"
    if surum_gecerli "$surum" && [[ "/opt/$ad/releases/$surum" != "$onceki" ]]; then
        rm -rf -- "/opt/$ad/releases/$surum"
    fi
    echo "$surum"
}
