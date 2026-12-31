# Hardware & Wiring

[Türkçe](../tr/donanim.md)

`ayna-rs` is designed around a **Raspberry Pi 4B**, a repurposed monitor behind two-way mirror film, four environmental/interaction sensors, and an optional RC-5 GPIO IR receiver.

## Enclosure Layers (Front to Back)

![Enclosure layers from front matte film to rear chassis](../assets/enclosure-layers.png)

1. Matte black front bezel vinyl film
2. Foam-board front mask (`5 mm`)
3. Two-way mirror film
4. Glass panel
5. Monitor LCD panel
6. Rear frame, corner blocks, and electronics carrier

## Physical Sensor Placement

![Sensor placement on front bezel and right side panel](../assets/sensor-placement.png)

- **Top front bezel:** `APDS-9960` gesture sensor (recessed beneath the `5 mm` foam board)
- **Bottom front bezel:** `HC-SR501` PIR motion sensor dome
- **Right side panel (front):** `DHT22` temperature & humidity sensor behind vent cutouts
- **Right side panel (rear):** `LDR` (`LM393` comparator module) ambient light sensor

![APDS-9960 upper bezel side cross-section](../assets/apds-cross-section.png)

## 40-Pin GPIO Header Map

![Raspberry Pi 4B 40-pin GPIO layout](../assets/gpio-pinout.png)

![Data signal lines from Raspberry Pi 4B GPIO header to sensors](../assets/data-lines.png)

| Sensor | Signal / Rail | Physical Pin | BCM GPIO | Interface | Notes |
| :--- | :--- | ---: | :--- | :--- | :--- |
| **APDS-9960** (Gesture) | `SDA` | Pin 3 | `GPIO2` | I²C-1 (`0x39`) | Hardware gesture FIFO; `INT` not connected |
| **APDS-9960** (Gesture) | `SCL` | Pin 5 | `GPIO3` | I²C-1 (`0x39`) | LED boost capped at 100% for stability |
| **APDS-9960** (Gesture) | `VCC`, `VL` | Pin 17 | `3.3 V` | Power | Spliced together to feed both logic and IR LED |
| **DHT22** (Temp/Humidity) | `OUT` / `DATA` | Pin 7 | `GPIO4` | Single-wire | Requires `>= 2 s` minimum interval (polled every `5 s`) |
| **DHT22** (Temp/Humidity) | `VCC` | Pin 1 | `3.3 V` | Power | Shared rail with LDR |
| **LDR** (`LM393` module) | `DO` | Pin 11 | `GPIO17` | Digital input | `1` = dark, `0` = bright (threshold tuned via onboard pot) |
| **LDR** (`LM393` module) | `VCC` | Pin 1 | `3.3 V` | Power | Shared rail with DHT22 |
| **PIR** (`HC-SR501`) | `OUT` | Pin 16 | `GPIO23` | Digital input | `3.3 V` logic output; sampled at `20 Hz` |
| **PIR** (`HC-SR501`) | `VCC` | Pin 2 | `5 V` | Power | Dedicated 5 V feed |
| **Cooling Fan** | `+` / `−` | Pin 4 / Pin 6 | `5 V` / `GND` | Power | Continuous cooling on heatsink case |
| **Shared Ground** | `GND` | Pin 34 (×3), Pin 30 (×1) | `GND` | Ground | Common return for all 4 sensors |

## Individual Sensor Jumper Wiring

![Individual jumper wiring for LDR, DHT22, PIR, and APDS-9960](../assets/sensor-wiring.png)

> Always verify silkscreen pin labels on your specific breakout boards — pin ordering varies across third-party clones.

## Power / Ground Splicing & Soldering

Because the Raspberry Pi 4B exposes only two `3.3 V` pins and limited `GND` pins, shared rails are joined with soldered splices and heat-shrink tubing:

![Soldered splice points for shared 3.3V and GND rails](../assets/power-ground-splicing.png)

- **Pin 1 (`3.3 V`)** → soldered Y-splice → `DHT22 VCC` + `LDR VCC`
- **Pin 17 (`3.3 V`)** → soldered Y-splice → `APDS-9960 VCC` + `APDS-9960 VL`
- **Pin 2 (`5 V`)** → direct lead → `PIR VCC`
- **Pin 34 (`GND`)** → soldered 3-way splice → 3 sensor grounds
- **Pin 30 (`GND`)** → direct lead → 4th sensor ground

## Rear Mounting & Cable Routing

![Rear monitor mounting with corner blocks and zip ties](../assets/rear-mounting.png)

![Rear view cable routing paths for all four sensors](../assets/rear-cable-routing.png)

## Sensor Acquisition Details

| Sensor | Rust Binary | Python Script | Sampling & Filtering | Bridge Endpoint |
| :--- | :--- | :--- | :--- | :--- |
| **PIR (`HC-SR501`)** | `r_pir` | `sensors/pir.py` | `20 Hz` (`50 ms`), `30 s` idle sleep timeout, respects bridge `suppressed` / `retry_in_sec` | `POST /api/config/mirror` |
| **LDR (`LM393`)** | `r_ldr` | `sensors/ldr.py` | `1 Hz`, 5-sample majority vote (`>= 3` dark → `50%` brightness); skipped when `autoBrightness` is `false` | `POST /api/config/mirror` |
| **DHT22** | `r_dht22` | `sensors/dht22.py` | Every `5 s`, atomic write to `/tmp/ayna_dht22.json`, retry backoff on timing errors | `POST /api/sensor/temperature` |
| **APDS-9960** | `r_apds9960` | `sensors/apds9960.py` | `50 ms` FIFO poll, `500 ms` debounce, auto-reinit after 3 consecutive I²C errors | `POST /api/mirror/remote-action` |
