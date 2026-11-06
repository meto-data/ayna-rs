#!/usr/bin/env bash
# ============================================================================
# DEÜ IoT Akıllı Ayna — Rust Köprü + Ayna Sunucusu Başlatıcı
# (Orijinal deu-IoT/baslat.sh'in Rust karşılığı; Python yok, tek binary.)
# ============================================================================
set -u

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$PROJECT_DIR"

BIN="${DEU_BIN:-$PROJECT_DIR/target/release/deu-iot}"
BRIDGE_PORT="${DEU_BRIDGE_PORT:-5050}"
MIRROR_PORT="${DEU_MIRROR_PORT:-8080}"

GREEN='\033[0;32m'; BLUE='\033[0;34m'; YELLOW='\033[1;33m'; RED='\033[0;31m'; NC='\033[0m'

echo -e "${BLUE}======================================================${NC}"
echo -e "${GREEN}   DEÜ IoT Akıllı Ayna (Rust) Başlatıcı              ${NC}"
echo -e "${BLUE}======================================================${NC}"

# 1) Eski/kalinti süreçleri temizle
echo -e "${YELLOW}[1/3] Önceki süreçler temizleniyor...${NC}"
pkill -f "deu-iot-rs/debug/deu-iot" 2>/dev/null || true
pkill -f "$PROJECT_DIR/target/release/deu-iot" 2>/dev/null || true
pkill -f "cloudflared tunnel" 2>/dev/null || true
# Sistemdeki eski Python/Node yiginina ait kalintilar varsa (portlari bosalt):
pkill -f "uvicorn bridge.server:app" 2>/dev/null || true
pkill -f "node ./serveronly" 2>/dev/null || true
sleep 2

# 2) Binary hazir mi? Degilse derle
if [[ ! -x "$BIN" ]]; then
    echo -e "${YELLOW}[2/3] Release binary bulunamadi; derleniyor...${NC}"
    if ! cargo build --release; then
        echo -e "${RED}Derleme basarisiz; ${NC}"
        exit 1
    fi
else
    echo -e "${YELLOW}[2/3] Binary hazir: ${BLUE}$BIN${NC}"
fi

# 3) Baslat — tünel varsayilan acik (DEU_TUNNEL=0 ile yalnizca yerel ag)
export DEU_TUNNEL="${DEU_TUNNEL:-1}"
echo -e "${YELLOW}[3/3] Servisler baslatiliyor (köprü :${BRIDGE_PORT}, ayna :${MIRROR_PORT})...${NC}"
setsid nohup "$BIN" > /tmp/deu_rust_run.log 2>&1 &
echo -e "${GREEN}✓ Arka planda baslatildi (PID: $!)${NC}"

# Hazir olmasini bekle (azami 15 sn)
for i in {1..15}; do
    if curl -sf "http://127.0.0.1:${BRIDGE_PORT}/api/status" > /dev/null 2>&1; then
        break
    fi
    sleep 1
done

get_field() {
    curl -s --max-time 5 "http://127.0.0.1:${BRIDGE_PORT}/api/status" 2>/dev/null \
        | python3 -c 'import json,sys; print(json.load(sys.stdin).get(sys.argv[1], ""))' "$1" 2>/dev/null || true
}

TUNNEL_URL=$(get_field tunnel_url)
SETUP_URL=$(get_field setup_url)
LOCAL_URL=$(get_field local_setup_url)

sleep 3   # tünele biraz yer ac
TUNNEL_URL=$(get_field tunnel_url)
SETUP_URL=$(get_field setup_url)

echo ""
echo -e "${GREEN}======================================================${NC}"
echo -e "${GREEN}  ✓ RUST SUNUCU AYAKTA                                ${NC}"
echo -e "${GREEN}======================================================${NC}"
echo -e "🖥️  ${BLUE}Ayna Ekrani:${NC}              http://localhost:${MIRROR_PORT}"
echo -e "📶  ${BLUE}Yerel Mobil Kurulum:${NC}      ${LOCAL_URL:-http://127.0.0.1:${BRIDGE_PORT}/setup}"
if [[ "$TUNNEL_URL" == https://*trycloudflare.com* ]]; then
    echo -e "🌍  ${BLUE}Dis Ag / Tunel Kurulum:${NC}  ${SETUP_URL}"
else
    echo -e "🌍  ${BLUE}Dis Ag / Tunel:${NC}          ${RED}Tunel henuz hazir degil; /tmp/deu_rust_run.log izlenebilir.${NC}"
fi
echo ""
echo -e "${YELLOW}Loglar:${NC}  tail -f /tmp/deu_rust_run.log"
echo -e "${RED}Durdurmak icin:${NC} ./durdur.sh"
echo -e "${GREEN}======================================================${NC}"
