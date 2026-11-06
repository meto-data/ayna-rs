#!/usr/bin/env bash
# DEÜ IoT Akıllı Ayna — Rust backend başlatıcı
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$SCRIPT_DIR"
TARGET_DIR="${CARGO_TARGET_DIR:-/home/logos/.Deve/cargo-targets/deu-iot-rs}"
BIN="$TARGET_DIR/release/deu-iot"

# Eski süreçleri temizle
pkill -f "$TARGET_DIR/.*/deu-iot" 2>/dev/null || true
pkill -f "$PROJECT_DIR/target/.*/deu-iot" 2>/dev/null || true
pkill -f "cloudflared tunnel" 2>/dev/null || true
pkill -f "node ./serveronly" 2>/dev/null || true
sleep 1

# Release ikilisini gerekirse derle
if [[ ! -x "$BIN" || "${1:-}" == "--build" ]]; then
    echo "[deu-iot] Release derleniyor..."
    (cd "$PROJECT_DIR" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release)
fi

echo "[deu-iot] Köprü (5050) ve MagicMirror host (8080) başlatılıyor..."
setsid nohup "$BIN" > /tmp/deu_iot.log 2>&1 &
BRIDGE_PID=$!
echo "✓ Başlatıldı (PID: $BRIDGE_PID), log: /tmp/deu_iot.log"

# Sağlık kontrolü
for i in $(seq 1 20); do
    if curl -fsS -m 2 http://127.0.0.1:5050/api/status >/dev/null 2>&1; then
        echo "✓ Köprü hazır."
        break
    fi
    sleep 1
done

# İsteğe bağlı kiosk modu
if [[ "${DEU_KIOSK:-0}" == "1" ]]; then
    if command -v google-chrome >/dev/null 2>&1; then
        echo "[deu-iot] Kiosk modu açılıyor..."
        nohup google-chrome --kiosk --no-sandbox --disable-gpu \
            http://127.0.0.1:8080/ >/tmp/deu_kiosk.log 2>&1 &
    elif command -v chromium >/dev/null 2>&1; then
        nohup chromium --kiosk http://127.0.0.1:8080/ >/tmp/deu_kiosk.log 2>&1 &
    fi
fi

echo "Durdurmak için: $PROJECT_DIR/durdur.sh"