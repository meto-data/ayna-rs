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

SENSOR_DIR="$PROJECT_DIR/sensors/rust"
impl="${DEU_SENSORS_IMPL:-python}"
case "$impl" in
    python|rust) ;;
    *) echo 'DEU_SENSORS_IMPL python veya rust olmalı.' >&2; exit 2 ;;
esac
sensors=(dht22 pir apds9960 ldr)
use_sensors=0
if [[ "${DEU_SENSORS:-1}" == 1 && -e /dev/gpiomem ]]; then
    use_sensors=1
    if [[ "$impl" == rust ]]; then
        for s in "${sensors[@]}"; do
            if [[ ! -x "$SENSOR_DIR/target/release/r_$s" || "${1:-}" == --build ]]; then
                (cd "$SENSOR_DIR" && CARGO_TARGET_DIR="$SENSOR_DIR/target" cargo build --locked --release --jobs 2)
                break
            fi
        done
    else
        command -v python3 >/dev/null
        for s in "${sensors[@]}"; do [[ -r "$PROJECT_DIR/sensors/$s.py" ]] || exit 1; done
    fi
fi

# Release ikilisini gerekirse derle
if [[ ! -x "$BIN" || "${1:-}" == "--build" ]]; then
    echo "[deu-iot] Release derleniyor..."
    (cd "$PROJECT_DIR" && CARGO_TARGET_DIR="$TARGET_DIR" nice -n 19 cargo build --locked --release --jobs 2)
fi

unset AYNA_MANAGED_KIOSK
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
        # X gamma parlaklığı: Varsayılan 1.0 (panel doğal görüntüsü). Aşırı yükseltmek
        # açık temada beyazları patlatıp yazıyı okunmaz yapar; gerekirse DEU_DISPLAY_BRIGHTNESS ile ayarlanır.
        if [[ -n "${DISPLAY:-}" ]] && command -v xrandr >/dev/null 2>&1; then
            XOUT="$(xrandr --query 2>/dev/null | awk '/ connected/{print $1; exit}' || true)"
            if [[ -n "$XOUT" ]]; then
                xrandr --output "$XOUT" --brightness "${DEU_DISPLAY_BRIGHTNESS:-1.0}" >/dev/null 2>&1 || true
            fi
        fi
        # DDC/CI: monitör parlaklığını %100'de tut; kontrast fabrika ayarında (50) kalır.
        # Kontrastı aşırı açmak (ör. 75+) açık temada tonları patlatır; isteğe bağlı DEU_DDC_CONTRAST.
        if [[ "${DEU_DDC:-1}" == "1" ]] && command -v ddcutil >/dev/null 2>&1; then
            modprobe i2c-dev >/dev/null 2>&1 || true
            DDC_BUS="$(timeout 12 ddcutil detect 2>/dev/null | awk '/I2C bus:/{print $NF; exit}' || true)"
            DDC_NUM="${DDC_BUS##*-}"
            if [[ "$DDC_NUM" =~ ^[0-9]+$ ]]; then
                timeout 10 ddcutil --bus "$DDC_NUM" setvcp 10 "${DEU_DDC_BRIGHTNESS:-100}" >/dev/null 2>&1 || true
                timeout 10 ddcutil --bus "$DDC_NUM" setvcp 12 "${DEU_DDC_CONTRAST:-50}" >/dev/null 2>&1 || true
                echo "[deu-iot] DDC/CI monitör ayarı: parlaklık=${DEU_DDC_BRIGHTNESS:-100}, kontrast=${DEU_DDC_CONTRAST:-50} (bus $DDC_NUM)"
            fi
        fi
        if [[ "${DEU_DEEP_SLEEP_SECS:-0}" != 0 ]]; then
            if ! [[ "$DEU_DEEP_SLEEP_SECS" =~ ^[1-9][0-9]{0,4}$ ]] || ((DEU_DEEP_SLEEP_SECS > 86400)); then
                echo "DEU_DEEP_SLEEP_SECS 0–86400 arasında olmalı." >&2
                exit 2
            fi
            if [[ ! -x "$PROJECT_DIR/tools/ayna-standby" || "$PROJECT_DIR/tools/ayna-standby.rs" -nt "$PROJECT_DIR/tools/ayna-standby" ]]; then
                rustc --edition=2021 -O "$PROJECT_DIR/tools/ayna-standby.rs" -o "$PROJECT_DIR/tools/ayna-standby"
            fi
            export AYNA_MANAGED_KIOSK="$PROJECT_DIR/tools"
        fi
    fi
fi

bash "$PROJECT_DIR/durdur.sh"
trap 'bash "$PROJECT_DIR/durdur.sh"' ERR
echo "[deu-iot] Köprü (5050) ve MagicMirror host (8080) başlatılıyor..."
setsid nohup "$BIN" > /tmp/deu_iot.log 2>&1 &
BRIDGE_PID=$!
echo "✓ Başlatıldı (PID: $BRIDGE_PID), log: /tmp/deu_iot.log"

# Sağlık kontrolü (/healthz: hafif ve yetkisiz sağlık ucu)
BRIDGE_READY=0
for i in $(seq 1 20); do
    kill -0 "$BRIDGE_PID"
    if curl -fsS -m 2 "http://127.0.0.1:${DEU_BRIDGE_PORT:-5050}/healthz" >/dev/null 2>&1; then
        echo "✓ Köprü hazır."
        BRIDGE_READY=1
        break
    fi
    sleep 1
done
if [[ "$BRIDGE_READY" != "1" ]]; then
    echo "✗ Köprü 20 saniye içinde yanıt vermedi! Log: /tmp/deu_iot.log" >&2
    bash "$PROJECT_DIR/durdur.sh"
    exit 1
fi

if [[ "${DEU_KIOSK:-1}" == "1" && -z "${AYNA_MANAGED_KIOSK:-}" ]]; then
    if [[ -x "$KIOSK_BIN" ]]; then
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

if (( use_sensors )); then
    sensor_pids=()
    for s in "${sensors[@]}"; do
        cmd=(python3 -u "$PROJECT_DIR/sensors/$s.py")
        if [[ "$impl" == rust ]]; then
            cmd=("$SENSOR_DIR/target/release/r_$s")
            if [[ "$s" == dht22 && "${DEU_DHT_PRIORITY:-0}" == 1 ]] && taskset -c 3 chrt -r 1 true 2>/dev/null; then
                cmd=(taskset -c 3 chrt -r 1 "${cmd[@]}")
            fi
        fi
        setsid nohup "${cmd[@]}" >"/tmp/ayna_${s}.log" 2>&1 </dev/null &
        sensor_pids+=("$!")
    done
    sleep 1
    for pid in "${sensor_pids[@]}"; do kill -0 "$pid"; done
    echo "Sensörler başlatıldı ($impl)."
fi
echo "Durdurmak için: $PROJECT_DIR/durdur.sh"
