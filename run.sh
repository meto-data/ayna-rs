#!/usr/bin/env bash
# Geliştirme modu: cargo run (derleme çıktıları paylaşılan CARGO_TARGET_DIR'de tutulur)
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    if [[ -d "/home/logos/.Deve" && -w "/home/logos/.Deve" ]]; then
        export CARGO_TARGET_DIR="/home/logos/.Deve/cargo-targets/deu-iot-rs"
    else
        export CARGO_TARGET_DIR="$SCRIPT_DIR/target"
    fi
fi
exec cargo run -- "$@"
