# DEÜ IoT Akıllı Ayna — Rust Backend

Dokuz Eylül Üniversitesi (DEÜ) akıllı ayna projesi için geliştirilmiş; köprü (bridge) API'sini, MagicMirror sunucusunu ve servis entegrasyonlarını tek bir Rust binary'sinde birleştiren hafif ve yüksek performanslı arka uç.

Harici Python/FastAPI ve Node.js süreçlerine ihtiyaç duymadan `assets/` altındaki MagicMirror istemcisini sunar, veri kalıcılığını `data/` dizininde yönetir ve düşük bellek tüketimiyle gömülü sistemlerde kararlı çalışır.

---

## Ekran görüntüleri

Yeşil temada günlük bakış, haftalık ders programı ve akademik notlar. Görseller örnek verilerle hazırlanmıştır.

### Günlük bakış

![Ayna ekranında günlük bakış](docs/screenshots/gunluk-bakis.png)

### Haftalık ders programı

![Ayna ekranında haftalık ders programı](docs/screenshots/ders-programi.png)

### Akademik notlar

![Ayna ekranında akademik notlar](docs/screenshots/akademik-notlar.png)

## Özellikler

- **Tek Binary Mimarisi:** REST/WebSocket köprüsü, statik dosya sunucusu ve Socket.IO motoru tek süreçte çalışır.
- **DEÜ Servis Entegrasyonları:**
  - **DEBİS:** Ders programı, notlar, yemekhane menüsü, duyurular ve transkript PDF'inden RAM içi GNO/AKTS/kredi ayrıştırma.
  - **Sakai:** Ödevler ve ders duyuruları.
  - **DEYSİS:** Devamsızlık takibi (Keycloak kimlik doğrulaması ve yerel önbellek desteği).
  - **Diğer:** İİBF haberleri, hava durumu, yol durumu ve yerel takvim (`calendar.ics`).
- **Mobil Kontrol ve Kurulum Paneli:** `/setup` arayüzü, QR kod üretimi ve WebSocket üzerinden anlık güncelleme.
- **Otomatik Tünel Yönetimi:** `cloudflared` üzerinden dış ağ erişimi; bağlantı koptuğunda otomatik yenileme ve QR kod güncellemesi.
- **Hafif Kiosk İstemcisi:** Chromium gerektirmeyen, WebKitGTK tabanlı tam ekran ayna görüntüleyici (`ayna-kiosk`).

---

## Mimari

### Bileşenler ve Erişim Noktaları

| Bileşen | Varsayılan Port | Görev |
|---|---|---|
| **Köprü (Bridge)** | `5050` | Mobil kurulum paneli (`/setup`), REST API (`/api/*`), WebSocket (`/ws`), QR ve oturum yönetimi |
| **Ayna Sunucusu (Mirror)** | `8080` | MagicMirror web istemcisi, `/config` uç noktası ve Socket.IO polling motoru |
| **Cloudflare Tüneli** | Köprü servisini (`127.0.0.1:5050`) dış ağa açar ve erişim URL'sini QR koduna işler |

**Erişim Adresleri:**
- **Ayna Ekranı:** `http://localhost:8080`
- **Yerel Mobil Panel:** `http://<yerel-ip>:5050/setup?token=<token>`
- **Uzak Erişim (Tünel):** `https://<alt-alan>.trycloudflare.com/setup?token=<token>`

### Dizin Yapısı

```text
src/
├── main.rs           # Uygulama girişi, HTTP/WS sunucuları ve periyodik senkronizasyon döngüsü
├── bridge/           # Köprü katmanı: REST/WS sunucusu, kimlik doğrulama ve Cloudflare tüneli
├── mirror/           # Ayna katmanı: statik sunucu, config.js yükleyici ve Engine.IO/Socket.IO motoru
├── clients/          # Harici servis istemcileri (DEBİS, Sakai, DEYSİS, İİBF, sınavlar, hava durumu vb.)
├── settings.rs       # Atomik ayar yönetimi (mirror_settings.json)
└── state.rs          # Paylaşılan uygulama durumu ve yayın kanalları
```

---

## Gereksinimler

- **Derleme:** Rust (Cargo), `gcc`, `pkg-config`
- **Kiosk (İsteğe bağlı):** `gtk+-3.0`, `webkit2gtk-4.1`
- **Uzak Erişim (İsteğe bağlı):** `cloudflared`

> **Not:** Düşük RAM'li cihazlarda (ör. Raspberry Pi) derleme sırasında bellek taşmasını önlemek için paralel iş parçacığı sayısının sınırlandırılması önerilir (`cargo build --release -j2`).

---

## Kullanım

Proje kök dizinindeki yardımcı betikler ile çalıştırma ve yönetim işlemleri gerçekleştirilebilir:

| Betik | Mod | Açıklama |
|---|---|---|
| `./baslat.sh` | Üretim | Eski süreçleri temizler, gerekirse release derlemesi yapar, servisi arka planda başlatır, sağlık kontrolü yapar ve `ayna-kiosk` penceresini tam ekran açar. |
| `./run.sh` | Geliştirme | Uygulamayı `cargo run` ile ön planda başlatır. |
| `./durdur.sh` | — | Çalışan arka uç, `cloudflared` ve kiosk süreçlerini sonlandırır. |

Üretim modu logları `/tmp/deu_iot.log` dosyasına yazılır:

```bash
tail -f /tmp/deu_iot.log
```

---

## Yapılandırma (Ortam Değişkenleri)

| Değişken | Varsayılan | Açıklama |
|---|---|---|
| `DEU_TUNNEL` | `1` | `0` yapıldığında Cloudflare tüneli başlatılmaz, yalnızca LAN üzerinden erişilir. |
| `DEU_BRIDGE_PORT` | `5050` | Köprü sunucusunun dinleyeceği port. |
| `DEU_MIRROR_PORT` | `8080` | Ayna sunucusunun dinleyeceği port. |
| `DEU_BRIDGE_BIND` | `0.0.0.0` | Köprü sunucusu dinleme adresi. |
| `DEU_MIRROR_BIND` | `0.0.0.0` | Ayna sunucusu dinleme adresi. |
| `DEU_DATA_DIR` | `<proje-kökü>/data` | Oturum ve ayar dosyalarının tutulacağı dizin. |
| `DEU_ASSETS_DIR` | `<proje-kökü>/assets` | MagicMirror ve köprü ön yüz varlıklarının dizini. |
| `DEU_CLOUDFLARED` | `cloudflared` | `cloudflared` ikili dosyasının yolu. |
| `DEU_KIOSK` | `1` | `0` yapıldığında kiosk arayüzü otomatik başlatılmaz. |
| `RUST_LOG` | `info,deu_iot=debug,html5ever=error` | Log seviyesi ve modül filtresi. |

---

## Kiosk Modu (`ayna-kiosk`)

`tools/ayna-kiosk.c`, tam bir tarayıcı (Chromium/Electron) çalıştırmadan sistemdeki WebKitGTK motorunu kullanarak MagicMirror arayüzünü tam ekran görüntüler.

### Derleme ve Manuel Çalıştırma

```bash
# Manuel derleme (baslat.sh ihtiyaç halinde otomatik derler)
gcc tools/ayna-kiosk.c -o tools/ayna-kiosk -Wall \
    $(pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1)

# Çalıştırma
tools/ayna-kiosk                         # Varsayılan: http://127.0.0.1:8080/
tools/ayna-kiosk http://<ip-adresi>:8080/

# Geliştirici araçları etkinleştirilerek çalıştırma
AYNA_KIOSK_DEBUG=1 tools/ayna-kiosk
```

- **Çıkış:** `ESC` tuşu ile kapatılır.
- **Özellikler:** Bağlam (sağ tık) menüsü devre dışıdır, tarayıcı konsol çıktıları standart çıktıya yönlendirilir ve Wayland/Hyprland ortamlarında pencere eşlemesi sonrası tam ekran modunu korur.

---

## Testler ve Durum Geçişleri

Oturum, tünel, navigasyon ve önbellek durum makinelerinin ayrıntılı dokümantasyonu için [docs/state-machines.md](docs/state-machines.md) dosyasına bakabilirsiniz.

Test paketini çalıştırmak için:

```bash
cargo test --locked -j 2
node --test tests/auth-transitions.cjs
```

---

## Bilinen Kısıtlamalar

- **Socket.IO Taşıma Katmanı:** WebSocket yükseltmesi (`upgrades`) kapalıdır; sunucu-istemci iletişimi MagicMirror ile uyumlu HTTP long-polling üzerinden yürütülür.
- **`config.js` Ayrıştırma:** MagicMirror yapılandırması yapılandırılmış bir JSON5 ayrıştırıcısı ile okunur; JavaScript fonksiyonları içeren dinamik yapılandırmalar desteklenmez.
- **Node Helper Desteği:** Harici Node.js `node_helper` süreçleri çalıştırılmaz; tüm veri sağlayıcıları doğrudan Rust istemcileri üzerinden gömülü olarak çalışır.
- **DEYSİS Çevrimdışı Davranışı:** DEYSİS canlı oturumu Keycloak kimlik doğrulama akışına bağlıdır; bağlantı veya giriş başarısız olursa yerel `data/.attendance.json` önbelleği kullanılır.
