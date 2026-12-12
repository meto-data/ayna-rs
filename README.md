# DEÜ IoT Akıllı Ayna — Rust Backend

Orijinal `deu-IoT` projesindeki **FastAPI köprüsü + Node MagicMirror sunucusu** ikilisinin
tek bir Rust binary'ye indirgenmiş hâli. Orijinal projeye **dokunmaz**; `assets/` altındaki
kendi MagicMirror kopyasından (`assets/magicmirror`) ve kendi veri klasöründen (`data/`) çalışır.
MagicMirror varlıkları `assets/` altında tutulur; özel DEÜ modülleri Rust
köprüsüyle birlikte geliştirilir.

## Betikler

| Betik | Görev |
|---|---|
| `./baslat.sh` | **Üretim**: eski süreçleri temizler, gerekirse release derler, `setsid nohup` ile arka plana alır, sağlık kontrolü yapar ve **WebKit tabanlı ayna-kiosk'u tam ekran açar** (ESC ile kapanır). |
| `./run.sh` | **Geliştirme**: `cargo run` ile ön planda çalıştırır. |
| `./durdur.sh` | Projeye ait köprüyü, tüneli, kiosk ve sensör süreçlerini durdurur. |

Loglar: `/tmp/deu_iot.log` (baslat) — izlemek için `tail -f /tmp/deu_iot.log`.

### Raspberry Pi 4B çalışma profilleri

İlk kurulumda veya kaynak güncellemesinden sonra ilgili profili `--build` ile çalıştırın. Normal açılışta kurulu ikililer kullanılır.

- `./baslat.sh` dört Python okuyucu ve WebKitGTK ile açılır.
- `./performans.sh` dört Rust okuyucu, WebKitGTK ve uzun uyku için GTK4 kullanır. İlk derleme için Rust, GTK 3, WebKitGTK 4.1 ve GTK4 geliştirme dosyaları gerekir.
- `DEU_DEEP_SLEEP_SECS=0 ./performans.sh` WebKit’i bellekte tutar. Uyanma hızının önemli olduğu sunumlarda bu seçeneği kullanın.
- `DEU_SENSORS_IMPL=python DEU_DHT_PRIORITY=0 ./performans.sh` Python sensörleriyle uzun uyku modunu birlikte çalıştırır.
- `./durdur.sh` ile durdurun. Python’a dönmek için `./baslat.sh` yeterli. Aynı GPIO üzerinde iki okuyucuyu elle birlikte çalıştırmayın.

PIR 30 saniye hareketsizlikten sonra ekranı karartır. Performans profilinde 120 saniye daha uyku devam ederse Rust köprüsü tam ekran siyah GTK4 penceresini başlatır. Pencere açıldığını bildirdikten sonra WebKit kapanır. Sensörler ve köprü çalışır. Hareket veya panelden uyandırma WebKit’i tekrar açar. Bu sırada sayfa yeniden yüklenir. Uyku sırasında önizleme gönderilmez. Monitörün fiziksel arka ışığı bu işlemle kapanmaz.

Rust sensörleri Python sürümüyle aynı yerel köprü adresini (127.0.0.1, port 5050) kullanır. BCM pinleri DHT22 için 4, PIR için 23, LDR için 11, APDS-9960 için I²C-1. DHT22 zamanlama hatalarını azaltmak üzere performans profili işlemci 3 üzerinde düşük öncelikli SCHED_RR (1) dener. Bu gerçek zamanlı bir zamanlama sınıfıdır. Destek yoksa normal zamanlama kullanılır. Kapatmak için `DEU_DHT_PRIORITY=0` verin. Sistem başlangıcına ve boot yapılandırmasına müdahale edilmez.

### Ölçüm ve doğrulama

```sh
cargo test --locked
cargo test --locked --manifest-path sensors/rust/Cargo.toml
node --test tests/*.cjs
./tools/olc.sh 15
```

Ölçümü Pi üzerinde tek bir ayna çalışırken ve başka WebKit uygulamaları kapalıyken alın. Betik belirtilen aralıkta süreç başına tek çekirdek CPU yüzdesini ve aralık sonunda PSS değerini MiB cinsinden verir. Masaüstü ve tünel hariçtir. Örnekleme sırasında durum değiştirmeyin. Kıyaslarken aynı sayfayı, parlaklığı ve oturumu kullanın.

### Ortam değişkenleri

| Değişken | Varsayılan | Açıklama |
|---|---|---|
| `DEU_TUNNEL` | `1` | `0` yapılırsa cloudflared hiç başlamaz, yalnızca LAN URL |
| `DEU_BRIDGE_PORT` / `DEU_MIRROR_PORT` | `5050` / `8080` | bağlantı noktaları |
| `DEU_BRIDGE_BIND` / `DEU_MIRROR_BIND` | `0.0.0.0` | dinleme adresleri |
| `DEU_DATA_DIR` | `<kök>/data` | oturum/ayar dosyaları |
| `DEU_ASSETS_DIR` | `<kök>/assets` | `magicmirror` + `bridge` varlıkları |
| `DEU_CLOUDFLARED` | `cloudflared` | cloudflared binary yolu |
| `DEU_KIOSK` | `1` | `0` yapılırsa kiosk açılmaz; varsayılan WebKit tabanlı `ayna-kiosk` tam ekran açılır |
| `CARGO_TARGET_DIR` | `~/.Deve/cargo-targets/deu-iot-rs` | derleme çıktı dizini (diskte tek kopya) |
| `RUST_LOG` | `info,deu_iot=debug,html5ever=error` | log filtresi |

## Ne yapıyor?

| Bileşen | Port | Görev |
|---|---|---|
| **Köprü (bridge)** | 5050 | Mobil kurulum/panel sayfası (`/setup`), REST API (`/api/*`), WebSocket (`/ws`), QR, DEBİS/Sakai oturumları |
| **Ayna sunucusu (mirror)** | 8080 | MagicMirror web istemcisi (statik dosyalar + `/config` + Socket.IO polling motoru) |
| **Cloudflare tüneli** | — | `cloudflared tunnel --url http://127.0.0.1:5050`; URL'yi bulup QR'ya işler, koptuğunda kendini yeniler |

Konuşturulan DEÜ servisleri: **DEBİS** (ders programı, notlar, OBS ders geçmişi → GNO,
yemekhane, duyurular), **Sakai** (ödevler, ders iletileri), **DEYSİS** (devam durumu),
**IIBF** (haberler), hava durumu/yol durumu ve yerel takvim (`calendar.ics`).

İstemci adresleri:

- Ayna ekranı → `http://localhost:8080`
- Yerel mobil kurulum → `http://<ip>:5050/setup?token=...` (QR'ya işlenir)
- Dış ağ → `https://....trycloudflare.com/setup?token=...` (tünel açıkken; her yeniden
  başlatmeda quick-tunnel URL'si değişir, QR kendini tazeler)

## Mimari (kısa)

```
src/
├── main.rs           # giriş: iki axum sunucusu + 2 dk'lık heartbeat döngüsü
├── bridge/           # köprü: server (REST/WS), auth (DEBİS+Sakai+DEYSİS), tunnel (cloudflared)
├── mirror/           # ayna: server (statik + /config), config (config.js yükleyici),
│                     #        socketio (Engine.IO/Socket.IO polling motoru)
├── clients/          # DEÜ servis istemcileri: debis, sakai, deysis, iibf, exams, weather, ...
├── settings.rs       # mirror_settings.json yükle/yama/kaydet (atomik yazma)
└── state.rs          # paylaşılan AppState (ayarlar, tünel, yayın kanalı)
```

Önemli noktalar:

- `scraper`/`ElementRef` **Sendç olmadığından**, HTML çözümlemeleri `await` atlamadan önce
  sahipli veriye dönüştürülür; olmayan `Html` değerleri `drop` edilir.
- OBS ders satırları akademik veri isteği başına bir kez alınır. Aynı satırlar not geçmişi ve transkript özetinde paylaşılır. Derse özel notlar en çok dört eşzamanlı istekle alınır.
- Socket.IO yalnızca polling modunda (`upgrades: []`) çalışır; MagicMirror istemcisi ile uyumlu.
- `activePage` yüklemede 1..5 aralığına kelepçelenir; favicon `/favicon.ico` 204 döner
  (orijinaldeki konsol 404 gürültüsü giderildi).

## Geri alma / sürüm güvenliği

Proje bir **git deposudur**:

```bash
git log --oneline          # ne yapıldığını gör
git diff                   # çalışma ağacı farkı
git checkout -- <dosya>    # yanlış değişikliği geri al
```

`data/` ve `assets/magicmirror/node_modules/` `.gitignore`'dadır; oturum bilgileri ve
devasa `node_modules` depoya girmez.

## ayna-kiosk — Chromium'suz tam ekran ayna

Bu klasörün var olma sebebi: aynayı **Google Chrome/Chromium çalıştırmadan** göstermek.
`tools/ayna-kiosk.c` (~60 satır C), sistemde zaten kurulu **WebKitGTK** (Safari motoru)
ile MagicMirror istemcisini tam ekran açar:

```bash
# elle derleme (baslat.sh zaten gerekirse derler)
gcc tools/ayna-kiosk.c -o tools/ayna-kiosk -Wall \
    $(pkg-config --cflags --libs gtk+-3.0 webkit2gtk-4.1)

# elle açma
tools/ayna-kiosk                       # varsayılan: http://127.0.0.1:8080/
tools/ayna-kiosk http://192.168.1.102:8080/
ESC                                    # kapat
AYNA_KIOSK_DEBUG=1 tools/ayna-kiosk    # geliştirici özellikleri açılır
```

Özellikler: sağ tık menüsü kapalı, konsol mesajları stdout'a döker (`/tmp/ayna_kiosk.log`),
Hyprland/Wayland'da eşleme sonrası fullscreen'i kendi garantiler.

**WPE + cog denemesi hakkında dürüst not:** orijinal hedef WPE WebKit + cog idi; Arch'ın
WebKit 2.54'ü cog'un kullandığı eski `WebKitWebViewBackend` API'sini kaldırdığı için cog
derlenemedi (eski WebKit'i sıfırdan derlemek saatler sürer). WebKitGTK aynı WebKit motorunu
GTK kabuğuyla sunar; kiosk süreç ağırlığı ~450-500 MB'dır (Chromium kiosk tipik 500-800 MB).
Asıl RAM kazancı bu projenin arka ucundadır (Python+Node ~200 MB → tek Rust binary ~30 MB).

## Bilinen sınırlar (dürüst liste)

- Socket.IO WebSocket yükseltmesi kapalıdır; ilk bağlantı polling süresi kadar gecikebilir.
- `config.js` yapılandırılmış JSON5 tarayıcısıyla okunur; orijinaldeki fonksiyon içeren
  dinamik yapılandırmalar desteklenmez.
- Node `node_helper` süreçleri yoktur; yerine gömülü Rust istemcileri çalışır.
- DEYSİS canlı girişi Keycloak akışına bağlıdır; başarısız olursa yerel
  `data/.attendance.json` kalışı kullanılır (orijinal de benzer davranır).
- Bu makine gibi dar RAM'li sistemlerde `cargo build -j2` önerilir; tam paralıl derleme
  bellek baskını büyütür.

## Durum geçişleri ve doğrulama

Oturum, tünel, navigasyon, önbellek ve arayüz geçişlerinin kaynak haritası ve
uyumluluk kuralları: [docs/state-machines.md](docs/state-machines.md).

```sh
cargo test --locked -j 2
node --test tests/auth-transitions.cjs
```
