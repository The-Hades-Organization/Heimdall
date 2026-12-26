#!/usr/bin/env bash
# Uso: saves-adb.sh recon [serial] | monitor
# recon:   lista aparelho, jogos e pastas de saves. Só leitura.
# monitor: mostra uma linha a cada conexão, desconexão ou mudança de estado.
set -uo pipefail

devices() { adb devices 2>/dev/null | awk 'NR>1 && NF>=2 {print $1, $2}' | sort; }

recon() {
  local serial=${1:-}
  if [[ -z $serial ]]; then
    local -a ready
    mapfile -t ready < <(devices | awk '$2=="device"{print $1}')
    if (( ${#ready[@]} != 1 )); then
      echo "Esperava 1 aparelho autorizado, achei ${#ready[@]}. Estado atual:" >&2
      devices >&2
      return 1
    fi
    serial=${ready[0]}
  fi
  adb -s "$serial" shell sh -s <<'REMOTE'
echo "## Aparelho"
echo "$(getprop ro.product.manufacturer) $(getprop ro.product.model), Android $(getprop ro.build.version.release) (SDK $(getprop ro.build.version.sdk))"
echo "## Pacotes"
pkgs=$(pm list packages --user 0 | sed 's/^package://' | grep -iE 'terraria|stardew|shizuku')
for p in $pkgs; do
  echo "$p $(dumpsys package "$p" 2>/dev/null | grep versionName | head -n1 | tr -d ' ')"
done
echo "## Pastas"
for p in $pkgs; do
  d=/sdcard/Android/data/$p
  echo "== $d"
  ls -ld "$d" 2>&1
  find "$d" -maxdepth 5 2>&1 | head -n 150
done
echo "== /sdcard/StardewValley (local antigo)"
ls -la /sdcard/StardewValley 2>&1
REMOTE
}

monitor() {
  local prev="" cur
  echo "monitorando (Ctrl+C para sair)"
  while true; do
    cur=$(devices)
    if [[ $cur != "$prev" ]]; then
      diff <(printf '%s\n' "$prev") <(printf '%s\n' "$cur") | while read -r sign serial state; do
        [[ -z ${serial:-} ]] && continue
        case $sign in
          '>') echo "$(date +%T) + $serial $state" ;;
          '<') echo "$(date +%T) - $serial (era $state)" ;;
        esac
      done
      prev=$cur
    fi
    sleep 2
  done
}

case ${1:-} in
  recon) recon "${2:-}" ;;
  monitor) monitor ;;
  *) sed -n '2,4p' "$0"; exit 2 ;;
esac
