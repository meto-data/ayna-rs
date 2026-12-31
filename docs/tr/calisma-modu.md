# Çalışma Modu ve IR Kumanda

[English](../en/study-mode.md)

`/study` ekranı, akıllı aynayı RC-5 kızılötesi kumandayla (veya klavye/fareyle) yönetilen sakin, kenarlıksız ve TV odaklı bir çalışma/ayarlar konsoluna dönüştürür. Not ve soru paketi `data/study/` içine aktarıldıktan sonra Raspberry Pi üzerinde **tamamen çevrimdışı** çalışır.

## Temel özellikler

- **Üçlü merkez:** `Modüller` (Testler), `Ders Notları` ve `Ayarlar` (mobil panelle atomik eşlenen ayna ayarları).
- **Kaldığın yerden devam:** Bir test açıldığında güncel geçmiş çekilir, kayıtlı cevaplar ve tüm açıklamalar geri yüklenir ve doğrudan ilk boş soruya atlanır (test bittiyse inceleme için 1. sorudan başlar).
- **Tekil son-cevap SQLite analizi ve örümcek ağı:** `data/study-history.sqlite3` tüm denemeleri saklarken `GET /api/study/history` modül istatistiklerini, yanlış listesini ve SVG örümcek ağı grafiğini yalnızca her sorunun **son cevabından** hesaplar. Tekrar çözülen doğru sorular `wrong` ve `review_count` sayısından temizce düşer.
- **Tüm şıklarda satır içi açıklama:** Cevap verildiğinde `A–E` şıklarının tamamının altında açıklamalar açılır; soru ve şık punto boyutu küçülmez.
- **Bağlama duyarlı sıfırlama (`0x122` / `Delete`):** `IR_RESET` veya `Delete` basıldığında varsayılan odağı **İptal** olan sakin bir onay penceresi açılır:
  - Test satırında, test içindeyken veya not sonundaki odaklanmış `MODÜLLERDE ÇÖZ` kartında → **yalnızca o testi** sıfırlar.
  - Modül satırında, `Yanlışlarımı Tekrar Çöz` / `Bu Dersin Verilerini Sıfırla` satırında veya tekrar testindeyken → **o modülü** sıfırlar.
  - `Ayarlar` içindeki genel sıfırlama da aynı onay penceresini kullanır.
- **Test ve okuyucu tipografi kontrolleri:** `VOL+` / `VOL-` test içinde yazı boyutunu (`%75–%150`), okuyucuda ise (`%75–%200`) ölçekler. `CH+` / `CH-` okuyucu sütun genişliğini (`%50–%100`) değiştirir.
- **Etkileşimli `[[wikilink]]` ve Mermaid SVG'leri:** Okuyucuda `◄` / `►` yalnızca o an ekranda görünen linkler (ve görünür not sonu test kartları) arasında gezer; `OK` ilgili bağlantının yanında opak, metinle aynı puntoda ve yumuşak kaydırmalı tooltip açar. Mermaid diyagramları 4 temaya (`deu_black`, `deu_green`, `deu_light`, `sync`) `--pele-*` değişkenleriyle uyum sağlar.
- **Not ↔ Test eşleştirmesi (`MODÜLLERDE ÇÖZ`):** `tools/link-notes-tests.py`, `data/study/note-test-map.json` üzerinden konu testlerini doğrudan eşleştiği notun başlığıyla eşitler (`deneme` testleri ayrı kalır). Nottan açılan testte `BACK` basınca notun kaldığın kaydırma konumuna dönülür.

## IR kumanda tuş haritası (`config/ir/ayna_rc5.toml`)

| RC-5 Kodu | Linux Tuşu | Eylem | Menü / Listeler | Okuyucu | Test |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `0x114` / `0x113` | `KEY_UP` / `KEY_DOWN` | `IR_UP` / `IR_DOWN` | Odağı taşı | Yumuşak kaydır (`0.325×`); en altta test kartına odaklan | Şık seç / açıklamaları kaydır |
| `0x115` / `0x116` | `KEY_LEFT` / `KEY_RIGHT` | `IR_LEFT` / `IR_RIGHT` | Kart / `Vize`↔`Final` / ayar değeri | Görünür wikilink & test kartları arasında gez | Önceki / sonraki soru |
| `0x135` | `KEY_ENTER` | `IR_OK` | Aç / onayla | Tooltip aç / bağlı testi başlat | Şıkkı onayla / sonraki soru |
| `0x10a` | `KEY_BACK` | `IR_BACK` | Geri dön | Tooltip kapat / not listesine dön | `Test Seç`'e veya açılan nota dön |
| `0x125` | `KEY_ESC` | `IR_EXIT` | Aynaya dön | Aynaya dön | Aynaya dön |
| `0x130` | `KEY_M` | `IR_MENU` | Menüyü aç/kapat | Menüyü aç | Menüyü aç |
| `0x110` / `0x111` | `KEY_VOLUMEUP` / `KEY_VOLUMEDOWN` | `IR_VOL_UP` / `IR_VOL_DOWN` | — | Yazı boyutu (`%75–%200`) | Yazı boyutu (`%75–%150`) |
| `0x120` / `0x121` | `KEY_PAGEUP` / `KEY_PAGEDOWN` | `IR_CH_UP` / `IR_CH_DOWN` | — | Sütun genişliği (`%50–%100`) | Açıklamaları kaydır |
| `0x101`–`0x105` | `KEY_1`–`KEY_5` | `IR_PICK` (`A–E`) | — | — | `A–E` şıkkını doğrudan işaretle |
| `0x122` | `KEY_DELETE` | `IR_RESET` | Odaklanan test/modül için onay kutusu | Odaklanan test kartı için onay kutusu | Aktif test/modül için onay kutusu |

## Not ve soru bankası dışa aktarma

Kişisel ders içeriği (`data/study/`) Git dışında tutulur. Yerel paket üretmek için:

```bash
python3 tools/export-tests.py /yol/test-bankasi data/study
python3 tools/export-notes.py /yol/content/0-ybs-notlari /yol/public/0-ybs-notlari data/study
python3 tools/link-notes-tests.py data/study
```

- `export-notes.py`, önceden işlenmiş Mermaid SVG'lerini korur, görselleri `data/study/media/` altında WebP/SVG'ye çıkarır, harici wikilink hedeflerini `data/study/refs/` altına yazar ve temizliği `note-\d+\.json` ile sınırlayarak `note-test-map.json` dosyasını korur.
- `export-tests.py` ve `export-notes.py`, `note-test-map.json` mevcutsa `link-notes-tests.py` betiğini otomatik çalıştırır.
- Soru kimlikleri deterministik SHA-256 özetidir; yeniden aktarımlarda `data/study-history.sqlite3` geçmişi bozulmaz.
