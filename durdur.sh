#!/usr/bin/env bash
# DEÜ IoT Akıllı Ayna (Rust) — tüm servisleri durdurur.
GREEN='\033[0;32m'; RED='\033[0;31m'; NC='\033[0m'
PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo -e "${RED}Akıllı Ayna (Rust) servisleri durduruluyor...${NC}"

pkill -f "$PROJECT_DIR/target/release/deu-iot" 2>/dev/null || true
pkill -f "deu-iot-rs/debug/deu-iot" 2>/dev/null || true
pkill -f "cloudflared tunnel" 2>/dev/null || true
sleep 1
pkill -9 -f "$PROJECT_DIR/target/release/deu-iot" 2>/dev/null || true
pkill -9 -f "deu-iot-rs/debug/deu-iot" 2>/dev/null || true

echo -e "${GREEN}✓ Rust köprü, ayna sunucusu ve Cloudflare tüneli kapatildi.${NC}"
