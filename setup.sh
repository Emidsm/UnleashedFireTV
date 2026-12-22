#!/usr/bin/env bash
# Instala build/tvhome.apk y lo deja como inicio. Uso: setup.sh IP | setup.sh IP --undo
set -euo pipefail
cd "$(dirname "$0")"
ip=${1:?uso: setup.sh IP [--undo]}; dev=$ip:5555
adb=$(command -v adb || echo "$HOME/Android/Sdk/platform-tools/adb")
"$adb" connect "$dev" >/dev/null
sh_() { "$adb" -s "$dev" shell "$@" </dev/null | tr -d '\r'; }
svc=dev.emi.tvhome/dev.emi.tvhome.HomeService
# Conserva otros servicios de accesibilidad que ya hubiera.
others=$(sh_ settings get secure enabled_accessibility_services | tr ':' '\n' | grep -vE '^(null|)$' | grep -vF "$svc" | paste -sd: || true)
if [[ ${2:-} == --undo ]]; then
  if [[ -n $others ]]; then sh_ settings put secure enabled_accessibility_services "$others"
  else sh_ settings delete secure enabled_accessibility_services; sh_ settings put secure accessibility_enabled 0; fi
  sh_ settings delete global alarm_manager_constants
  for k in screensaver_components screensaver_default_component; do
    sh_ settings put secure $k com.amazon.ftv.screensaver/.app.services.ScreensaverService; done
  "$adb" -s "$dev" uninstall dev.emi.tvhome
  exit
fi
"$adb" -s "$dev" install -r build/tvhome.apk
sleep 1
# Al reinstalar, Android suelta el servicio: se apaga y enciende para reconectarlo.
sh_ settings put secure enabled_accessibility_services "${others:-null}"
sleep 1
sh_ settings put secure enabled_accessibility_services "${others:+$others:}$svc"
sh_ settings put secure accessibility_enabled 1
sh_ settings put global alarm_manager_constants min_futurity=0   # Home inmediato
for k in screensaver_components screensaver_default_component; do   # sin anuncios
  sh_ settings put secure $k com.android.dreams.basic/com.android.dreams.basic.Colors; done
sleep 2
[[ $(sh_ dumpsys accessibility | grep -c "label=TV Home") -ge 1 ]] && echo "Servicio Home activo" || { echo "ERROR: el servicio Home no quedo activo"; exit 1; }
