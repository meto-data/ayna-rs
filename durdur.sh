#!/usr/bin/env bash
# DEÜ IoT Akıllı Ayna — Rust backend durdurucu
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-/home/logos/.Deve/cargo-targets/deu-iot-rs}"

pkill -f "$TARGET_DIR/.*/deu-iot" 2>/dev/null || true
pkill -f "$SCRIPT_DIR/target/.*/deu-iot" 2>/dev/null || true
pkill -x ayna-kiosk 2>/dev/null || true
pkill -x WebKitWebProcess 2>/dev/null || true
pkill -x WebKitNetworkProcess 2>/dev/null || true
pkill -f "cloudflared tunnel" 2>/dev/null || true
pkill -f "node ./serveronly" 2>/dev/null || true

echo "DEÜ IoT süreçleri durduruldu."