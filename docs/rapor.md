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

> **TO-DO (ertelendi, kullanıcı talebiyle):** Mobilde ders kaynaklarını
> toplu indirme — köprü `/api/sakai/download?url=...` proxy servisi
> (yalnız `/access/content/group/` önekine izinli, aynada gösterim yok).
> Kaynak İzleyici altyapısı hazır olduğunda tek oturumluk iş.
1. (Öneri) Şifre değişimi — bu gece sohbet açık-metin geçti.
2. ogrmail servisi açıldığında tek-tur doğrulama (10 dk).
3. P1 üçlüsünün Rust istemcileri + ayna kartları (ayrı oturum).

---
---

# V2 EKİ — DERS-DERS DERİNLEMESİNE (ikinci tur, aynı gece)

> Kullanıcı talebi: Sakai **her dersin** içindeki duyuru/mesaj/ödev/kaynak/notes bölümlerini
> tek tek gez; hocanın paylaştığı **PDF/sunum** desteği değerlendir; oturum için
> **1 dakikalık sürekli teyit + otomatik yeniden-giriş** tasarlanmalı; ogrmail'e
> "mail zaten gelmiyor" notuyla raf.

## V2.1) Tüm derslerde veri sweep'i (canlı oturum, yalnızca GET)

| Ders | Duyuru | Ödev | **Kaynak** | Takvim |
|---|---|---|---|---|
| IBF 1001 | 0 | 0 | 2 | 0 |
| ISL 1003 | 0 | 0 | 1 | 0 |
| YBS 1001 | 0 | **6** | 28 | 0 |
| YBS 2017 | 0 | 0 | 2 | 0 |
| **YBS 2023 (Donanım)** | 0 | 1 | **93** | **19** |
| **YBS 3017 (Yabancı Dil)** | **1 (VİZE!)** | 0 | 33 | 9 |
| YBS 3023 | 0 | 0 | 14 | 0 |

Kullanılan uçlar (hepsi 200): `/direct/announcement/site/{id}.json`,
`/direct/assignment/site/{id}.json`, `/direct/content/site/{id}.json`,
`/direct/calendar/site/{id}.json`.

## V2.2) Kaynaklar (ders notları, PDF/sunum) — büyük bulgu

YBS 2023 (Vahap Tecim'in dersi) kaynak MIME dağılımı:

```
pdf: 15 · sunum(pptx): 7 · video(mp4): 8 · png/jpg: 33 · docx: 4
zip: 1 · C kaynak(.ino/.c): 4 · exe: 2 · dış-link(url): 16 · klasör: 10
```

- JSON alanları (sırayla kullanışlılar): `title, type(mime), size, modifiedDate, author,
  url, description, hidden, visible,Quota, usage`.
- İndirme kalıbı: `https://online.deu.edu.tr/access/content/group/{siteId}/...`
  — oturum çereğiyle **birebir indirilebilir** (V2 test: `Arduino2.pdf`,
  997.564 bayt, HTTP 200, `application/pdf`, `%PDF-` imzası, Content-Length birebir).
- **Ayna entegrasyon modları (değerlendirme):**
  - **(a) P1 — "Son Eklenen Ders Malzemesi" kartı:** `modifiedDate`
    alanına göre en yeni 3-5 dosya → aynada *isim + ders + tarih*" göster, indir
    edilmez. (ör. "Arduino2.pdf · YBS 2023 · 02 Kas"). Hoca not attığında anında görünür.
  - **(b) P2 — Köprü indirme servisi (telefon paneli):** bridge'e
    `/api/sakai/download?url=...` proxy ucu → telefonda ders notu tek dokunuşla açılır.
    URL doğrulaması: sadece `/access/content/group/` öneki; şifre-korumalı değil,
    panelin QR çereziyle korunur; aynada GÖSTERİLMEZ.
  - **(c) — Otomatik yedekleme:** tüm kaynakları `~/ayna-kaynaklar/` gibi bir klasöre
    senkronize etmek → mümkün ama disk baskısı var; sadece isterse.
- **Kara liste (V2 için netleşti):** aynada PDF/sunum GÖRÜNTELLENDIRMESİ yok —
  ayna bir bildirim cihazıdır. `(b)` modu zaten "telefonda bakmak" ihtiyacını karşılar.

## V2.3) Duyuru örneği (canlı yakalanan, tipik içerik)

```
Ders   : YBS 3017
Baslk  : "YBS3017 VİZE"
Gövde  : "VİZE: 05 KASIM 2026 PERŞEMBE SAAT: 14:45 B1-B2 AMFİ
          HANGİ AMFİDE SINAVA GİRECEĞİNİZİ WEB'DEN KONTROL EDİN..."
Yazar  : ÇİĞDEM TARHAN | createdOn: epoch-ms (1793435418053)
Ek alan: attachments[] (varsa ek dosyaları da listede geliyor)
```
**Sonuç:** duyuru akışı zaten aynada (bu gece canlandı) — bu örnek türün
kalitesini doğruluyor (sınav salonu bilgisi aynada değerli).

## V2.4) Takvim en az bir "haftalıl ders" esaslı

`calendar_collection[]` → `type: Meeting`, `firstTime: {display: "23 Eyl 2026 13:00", epochSecond}`.
YBS 2023 → 19 haftalık ders takvimi; YBS 3017 → 9 öğüt.
**Ayna değeri (P2):** "Hafta N · YBS 2013" etiketiyle dersin KAÇINCI haftası
olduğu başlıkta gösterilebilir; ayrıca ödev/quiz takvim etkinlikleri buradan gelir.

## V2.5) Ödev ucu da netleşti

`/direct/assignment/site/{id}.json` → `assignment_collection[]`:
`title, openTime, dueTime, status (CLOSED/OPEN)`. YBS 1001'de 6 kapanmış ödev
(yüklem tamamlanmış) sağlıklı listelendi. Aynadaki mevcut ödev modülüne
takviye olarak kullanılabilir.

## V2.6) DEBİS ikinci tur

- **ssomesaj:** 72.9 KB sunucu-taraflı HTML; "Okunmamış Mesajlar N" HTML'e basılı
  (kazıma kolay, JS gerekmez). (İç rota JS-yönlendirmeli, `gelen.php` gibi bir uç yok —
  ama aynada yalnız sayı rozeti gerekiyor zaten.)
- **Belge Talebi:** yazma-odaklı → **kara liste** (V1 ile aynı).
- **DEÜ genel duyuruları (`www.deu.edu.tr/tum-duyurular`):** sayfa linkleri JS ile
  istihsal ediyor (raw HTML'de `/duyuru/` href'i yok) → ayna için parse edilmesi
  headless gerektirir veya başka bir JSON kaynağı bulunmalı → **P2'de duruyor.**

## V2.7) Oturum otomasyonu — kullanıcının istediği mimari

```
60 SANİYELİK SAGLIK DÖNGÜSÜ (ayna servisinde arka plan görevi):
  GET /direct/site.json
  ├─ collection > 0      → oturum sağlıklı (hiçbir şey yapma)
  └─ boş / 403 / hata    → OTOMATIK YENIDEN GIRIS:
        POST /portal/xlogin   (eid=2024469135@ogr.deu.edu.tr, pw=creds)
        ~200 + SAKAI2SESSIONID döndüyse:
             data/sakai_session.json güncelle
             [Sakai-Msg] log: "oturum 60 sn içersinde yenilendi"
        başarısızsa: 5 dk sonra tekrar dene (hesap-kilidi koruması)
```
**Tasarım gerekçeleri:**
- Login ucu **bu gece kanıtlandı** (`POST /portal/xlogin`, alanlar `eid`+`pw`,
  eid biçimi `<öğrenci_no>@ogr.deu.edu.tr`) — dolayısıyla otomasyon sıfır riskle
  uygulanabilir.
- Edebilgi saklama: `data/.sakai_creds.json` (mod 600, yalnız ayna kullanıcısı;
  README'de belirtilir, `.gitignore`'da). Alternatif: creds YOKSA mekanizma
  kapalı kalır, mobil panel (QR) üzerinden elle giriş akışı çalışmaya devam eder.
- 1 dakikalık teyit ucuz: tek site.json GET (XHR gibi küçük, DEÜ tarafına hafif);
  usersüfresi asla loglanmaz, yalnız "yenilendi" olayı yazılır.
- DEBİS oturumuun da aynısı Keycloak SSO zinciriyle yapılabilir (kullanıcı adı +
  şifre ile debis.deu.edu.tr Keycloak form'u — V1'de zinciri doğrulandığı için.
  Öncelik iki ucun da tek `.deu_creds` dosyasından beslenmesi).

## V2.8) ogrmail — kullanıcı notuyla raf

> "ogrmail'e mail gelmiyor zaten" → teknomik değer düşük; além P3 altına
> indirilir. Depolanan tasarım (login + `_task=mail` list kazıma) raporda durur;
> servis canlanıp gerçekten mail akmaya başlarsa tek-tur test yeter.

## V2.9) Güncellenmiş yol haritası

| Öncelik | Aday | Durum |
|---|---|---|
| **P0** | Sakai mesaj/duyuru havuzu + otomatik oturum yenileme (60 sn) | tasarım hazır, uygulama jazzgılı |
| **P1** | **Kaynaklar "son eklenen ders notu" kartı** (modifiedDate bazlı, isim+ders+tarih) | **eklendi (V2.2a)** |
| P1 | DEBİS Mesajlaşma okunmamış rozeti (`ssomesaj`) | V1'deki gibi |
| P1 | DEYSİS ders-bazlı devamlılık / canlı görünüm | V1'deki gibi |
| P2 | Köprüdern notu indirme proxy (telefon paneli) | V2.2(b) taslak |
| P2 | "Hafta N" bilgisi + ödev takvim etkinlikleri | V2.4 doğrulandı |
| P2 | Katkı payı mantıksal rozeti; DEÜ genel duyurular (JS-render, çözüm gerek) | V1 + V2.6 |
| P3 | ogrmail (raf) | Not Bakan sonra yeniden değerlendir |
| 🔴 | Aynada PDF görüntüleme, parasal veriler, yazma arayüzleri, mail gövdesi, dosya listesi tam metni | kara liste (aynı) |


## Güncelleme (8 Kasım 2026) — Yapıldı

- **Ders kaynakları toplu indirme (TO-DO tamamlandı):** Mobil panelde yeni
  "Kaynaklar" sekmesi — Sakai Content API'den ders başına dosya listesi
  (ad/tür/boyut/gerçek tarih), tek seçim veya "tümünü seç", seçilenleri
  tek ZIP olarak indirme (Rust: token'lı `POST /api/sakai/resources/download`,
  SSRF kilidi: yalnız `online.deu.edu.tr/access/content/` adresleri, dosya
  150 MB / toplam 600 MB sınır, çakışan adlar numaralanır).
- **ogrmail entegrasyonu (bekleme -> tamamlandı):** Öğrenci IMAP'ı kapalı
  olduğu için Roundcube üzerinden: CSRF `_token` ile login → `_remote=1`
  list AJAX → `add_message_row` JSON ayrıştırma (kendi yazdığım küme-
  parantez eşleyici). React/Rust `GET /api/mail/latest` + Socket.IO
  `FETCH_MAIL_DATA` → `MAIL_DATA`; panel kartı + aynada MMM-DEU-Mail modülü.
  Gövde asla çekilmez; kullanıcı adı DEBİS ad-soyaddan türetilir
  (metin.selayet@ogr.deu.edu.tr), şifre chmod 600 creds dosyasından.
  Not: ogrmail TLS sertifikası geçersiz — okuma istemcisi için
  `danger_accept_invalid_certs` kabul edildi (kurum içi zincir).


## Güncelleme (8 Kasım 2026, akşam) — İkinci tur

- **Ders İçerikleri (Lesson Builder) desteği tamamlandı:** eski `tool/...`
  href kazıması portalın JS çerçevesine geçince kör kalmıştı (öğe 0).
  Yeni iz: `sitePages` → sayfa 302 yönlendirmesinden tool yerleşimi →
  `/portal/tool/{id}/` + `PagePicker?source=summary` alt sayfaları →
  `access/lessonbuilder/item/...` bağlantıları. Canlı ders kayıtları
  (Finland vision 2030.mp4, RaspberryPi dersleri vb.) artık listede;
  Kaynak İzleyici'nin KAYNAK kartı LB eklemelerini de yakalar.
- **İndirme merkezi disk-akışlı ZIP'e geçti:** RAM yerine /tmp birikimi;
  dosya başına 500 MB / toplam 1 GB sınır (MP4 kayıtlar için), aşanlar
  ZIP içindeki ATLANANLAR.txt'e yazılır. ZIP adları URL kalıntısı değil,
  öge başlıklarından (url→başlık haritası, ;jsessionid temizliği).
  Ölçüm: 2 doküman + 51 MB canlı kayıt = 53.8 MB ZIP / 24-32 sn, RAM sabit.
- **Google Takvim telefondan bağlanır:** panel Kaynaklar sekmesinde
  "GOOGLE TAKVİM BAĞLANTISI" kartı — iCal gizli adresini yapıştır →
  köprü adresi gerçekten VCALENDAR yayınlayıyor mu diye doğrular (15 sn,
  kötü adrese 400), `data/.calendar_url.json`'a yazar, CALENDAR_SYNC
  yayınlar; ICS çekimi artık 2 dk TTL önbellekli. Bağlantıyı kopar da
  yapılabilir. (Doğrulama: kamu iCal akışıyla bağlan/kopar test edildi.)
- **Mail modülü İİBF kolonu stiline taşındı:** `top_bar` → `top_left`,
  İİBF'nin altında; aynı kompakt dil (üstbilgi/etiket/opaklıklar), iki
  temada da nötr beyaz opaklık paleti. Okunmamışlarda İİBF "bright"
  vurgusu kullanılır.
