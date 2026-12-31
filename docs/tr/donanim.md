# Donanım ve Kablolama

[English](../en/hardware.md)

`ayna-rs`; **Raspberry Pi 4B**, çift yönlü ayna filmi arkasında yeniden değerlendirilen bir monitör, dört çevresel/etkileşim sensörü ve isteğe bağlı RC-5 GPIO IR alıcı etrafında kurgulanmıştır.

## Kasa katmanları (önden arkaya)

![Kasa katmanları: önden arkaya yerleşim](../assets/enclosure-layers.png)

1. Mat siyah ön çerçeve folyosu
2. Fotoblok ön maske (`5 mm`)
3. Çift yönlü ayna filmi
4. Cam panel
5. Monitör LCD paneli
6. Arka gövde, köşe takozları ve elektronik taşıyıcı

## Sensörlerin kasa üzerindeki yerleşimi

![Sensörlerin ön çerçeve ve sağ yan yüzeydeki konumu](../assets/sensor-placement.png)

- **Üst ön çerçeve:** `APDS-9960` jest sensörü (`5 mm` fotobloğun altına gömülü)
- **Alt ön çerçeve:** `HC-SR501` PIR hareket sensörü kubbesi
- **Sağ yan yüzey (ön):** `DHT22` sıcaklık ve nem sensörü
- **Sağ yan yüzey (arka):** `LDR` (`LM393` karşılaştırıcı modülü) ortam ışığı sensörü

![APDS-9960 üst çerçeve yan kesiti](../assets/apds-cross-section.png)

## 40 pin GPIO başlık haritası

![Raspberry Pi 4B 40 pin GPIO düzeni](../assets/gpio-pinout.png)

![Raspberry Pi 4B veri hatları](../assets/data-lines.png)

| Sensör | Hat | Fiziksel Pin | BCM GPIO | Arayüz | Not |
| :--- | :--- | ---: | :--- | :--- | :--- |
| **APDS-9960** (Jest) | `SDA` | Pin 3 | `GPIO2` | I²C-1 (`0x39`) | Donanımsal jest FIFO; `INT` bağlı değil |
| **APDS-9960** (Jest) | `SCL` | Pin 5 | `GPIO3` | I²C-1 (`0x39`) | Kararlılık için LED boost %100 ile sınırlı |
| **APDS-9960** (Jest) | `VCC`, `VL` | Pin 17 | `3.3 V` | Besleme | Mantık ve IR LED beslemesi lehimli Y-ek ile birleştirildi |
| **DHT22** (Sıcaklık/Nem) | `OUT` / `DATA` | Pin 7 | `GPIO4` | Tek tel | En az `>= 2 sn` okuma aralığı gerekir (`5 sn`'de bir okunur) |
| **DHT22** (Sıcaklık/Nem) | `VCC` | Pin 1 | `3.3 V` | Besleme | LDR ile ortak hat |
| **LDR** (`LM393` modülü) | `DO` | Pin 11 | `GPIO17` | Dijital giriş | `1` = karanlık, `0` = aydınlık (eşik potansiyometre ile ayarlanır) |
| **LDR** (`LM393` modülü) | `VCC` | Pin 1 | `3.3 V` | Besleme | DHT22 ile ortak hat |
| **PIR** (`HC-SR501`) | `OUT` | Pin 16 | `GPIO23` | Dijital giriş | `3.3 V` lojik çıkış; `20 Hz` örnekleme |
| **PIR** (`HC-SR501`) | `VCC` | Pin 2 | `5 V` | Besleme | Bağımsız 5 V hattı |
| **Soğutucu fan** | `+` / `−` | Pin 4 / Pin 6 | `5 V` / `GND` | Besleme | Soğutucu kasa üstünde sürekli soğutma |
| **Ortak toprak** | `GND` | Pin 34 (×3), Pin 30 (×1) | `GND` | Toprak | 4 sensörün ortak dönüş hattı |

## Sensör bazlı jumper bağlantıları

![LDR, DHT22, PIR ve APDS-9960 jumper bağlantıları](../assets/sensor-wiring.png)

> Klon modüllerde pin sırası değişebileceği için her zaman modül üzerindeki baskılı etiketleri kontrol edin.

## Besleme / toprak ekleri ve lehim noktaları

Raspberry Pi 4B sınırlı sayıda `3.3 V` ve `GND` pini sunduğu için ortak hatlar lehimli ek ve makaronla birleştirilir:

![3.3V ve GND ortak hatlarının lehim noktaları](../assets/power-ground-splicing.png)

- **Pin 1 (`3.3 V`)** → lehimli Y-ek → `DHT22 VCC` + `LDR VCC`
- **Pin 17 (`3.3 V`)** → lehimli Y-ek → `APDS-9960 VCC` + `APDS-9960 VL`
- **Pin 2 (`5 V`)** → tek hat → `PIR VCC`
- **Pin 34 (`GND`)** → lehimli 3'lü ek → 3 sensör toprağı
- **Pin 30 (`GND`)** → tek hat → 4. sensör toprağı

## Arka montaj ve kablo güzergâhı

![Monitörün köşe takozları ve kablo bağıyla arkadan sabitlenmesi](../assets/rear-mounting.png)

![Arka görünüm ve dört sensörün kablo yolları](../assets/rear-cable-routing.png)

## Sensör okuma mimarisi

| Sensör | Rust İkilisi | Python Betiği | Örnekleme ve filtreleme | Köprü uç noktası |
| :--- | :--- | :--- | :--- | :--- |
| **PIR (`HC-SR501`)** | `r_pir` | `sensors/pir.py` | `20 Hz` (`50 ms`), `30 sn` boşta uyku; köprüden gelen `suppressed` / `retry_in_sec` cevabına uyar | `POST /api/config/mirror` |
| **LDR (`LM393`)** | `r_ldr` | `sensors/ldr.py` | `1 Hz`, son 5 örneğin çoğunluk oylaması (`>= 3` karanlık → `%50`); `autoBrightness=false` iken pas geçilir | `POST /api/config/mirror` |
| **DHT22** | `r_dht22` | `sensors/dht22.py` | `5 sn`'de bir, `/tmp/ayna_dht22.json` dosyasına atomik yazım ve hata sonrası geri çekilme | `POST /api/sensor/temperature` |
| **APDS-9960** | `r_apds9960` | `sensors/apds9960.py` | `50 ms` FIFO yoklama, `500 ms` debounce, 3 ardışık I²C hatasında otomatik yeniden başlatma | `POST /api/mirror/remote-action` |
