#!/usr/bin/env bash
# Geliştirme modu: cargo run (derleme çıktıları paylaşılan CARGO_TARGET_DIR'de tutulur)
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/home/logos/.Deve/cargo-targets/deu-iot-rs}"
exec cargo run -- "$@"
