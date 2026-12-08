# Durum makineleri: kaynak haritası ve geçiş sözleşmeleri

Bu envanter Rust backend, mobil panel, özel MagicMirror modülleri, kiosk ve
başlatma/durdurma betiklerindeki uygulama durumlarını kapsar. MagicMirror'ın
vendored çekirdeği ve varsayılan modülleri ayrı bir katmandır; bunların genel
yaşam döngüleri aşağıda gruplanır. Bu belge canlı DEÜ servislerinin doğrulandığı
anlamına gelmez. Durum adları, kaynakta enum olmayan yerlerde kavramsaldır.

## Kaynak envanteri

| Makine | Durumlar / geçiş tetikleyicileri | Durumun sahibi |
|---|---|---|
| Hesap eşleştirme | `WAITING_DEBIS`, uyumluluk için `WAITING_SAKAI`, `COMPLETED`; başarılı giriş/oturum keşfi tamamlar, çıkış veya oturum sona ermesi beklemeye döndürür | `src/bridge/auth.rs`: `AuthPhase`, `AuthStatus` |
| Oturum kontrolü | boş → kontrol ediliyor → sonuç 30 sn önbellekte → bayat; iptal kilidi serbest bırakır | `AuthService::check_existing_sessions` |
| DEBİS oturumu ve erişilebilirliği | diskten yükle → canlı teyit → bağlı / çerez geçersiz / sunucu erişilemiyor; heartbeat ve giriş tekrar dener | `src/clients/debis.rs` |
| Sakai oturumu | yükle → teyit → bağlı / geçersiz → kayıtlı kimlikle yeniden giriş; 60 sn denetim | `src/clients/sakai.rs`, `src/main.rs` |
| DEYSİS oturumu | çerez/Keycloak girişi → bağlı → süre dolması / çıkış; başarısız ağda yerel devam kaydı | `src/clients/deysis.rs` |
| E-posta oturumu | giriş yapılmamış → Roundcube girişi → bağlı → başarısız istek sonrası yeniden giriş | `src/clients/mail.rs` |
| Tünel | `disabled`, `starting`, `ready { public_url }`, `unavailable { last_error }`; keşif ve internet doğrulaması tamamlanınca ready | `src/state.rs`: `TunnelPhase`; `src/bridge/tunnel.rs` |
| Mobil WebSocket | bağlanıyor → açık → kapalı → 4 sn sonra yeniden bağlanma; açılışta `STATUS_INIT` + `SETTINGS_SYNC` | `assets/bridge/setup.html`, `src/bridge/server.rs` |
| Ayna WebSocket'leri | Auth: 4 sn, Navigation: 8 sn yeniden bağlanma; açıkken 25 sn ping | `MMM-DEU-Auth.js`, `MMM-DEU-Navigation.js` |
| Engine.IO polling | oturum oluştur → açık/poll bekliyor/kuyrukta paket → kapalı veya 10 dk sessizlikte hasat; 25 sn boş poll ping üretir | `src/mirror/socketio.rs` |
| Socket.IO namespace | bağlanmamış → CONNECT/ack → bağlı → DISCONNECT; engine kapanması üst sınırdır | `EngineSession::namespaces`, `handle_socketio_packet` |
| Ayna giriş görünümü | QR bekleniyor → eski iki adımlı akışta Sakai bekleniyor → başarı animasyonu → gizli; terminal sayfasında QR görünür; logout tekrar QR | `MMM-DEU-Auth.js` |
| Navigasyon | kilitli / aktif sayfa / geçiş kilidi; klavye, panel, otomatik döndürme; indeks yerine sayfa kimliği liste değişimini tolere eder | `MMM-DEU-Navigation.js` |
| Sınav sayfası kullanılabilirliği | bilinmiyor/önbellek → var/yok; sonuç ve geçen zaman filtrelemesi sayfa listesini değiştirir, `PAGES_SYNC` yayılır | `src/state.rs`, `sync_pages_availability`, `MMM-DEU-Exams.js` |
| Görünürlük | oturum kilidi + aktif sayfa + modül tercihi + uyku + gizlilik; tema/yön/parlaklık/yazı ölçeği paralel ayarlardır | `MMM-DEU-Navigation.js`: `applyPageVisibility`, `applyMirrorSettings` |
| Ayar yazımı | oku → birleştir/normalize et → geçici dosya → rename → belleğe uygula → `SETTINGS_SYNC`; REST ve WS aynı yazma kilidini kullanır | `src/settings.rs`, `src/bridge/server.rs` |
| Ekran yakalama | boş/bayat → tek yakalama → taze (6 sn); ayar değişikliği nesli artırır; eski nesil sonucu reddedilir; hata/iptal sonrası tekrar denenebilir | `src/bridge/snapshot.rs` |
| Panel görünümü ve komutlar | giriş/panel, sekme seçimi, form gönderiliyor/başarılı/hatalı; ayar düğmeleri/slider debounce, toast zamanlayıcısı | `assets/bridge/setup.html` |
| Panel önizlemesi | debounce → resim yükleniyor → görüntü veya fallback; SETTINGS_SYNC yeni çekim planlar | `refreshMirrorSnapshot` |
| Panel kaynaklar/e-posta | yüklenmedi → yükleniyor → dolu/boş/kilitli/hatalı; TTL ve manuel tazeleme | `setup.html`: kaynak ve posta fonksiyonları |
| Takvim bağlantısı | bağlı değil → URL doğrulama/indirme → bağlı → adres silinince bağlı değil; bugün etkinlik var/yok ayrı sonuçtur | `setup.html`, `src/bridge/server.rs`, `src/clients/calendar.rs` |
| Veri önbellekleri | boş/taze/bayat → yükleniyor → canlı/önbellek/boş sonuç; ağır kaynaklarda tek-uçuş kilidi | `auth.rs`: akademik/program/ödev/sınav; `clients/{weather,iibf,cafeteria,courses,messages,resources,mail}.rs` |
| Sınav veri kaynağı | taze disk → ağ yenileme → canlı veya çevrimdışı disk; tekrar deneme ve yaklaşan sınav filtresi | `src/clients/exams.rs`, `AuthService::get_formatted_exams` |
| Bildirim/okunma | yeni → görüldü/okundu; hash/kimlik kümesi diskte saklanır, posta okundu işareti Roundcube'a yazılır | `clients/{alerts,resources,assignments,messages,mail}.rs`, `auth.rs`, panel |
| Dersin zaman durumu | gelecekte → 10 dk içinde yaklaşan → 90 dk canlı pencere → geçmiş; 6 saatte takvim tazeleme | `src/clients/lessons.rs` |
| Özel veri kartları | ilk veri bekleniyor → dolu/boş/kilitli/hatalı; periyodik istek, auth/page/refresh bildirimleri | `assets/magicmirror/modules/MMM-DEU-*` |
| Sensör | oturum yoksa `LOCKED`, oturum varsa `WAITING_SENSOR`; gerçek donanım ölçümü henüz üretilmiyor | bridge/server ve mirror/socketio, `MMM-DEU-Sensor` |
| Uygulama süreçleri | başlat → ön ısıtma/oturum keşfi → iki listener + periyodik görevler; durdur betiği süreçleri sonlandırır | `src/main.rs`, `baslat.sh`, `run.sh`, `durdur.sh` |
| Kiosk | pencere oluştur → sayfa yükle → tam ekran; yükleme/konsol olayları; ESC kapatır | `tools/ayna-kiosk.c`, `baslat.sh` |
| MagicMirror altyapısı | modül yükle/start/render/suspend/resume, socket reconnect; varsayılan kartların yükleme/tazeleme/rotasyon durumları | `assets/magicmirror/js`, `defaultmodules`; vendored katman |

## Açık hale getirilen sözleşmeler

### Oturum

```mermaid
stateDiagram-v2
    [*] --> WAITING_DEBIS
    WAITING_DEBIS --> COMPLETED: başarılı giriş veya mevcut oturum teyidi
    COMPLETED --> WAITING_DEBIS: çıkış veya expire_sessions
    COMPLETED --> COMPLETED: oturum teyidi / kısmi servis erişimi
```

`WAITING_SAKAI` tel uyumluluğu için enum'da tutulur. Mevcut birleşik Rust giriş
akışı bu ara durumu üretmez. İstemcideki `AUTHENTICATED` yalnızca yerel başlangıç
önbelleğinin görünüm durumudur; backend oturum durumu değildir.

`AuthPhase` mevcut JSON dizgilerini korur. Kontrol sırasında gelen ikinci çağrı
sonucu bekler; eski `AtomicBool` yaklaşımında iptal sonrası kilitli kalma ve henüz
teyit edilmemiş oturum bayrağını sonuç gibi döndürme riski vardı.

### Tünel

```mermaid
stateDiagram-v2
    [*] --> disabled: DEU_TUNNEL=0
    [*] --> starting: tünel açık
    starting --> ready: URL keşfi ve HTTP doğrulaması
    starting --> unavailable: binary / başlatma / doğrulama hatası
    unavailable --> starting: yeniden deneme
    ready --> starting: süreç çıkışı / iki başarısız sağlık kontrolü
```

Sadece `ready` public URL taşıyabilir. Diğer durumlarda QR yerel URL kullanır.
REST ve STATUS_INIT içindeki ek `tunnel.status` alanı tanılama içindir; eski
alanlar korunur. Ayna QR ekranı tünel hazır değilken yerel ağ bağlantısı yazar.

### Asenkron sonuçların sırası

- Ayna giriş başarı zamanlayıcısı yeni auth olayında iptal edilir. Logout,
  `SESSION_EXPIRED` veya STATUS_INIT sonrasında eski callback ekranı gizleyemez.
- REST durum isteği başladığı auth revision'ını saklar. Daha yeni WebSocket auth
  olayı gelmişse bu isteğin sonucu uygulanmaz.
- Ekran yakalaması başladığı nesli saklar. SETTINGS_SYNC nesli değiştirirse eski
  kare ne yanıt olarak sunulur ne de yeniden önbelleğe girer. Panelin sonraki
  isteği yeniden yakalar. Timeout sırasında alt süreçler `kill_on_drop` ile kapanır.
- Engine.IO `Notify::notify_one` bir bildirim izni saklar. Kuyruk kontrolü ile
  bekleme arasındaki paket/kapanış olayı kaybolup 25 sn bekletmez. Kapalı engine
  yeni paketleri işlemez ve kuyruk verisini servis etmez.

## Bu değişiklikte korunmuş sınırlar

Her bayrağı enum'a dönüştürmek yararlı değildir: uyku ve gizlilik birbirinden
bağımsızdır; ikisini tek durum dizisine toplamak gereksiz kombinasyonlar üretir.
Veri sağlayıcılarının boş veri/çevrimdışı fallback politikaları ve özel kartların
mevcut zamanlamaları korunmuştur. Yeni bir state-machine bağımlılığı eklenmemiştir.

İncelemede ayrıca görülen ve bu değişiklikle çözülmeyen davranışlar:

- Login, logout, arka plan Sakai yeniden girişi ve session discovery ortak bir
  hesap yaşam döngüsü kilidi kullanmıyor. Hesaplar arası cache izolasyonu ve bu
  işlemlerin iptali ayrı bir entegrasyon çalışması gerektirir.
- Açılışta session dosyası varlığı geçici olarak tamamlanmış oturum sayılır;
  arka plandaki canlı teyit daha sonra çalışır. Bu açılış UX'i korunmuştur.
- Bekleme durumunda eski token'ların kabul edilmesi mevcut eşleştirme
  politikasıdır; bu çalışmada yetkilendirme sözleşmesi değiştirilmemiştir.
- Bazı ayar yazımlarında disk hatası yutulur. Yazma kilidi çakışmayı önler fakat
  disk hatası halinde bellek/disk tutarlılığını tek başına garanti etmez.
- Mobil ve ayna bağlantılarında yeniden deneme zamanlayıcıları ayrı tutulur;
  ortak bir bağlantı yöneticisine geçirilmemiştir.
- Vendored MagicMirror çekirdeği ve Node helper dosyaları yeniden yazılmamıştır.
  Aktif Rust yolunda Node helper yerine `src/mirror/socketio.rs` kullanılır.

## Doğrulama ve sonraki değişiklikler

```sh
cargo test --locked -j 2
node --test tests/auth-transitions.cjs
git diff --check
```

Rust testleri JSON sözleşmesini, tünel URL seçimini, önizleme geçersizleşmesi /
paralel istek / hata sonrası tekrar denemeyi ve polling bildirim yarışını kapsar.
Node testleri gerçek Auth modülünü sahte zamanlayıcılar ve geciktirilmiş REST
cevapları ile çalıştırır. Harici DEÜ hesabına, grafik oturumuna veya tünele
bağlanmazlar. Canlı Sakai/DEBİS girişi ve fiziksel kiosk görünümü ayrıca ortamda
kontrol edilmelidir.

Bir geçiş değiştirildiğinde önce bu tabloda sahibini bul, mevcut JSON olay
adlarını koru, geciken sonuç ve iptal senaryosunu değerlendir ve ilgili regresyon
testini güncelle. `yedek-ayna-rs` çalışma kaynağı değildir; değiştirilmez.

## Canlı yükleme gecikmesi düzeltmesi

Socket.IO modülleri tek Engine.IO bağlantısını paylaşır. Veri kazımasını POST
cevabında bekletmek, 34 saniyelik materyal taramasının diğer kartların isteklerini
de kuyrukta tutmasına yol açıyordu. EVENT paketleri artık bağımsız görevlerde
çalışır; CONNECT/DISCONNECT ve taşıma kontrol paketleri sıralı işlenir. İstemci
POST onayını hemen alır; sonuçlar hazır oldukça polling kuyruğuna yazılır.

Materyal taraması ve ders takvimi keşfi ilk ödev/ileti yanıtının dışında arka
planda çalışır. Mevcut tarama aralıkları ve tek-uçuş önbellekleri korunur. Canlı
DEBİS cevabı bir giriş sayfası veya boş tabloysa da yerel ders programına geçilir.
Başarılı yeniden giriş, önceki oturumdan kalan veri/kontrol önbelleklerini temizler.

`transport_tests` gerçek router üzerinde ödev kilidini bilerek tutar; POST onayı
ve sensör yanıtı bu kilit bırakılmadan gelmek zorundadır. Yerel program testleri
hem giriş sayfası fallback'ini hem canlı verinin önceliğini doğrular.

Çalışan ayna üzerinde içerik göstermeden süre ve öğe sayısı ölçmek için:

```sh
python3 tests/transport-smoke.py
```

Canlı doğrulamada eski sürümde aynı çoklu EVENT POST onayı 14.381 sn sürdü
ve taşıma testi bu nedenle başarısız oldu. Düzeltme sonrası POST onayı 1 ms
altında döndü; dokuz kanalın tamamı yanıtlandı. Ön ısıtmanın başladığı bu ölçümde
sekiz kanal yaklaşık 1–5 ms, akademik kanal 12.644 sn sürdü. Bu değerler ağdan
bağımsız hız garantisi değildir; akademik kanalın DEBİS işlem süresi devam ederken
diğer kanalların ilerleyebildiğini gösterir. İlk incelemede boş dönen ders programı
ve yemekhane, kayıtlı kimlikle başarılı DEBİS oturum yenilemesinden sonra yeniden
veri döndürdü.
