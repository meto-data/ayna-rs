# DEÜ IoT Akıllı Ayna — Rust Portu

Orijinal `deu-IoT` projesindeki **FastAPI köprüsü + Node MagicMirror sunucusu** ikilisinin
tek bir Rust binary'ye indirgenmiş hâli. Orijinal projeye **dokunmaz**; `assets/` altındaki
kendi MagicMirror kopyasından (`assets/magicmirror`) ve kendi veri klasöründen (`data/`) çalışır.

## Ne yapıyor?

| Bileşen | Port | Görev |
|---|---|---|
| **Köprü (bridge)** | 5050 | Mobil kurulum/panel sayfası (`/setup`), REST API (`/api/*`), WebSocket (`/ws`), QR, DEBİS/Sakai oturumları |
| **Ayna sunucusu (mirror)** | 8080 | MagicMirror web istemcisi (statik dosyalar + `/config` + Socket.IO polling motoru) |
| **Cloudflare tüneli** | — | `cloudflared tunnel --url http://127.0.0.1:5050`; URL'yi bulup QR'ya işler, koptuğunda kendini yeniler |

Rust tarafı takip eden DEÜ servislerini konuşturur: **DEBİS** (ders programı, notlar,
transkript PDF → GNO, yemekhane, duyurular), **Sakai** (ödevler, ders iletileri),
**DEYSİS** (devam durumu), **IIBF** (haberler), **DEÜ hava durumu / Fake** (yolda-durum)
ve yerel takvim (`calendar.ics`).

## Çalıştırma

```bash
./run.sh        # derler (gerekirse), başlatır, URL'leri basar
./durdur.sh     # hepsini durdurur
tail -f /tmp/deu_rust_run.log
```

İstemci/adresler:

- Ayna ekranı → `http://localhost:8080`
- Yerel mobil kurulum → `http://<ip>:5050/setup?token=...` (QR'ya İşli)
- Dış ağ → `https://....trycloudflare.com/setup?token=...` (tünel açıksa)

### Ortam değişkenleri

| Değişken | Varsayılan | Açıklama |
|---|---|---|
| `DEU_TUNNEL` | `1` | `0` yapılırsa cloudflared hiç başlamaz, yalnızca LAN URL |
| `DEU_BRIDGE_PORT` / `DEU_MIRROR_PORT` | `5050` / `8080` | bağlantı noktaları |
| `DEU_BRIDGE_BIND` / `DEU_MIRROR_BIND` | `0.0.0.0` | dinleme adresleri |
| `DEU_DATA_DIR` | `<kök>/data` | oturum/ayar dosyaları |
| `DEU_ASSETS_DIR` | `<kök>/assets` | `magicmirror` + `bridge` varlıkları |
| `DEU_CLOUDFLARED` | `cloudflared` | cloudflared binary yolu |
| `RUST_LOG` | `info,deu_iot=debug,html5ever=error` | log filtresi |

## Mimari (kısa)

```
src/
├── main.rs             # giriş: iki axum sunucusu + 2 dk'lık heartbeat döngüsü
├── bridge/             # köprü: server (REST/WS), auth (DEBİS+Sakai+DEYSİS), tunnel (cloudflared)
├── mirror/             # ayna: server (statik + /config), config (config.js yükleyici), socketio (Engine.IO/Socket.IO polling)
├── clients/            # DEÜ servis istemcileri: debis, sakai, deysis, iibf, exams, weather, ...
├── settings.rs         # mirror_settings.json yükle/yama/kaydet (atomik yazma)
└── state.rs            # paylaşılan AppState (ayarlar, tünel, yayın kanalı)
```

Önemli noktalar:

- `scraper`/`ElementRef` **Send olmadığından**, HTML çözümlemeleri `await` atlamadan önce
  sahipli veriye dönüştürülür (paralel/kesintisiz çalışma şart).
- Transkript PDF'i `pdf-extract` ile **tamamen RAM'de** çözülür; `Kümülatif Ortalaması`
  satırından GNO/AKTS/kredi okunur (orijinal pypdf akışı aynı).
- Socket.IO yalnızca polling modunda (`upgrades: []`) çalışır; MagicMirror istemcisi ile uyumlu.

## Geri alma / sürüm güvenliği

Proje bir **git deposudur** (bkz. `docs/...` değil, doğrudan `git log`). Zincirleme
ilerlemeler yerine anlık commit'ler atılır:

```bash
git log --oneline
git diff
git checkout -- <dosya>     # yanlış değişikliği geri al
```

`data/` ve `assets/magicmirror/node_modules/` `.gitignore`'dadır (oturumlar ve devasa
`node_modules` depoya girmez).

## Bilinmeyen sınırlar ( dürüst liste )

- Socket.IO WebSocket yükseltmesi kapalıdır; ilk bağlantı birkaç yüz ms polling süresi kadar gecikir.
- `config.js` tam bir JS çalıştırıcısıyla değil, yapılandırılmış JSON5 tarayıcısıyla okunur;
  orijinalin dinamik (fonksiyon içeren) yapılandırmaları desteklenmez.
- Node `node_helper` süreçleri yoktur (ölçüm kiti yok); yerine gömülü rust istemcileri çalışır.
- DEYSİS canlı girişi Keycloak akışına bağlıdır; başarısız olursa yerel `data/.attendance.json` kalışı kullanılır (orijinal de benzer davranır).
