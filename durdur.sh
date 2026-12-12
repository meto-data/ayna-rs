#!/usr/bin/env bash
# DEÜ IoT Akıllı Ayna — Rust backend durdurucu
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    TARGET_DIR="$CARGO_TARGET_DIR"
elif [[ -d "/home/logos/.Deve" && -w "/home/logos/.Deve" ]]; then
    TARGET_DIR="/home/logos/.Deve/cargo-targets/deu-iot-rs"
else
    TARGET_DIR="$SCRIPT_DIR/target"
fi

pids=()
for proc in /proc/[0-9]*; do
    [[ -r "$proc/cmdline" ]] || continue
    mapfile -d '' -t args < "$proc/cmdline" 2>/dev/null || continue
    case "${args[0]:-}" in
        "$TARGET_DIR/release/deu-iot"|"$SCRIPT_DIR/target/release/deu-iot"|"$SCRIPT_DIR/tools/ayna-kiosk"|"$SCRIPT_DIR/tools/ayna-standby"|"$SCRIPT_DIR/sensors/rust/target/release/r_"*)
            pids+=("${proc##*/}") ;;
        python3|*/python3)
            [[ "${args[1]:-}" == -u && "${args[2]:-}" == "$SCRIPT_DIR/sensors/"*.py ]] && pids+=("${proc##*/}") ;;
    esac
done
for pid in "${pids[@]}"; do
    pkill -TERM -P "$pid" -x cloudflared 2>/dev/null || true
    kill -TERM "$pid" 2>/dev/null || true
done
for pid in "${pids[@]}"; do
    for _ in {1..50}; do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
        echo "Süreç durmadı: $pid" >&2
        exit 1
    fi
done
echo "DEÜ IoT süreçleri durduruldu."
