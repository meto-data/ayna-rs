// r_dht22 — DHT22 sıcaklık ve bağıl nem sensörünün Rust okuyucusu.
//
// sensors/dht22.py ile birebir aynı davranır: aynı uç noktalara POST atar,
// aynı durum dosyasına yazar, aynı log satırlarını basar. Tek fark okuma
// döngüsünün yorumcusuz Rust'ta çalışması.
//
// Donanım: DHT22 (AM2302), veri ucu BCM GPIO4 üzerinde.
// İletişim tek telli (one-wire), zamanlama kritik:
//   1. Biz hattı 2 ms LOW çekeriz (sensörü uyandıran başlangıç sinyali).
//   2. Sensör yanıtı verir: 80 µs LOW + 80 µs HIGH.
//   3. Ardından 40 bit gelir. Her bit 50 µs LOW ile başlar; HIGH süresi
//      bitin değerini belirler: ~26 µs HIGH = 0, ~70 µs HIGH = 1.
//   4. 40 bit = 5 bayt: nem üst, nem alt, sıcaklık üst, sıcaklık alt,
//      sağlama toplamı. Nem ve sıcaklık 10 katı olarak gelir (217 = 21,7°C).
//      Sıcaklık üst baytının en yüksek biti negatif işarettir.
//
use rppal::gpio::{Bias, Gpio, IoPin, Mode};
use serde_json::json;
use std::error::Error;
use std::fs;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;

// Köprünün dinlediği uç noktalar — Python dosyasındakiyle aynı.
const BRIDGE_URL: &str = "http://127.0.0.1:5050/api/sensor/temperature";
const DEV_LOG_URL: &str = "http://127.0.0.1:5050/api/dev/sensor-log";
const STATE_FILE: &str = "/tmp/ayna_dht22.json";
const READ_INTERVAL_SEC: u64 = 5;
const PIN_BCM: u8 = 4;

// Sensörün veri treni toplam ~5 ms sürer; 10 ms içinde bitmezse okuma başarısız sayılır.
const READ_DEADLINE: Duration = Duration::from_millis(10);
// Bir bitin HIGH süresi bu eşiği geçerse 1, geçmezse 0 kabul edilir.
// 0 biti ~26-28 µs, 1 biti ~70 µs HIGH kalır; eşik ikisinin ortası.
const BIT_THRESHOLD_US: u64 = 50;

// Geliştirme günlüğü: sensör olaylarını köprünün /api/dev/sensor-log ucuna
// yazar. Köprüye ulaşamazsa sessizce atlanır (Python'daki try/except ile aynı).
fn push_dev_log(level: &str, message: &str, state: serde_json::Value) {
    let _ = ureq::post(DEV_LOG_URL)
        .timeout(Duration::from_millis(800))
        .send_json(json!({
            "sensor": "dht22",
            "level": level,
            "message": message,
            "state": state,
        }));
}

// Hattı sadece başlangıç darbesinde sür. Yanıt sırasında pull-up açık kalır.
fn read_dht22(pin: &mut IoPin) -> Result<(f32, f32), String> {
    pin.set_low();
    pin.set_mode(Mode::Output);
    sleep(Duration::from_millis(2));
    let mut times = [0u64; 84];
    let start = Instant::now();
    pin.set_mode(Mode::Input);
    let mut level = false;
    for (i, edge) in times.iter_mut().enumerate() {
        while pin.is_high() == level {
            if start.elapsed() > READ_DEADLINE {
                return Err(format!("Eksik geçiş: {i}/84"));
            }
        }
        *edge = start.elapsed().as_micros() as u64;
        level = !level;
    }
    // Başlangıç yükselişi, yanıt LOW ve HIGH, ardından 40 veri darbesi.
    decode(times[3..].try_into().unwrap())
}

fn decode(edges: &[u64; 81]) -> Result<(f32, f32), String> {
    let mut bytes = [0u8; 5];
    for (i, pair) in edges[1..].as_chunks::<2>().0.iter().enumerate() {
        let high = pair[1].saturating_sub(pair[0]);
        if !(10..=110).contains(&high) {
            return Err("Geçersiz darbe".into());
        }
        if high > BIT_THRESHOLD_US {
            bytes[i / 8] |= 1 << (7 - i % 8);
        }
    }
    // 5) Sağlama: ilk 4 baytın toplamı (mod 256) 5. bayta eşit olmalı.
    let checksum = bytes[0]
        .wrapping_add(bytes[1])
        .wrapping_add(bytes[2])
        .wrapping_add(bytes[3]);
    if checksum != bytes[4] {
        return Err("sağlama uyuşmazlığı".into());
    }

    // 6) Değerler 10 katı olarak gelir; sıcaklığın işaret biti 15. bittir.
    let humidity = (((bytes[0] as u16) << 8) | bytes[1] as u16) as f32 / 10.0;
    let raw_temp = (((bytes[2] & 0x7f) as u16) << 8) | bytes[3] as u16;
    let mut temperature = raw_temp as f32 / 10.0;
    if bytes[2] & 0x80 != 0 {
        temperature = -temperature;
    }
    if humidity > 100.0 || !(-40.0..=80.0).contains(&temperature) {
        return Err("Ölçüm sınır dışında".into());
    }
    Ok((temperature, humidity))
}

fn round1(v: f32) -> f64 {
    ((v as f64) * 10.0).round() / 10.0
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut pin = Gpio::new()?.get(PIN_BCM)?.into_io(Mode::Input);
    pin.set_bias(Bias::PullUp);
    sleep(Duration::from_millis(150));
    println!("[DHT22] GPIO4 üzerinden başlatıldı...");
    push_dev_log(
        "info",
        "GPIO4 üzerinden başlatıldı",
        json!({"pin": "GPIO4", "status": "INIT"}),
    );

    loop {
        match read_dht22(&mut pin) {
            Ok((temp, hum)) => {
                let payload = json!({
                    "status": "OK",
                    "temperature": round1(temp),
                    "humidity": round1(hum),
                    "unit": "°C",
                    "pin": "GPIO4",
                    "model": "DHT22",
                });

                // Durum dosyasına önce geçici dosyaya yazıp adını değiştirerek
                // yazıyoruz: yarım kalan JSON okuyamaz kimse (Python'dakiyle aynı).
                let tmp = format!("{}.{}.tmp", STATE_FILE, std::process::id());
                let saved = fs::File::create_new(&tmp).and_then(|mut file| {
                    use std::io::Write;
                    file.write_all(payload.to_string().as_bytes())?;
                    fs::rename(&tmp, STATE_FILE)
                });
                if let Err(err) = saved {
                    eprintln!("DHT22 yedek dosyası yazılamadı: {err}");
                    let _ = fs::remove_file(&tmp);
                }

                let _ = ureq::post(BRIDGE_URL)
                    .timeout(Duration::from_secs(2))
                    .send_json(payload.clone());

                let msg = format!("{:.1}°C | %{:.1} nem", round1(temp), round1(hum));
                println!("[DHT22] {}", msg);
                push_dev_log("ok", &msg, payload);
            }
            Err(err) => {
                let msg = format!("Geçici okuma hatası: {}", err);
                println!("[DHT22] {}", msg);
                push_dev_log(
                    "warn",
                    &msg,
                    json!({"pin": "GPIO4", "status": "RETRY", "error": err.to_string()}),
                );
                // Geçersiz veriyi yayınlama. Sensöre yeniden ölçüm için süre bırak.
                sleep(Duration::from_millis(2500));
                continue;
            }
        }
        sleep(Duration::from_secs(READ_INTERVAL_SEC));
    }
}

#[test]
fn negative_temperature_and_checksum() {
    let mut edges = [0; 81];
    let bytes = [2u8, 88, 128, 35, 253];
    for i in 0..40 {
        edges[i * 2 + 1] = edges[i * 2] + 50;
        edges[i * 2 + 2] = edges[i * 2 + 1]
            + if bytes[i / 8] & (1 << (7 - i % 8)) != 0 {
                70
            } else {
                27
            };
    }
    assert_eq!(decode(&edges).unwrap(), (-3.5, 60.0));
    edges[80] -= 43;
    assert!(decode(&edges).is_err());
}
