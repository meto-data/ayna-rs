# ayna-rs

Türkçe | [English](README.en.md)

[![Lisans: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](Cargo.toml)
[![Hedef](https://img.shields.io/badge/Target-Raspberry%20Pi%204B-c51a4a.svg)](docs/tr/donanim.md)

**Raspberry Pi'da çalışan akıllı aynalar için tek Rust arka ucu, sensör merkezi, Chromium'suz WebKitGTK kiosk ve çevrim dışı, kumandalı ders çalışma konsolu.**

`ayna-rs`, ayrı çalışan FastAPI + Node MagicMirror yığınını tek bir hafif Rust ikilisine (`deu-iot`) indirger. Dokuz Eylül Üniversitesi kampüs ekranını, dört donanım sensörünü, RC-5 kızılötesi kumandayı, mobil kontrol panelini ve yerel ders/sınav çalışma konsolunu tek süreçten yönetir.

## Ayna ekran görüntüleri 

Aşağıdaki dört ekran görüntüsü gerçek arayüz modüllerinden örnek verilerle üretilmiştir.

![Günlük Bakış: duyurular, ödevler, günün dersleri, yemekhane, e-posta, sensör ve GANO](docs/assets/mirror-page-1.jpg)

![Haftalık Ders Programı: 5 günlük blok çizelge ve derslikler](docs/assets/mirror-page-2.jpg)

![Akademik Notlar: GANO, AKTS ilerlemesi, aktif dönem notları ve harf notu dağılımı](docs/assets/mirror-page-3.jpg)

![Kontrol Terminali: QR eşleştirme, veri kaynakları sağlığı, bellek ve ağ telemetrisi](docs/assets/mirror-page-5.jpg)

## Temel özellikler

- **Tek Rust ikilisi:** İki Axum sunucusu (`:5050` köprü/API/panel + `:8080` MagicMirror statik sunucu ve Engine.IO polling motoru), üniversite istemcileri, ekran önizleme kodlayıcısı ve IR dinleyici tek süreçte çalışır.
- **Saf Rust donanım ve IR entegrasyonu:** PIR hareket, LDR ortam ışığı, DHT22 sıcaklık/nem ve APDS-9960 jest sensörleri için hem Rust (`r_pir`, `r_ldr`, `r_dht22`, `r_apds9960`) hem Python (`sensors/*.py`) okuyucularını, ayrıca özel kilitli (`EVIOCGRAB`) `evdev` RC-5 IR dinleyicisini barındırır.
- **Giriş duyarlı uyku ve GTK4 derin uyku:** PIR 30 sn hareketsizlikte ekranı uyutur ancak herhangi bir kumanda veya panel girdisi sayacı sıfırlar ve aktif kullanımda ekran kapanmaz. `performans.sh` profilinde 120 sn uyku sonrasında tam ekran siyah GTK4 penceresi açılıp WebKit bellekten düşürülür.
- **Hafif kiosk ve senkron temalar:** ~60 satırlık C WebKitGTK kabuğu (`tools/ayna-kiosk.c`) ile Chromium yükü olmadan çalışır. Telefon paneli ve ayna ayarları atomik çift yönlü senkronize olur ve WebKitGTK `2.50.6` WebGL kısıtında 3 fazlı baked canvas fallback otomatik devreye girer (`~%12` CPU).
- **DEÜ kampüs entegrasyonları:** DEBİS (program, notlar, OBS transkript, yemekhane), Sakai (CSRF giriş, ödevler, duyurular, akışlı ZIP kaynak indirme), DEYSİS (Keycloak yoklama ve 60 sn keep-alive), Roundcube e-posta, fakülte duyuruları ve `deuiibf.sinavplanlama.com` sınav takvimi/oturma yeri sorgusu.
- **Çevrim dışı TV Çalışma Modu (`/study`):** `[[wikilink]]` konum-çapalı tooltip'ler, temaya duyarlı Mermaid SVG'leri, testte kaldığın yerden devam, tekil son-cevap SQLite istatistiği ve SVG örümcek ağı, tüm şıklarda satır içi açıklama, `MODÜLLERDE ÇÖZ` not↔test bağları, `VOL±`/`CH±` punto/genişlik ayarı ve `0x122`/`Delete` kapsamlı sıfırlama onayı.

## Mimari

| Bileşen | Port / Yol | Görev |
| :--- | :--- | :--- |
| **Köprü sunucusu** | `:5050` | Mobil panel (`/setup`), Çalışma Modu (`/study`), REST API (`/api/*`), WebSocket (`/ws`), QR eşleştirme ve önbellekler |
| **Ayna sunucusu** | `:8080` | MagicMirror web istemcisi, `/config` JSON5 yükleyici, Engine.IO / Socket.IO polling motoru |
| **IR dinleyici** | `/dev/input/event*` | Özel kilitli `gpio_ir_recv` (`EVIOCGRAB`) RC-5 okuyucu (debounce, uyandırma ve aktivite sayacı) |
| **Sensörler** | `sensors/rust/`, `sensors/*.py` | Loopback `:5050`'ye veri/olay basan bağımsız süreçler (`PIR`, `LDR`, `DHT22`, `APDS-9960`) |
| **Kiosk ve standby** | `tools/ayna-kiosk.c`, `tools/ayna-standby.rs` | WebKitGTK tam ekran kabuk + GTK4 derin uyku penceresi |
| **Tünel yöneticisi** | `src/bridge/tunnel.rs` | İsteğe bağlı `cloudflared` quick-tunnel yönetimi, sağlık kontrolü ve QR güncellemesi |

## Donanım ve kablolama

**Raspberry Pi 4B**, yeniden değerlendirilmiş monitör önünde çift yönlü ayna filmi, lehimli `3.3 V` / `GND` ortak hatları ve dört sensör (`APDS-9960`, `DHT22`, `LDR`, `HC-SR501`) üzerine kuruludur.

![Kasa katmanları: önden arkaya yerleşim](docs/assets/enclosure-layers.png)

![Raspberry Pi 4B 40 pin GPIO düzeni](docs/assets/gpio-pinout.png)

![LDR, DHT22, PIR ve APDS-9960 jumper bağlantıları](docs/assets/sensor-wiring.png)

Tam kesit çizimleri, kablo yolları, lehim ekleri ve pin tablosu: [docs/tr/donanim.md](docs/tr/donanim.md).

## Çalışma Modu ekran görüntüleri

![Çalışma Modu TV menüsü](docs/assets/study-hub.jpg)

![SVG örümcek ağı ve test ilerlemeli Test Seç ekranı](docs/assets/study-tests.jpg)

![Tüm şıklarda satır içi açıklamalı test ekranı](docs/assets/study-quiz.jpg)

![Not sonunda bağlı teste götüren MODÜLLERDE ÇÖZ alanı](docs/assets/study-reader.jpg)

Tam RC-5 kumanda haritası, kapsamlı sıfırlama akışı ve çevrim dışı dışa aktarma komutları: [docs/tr/calisma-modu.md](docs/tr/calisma-modu.md).

## Hızlı başlangıç

### 1. Sistem paketleri (Raspberry Pi / Debian)

```bash
sudo apt update
sudo apt install -y \
  build-essential pkg-config curl git \
  libgtk-3-dev libwebkit2gtk-4.1-dev libgtk-4-dev \
  i2c-tools v4l-utils ddcutil
```

### 2. Derleme ve çalıştırma

```bash
git clone https://github.com/meto-data/ayna-rs.git
cd ayna-rs

./performans.sh --build   # Önerilen: Rust sensörleri + GTK4 derin uyku
./baslat.sh               # Alternatif: Python sensörleri, WebKit açık kalır
./run.sh                  # Ön planda geliştirme
./durdur.sh               # Köprü, tünel, kiosk ve sensörleri temiz durdur
```

### 3. IR kumanda tuş haritasını kurma (isteğe bağlı)

```bash
sudo install -D -m 644 config/ir/ayna_rc5.toml /etc/rc_keymaps/ayna_rc5.toml
sudo install -D -m 644 config/ir/ayna-ir.service /etc/systemd/system/ayna-ir.service
sudo systemctl daemon-reload
sudo systemctl enable --now ayna-ir.service
```

### 4. Doğrulama

```bash
cargo test --locked -j $(( $(nproc) * 3 / 4 ))
cargo test --locked --manifest-path sensors/rust/Cargo.toml -j $(( $(nproc) * 3 / 4 ))
node --test tests/*.cjs
curl -sf http://127.0.0.1:5050/healthz
```

## Dokümantasyon

| Konu | Türkçe | English |
| :--- | :--- | :--- |
| Kurulum, Çapraz Derleme ve Profiller | [docs/tr/kurulum.md](docs/tr/kurulum.md) | [docs/en/installation.md](docs/en/installation.md) |
| Donanım, GPIO Haritası ve Kasa | [docs/tr/donanim.md](docs/tr/donanim.md) | [docs/en/hardware.md](docs/en/hardware.md) |
| Mimari, Uç Noktalar ve Güvenlik | [docs/tr/mimari.md](docs/tr/mimari.md) | [docs/en/architecture.md](docs/en/architecture.md) |
| Çalışma Modu, IR Kumanda ve Aktarma | [docs/tr/calisma-modu.md](docs/tr/calisma-modu.md) | [docs/en/study-mode.md](docs/en/study-mode.md) |
| Durum Makineleri Envanteri | [docs/state-machines.md](docs/state-machines.md) | — |

## Bilinen sınırlar

- Socket.IO yalnızca HTTP polling modunda (`upgrades: []`) çalışır ve WebSocket yükseltmesi yapmaz.
- `config.js` yapılandırılmış JSON5 okuyucuyla yüklenir ve içindeki dinamik JS fonksiyonları çalıştırılmaz.
- Yazılımsal derin uyku monitörün fiziksel arka ışığını kapatmaz, bunun yerine GTK4 siyah penceresi açılıp WebKit bellekten boşaltılır.
- Kişisel ders notları ile soru bankaları depoda yer almaz ve kendi paketinizi `tools/export-notes.py` ile `tools/export-tests.py` üzerinden üretebilirsiniz.

## Lisans

MIT Lisansı (bkz. [LICENSE](LICENSE)).
