# Installation & Deployment

[Türkçe](../tr/kurulum.md)

This guide covers building, configuring, and running `ayna-rs` on a **Raspberry Pi 4B** (DietPi or Raspberry Pi OS, 64-bit `aarch64`) as well as on a local Linux workstation.

## 1. Prerequisites

### Runtime & System Packages (Raspberry Pi / Debian)

```bash
sudo apt update
sudo apt install -y \
  build-essential pkg-config curl git \
  libgtk-3-dev libwebkit2gtk-4.1-dev libgtk-4-dev \
  i2c-tools v4l-utils ddcutil
```

| Package | Purpose |
| :--- | :--- |
| `libgtk-3-dev`, `libwebkit2gtk-4.1-dev` | Builds the lightweight Chromium-free kiosk (`tools/ayna-kiosk.c`). |
| `libgtk-4-dev` | Builds the deep-sleep black overlay (`tools/ayna-standby.rs`) used by `performans.sh`. |
| `i2c-tools` | Verifies the APDS-9960 gesture sensor (`i2cdetect -y 1` should report `0x39`). |
| `v4l-utils` | Provides `ir-keytable` for loading the RC-5 IR remote keymap. |
| `ddcutil` | Optional; lets `baslat.sh` adjust monitor brightness/contrast over DDC/CI. |

Optional tools:

- **`cloudflared`**: Enables HTTPS quick-tunnels for remote phone panel access (`DEU_TUNNEL=1`).
- **Python 3 + `requests`, `adafruit-blinka`, `adafruit-circuitpython-dht`, `RPi.GPIO`, `smbus2`, `apds9960`**: Only needed if you run the Python sensor profile (`./baslat.sh` with `DEU_SENSORS_IMPL=python`). The default performance profile (`./performans.sh`) uses pure-Rust sensor binaries (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`).

### Rust Toolchain

Requires Rust stable (`1.80+`, Edition 2021):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

### Enable I²C and GPIO IR Receiver on Raspberry Pi

Add or confirm the following lines in `/boot/config.txt` (or `/boot/dietpi/config.txt` / `/boot/firmware/config.txt`), then reboot:

```ini
dtparam=i2c_arm=on
dtoverlay=gpio-ir,gpio_pin=18
```

Verify the bus and IR receiver after reboot:

```bash
i2cdetect -y 1 | grep 39
ls /sys/class/rc/rc*
```

> Replace `gpio_pin=18` if your IR receiver data pin is wired to a different GPIO.

## 2. Clone and Build

```bash
git clone https://github.com/meto-data/ayna-rs.git
cd ayna-rs
```

### Option A: Native Build on Raspberry Pi

First build (or after source updates), pass `--build` to the profile script:

```bash
./performans.sh --build
```

Or build manually with reduced parallelism to avoid OOM on low-RAM boards:

```bash
cargo build --locked --release -j 2
cargo build --locked --release --manifest-path sensors/rust/Cargo.toml -j 2
```

### Option B: Fast ARM64 Cross-Compile from x86_64 Linux (Zig)

To avoid long builds on the Pi, you can cross-compile using `zig cc` as the linker:

```bash
rustup target add aarch64-unknown-linux-gnu
```

Create a small wrapper script `armcc` pointing at Zig (`0.14+`) that strips `--target=aarch64-unknown-linux-gnu` and `-Wl,--fix-cortex-a53-843419` and invokes `zig cc -target aarch64-linux-gnu.2.36 "$@"`. Then:

```bash
CC_aarch64_unknown_linux_gnu=/path/to/armcc \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/path/to/armcc \
cargo build --release --target aarch64-unknown-linux-gnu --locked

CC_aarch64_unknown_linux_gnu=/path/to/armcc \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/path/to/armcc \
cargo build --release --target aarch64-unknown-linux-gnu --manifest-path sensors/rust/Cargo.toml
```

Copy `target/aarch64-unknown-linux-gnu/release/deu-iot` and `r_*` binaries onto the Pi at `target/release/` and `sensors/rust/target/release/`.

## 3. Configure the IR Remote (RC-5)

Install the included keymap and systemd unit:

```bash
sudo install -D -m 644 config/ir/ayna_rc5.toml /etc/rc_keymaps/ayna_rc5.toml
sudo install -D -m 644 config/ir/ayna-ir.service /etc/systemd/system/ayna-ir.service
sudo systemctl daemon-reload
sudo systemctl enable --now ayna-ir.service
```

Verify active scancodes:

```bash
ir-keytable -s rc0 -r
```

`deu-iot` scans `/sys/class/input/event*/device/name` for `gpio_ir_recv` and opens it exclusively (`EVIOCGRAB`) so presses never double-fire into X11 or WebKitGTK.

## 4. Run Profiles

| Script | Profile | Sensors | Deep Sleep |
| :--- | :--- | :--- | :--- |
| `./performans.sh` | Recommended production | Rust (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`) | GTK4 overlay after `120 s` of sleep (WebKit suspended to save RAM) |
| `./baslat.sh` | Standard / fallback | Python (`sensors/*.py`) | Off (`WebKitGTK` stays resident) |
| `./run.sh` | Foreground development | None | Off |
| `./durdur.sh` | Clean stop | Stops bridge, tunnel, kiosk, standby, and sensors | — |

Common overrides:

```bash
DEU_DEEP_SLEEP_SECS=0 ./performans.sh        # keep WebKit warm for instant wake
DEU_SENSORS_IMPL=python DEU_DHT_PRIORITY=0 ./performans.sh
DEU_TUNNEL=0 ./performans.sh                 # LAN-only mode, no cloudflared
DEU_KIOSK=0 ./run.sh                         # headless backend on workstation
```

Logs are written to `/tmp/deu_iot.log`, `/tmp/ayna_kiosk.log`, and `/tmp/ayna_<sensor>.log`.

## 5. Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `DEU_BRIDGE_PORT` | `5050` | Mobile panel, REST API, WebSocket, and Study Mode port. |
| `DEU_MIRROR_PORT` | `8080` | MagicMirror web client & Socket.IO polling host port. |
| `DEU_BRIDGE_BIND` / `DEU_MIRROR_BIND` | `0.0.0.0` | Listener bind addresses. |
| `DEU_TUNNEL` | `1` | Set `0` to disable `cloudflared` quick-tunneling. |
| `DEU_CLOUDFLARED` | `cloudflared` | Path to the `cloudflared` executable. |
| `DEU_SENSORS` | `1` | Set `0` to skip spawning sensor daemons (auto-skipped if `/dev/gpiomem` is absent). |
| `DEU_SENSORS_IMPL` | `python` (`rust` in `performans.sh`) | Sensor daemon implementation (`rust` or `python`). |
| `DEU_DHT_PRIORITY` | `0` (`1` in `performans.sh`) | Attempts `taskset -c 3 chrt -r 1` for tighter DHT22 single-wire timing. |
| `DEU_DEEP_SLEEP_SECS` | `0` (`120` in `performans.sh`) | Seconds after screen sleep before spawning the GTK4 blank window and closing WebKit (`0–86400`). |
| `DEU_KIOSK` | `1` | Set `0` to disable launching `ayna-kiosk`. |
| `DEU_DDC` / `DEU_DDC_BRIGHTNESS` / `DEU_DDC_CONTRAST` | `1` / `100` / `50` | DDC/CI monitor brightness and contrast tuning via `ddcutil`. |
| `DEU_DISPLAY_BRIGHTNESS` | `1.0` | `xrandr --brightness` gamma multiplier. |
| `DEU_DATA_DIR` | `<repo>/data` | Runtime credentials, caches, settings, and SQLite study database (gitignored). |
| `DEU_ASSETS_DIR` | `<repo>/assets` | `magicmirror/` and `bridge/` static assets. |
| `CARGO_TARGET_DIR` | `<repo>/target` | Cargo build output directory. |
| `RUST_LOG` | `info,deu_iot=debug,html5ever=error` | Tracing log filter. |

## 6. First Login & Pairing

1. Start the mirror (`./performans.sh`).
2. The mirror displays a QR code pointing to `http://<lan-ip>:5050/setup?token=...` (or `https://<tunnel>.trycloudflare.com/setup?token=...` when the Cloudflare tunnel reaches `ready`).
3. Scan the QR code on your phone, sign in with your university credentials, and pair your session. Credentials and tokens are stored strictly under `data/` with `0600` atomic writes and are never committed to Git.

## 7. Verification & Troubleshooting

```bash
cargo test --locked -j $(( $(nproc) * 3 / 4 ))
cargo test --locked --manifest-path sensors/rust/Cargo.toml -j $(( $(nproc) * 3 / 4 ))
node --test tests/*.cjs
curl -sf http://127.0.0.1:5050/healthz
./tools/olc.sh 15
```

- **IR presses trigger twice:** Confirm `grep -i exclusive /tmp/deu_iot.log` prints `exclusive=true` and `ayna-ir.service` is active.
- **Mirror sleeps while using the remote:** Ensure both `deu-iot` and `r_pir` are running from the same build; every IR or panel action resets the 30 s input timer on the bridge and `r_pir` syncs wake state every 3 s.
- **APDS-9960 `Errno 121`:** Thin jumper wires can sag 3.3 V during IR LED pulses; the driver caps LED boost to 100% and retries/reinitializes automatically after 3 consecutive errors.
- **DHT22 timing errors:** Shorten the data wire, verify the 3.3 V supply, and use `./performans.sh` (`DEU_DHT_PRIORITY=1`).
- **Kiosk shows blank WebGL shader on Pi:** Expected on WebKitGTK `2.50.6`; `MMM-DEU-Navigation.js` runs a self-test and automatically switches to the 3-phase baked canvas compositor fallback (`~12%` CPU).
