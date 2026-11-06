# DEÜ Sistemleri Pasif Keşif Raporu
**Tarih:** 6 Kasım 2026 (gece) · **Yöntem:** Headless Chromium + aktif oturum çerezleriyle **yalnızca-okuma** sniff · **Yaşam:** DEBİS, Sakai, DEYSİS, ogrmail

> Emniyet notu: Bu keşif boyunca hiçbir mesaj/mail/duyuru GÖNDERİLMEDİ, hiçbir veri
> GİRİLMEDİ, hiçbir silme/güncelleme yapılmadı. Yalnızca yetkili giriş formları (kullanıcı
> bilgisiyle) dolduruldu ve sayfalar/get-istekleri gezildi. Kimlik bilgileri hiçbir dosyaya
> yazılmadı (yalnızca geçici oturum değişkeni olarak kullanıldı).

---

## 0) Yönetici özeti

| Sistem | Oturum | Pasif veri potansiyeli | Bu gece sonucu |
|---|---|---|---|
| **DEBİS** | Canlı (Keycloak) | Menü ağırlıklı; **öz mesaj kutusu** (öğrenci işleri yazışmaları), anketler, katkı payı durumu | Menü haritası + 3 alt sayfa iskeleti çıkarıldı |
| **Sakai** | ✅ **BU GECE TAZELENDİ** | Ders mesajları, duyurular, ödevler, canlı ders, synoptic bildirimler | **Ayna mesaj akışı CANLANDI** (örn: "VİZE | Çiğdem Tarhan") |
| **DEYSİS** | Canlı (Keycloak SSO sessiz akış) | Ders geçmişi (ders listesi), yoklama/ders devam durumu | 5 API ucu doğrulandı, JSON örnekleri alındı |
| **ogrmail** | ❌ **Servis/Sunucu Hatası** | (Roundcube arka ucu şu an yüksekte değil: "IMAP sunucusu ile bağlantı kurulamadı", dış 993 kapalı) | Entegrasyon **ertelendi** — altyapı hazır, servis açıldığında test edilmeli |

İki kalıcı kazanç daha: (1) Sakai `site.json`'ın **boş dönme sebebi bayat oturummuş** — uç
ölü değil; canlı oturumla listeler tam dolu dönüyor. (2) `data/sakai_session.json` taze
oturumla güncellendi; aynanın mesaj panosu **bu gece ilk kez canlı veriyle doldu**.

---

## 1) Oturum mimarisi (tüm DEÜ sistemleri için ortak omurga)

```
                     sso.deu.edu.tr:8443  (Keycloak, realm: dokuzeylul)
                            ▲   ▲
             (sessiz SSO)   |   |   (açık login formu)
        ┌───────────────────┘   └───────────────┐
   DEBİS (debis.deu.edu.tr)              DEYSİS /sso
   Sakai xlogin (ayrı cookie havuzu — Keycloak'a değil,
                online.deu.edu.tr kendi oturumu)
   ogrmail (Roundcube, kendi IMAP arka ucu — **şu an kapalı**)
```

- **DEBİS çerezleri** (`PHPSESSID` + Keycloak seti: `AUTH_SESSION_ID`,
  `KC_AUTH_SESSION_HASH`, `KEYCLOAK_IDENTITY`, `KEYCLOAK_SESSION`,
  `KEYCLOAK_REMEMBER_ME`) — `data/.debis_session.json` içinde taşınır.
  DEYSİS bu çerezlerin **sso.deu.edu.tr domain'i kopyasıyla** sessiz açılır (ayna zaten böyle yapıyor).
- **Sakai çerezleri** ayrıdır: `SAKAI_AFFINITY`, `SAKAI2SESSIONID` (`@online.deu.edu.tr`)
  + ayrıca `onlinetip.deu.edu.tr` kopyası + `pasystem_timezone_ok`.
- Sakai login: `POST /portal/xlogin`, form alanları **`eid` + `pw`**.
  **KRİTİK KEŞİF:** eid biçimi **`<öğrenci_no>@ogr.deu.edu.tr`** yani
  `2024469135@ogr.deu.edu.tr` (mesajı yazdığı gibi `metin243493@...` DEĞİL — sistem
  reddediyor; hata mesajı formu açıkça söylüyor).

---

## 2) DEBİS (debis.deu.edu.tr) — bulgular

### 2.1 Ana portal: `debis_sso.php?token=1`
Oturumla birlikte **DEBİS v2** ana sayfası açılır. Sol menü envanteri (öğrenci butonları):

| Öğe | URL | Ayna değeri |
|---|---|---|
| **Mesajlar** (DEBİS Mesajlaşma Sistemi) | `/ssomesaj/index.php` | 🟢 **P1 — "Öğrenci İşleri'nden N okunmamış" rozeti** |
| Anketler | `/DEUWeb/Anket/index_sso.php` | 🟡 P3 (kampanya tablosu; kişisel "doldurulmamış" durumu dönem sonunda) |
| Ders Kayıt | `kayit.deu.edu.tr` | 🔴 kara liste (yazma arayüzü, dönem dışı anlamsız) |
| Belge Talebi | `/OgrenciIsleri/Ogrenci/belge_talep/index_sso.php` | 🔴 (yazma ağırlıklı) |
| Katkı Payı Ödemelerim | `/OgrenciIsleri/Ogrenci/OgrenciHarc/index_sso.php` | 🟡 **yalnız mantıksal durum** ("Borç yok ✓") — miktar ASLA aynada |
| Hak Saklamalarım | `.../hak_saklama/index_sso.php` | 🔴 (statik, ayna dışı) |
| YDY Not / Devamsızlık | `.../ydy_not/...` `ydy_devamsizlik/...` | 🔴 (hazırlık okulu — YBS öğrencisi için ilgisiz) |
| Çıkış | `/sso_cikis.php` | — |

Kurumsal hızlı erişimler: DEYSİS `/sso`, kütüphane ana sayfası (kişisel ödünç paneli DEBİS
menüsünde **yok** — kütüphane kendi sistemidir), `www.deu.edu.tr/tum-duyurular` (genel
kampüs duyuruları — ayrı bir "kampüs gündemi" kaynağı olabilir).

### 2.2 `ssomesaj` (DEBİS Mesajlaşma) — incelendi
- Sayfa başlığı: *"DEBİS Mesajlaşma Sistemi"*. Tek sayfalık Tailwind+Alpine uygulaması.
- Panoda **"Okunmamış Mesajlar 0"** sayacı sunucu tarafından HTML'e basılıyor (JS
  beklemeden kazınabilir) — ayna için yeterli sinyal.
- Alt sayfalar JS-yönlendirmeli (`gelen.php` yok — rota yazılmamış; kullanılmayacak
  detay). Şu an kutuda okunmamış yok; **yapısal değer = sayı rozeti**.
- Entegrasyon önerisi: `get_sso_mesaj_oku()` → `/ssomesaj/index.php` HTML →
  `Okunmamış Mesajlar\s*(\d+)` regex (turşu değil — sade ve kalıcıdesen).

### 2.3 Örnek HTML iskeletleri (kazıma için)
- Harç sayfası: Kişisel veri `debis-schedule-table` sınıfı HTML tablolarda
  (`ADI SOYADI / OGRENCI NO / ...`); borç durumu bloğu metin.indexOf ile ayrılır
  — *"Sistemde tanımlı herhangi bir borcunuz bulunmamaktadır"** cümlesi tek doğrulama noktası.
- Anket sayfası: tek büyük `<fieldset>`-tabloda kampanya listesi (kolaylar: ANKET ADI /
  BASLANGIC / BITIS tarihleri).

---

## 3) Sakai (online.deu.edu.tr) — bulgular ve bu geceki onarım

### 3.1 Doğrulanan uç noktalar (canlı oturumla, hepsi GET):

| Uç | Ne döner | Durum |
|---|---|---|
| `GET /direct/site.json` | Kayıtlı tüm ders siteleri (`site_collection[]`) | ✅ 200 — **canlı oturumla DOLU** (bayat oturumla boş dönüyormuş; bugünümüzün çözümü) |
| `GET /direct/site/{siteId}/pages.json` | Sayfa+araç yerleşimleri (placement UUID) | ✅ 200 (örn. IBF 1001: `sakai.messages` → `f2285ef0-...`) |
| `GET /portal/tool-reset/{placementId}` | Mesaj aracının form ekranı (`form#msgForum`, "Gelen N mesaj" satırları) | ✅ 200 (14.6 KB örnek) |
| Mesaj kutusu akışı | `msgForum` POST → gelen listesi → konu satırları | ✅ aynadaki tarama zinciri **birebir çalışıyor** |
| `GET /direct/announcement/site/{siteId}.json?count=4` | Ders duyuruları | ✅ 200 (IBF 1001'de şu an boş koleksiyon — **haklı boş**, endpoint sağlıklı) |

### 3.2 Ders site araç envanteri (IBF 1001 örneği, tüm dersler benzer):
`Genel Bakış` (iframe.site), `Son Duyurular` (synoptic.announcement),
`Mesaj Bildirimleri` (synoptic.messagecenter), `Duyurular` (announcements),
`Kaynaklar` (resources), `Ödevler` (assignment.grades), `Şube Bilgisi`,
`Site Bilgisi`, **`Canlı Ders` (bbb)**, `Mesajlar` (messages), `Sınıf Listesi`.

Ayna adayları buradan: **Ödevler** (zaten var), **Mesajlar/Duyurular** (bu gece canlandı),
`Canlı Ders` (P2 — "şu an/şimdi canlı ders" rozeti; ders programıyla eşleşir),
`Kaynaklar` (🔴 — ayna ekranında dosya listesinin karşılığı yok).

### 3.3 Bu geceki onarım (aynaya yansımış durumda):
`data/sakai_session.json` taze `SAKAI2SESSIONID` çerezleriyle güncellendi; servis
yeniden başlatıldı. **Örnek canlı akış** (`/api/sakai/assignments`):
```
2026-10-31 | MESAJ  YBS 3017 MESLEKİ YABANCI... | VİZE | Çiğdem Tarhan
2026-10-20 | MESAJ  YBS 2023 BİLGİSAYAR DONA... | Dönem Proje Öneri Formu | Vahap Tecim
2026-10-05 | MESAJ  YBS 1001 YÖNETİM BİLİ...    | YBS Kitabınız gelmiş... | Vahap Tecim
```
Havuz günlüğü: `8 ученик yazıldı → görünümlük 3` (kural: 7 günde 4+ taze ise 5'e kadar).
**Önemli not:** Sakai oturumlarının ömrü öğrenci için kısa görünüyor (birkaç gün).
Aynanın mobil kurulum panelindeki Sakai-giriş formu bu amaçla değerli; periyodik "oturum
bayatladı" uyarısı eklenebilir (log'da `[Sakai-Msg] pages.json alınamadı` kalıbı).

---

## 4) DEYSİS (deysis.deu.edu.tr) — bulgular

### Sessiz SSO zinciri (tarayıcı izlenimi):
```
GET  /sso                          → CheckAuth(isAuth:false), KeycloakConfig
302  sso.deu.edu.tr:8443/.../auth  (Keycloak, debis çerezleriyle SESSİZ onay)
GET  /callback?state=...&code=...  → POST /api/KeycloakAuth (200)
GET  /api/User                     → ad/soyad/rol JSON
→ URL: /ogrenci  (Öğrenci paneli: Derse Katıl / Yoklamalarım / Ana Sayfa)
```

### Doğrulanan API uçları (hepsi GET, oturum çereziyle):
| Uç | Dönen | Ayna değeri |
|---|---|---|
| `/api/CheckAuth` | `{"isAuth":bool}` | oturum damıtma |
| `/api/KeycloakConfig` | SSO parametreleri | altyapı |
| `/api/KeycloakAuth` | SSО kod işleme | altyapı |
| `/api/User` | ad, soyad, öğrenci no, rol (JSON sarmalı) | ✓ zaten kullanılıyor |
| `/api/Ogrenci/DersGecmis` | **öğrenci_ders_getir[]** (dönem, birim, ders adı, şube, öğrenci no) | ✓ zaten kullanılıyor (yoklama sayfası bunu çekiyor) |
| `/api/Ogrenci/DersYoklama` | **ders/haftalık yoklama** (parametre veya sayfa-içi istek gerektiriyor) | ✓ Rust tarafında entegre (attendance akışında), bağımsız GET'de 404 — parametre şart |

Ayna durumu: Mevcut `deysis.rs` bu zinciri zaten aynen işletiyor; **canlı doğrulandı**.
Ek aday: "yoklama yüzdesi" kartı — DersYoklama verisinden ders-bazlı devamlılık oranı
görselleştirilebilir (P1; `attend...json` zaten aynı veriyi önbellekliyor).

---

## 5) ogrmail (ogrmail.deu.edu.tr) — MECBURİ ARA VERME

- **Yazılım:** Roundcube (Elastic teması). Giriş formu alanları:
  `_user`, `_pass`, gizli `_task=login&_action=login&_token` (CSRF), `_timezone`, `_url`.
  Form `POST https://ogrmail.deu.edu.tr/?_task=login`.
- **Kullanıcı adı denemeleri** (`metin.selayet@ogr.deu.edu.tr`, `metin.selayet`,
  `2024469135`) — üçünde de sunucu cevabı aynı: **"IMAP sunucusu ile bağlantı
  kurulamadı"**. Bu bir **yanlış şifre hatası değil**, Roundcube'un kendi arka ucuna
  (IMAP) ulaşamadığı anlamına gelen servis-kapasite/durum hatası.
- **Dış IMAP (993):** dışarıdan bağlantı kurulamıyor (banner yok) — dış IMAP kapalı.
- **Sonuç:** Bugün entegrasyon **doğrulanamadı**. DEBİS sayfasındaki "E-Posta Kullanım
  Kılavuzu"nda ilk kurulum/kota işlemleri anlatılıyor — kutun ilk kez açıkığında
  sağlanıyor olabilir. Servis ayağa kalktığında tek tur testle netleşir.
- **Entegrasyon taslağı (servis açılınca):** Roundcube AJAX izlemek yerine tarayıcısız
  yol: `POST /?_task=login` + `_token` parse → idle değil (IDLE ancak IMAP'ta).
  Ayna için önerilen: **günlük 2 kez "okunmamış sayısı + son 3 gönderen"** kazıyıp
  (`_task=mail&_action=list` yanıtlarından) tek kart yazdırmak (P1-beklemede).

---

## 6) Ayna Yol Haritası (önceliklendirme + gerekçe)

### P0 — Bu gece yapıldı 🔥
1. **Sakai mesaj/duyuru havuzu** (canlı oturum + 3/5 görünürlük kuralı, agresif önbellek) → *ayna mesaj paneli artık gerçek veriyle çalışıyor.*
2. **Sakai oturumu tazeleme** (session dosyası + `site.json` boş-dönme tehlikesine kurum-yedekli çekim) → *"oysa var" diyen pano sustu.*

### P1 — Bir sonraki proje akşamı (önerilen)
1. **DEBİS Mesaj rozeti** (`ssomesaj` okunmamış sayısı) — *aynanın 1. sayfasına
   "ÖĞRENCİ İŞLERİ: N yeni" tek satırı; öğrenci işleri yazışmaları en az Sakai kadar
   değerli (harç/kayıt/burs duyuruları).*
2. **DEYSİS ders-bazlı devamlılık** — *mevcut "DEVAM DURUMU" kartını sayısal
   oranla zenginleştir (örn. "YBS 3017: %92 devam").*
3. **ogrmail özet kartı** — *canlı ders iptalleri, hoca mailleri çoğunlukla buraya
   düşer. (servis çözülünce)*.

### P2 — değer var, zamanla
- **Canlı Ders (BBB) rozeti** — *"şu an 14:45 YBS 2017 canlı derse 5 dk" gibi;
  Sakai calendar/tool verisiyle program eşleştirmeli.*
- **Katkı payı mantıksal rozeti** — *yalnız "Borç yok ✓/Borç VAR!" ikili durumu;
  miktar/para bilgisi bu kapsamda hiçbir zaman aynaya girmez.*
- **DEÜ genel kampüs duyuruları** — *"DEÜ duyuruları" listesine birkaç genel
  duyuru karıştırmak (sadece mantıklı başlıklar; next: iversite duyuru RSS).*

### P3 / kara liste — özellikle YAPILMA
| Öğe | Gerekçe |
|---|---|
| Burs/harcama **miktarları** | Mahremiyet — ayna ortak alanda asılı bir cihaz |
| Mail **gövdesi** | Mahremiyet + ekran alanı; yalnız gönderen+konu yeterli |
| Kaynaklar/Dosya listeleri | Ekranda görüntülenebilir karşılığı yok |
| Belge Talebi/Kayıt/Yurt başvuru | **Yazma arayüzleri** — pasif ilke dışına çıkmadan kazınabilir de anlamlı bir ayna öğesi değil |
| Anket doldurma/ders kayıt işlemi | Ayna `yalnız-okumayetkili` kalmalı |

---

## 7) Teknik uygulama notları (ayna-rs mimarisine göre)

| İstemci | Dosya | Not |
|---|---|---|
| Sakai mesajlar/duyurular | `src/clients/messages.rs` + `bridge/auth.rs` | ✅ hazır; `pages.json`→`tool-reset`→`msgForum` zinciri canlı doğrulandı; havuz `data/.sakai_messages_pool.json`'a yazılıyor |
| Sakai ödevler | `src/clients/assignments.rs` | ✓ zaten canlı (1 ödev döndü) |
| DEYSİS | `src/clients/deysis.rs` | ✓ sessiz SSO zinciri doğrulandı; `/ogrenci/yoklamalar` sayfa-içi `DersGecmis` çağırıyor |
| DEBİS mesaj rozeti (yeni, P1) | `src/clients/debis.rs` içine `get_sso_unread_count()` | `/ssomesaj/index.php` HTML → `Okunmamış Mesajlar\s*([\d]+)` |
| ogrmail (bekleme) | `src/clients/ogrmail.rs` taslağı | Roundcube Elastic; `_token` CSRF'siyle login → `_task=mail` list AJAX; IMAP dışarıdan kapalı |

### Bu raporda kasıtlı olarak YOK
- Kimlik bilgileri (kullanıcı adı dışındaki), şifreler
- Kullanıcıdan eylem gerektirecek hiçbir "buraya tıkla" tarifi

## 8) Sıradaki adımlar
1. (Öneri) Şifre değişimi — bu gece sohbet açık-metin geçti.
2. ogrmail servisi açıldığında tek-tur doğrulama (10 dk).
3. P1 üçlüsünün Rust istemcileri + ayna kartları (ayrı oturum).
