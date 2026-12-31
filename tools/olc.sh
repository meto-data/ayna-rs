#!/usr/bin/env bash
set -euo pipefail
duration=${1:-15}
[[ $duration =~ ^[1-9][0-9]*$ ]] || exit 2
hz=$(getconf CLK_TCK)
declare -A initial names born
read_ticks() {
    local line
    read -r line <"/proc/$1/stat" || return 1
    line=${line##*) }
    read -ra fields <<<"$line"
    ticks=$((fields[11]+fields[12]))
    birth=${fields[19]}
}
for p in /proc/[0-9]*; do
    read -r name <"$p/comm" || continue
    case "$name" in
        deu-iot|ayna-kiosk|WebKitWebProces|WebKitNetworkPr|ayna-standby|r_ldr|r_pir|r_dht22|r_apds9960) ;;
        python3)
            mapfile -d '' -t args <"$p/cmdline" || continue
            [[ "${args[2]:-}" == */ayna-rs/sensors/*.py ]] || continue
            name=${args[2]##*/} ;;
        *) continue ;;
    esac
    pid=${p##*/}
    read_ticks "$pid" || continue
    initial[$pid]=$ticks
    born[$pid]=$birth
    names[$pid]=$name
done
(( ${#initial[@]} > 0 )) || exit 1
read -r start _ </proc/uptime
sleep "$duration"
read -r end _ </proc/uptime
echo 'pid,process,cpu_one_core_percent,pss_mib'
for pid in "${!initial[@]}"; do
    if ! read_ticks "$pid" || [[ "$birth" != "${born[$pid]}" ]]; then
        echo "Ölçüm sırasında süreç değişti. Yeniden ölçün." >&2
        exit 1
    fi
    LC_ALL=C awk -v pid="$pid" -v n="${names[$pid]}" -v t="$((ticks-initial[$pid]))" -v hz="$hz" -v start="$start" -v end="$end" '$1=="Pss:" {printf "%s,%s,%.2f,%.2f\n",pid,n,100*t/(hz*(end-start)),$2/1024}' "/proc/$pid/smaps_rollup"
done
