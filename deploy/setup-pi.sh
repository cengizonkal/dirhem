#!/usr/bin/env bash
# deploy/pi dizinini Pi'ye kopyalar ve kurulum betiğini orada çalıştırır.
#   deploy/setup-pi.sh                 dirhem.local'e kurar
#   deploy/setup-pi.sh --yukselt       ayrıca sistem paketlerini yükseltir (ilk kurulumda)
#   DIRHEM_HOST=10.0.0.5 deploy/setup-pi.sh
#
# Kurulum Pi'de systemd altında koşar: bağlantı kopsa da yarıda kalmaz.
# Kopan bir kurulumun çıktısı: ssh <pi> sudo journalctl -u dirhem-setup
set -euo pipefail

host="${DIRHEM_HOST:-dirhem.local}"
here="$(cd "$(dirname "$0")" && pwd)"

secenek=
if [[ "${1:-}" == --yukselt ]]; then
    secenek=--yukselt
fi

ssh -4 -o BatchMode=yes "$host" 'rm -rf /tmp/dirhem-setup && mkdir -p /tmp/dirhem-setup'
scp -4 -q "$here"/pi/* "$host:/tmp/dirhem-setup/"
# shellcheck disable=SC2029
ssh -4 -o BatchMode=yes "$host" "
    sudo journalctl -u dirhem-setup -f -n 0 -o cat --no-pager &
    follower=\$!
    status=0
    sudo systemd-run --unit=dirhem-setup --wait --collect --quiet bash /tmp/dirhem-setup/setup.sh $secenek || status=\$?
    sleep 1
    kill \"\$follower\" 2> /dev/null
    exit \"\$status\"
"
