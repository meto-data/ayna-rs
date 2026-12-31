# ayna-rs

[Türkçe](README.md) | English

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](Cargo.toml)
[![Target](https://img.shields.io/badge/Target-Raspberry%20Pi%204B-c51a4a.svg)](docs/en/hardware.md)

**A single-binary Rust backend, sensor hub, Chromium-free WebKitGTK kiosk, and offline TV study console for Raspberry Pi 4B smart mirrors.**

`ayna-rs` replaces a multi-process FastAPI + Node MagicMirror server stack with one lightweight Rust executable (`deu-iot`) driving a Dokuz Eylül University (DEÜ) campus dashboard, four hardware sensors, an RC-5 infrared remote, a mobile control panel, and a local study/quiz console.

## Mirror Interface Showcase (Mock Data)

The four mirror screenshots below are rendered from the real MagicMirror modules using synthetic mock data.

![Daily Overview: announcements, assignments, today's classes, cafeteria, mail, sensor, and GPA](docs/assets/mirror-page-1.jpg)

![Weekly Schedule: 5-day block timetable and rooms](docs/assets/mirror-page-2.jpg)

![Academic Grades: GPA, ECTS progress, current term marks, and grade distribution](docs/assets/mirror-page-3.jpg)

![Control Terminal: QR pairing, data-source health strip, memory, and network telemetry](docs/assets/mirror-page-5.jpg)

## Why ayna-rs?

- **Single Rust binary:** Two Axum servers (`:5050` bridge/API/panel + `:8080` MagicMirror static host & Engine.IO polling engine), university clients, snapshot encoder, and IR listener run inside one process instead of separate Python and Node stacks.
- **Pure-Rust hardware & IR integration:** Supports both Rust (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`) and Python (`sensors/*.py`) readers for PIR motion, LDR ambient light, DHT22 temperature/humidity, and APDS-9960 gesture sensing, plus an exclusive (`EVIOCGRAB`) `evdev` RC-5 IR remote listener.
- **Input-aware sleep & GTK4 deep sleep:** PIR triggers screen sleep after 30 s idle, while every IR remote or panel action resets the countdown so the display never shuts off during active use. Under `performans.sh`, a full-screen GTK4 blank window suspends WebKit after 120 s of sleep to reclaim memory.
- **Lightweight kiosk & synced themes:** Renders via a ~60-line C WebKitGTK shell (`tools/ayna-kiosk.c`) with zero Chromium overhead, atomic bidirectional theme/settings sync between phone panel and mirror, and an automatic 3-phase baked canvas fallback where WebKitGTK `2.50.6` WebGL is broken (`~12%` CPU).
- **DEÜ campus integrations:** DEBİS (schedule, grades, OBS transcript, cafeteria), Sakai (CSRF login, assignments, announcements, streaming ZIP resources), DEYSİS (Keycloak attendance with 60 s keep-alive), Roundcube webmail, faculty news, and `deuiibf.sinavplanlama.com` exam calendar with per-student seat lookup.
- **Offline TV-style Study Mode (`/study`):** Remote-controlled reader and quiz console with `[[wikilink]]` anchored tooltips, themed Mermaid SVGs, per-test resume, latest-only SQLite analytics + SVG radar charts, all-option inline explanations, `MODÜLLERDE ÇÖZ` note↔test links, `VOL±`/`CH±` typography controls, and `0x122`/`Delete` scoped reset confirmation.

## Architecture

| Component | Port / Path | Role |
| :--- | :--- | :--- |
| **Bridge server** | `:5050` | Mobile panel (`/setup`), Study Mode (`/study`), REST API (`/api/*`), WebSocket (`/ws`), QR pairing, auth & caches |
| **Mirror host** | `:8080` | MagicMirror web client, `/config` JSON5 loader, Engine.IO / Socket.IO polling transport |
| **IR listener** | `/dev/input/event*` | Exclusive `gpio_ir_recv` (`EVIOCGRAB`) RC-5 reader with debounce, wake, and activity timer reset |
| **Sensors** | `sensors/rust/`, `sensors/*.py` | Independent daemons pushing readings/events to loopback `:5050` (`PIR`, `LDR`, `DHT22`, `APDS-9960`) |
| **Kiosk & standby** | `tools/ayna-kiosk.c`, `tools/ayna-standby.rs` | WebKitGTK full-screen mirror shell + GTK4 deep-sleep blank overlay |
| **Tunnel supervisor** | `src/bridge/tunnel.rs` | Optional `cloudflared` quick-tunnel manager with health verification and QR updates |

## Hardware & Wiring

Built around a **Raspberry Pi 4B**, two-way mirror film over a repurposed monitor, soldered `3.3 V` / `GND` rail splices, and four sensors (`APDS-9960`, `DHT22`, `LDR`, `HC-SR501`).

![Enclosure layers from front matte film to rear chassis](docs/assets/enclosure-layers.png)

![Raspberry Pi 4B 40-pin GPIO layout](docs/assets/gpio-pinout.png)

![Individual jumper wiring for LDR, DHT22, PIR, and APDS-9960](docs/assets/sensor-wiring.png)

Full enclosure cross-sections, cable routing paths, solder splices, and pinout tables are documented in [docs/en/hardware.md](docs/en/hardware.md).

## Study Mode Showcase

![Study Mode TV hub](docs/assets/study-hub.jpg)

![Module test selector with SVG radar chart and per-test progress](docs/assets/study-tests.jpg)

![Quiz screen with all-option inline explanations](docs/assets/study-quiz.jpg)

![Note reader with end-of-note linked quiz CTA](docs/assets/study-reader.jpg)

See [docs/en/study-mode.md](docs/en/study-mode.md) for the complete RC-5 remote keymap, scoped reset flow, and offline note/test export pipeline.

## Quick Start

### 1. Install Dependencies (Raspberry Pi / Debian)

```bash
sudo apt update
sudo apt install -y \
  build-essential pkg-config curl git \
  libgtk-3-dev libwebkit2gtk-4.1-dev libgtk-4-dev \
  i2c-tools v4l-utils ddcutil
```

### 2. Build & Run

```bash
git clone https://github.com/meto-data/ayna-rs.git
cd ayna-rs

./performans.sh --build   # Recommended: Rust sensors + GTK4 deep sleep
./baslat.sh               # Alternative: Python sensors, WebKit kept warm
./run.sh                  # Foreground dev run
./durdur.sh               # Cleanly stop bridge, tunnel, kiosk, and sensors
```

### 3. Install the IR Remote Keymap (Optional)

```bash
sudo install -D -m 644 config/ir/ayna_rc5.toml /etc/rc_keymaps/ayna_rc5.toml
sudo install -D -m 644 config/ir/ayna-ir.service /etc/systemd/system/ayna-ir.service
sudo systemctl daemon-reload
sudo systemctl enable --now ayna-ir.service
```

### 4. Verify

```bash
cargo test --locked -j $(( $(nproc) * 3 / 4 ))
cargo test --locked --manifest-path sensors/rust/Cargo.toml -j $(( $(nproc) * 3 / 4 ))
node --test tests/*.cjs
curl -sf http://127.0.0.1:5050/healthz
```

## Documentation

| Topic | English | Türkçe |
| :--- | :--- | :--- |
| Installation, Cross-Compile & Profiles | [docs/en/installation.md](docs/en/installation.md) | [docs/tr/kurulum.md](docs/tr/kurulum.md) |
| Hardware, GPIO Pinout & Enclosure | [docs/en/hardware.md](docs/en/hardware.md) | [docs/tr/donanim.md](docs/tr/donanim.md) |
| Architecture, Endpoints & Security | [docs/en/architecture.md](docs/en/architecture.md) | [docs/tr/mimari.md](docs/tr/mimari.md) |
| Study Mode, IR Remote & Exporters | [docs/en/study-mode.md](docs/en/study-mode.md) | [docs/tr/calisma-modu.md](docs/tr/calisma-modu.md) |
| State Machine Inventory | — | [docs/state-machines.md](docs/state-machines.md) |

## Known Limitations

- Socket.IO runs in HTTP polling mode (`upgrades: []`) and does not perform WebSocket upgrades.
- `config.js` is parsed with a structured JSON5 loader and dynamic JavaScript functions inside it are not executed.
- Software deep sleep does not power off the monitor backlight and instead displays a black GTK4 overlay while suspending WebKit.
- Personal study notes and question banks are not included in this repository, so export your own bundle with `tools/export-notes.py` and `tools/export-tests.py`.

## License

MIT License (see [LICENSE](LICENSE)).
