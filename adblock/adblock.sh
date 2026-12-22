#!/usr/bin/env bash
# Bloqueo de anuncios y rastreo para TODAS las apps, con el DNS privado de Android (cifrado, sin root ni apps extra).
# Uso: adblock.sh on|off|status IP [servidor]   Servidor por defecto: dns.adguard-dns.com
# Todas las consultas DNS de la tele pasan a ese servidor. No puede quitar anuncios que vienen
# dentro del propio video o del mismo dominio que el contenido (YouTube, Prime Video, Tubi...).
set -uo pipefail
mode=${1:-}; ip=${2:-}; server=${3:-dns.adguard-dns.com}
[[ $mode =~ ^(on|off|status)$ && -n $ip && $server =~ ^[a-zA-Z0-9.-]+$ ]] || { echo "uso: $0 on|off|status IP [servidor]"; exit 2; }
[[ $ip == *:* ]] || ip=$ip:5555
adb=$(command -v adb || echo "$HOME/Android/Sdk/platform-tools/adb")
"$adb" connect "$ip" >/dev/null
sh_() { "$adb" -s "$ip" shell "$@" </dev/null 2>&1 | tr -d '\r'; }
[[ $(sh_ echo ok) == ok ]] || { echo "sin conexion con $ip"; exit 1; }
off() { sh_ settings delete global private_dns_mode >/dev/null; sh_ settings delete global private_dns_specifier >/dev/null; }
addr() { sh_ "ping -c1 -W2 $1" | grep -m1 -oE '^PING [^ ]+ \([^)]*\)|unknown host'; }
status() {
  echo "modo: $(sh_ settings get global private_dns_mode)  servidor: $(sh_ settings get global private_dns_specifier)"
  for h in doubleclick.net googleads.g.doubleclick.net device-metrics-us.amazon.com www.netflix.com www.amazon.com; do echo "  $h -> $(addr $h)"; done
}
case $mode in
  off) off; sleep 2; status ;;
  status) status ;;
  on)
    sh_ settings put global private_dns_specifier "$server"
    sh_ settings put global private_dns_mode hostname
    ok=
    for _ in 1 2 3 4 5 6 7 8; do sleep 1; [[ $(addr www.amazon.com) == PING* ]] && { ok=1; break; }; done
    [[ -n $ok ]] || { off; echo "ERROR: $server no responde (puerto 853 cerrado?). Se dejo como estaba."; exit 1; }
    status ;;
esac
