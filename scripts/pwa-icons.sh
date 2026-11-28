#!/usr/bin/env bash
# Ana ekran kısayolunun (PWA) ikonları: crates/web/assets/logo.svg'den PNG üretir.
# Logo değişince yeniden çalıştırılır; çıktılar depoya girer. Gerekenler: rsvg-convert (librsvg).
#   icon-192.png, icon-512.png     Android ("any")
#   icon-maskable-512.png          Android uyarlanabilir ikon: logo güvenli bölgede (%80 daire)
#   apple-touch-icon.png (180)     iPhone; saydamlık olmamalı
set -euo pipefail
cd "$(dirname "$0")/../crates/web/assets"

background="#1b2a5e"   # baskıdaki mürekkep rengi
foreground="#ffffff"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Logoyu kare bir zeminin ortasına, kenarın `scale` oranında yerleştirir.
icon() {
    local scale="$1" size="$2" out="$3"
    local inner offset
    inner=$(( 1024 * scale / 100 ))
    offset=$(( (1024 - inner) / 2 ))
    sed -e "s/currentColor/$foreground/g" logo.svg > "$work/logo.svg"
    cat > "$work/icon.svg" << EOF
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1024 1024">
<rect width="1024" height="1024" fill="$background"/>
<image x="$offset" y="$offset" width="$inner" height="$inner" xlink:href="logo.svg"/>
</svg>
EOF
    (cd "$work" && rsvg-convert -w "$size" -h "$size" icon.svg) > "$out"
}

icon 72 192 icon-192.png
icon 72 512 icon-512.png
icon 60 512 icon-maskable-512.png
icon 72 180 apple-touch-icon.png
ls -l icon-*.png apple-touch-icon.png
