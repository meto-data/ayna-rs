# Mimari ve API

[English](../en/architecture.md)

`ayna-rs`, ayrı çalışan FastAPI + Node MagicMirror arka ucunu tek bir Rust ikilisine (`deu-iot`) indirger. İki Axum HTTP sunucusu, saf Rust `evdev` IR dinleyicisi ve DEÜ servis istemcileri aynı süreçte çalışır.

## Genel veri akışı

```text
  [4 Sensör: PIR, LDR, DHT22, APDS-9960]      [RC-5 IR Kumanda]
                    |                                 |
           HTTP POST (loopback)               /dev/input/event*
                    v                            (EVIOCGRAB)
   +-----------------------------------------------------------+
   |              deu-iot  (Tek Rust İkilisi)                  |
   |  Köprü :5050  (REST, WS, Setup, Study, Snapshot, Auth)    |
   |  Ayna  :8080  (MagicMirror statik sunucu + Socket.IO EIO) |
   |  Ortak AppState + atomik mirror_settings.json + SQLite    |
   +-----------------------------------------------------------+
        |                  |                        |
        v                  v                        v
  WebKitGTK Kiosk     Telefon Paneli         DEÜ Servisleri ve
  (+ GTK4 Standby)    (LAN / CF Tüneli)      Sınav Planlama RPC
```

## Kaynak dizin yapısı

```text
src/
├── main.rs               # Giriş: Axum dinleyicileri (:5050, :8080), heartbeat, derin uyku kontrolü
├── config.rs             # Ortam değişkeni tabanlı AppConfig
├── state.rs              # Ortak AppState, giriş aktivite sayacı, TunnelPhase, yayın kanalı
├── settings.rs           # data/mirror_settings.json atomik yükle/yama/kaydet
├── power.rs              # Derin uykuda GTK4 siyah pencere yönetimi
├── bridge/
│   ├── server.rs         # REST API, WebSocket (/ws), /bridge-assets, token/loopback yetkilendirme
│   ├── auth.rs           # Birleşik giriş, oturum teyidi, singleflight önbellekleri
│   ├── ir.rs             # Saf Rust evdev IR dinleyici (EVIOCGRAB, debounce, uyandırma & sayaç)
│   ├── study.rs          # Çalışma Modu API, tekil son-cevap SQLite istatistiği, kapsamlı sıfırlama
│   ├── snapshot.rs       # Kiosk ekran yakalama ve Rust içi JPEG ölçekleme önbelleği (6 sn TTL)
│   └── tunnel.rs         # cloudflared quick-tunnel yönetimi ve sağlık kontrolleri
├── mirror/
│   ├── server.rs         # Statik MagicMirror sunucusu ve /config uç noktası
│   ├── config.rs         # JSON5 config.js okuyucu
│   └── socketio.rs       # Engine.IO / Socket.IO polling motoru
└── clients/
    ├── debis.rs          # DEBİS ders programı, notlar, OBS transkript, yemekhane
    ├── sakai.rs          # Sakai LMS girişi (CSRF uyumlu), ödevler
    ├── courses.rs        # Ders keşfi
    ├── lessons.rs        # Canlı/yaklaşan ders zaman pencereleri
    ├── messages.rs       # Sakai duyuru ve mesaj havuzu
    ├── resources.rs      # Ders kaynakları ve akışlı ZIP indirme
    ├── deysis.rs         # DEYSİS Keycloak devam durumu + 60 sn keep-alive
    ├── exams.rs          # Sınav takvimi ve öğrenci oturma yeri (deuiibf.sinavplanlama.com)
    ├── mail.rs           # Roundcube e-posta istemcisi
    ├── iibf.rs           # Fakülte duyuruları
    ├── weather.rs        # Hava ve ulaşım durumu
    ├── display.rs        # DRM/EDID/framebuffer geometri algılama
    ├── sysinfo.rs        # RAM, ağ ve hız telemetrisi
    ├── health.rs         # Kaynak bazlı sağlık sicili
    └── http.rs           # Ortak HTTP yardımcıları ve 0600 atomik gizli dosya yazımı
```

## Temel HTTP uç noktaları (Köprü `:5050`)

| Metot | Yol | Görev |
| :--- | :--- | :--- |
| `GET` | `/healthz` | Yetkisiz hafif sağlık kontrolü (`{"ok":true}`). |
| `GET` | `/`, `/setup` | Mobil kontrol paneli (`assets/bridge/setup.html`). |
| `GET` | `/study` | TV odaklı Çalışma Modu ve Ayarlar konsolu (`assets/bridge/study.html`). |
| `GET` | `/ws` | Gerçek zamanlı yayın WebSocket kanalı (`STATUS_INIT`, `SETTINGS_SYNC`, `REMOTE_ACTION`, `FORCE_REFRESH`, `HEALTH_SYNC`). |
| `GET` / `POST` | `/api/config/mirror` | Ayarları atomik okur/günceller; manuel parlaklık politikasını ve 30 sn uyku ertelemeyi uygular. |
| `POST` | `/api/config/reset` | Ayna ayarlarını varsayılanlara döndürür. |
| `POST` | `/api/mirror/remote-action` | IR, jest, panel veya `STUDY_*` komutlarını iletir; 30 sn giriş sayacını sıfırlar. |
| `POST` | `/api/sensor/temperature` | DHT22 sıcaklık/nem verisini kabul eder (`GET` son okumayı döndürür). |
| `GET` | `/api/exams` | `deuiibf.sinavplanlama.com` sınav takvimi ve öğrenci oturma düzeni. |
| `GET` | `/api/study/modules` | Test modülleri, `vize`/`final` dağılımı ve temiz başlıklar. |
| `GET` | `/api/study/catalog` | `MODÜLLERDE ÇÖZ` bağlantılı `tests` dizileriyle not kataloğu. |
| `GET` | `/api/study/test/{id}` | İlgili testin normalize edilmiş soru dizisi. |
| `GET` | `/api/study/review?module=...` | Son cevabı yanlış olan sorular (isteğe bağlı ders bazlı). |
| `GET` / `POST` | `/api/study/history` | Tekil son-cevap SQLite istatistiği + test bazlı kaldığın yer haritası (`tests.<id>.answers`), ya da cevap kaydı. |
| `POST` | `/api/study/reset` | Kapsamlı sıfırlama: `{ "test": id }`, `{ "module": id }` veya `{}` (`all`). İkisi birlikte gelirse `400` döner. |
| `GET` | `/api/study/ref/{id}` | Harici kavram tooltip içeriği (temizlenmiş HTML). |
| `GET` | `/api/study/media/{name}` | Dışa çıkarılmış WebP/SVG/GIF not medyası (`Cache-Control: public, max-age=86400`). |
| `GET` | `/api/preview/snapshot` | Canlı kiosk karesinin Rust'ta kodlanmış JPEG önizlemesi (`6 sn` TTL, `SETTINGS_SYNC` ile sıfırlanır). |

## Öne çıkan mühendislik kararları

- **Giriş duyarlı uyku erteleme:** `AppState::record_input_activity()`, `LOGOUT` ve `STUDY_EXIT` dışındaki her IR tuşu ve uzak komutta sıfırlanır. Son 30 sn içinde aktif girdi varsa sensörlerin `sleeping: true` isteği `{ "suppressed": true, "retry_in_sec": ... }` ile ertelenir; `r_pir` ve `pir.py` kendi sayacını tam kalan süreye geri sarar.
- **Manuel parlaklık önceliği:** `autoBrightness` kapalıyken loopback sensör yazımlarındaki `brightness` alanı silinir; LDR kullanıcının ayarını ezemez. Yetkili token ile `brightness` değiştirildiğinde `autoBrightness: false` kalıcı kaydedilir.
- **WebKitGTK `2.50.6` shader fallback:** Pi üzerindeki WebKitGTK geçersiz WebGL durumu (`GL_INVALID_OPERATION 1282`) döndürdüğü için `MMM-DEU-Navigation.js` self-test sonrası 3 fazlı baked `160×90` compositor katmanına düşer (`~%132` → `~%12` CPU).
- **`Send` uyumlu HTML çözümleme:** `scraper::ElementRef` `Send` olmadığından tüm HTML dokümanları `.await` öncesi sahipli yapılara çevrilip bırakılır.
- **Güvenlik ve gizlilik:** Oturum ve kimlik dosyaları `data/` altında `0600` izinleriyle atomik yazılır ve Git dışı tutulur. LAN ve Cloudflare tünelinden gelen tüm isteklerde geçerli token zorunludur.

Ayrıntılı durum makinesi haritası için: [docs/state-machines.md](../state-machines.md).
