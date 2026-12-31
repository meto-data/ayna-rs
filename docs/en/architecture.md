# Architecture & API

[Türkçe](../tr/mimari.md)

`ayna-rs` replaces a multi-process FastAPI + Node MagicMirror backend with a single Rust executable (`deu-iot`) that embeds two Axum HTTP servers, a pure-Rust `evdev` IR listener, and university data clients.

## High-Level Data Flow

```text
  [4 Sensors: PIR, LDR, DHT22, APDS-9960]      [RC-5 IR Remote]
                    |                                 |
           HTTP POST (loopback)               /dev/input/event*
                    v                            (EVIOCGRAB)
   +-----------------------------------------------------------+
   |              deu-iot  (Single Rust Binary)                |
   |  Bridge :5050  (REST, WS, Setup, Study, Snapshot, Auth)   |
   |  Mirror :8080  (MagicMirror static host + Socket.IO EIO)  |
   |  Shared AppState + atomic mirror_settings.json + SQLite   |
   +-----------------------------------------------------------+
        |                  |                        |
        v                  v                        v
  WebKitGTK Kiosk     Phone Panel            DEÜ Services &
  (+ GTK4 Standby)    (LAN / CF Tunnel)      Exam Planner RPC
```

## Source Layout

```text
src/
├── main.rs               # Entry point: Axum listeners (:5050, :8080), heartbeat, deep-sleep controller
├── config.rs             # Environment-driven AppConfig
├── state.rs              # Shared AppState, input activity timer, TunnelPhase, broadcast channel
├── settings.rs           # Atomic load/merge/save for data/mirror_settings.json
├── power.rs              # GTK4 standby overlay orchestration during deep sleep
├── bridge/
│   ├── server.rs         # REST API, WebSocket (/ws), static /bridge-assets, token/loopback auth
│   ├── auth.rs           # Unified login, session verification, singleflight caches
│   ├── ir.rs             # Pure-Rust evdev IR listener (EVIOCGRAB, debounce, wake & activity reset)
│   ├── study.rs          # Study Mode API, SQLite latest-only analytics, scoped reset, media/refs
│   ├── snapshot.rs       # Kiosk screen capture & Rust-side JPEG scaling cache (6 s TTL)
│   └── tunnel.rs         # cloudflared quick-tunnel supervisor & health checks
├── mirror/
│   ├── server.rs         # Static MagicMirror host + /config endpoint
│   ├── config.rs         # JSON5 config.js loader
│   └── socketio.rs       # Engine.IO / Socket.IO polling transport
└── clients/
    ├── debis.rs          # DEBİS schedule, grades, OBS transcript, cafeteria
    ├── sakai.rs          # Sakai LMS login (CSRF-aware), assignments
    ├── courses.rs        # Course discovery
    ├── lessons.rs        # Live/upcoming class timing windows
    ├── messages.rs       # Sakai announcements & messages pool
    ├── resources.rs      # Course resources & streaming ZIP downloads
    ├── deysis.rs         # DEYSİS Keycloak attendance + 60 s keep-alive
    ├── exams.rs          # Exam schedule & student seat lookup (deuiibf.sinavplanlama.com)
    ├── mail.rs           # Roundcube webmail client
    ├── iibf.rs           # Faculty news scraper
    ├── weather.rs        # Weather & commute status
    ├── display.rs        # DRM/EDID/framebuffer geometry detection
    ├── sysinfo.rs        # RAM, network & throughput telemetry
    ├── health.rs         # Per-source health registry
    └── http.rs           # Shared HTTP helpers & 0600 atomic secret writes
```

## Key HTTP Endpoints (Bridge `:5050`)

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` | `/healthz` | Lightweight unauthenticated liveness check (`{"ok":true}`). |
| `GET` | `/`, `/setup` | Mobile control panel (`assets/bridge/setup.html`). |
| `GET` | `/study` | TV-style Study Mode & Settings console (`assets/bridge/study.html`). |
| `GET` | `/ws` | Real-time broadcast WebSocket (`STATUS_INIT`, `SETTINGS_SYNC`, `REMOTE_ACTION`, `FORCE_REFRESH`, `HEALTH_SYNC`). |
| `GET` / `POST` | `/api/config/mirror` | Read/patch mirror settings atomically; enforces manual brightness policy and 30 s input sleep suppression. |
| `POST` | `/api/config/reset` | Reset mirror settings to defaults. |
| `POST` | `/api/mirror/remote-action` | Dispatch IR, gesture, panel, or `STUDY_*` actions; resets the 30 s input activity timer. |
| `POST` | `/api/sensor/temperature` | Ingest DHT22 temperature/humidity readings (`GET` returns latest reading or fallback). |
| `GET` | `/api/exams` | Exam calendar and per-student seat lookup from `deuiibf.sinavplanlama.com`. |
| `GET` | `/api/study/modules` | Quiz modules, terms (`vize`/`final`), and clean titles. |
| `GET` | `/api/study/catalog` | Study note catalog with linked `tests` arrays for `MODÜLLERDE ÇÖZ`. |
| `GET` | `/api/study/test/{id}` | Normalized question array for a test. |
| `GET` | `/api/study/review?module=...` | Latest-wrong questions (optionally scoped to one module). |
| `GET` / `POST` | `/api/study/history` | Latest-only SQLite analytics + per-test resume map (`tests.<id>.answers`), or record an attempt. |
| `POST` | `/api/study/reset` | Scoped reset: `{ "test": id }`, `{ "module": id }`, or `{}` (`all`). Returns `400` if both `test` and `module` are sent. |
| `GET` | `/api/study/ref/{id}` | External concept tooltip payload (sanitized HTML). |
| `GET` | `/api/study/media/{name}` | Externalized WebP/SVG/GIF note media (`Cache-Control: public, max-age=86400`). |
| `GET` | `/api/preview/snapshot` | Rust-encoded JPEG snapshot of the live kiosk frame (`6 s` TTL, invalidated on `SETTINGS_SYNC`). |

## Important Engineering Details

- **Input-aware sleep suppression:** `AppState::record_input_activity()` updates on every IR key and remote action (except `LOGOUT` / `STUDY_EXIT`). Unauthenticated local sensor requests attempting `sleeping: true` within 30 s receive `{ "suppressed": true, "retry_in_sec": ... }`, and `r_pir` / `pir.py` rewind their idle timers accordingly.
- **Brightness ownership:** When `autoBrightness` is `false`, loopback sensor writes carrying `brightness` are stripped so LDR readings never override manual brightness. Authenticated writes to `brightness` automatically persist `autoBrightness: false`.
- **WebKitGTK `2.50.6` shader fallback:** Pi WebKitGTK returns invalid WebGL state (`GL_INVALID_OPERATION 1282`). `MMM-DEU-Navigation.js` runs a self-test and falls back to 3-phase pre-baked `160×90` compositor-animated silk layers (`~12%` CPU instead of `~132%`).
- **Send-safe HTML parsing:** `scraper::ElementRef` is not `Send`, so HTML documents are parsed into owned structs and dropped before crossing `.await` boundaries.
- **Security & privacy:** Secret files (`.sakai_creds.json`, `.debis_session.json`, `.deysis_session.json`, `sakai_session.json`) are written atomically with `0600` permissions inside `data/`. Remote requests via LAN or Cloudflare tunnel require a valid mirror token; only direct loopback requests bypass token checks for local kiosk and sensor daemons.

For the complete state-machine inventory (auth, tunnel, Engine.IO, navigation, caching, snapshots), see [docs/state-machines.md](../state-machines.md).
