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

pkill -f "$TARGET_DIR/.*/deu-iot" 2>/dev/null || true
pkill -f "$SCRIPT_DIR/target/.*/deu-iot" 2>/dev/null || true
pkill -x ayna-kiosk 2>/dev/null || true
pkill -f "sensors/(dht22|pir|apds9960|ldr)\.py" 2>/dev/null || true
pkill -f "cloudflared tunnel --url http://127.0.0.1:5050" 2>/dev/null || true

echo "DEÜ IoT süreçleri durduruldu."