#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
export DEU_SENSORS_IMPL="${DEU_SENSORS_IMPL:-rust}"
export DEU_DEEP_SLEEP_SECS="${DEU_DEEP_SLEEP_SECS:-120}"
export DEU_DHT_PRIORITY="${DEU_DHT_PRIORITY:-1}"
exec ./baslat.sh "$@"
