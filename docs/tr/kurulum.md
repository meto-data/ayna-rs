# Kurulum ve Çalıştırma

[English](../en/installation.md)

Bu rehber `ayna-rs` projesinin **Raspberry Pi 4B** (DietPi veya Raspberry Pi OS, 64-bit `aarch64`) ve yerel Linux makinelerde kurulumunu, derlenmesini ve çalıştırılmasını adım adım anlatır.

## 1. Gereksinimler

### Sistem paketleri (Raspberry Pi / Debian)

```bash
sudo apt update
sudo apt install -y \
  build-essential pkg-config curl git \
  libgtk-3-dev libwebkit2gtk-4.1-dev libgtk-4-dev \
  i2c-tools v4l-utils ddcutil
```

| Paket | Görev |
| :--- | :--- |
| `libgtk-3-dev`, `libwebkit2gtk-4.1-dev` | Chromium'suz hafif kiosku (`tools/ayna-kiosk.c`) derler. |
| `libgtk-4-dev` | `performans.sh` uzun uyku modundaki siyah GTK4 penceresini (`tools/ayna-standby.rs`) derler. |
| `i2c-tools` | APDS-9960 jest sensörünü doğrular (`i2cdetect -y 1` çıktısında `0x39` görünmeli). |
| `v4l-utils` | RC-5 kızılötesi kumanda haritasını yükleyen `ir-keytable` aracını sağlar. |
| `ddcutil` | İsteğe bağlı; `baslat.sh` üzerinden DDC/CI monitör parlaklık/kontrast ayarı yapar. |

İsteğe bağlı araçlar:

- **`cloudflared`**: Uzaktan telefon paneli erişimi için HTTPS quick-tunnel açar (`DEU_TUNNEL=1`).
- **Python 3 + `requests`, `adafruit-blinka`, `adafruit-circuitpython-dht`, `RPi.GPIO`, `smbus2`, `apds9960`**: Yalnızca Python sensör profili (`./baslat.sh`) için gerekir. Önerilen performans profili (`./performans.sh`) saf Rust sensör ikililerini (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`) çalıştırır.

### Rust araç zinciri

Rust stable (`1.80+`, Edition 2021) gerekir:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

### Raspberry Pi üzerinde I²C ve IR alıcıyı açma

`/boot/config.txt` (veya `/boot/dietpi/config.txt` / `/boot/firmware/config.txt`) dosyasına şu satırları ekleyip yeniden başlatın:

```ini
dtparam=i2c_arm=on
dtoverlay=gpio-ir,gpio_pin=18
```

Açılış sonrası doğrulama:

```bash
i2cdetect -y 1 | grep 39
ls /sys/class/rc/rc*
```

> IR alıcı veri pini farklı bir GPIO'ya bağlıysa `gpio_pin=18` değerini değiştirin.

## 2. Klonlama ve derleme

```bash
git clone https://github.com/meto-data/ayna-rs.git
cd ayna-rs
```

### Yöntem A: Raspberry Pi üzerinde yerel derleme

İlk kurulumda veya kaynak güncellemesinden sonra `--build` parametresiyle çalıştırın:

```bash
./performans.sh --build
```

Düşük RAM'li kartlarda bellek baskısını sınırlamak için elle derlerken paralelliği düşürün:

```bash
cargo build --locked --release -j 2
cargo build --locked --release --manifest-path sensors/rust/Cargo.toml -j 2
```

### Yöntem B: x86_64 Linux'tan Zig ile hızlı ARM64 çapraz derleme

Pi'de uzun derleme süresini atlamak için `zig cc` sarmalayıcısıyla çapraz derleyebilirsiniz:

```bash
rustup target add aarch64-unknown-linux-gnu
```

`zig cc -target aarch64-linux-gnu.2.36 "$@"` çağıran (ve `--target=aarch64-unknown-linux-gnu` ile `-Wl,--fix-cortex-a53-843419` bayraklarını ayıklayan) bir `armcc` sarmalayıcısı oluşturup:

```bash
CC_aarch64_unknown_linux_gnu=/yol/armcc \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/yol/armcc \
cargo build --release --target aarch64-unknown-linux-gnu --locked

CC_aarch64_unknown_linux_gnu=/yol/armcc \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/yol/armcc \
cargo build --release --target aarch64-unknown-linux-gnu --manifest-path sensors/rust/Cargo.toml
```

Üretilen `deu-iot` ikilisini Pi'de `target/release/`, `r_*` ikililerini ise `sensors/rust/target/release/` konumuna kopyalayın.

## 3. IR kumanda (RC-5) kurulumu

Depodaki tuş haritasını ve systemd servisini yükleyin:

```bash
sudo install -D -m 644 config/ir/ayna_rc5.toml /etc/rc_keymaps/ayna_rc5.toml
sudo install -D -m 644 config/ir/ayna-ir.service /etc/systemd/system/ayna-ir.service
sudo systemctl daemon-reload
sudo systemctl enable --now ayna-ir.service
```

Aktif tuş haritasını doğrulayın:

```bash
ir-keytable -s rc0 -r
```

`deu-iot`, `/sys/class/input/event*/device/name` altında `gpio_ir_recv` aygıtını bulup özel kilitle (`EVIOCGRAB`) açar; böylece basışlar X11/WebKitGTK'ya ikinci kez sızmaz.

## 4. Çalışma profilleri

| Betik | Profil | Sensörler | Derin uyku |
| :--- | :--- | :--- | :--- |
| `./performans.sh` | Önerilen üretim | Rust (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`) | `120 sn` uyku sonrası siyah GTK4 penceresi (WebKit kapanır, RAM boşalır) |
| `./baslat.sh` | Standart / yedek | Python (`sensors/*.py`) | Kapalı (WebKitGTK bellekte kalır) |
| `./run.sh` | Ön plan geliştirme | Yok | Kapalı |
| `./durdur.sh` | Temiz durdurma | Köprü, tünel, kiosk, standby ve sensörleri kapatır | — |

Sık kullanılan geçici ayarlar:

```bash
DEU_DEEP_SLEEP_SECS=0 ./performans.sh        # sunumlarda anında uyanma için WebKit açık kalır
DEU_SENSORS_IMPL=python DEU_DHT_PRIORITY=0 ./performans.sh
DEU_TUNNEL=0 ./performans.sh                 # cloudflared kapalı, yalnızca LAN
DEU_KIOSK=0 ./run.sh                         # bilgisayarda kiosksız arka uç
```

Log dosyaları: `/tmp/deu_iot.log`, `/tmp/ayna_kiosk.log`, `/tmp/ayna_<sensör>.log`.

## 5. Ortam değişkenleri

| Değişken | Varsayılan | Açıklama |
| :--- | :--- | :--- |
| `DEU_BRIDGE_PORT` | `5050` | Mobil panel, REST API, WebSocket ve Çalışma Modu portu. |
| `DEU_MIRROR_PORT` | `8080` | MagicMirror web istemcisi ve Socket.IO polling portu. |
| `DEU_BRIDGE_BIND` / `DEU_MIRROR_BIND` | `0.0.0.0` | Dinleme adresleri. |
| `DEU_TUNNEL` | `1` | `0` yapılırsa `cloudflared` hiç başlatılmaz. |
| `DEU_CLOUDFLARED` | `cloudflared` | `cloudflared` ikilisinin yolu. |
| `DEU_SENSORS` | `1` | `0` yapılırsa sensör süreçleri açılmaz (`/dev/gpiomem` yoksa otomatik atlanır). |
| `DEU_SENSORS_IMPL` | `python` (`performans.sh`: `rust`) | Sensör uygulaması (`rust` veya `python`). |
| `DEU_DHT_PRIORITY` | `0` (`performans.sh`: `1`) | DHT22 tek tel zamanlaması için `taskset -c 3 chrt -r 1` dener. |
| `DEU_DEEP_SLEEP_SECS` | `0` (`performans.sh`: `120`) | Uyku sonrası GTK4 siyah ekrana geçip WebKit'i kapatma süresi (`0–86400`). |
| `DEU_KIOSK` | `1` | `0` yapılırsa `ayna-kiosk` başlatılmaz. |
| `DEU_DDC` / `DEU_DDC_BRIGHTNESS` / `DEU_DDC_CONTRAST` | `1` / `100` / `50` | `ddcutil` ile monitör parlaklık/kontrast ayarı. |
| `DEU_DISPLAY_BRIGHTNESS` | `1.0` | `xrandr --brightness` çarpanı. |
| `DEU_DATA_DIR` | `<depo>/data` | Oturum, önbellek, ayarlar ve SQLite veritabanı (Git dışı). |
| `DEU_ASSETS_DIR` | `<depo>/assets` | `magicmirror/` ve `bridge/` varlık dizini. |
| `CARGO_TARGET_DIR` | `<depo>/target` | Cargo derleme çıktı dizini. |
| `RUST_LOG` | `info,deu_iot=debug,html5ever=error` | Log seviyesi filtresi. |

## 6. İlk giriş ve eşleştirme

1. Aynayı `./performans.sh` ile başlatın.
2. Ekrandaki QR kod `http://<lan-ip>:5050/setup?token=...` (tünel hazır olduğunda `https://<tünel>.trycloudflare.com/setup?token=...`) adresini taşır.
3. Telefonla QR'ı okutup üniversite hesabınızla giriş yapın. Kimlik ve oturum dosyaları yalnızca `data/` altında `0600` izinleriyle atomik yazılır; depoya girmez.

## 7. Doğrulama ve sorun giderme

```bash
cargo test --locked -j $(( $(nproc) * 3 / 4 ))
cargo test --locked --manifest-path sensors/rust/Cargo.toml -j $(( $(nproc) * 3 / 4 ))
node --test tests/*.cjs
curl -sf http://127.0.0.1:5050/healthz
./tools/olc.sh 15
```

- **Kumanda tuşları çift basıyor:** `/tmp/deu_iot.log` içinde `exclusive=true` satırını ve `ayna-ir.service` durumunu kontrol edin.
- **Kumanda kullanırken ekran uyuyor:** Hem `deu-iot` hem `r_pir` güncel sürümden çalışmalıdır; her IR/panel girdisi 30 sn sayacını sıfırlar ve `r_pir` uyku durumunu 3 sn'de bir eşitler.
- **APDS-9960 `Errno 121`:** İnce jumper kablolarda IR LED darbesi 3.3 V hattını çökertebilir; sürücü LED boost'u %100'de tutar ve 3 ardışık hatada I²C'yi yeniden başlatır.
- **DHT22 zamanlama hatası:** Veri kablosunu kısaltın, 3.3 V beslemeyi kontrol edin ve `./performans.sh` (`DEU_DHT_PRIORITY=1`) kullanın.
- **WebKitGTK `2.50.6` shader boş görünüyor:** Pi üzerindeki WebKitGTK'nin bilinen WebGL kısıtıdır; `MMM-DEU-Navigation.js` otomatik self-test ile 3 fazlı baked canvas fallback'e geçer (`~%12` CPU).
