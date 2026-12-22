#!/usr/bin/env bash
# Uso: debloat.sh apply|restore IP[:puerto]
set -uo pipefail
cd "$(dirname "$0")"
mode=${1:-}; dev=${2:-}
[[ $mode =~ ^(apply|restore)$ && -n $dev ]] || { echo "uso: $0 apply|restore IP[:puerto]"; exit 2; }
[[ $dev == *:* ]] || dev=$dev:5555
adb=$(command -v adb || echo "$HOME/Android/Sdk/platform-tools/adb")
"$adb" connect "$dev" >/dev/null
sh_() { "$adb" -s "$dev" shell "$@" </dev/null | tr -d '\r'; }
[[ $(sh_ echo ok) == ok ]] || { echo "sin conexion con $dev"; exit 1; }
orig=backup/settings-secure.txt
if [[ $mode == apply && ! -s $orig ]]; then
  # Respaldo previo a cualquier cambio; es personal y no se sube al repositorio.
  mkdir -p backup && chmod 700 backup
  sh_ settings list secure > "$orig"
  [[ -s $orig ]] || { echo "no se pudo crear el respaldo"; exit 1; }
elif [[ $mode == restore && ! -s $orig ]]; then
  echo "aviso: falta $orig; solo se reactivan los paquetes"
fi
while read -r p _; do
  [[ -z $p || $p == \#* ]] && continue
  if [[ $mode == apply ]]; then sh_ "pm disable-user --user 0 $p" 2>&1 | head -1; else sh_ "pm enable $p" 2>&1 | head -1; fi
done < packages.txt
while IFS='=' read -r k v; do
  [[ -z $k ]] && continue
  [[ $mode == restore && ! -s $orig ]] && continue
  # restore: valor original del respaldo
  [[ $mode == restore ]] && v=$(grep -F -m1 "$k=" backup/settings-secure.txt | cut -d= -f2-)
  sh_ "settings put secure '$k' '$v'"
  echo "$k = $(sh_ "settings get secure '$k'")"
done < settings.txt
