#!/usr/bin/env bash
# DEÜ IoT Akıllı Ayna — Rust backend başlatıcı
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$SCRIPT_DIR"
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    TARGET_DIR="$CARGO_TARGET_DIR"
elif [[ -d "/home/logos/.Deve" && -w "/home/logos/.Deve" ]]; then
    TARGET_DIR="/home/logos/.Deve/cargo-targets/deu-iot-rs"
else
    TARGET_DIR="$PROJECT_DIR/target"
fi
BIN="$TARGET_DIR/release/deu-iot"

# Eski süreçleri temizle
pkill -f "$TARGET_DIR/.*/deu-iot" 2>/dev/null || true
pkill -f "$PROJECT_DIR/target/.*/deu-iot" 2>/dev/null || true
pkill -x ayna-kiosk 2>/dev/null || true
pkill -f "sensors/(dht22|pir|apds9960|ldr)\.py" 2>/dev/null || true
pkill -f "sensors/rust/target/release/r_" 2>/dev/null || true
pkill -f "cloudflared tunnel" 2>/dev/null || true
pkill -f "node ./serveronly" 2>/dev/null || true
sleep 1

# Release ikilisini gerekirse derle
if [[ ! -x "$BIN" || "${1:-}" == "--build" ]]; then
    echo "[deu-iot] Release derleniyor..."
    (cd "$PROJECT_DIR" && CARGO_TARGET_DIR="$TARGET_DIR" nice -n 19 cargo build --release --jobs 2)
fi

echo "[deu-iot] Köprü (5050) ve MagicMirror host (8080) başlatılıyor..."
setsid nohup "$BIN" > /tmp/deu_iot.log 2>&1 &
BRIDGE_PID=$!
echo "✓ Başlatıldı (PID: $BRIDGE_PID), log: /tmp/deu_iot.log"

# Sağlık kontrolü (/healthz: hafif ve yetkisiz sağlık ucu)
BRIDGE_READY=0
for i in $(seq 1 20); do
    if curl -fsS -m 2 http://127.0.0.1:5050/healthz >/dev/null 2>&1; then
        echo "✓ Köprü hazır."
        BRIDGE_READY=1
        break
    fi
    sleep 1
done
if [[ "$BRIDGE_READY" != "1" ]]; then
    echo "✗ Köprü 20 saniye içinde yanıt vermedi! Log: /tmp/deu_iot.log" >&2
    exit 1
fi

# Kiosk: WebKit tabanlı ayna-kiosk (Chromium yok, ESC ile kapanır)
if [[ "${DEU_KIOSK:-1}" == "1" ]]; then
    KIOSK_BIN="$PROJECT_DIR/tools/ayna-kiosk"
    NEED_KIOSK_BUILD=0
    if [[ ! -x "$KIOSK_BIN" || "$PROJECT_DIR/tools/ayna-kiosk.c" -nt "$KIOSK_BIN" ]]; then
        NEED_KIOSK_BUILD=1
    elif command -v file >/dev/null 2>&1; then
        HOST_ARCH="$(uname -m)"
        BIN_INFO="$(file -b "$KIOSK_BIN" 2>/dev/null || true)"
        if [[ "$HOST_ARCH" == "aarch64" && "$BIN_INFO" != *"ARM aarch64"* ]] \
           || [[ "$HOST_ARCH" == "armv7l" && "$BIN_INFO" != *"ARM,"* ]] \
           || [[ "$HOST_ARCH" == "x86_64" && "$BIN_INFO" != *"x86-64"* ]]; then
            echo "[deu-iot] ayna-kiosk mimari uyuşmuyor ($HOST_ARCH); yeniden derlenecek..."
            NEED_KIOSK_BUILD=1
        fi
    fi
    if [[ "$NEED_KIOSK_BUILD" == "1" ]]; then
        echo "[deu-iot] ayna-kiosk derleniyor (WebKitGTK)..."
        gcc "$PROJECT_DIR/tools/ayna-kiosk.c" -o "$KIOSK_BIN" -Wall \
            $(pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1) \
            || echo "[uyari] kiosk derlenemedi; servis kiosksuz devam ediyor"
    fi
    if [[ -x "$KIOSK_BIN" ]]; then
        # SSH üzerinden başlatıldığında çalışan Xorg oturumunu (DISPLAY + XAUTHORITY) otomatik algıla
        if [[ -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
            XORG_LINE="$(ps -eo args | grep -E '/Xorg( |$)' | head -1 || true)"
            if [[ -n "$XORG_LINE" ]]; then
                X_DISP="$(echo "$XORG_LINE" | grep -oE ' :[0-9]+' | tr -d ' ' | head -1 || true)"
                X_AUTH="$(echo "$XORG_LINE" | sed -n 's/.*-auth \([^ ]*\).*/\1/p' | head -1 || true)"
                export DISPLAY="${X_DISP:-:0}"
                if [[ -n "$X_AUTH" && -r "$X_AUTH" ]]; then
                    export XAUTHORITY="$X_AUTH"
                fi
                echo "[deu-iot] X11 oturumu algılandı: DISPLAY=$DISPLAY${XAUTHORITY:+ XAUTHORITY=$XAUTHORITY}"
            fi
        fi
        rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/ayna-kiosk" "${XDG_CACHE_HOME:-$HOME/.cache}/webkitgtk-4.1" 2>/dev/null || true
        MIRROR_URL="http://127.0.0.1:${DEU_MIRROR_PORT:-8080}/"
        echo "[deu-iot] Ayna kiosku açılıyor: $MIRROR_URL"
        setsid nohup "$KIOSK_BIN" "$MIRROR_URL" >/tmp/ayna_kiosk.log 2>&1 &
        echo "  (ESC ile kapanır; konsol logu: /tmp/ayna_kiosk.log)"
        # Hyprland emniyeti: GTK'nin fullscreen talebi bazı açılışlarda geç
        # işlem görürse pencereyi başlığından bulup zorla fullscreene al.
        if command -v hyprctl >/dev/null 2>&1 && [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]]; then
            sleep 2
            WIN_ADDR=$(hyprctl clients 2>/dev/null | grep -E '^Window .*DEÜ Akıllı Ayna' | awk '{print $2}' | head -1 || true)
            if [[ -n "$WIN_ADDR" ]]; then
                FS=$(hyprctl clients 2>/dev/null | awk '/DEÜ Akıllı Ayna/{f=1} f && /fullscreen:/ {print $3; exit}' || true)
                [[ "$FS" == "0" ]] && hyprctl dispatch fullscreen address:0x"$WIN_ADDR" >/dev/null 2>&1 || true
            fi
        fi
    fi
fi

# Raspberry Pi GPIO sensörleri (sadece GPIO donanımı olan cihazda otomatik başlar)
# DEU_SENSORS_IMPL: python (varsayılan) → Python okuyucular, rust → Rust ikizleri.
if [[ "${DEU_SENSORS:-1}" == "1" && -e /dev/gpiomem && -d "$PROJECT_DIR/sensors" ]]; then
    if [[ "${DEU_SENSORS_IMPL:-python}" == "rust" && -d "$PROJECT_DIR/sensors/rust" ]]; then
        echo "[deu-iot] Raspberry Pi sensörleri (Rust ikizleri) başlatılıyor..."
        RUST_SENSOR_DIR="$PROJECT_DIR/sensors/rust"
        if [[ ! -x "$RUST_SENSOR_DIR/target/release/r_dht22" ]]; then
            (cd "$RUST_SENSOR_DIR" && cargo build --release)
        fi
        for s in r_dht22 r_pir r_ldr r_apds9960; do
            if [[ -x "$RUST_SENSOR_DIR/target/release/$s" ]]; then
                setsid nohup "$RUST_SENSOR_DIR/target/release/$s" >"/tmp/ayna_${s#r_}.log" 2>&1 </dev/null &
            fi
        done
        echo "✓ Sensörler başlatıldı (Rust; loglar: /tmp/ayna_{dht22,pir,apds9960,ldr}.log)"
    else
        echo "[deu-iot] Raspberry Pi sensörleri başlatılıyor..."
        for s in dht22 pir apds9960 ldr; do
            if [[ -f "$PROJECT_DIR/sensors/${s}.py" ]]; then
                setsid nohup python3 -u "$PROJECT_DIR/sensors/${s}.py" >"/tmp/ayna_${s}.log" 2>&1 </dev/null &
            fi
        done
        echo "✓ Sensörler başlatıldı (loglar: /tmp/ayna_{dht22,pir,apds9960,ldr}.log)"
    fi
fi

echo "Durdurmak için: $PROJECT_DIR/durdur.sh"