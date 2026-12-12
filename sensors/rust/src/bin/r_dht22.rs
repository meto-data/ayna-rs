// r_dht22 — DHT22 sıcaklık ve bağıl nem sensörünün Rust okuyucusu.
//
// sensors/dht22.py ile birebir aynı davranır: aynı uç noktalara POST atar,
// aynı durum dosyasına yazar, aynı log satırlarını basar. Tek fark okuma
// döngüsünün yorumcusuz Rust'ta çalışması.
//
// Donanım: DHT22 (AM2302), veri ucu BCM GPIO4 üzerinde.
// İletişim tek telli (one-wire), zamanlama kritik:
//   1. Biz hattı 1 ms LOW çekeriz (sensörü uyandıran başlangıç sinyali).
//   2. Sensör yanıtı verir: 80 µs LOW + 80 µs HIGH.
//   3. Ardından 40 bit gelir. Her bit 50 µs LOW ile başlar; HIGH süresi
//      bitin değerini belirler: ~26 µs HIGH = 0, ~70 µs HIGH = 1.
//   4. 40 bit = 5 bayt: nem üst, nem alt, sıcaklık üst, sıcaklık alt,
//      sağlama toplamı. Nem ve sıcaklık 10 katı olarak gelir (217 = 21,7°C).
//      Sıcaklık üst baytının en yüksek biti negatif işarettir.
//
// Python tarafında adafruit_dht kütüphanesi (use_pulseio=False) bu işi
// saf Python'da meşgul döngüyle yapıyordu; burada aynı protokol, daha yalın
// bir döngüyle uygulanıyor. Okuma hataları (zamanlama seğirmesi) sağlama
// toplamı ile yakalanır ve bir sonraki çevrimde yeniden denenir.

use rppal::gpio::Gpio;
use serde_json::json;
use std::error::Error;
use std::fs;
use std::thread::sleep;
use std::time::{Duration, Instant};

// Köprünün dinlediği uç noktalar — Python dosyasındakiyle aynı.
const BRIDGE_URL: &str = "http://127.0.0.1:5050/api/sensor/temperature";
const DEV_LOG_URL: &str = "http://127.0.0.1:5050/api/dev/sensor-log";
const STATE_FILE: &str = "/tmp/ayna_dht22.json";
const READ_INTERVAL_SEC: u64 = 5;
const PIN_BCM: u8 = 4;

// Sensörün veri treni toplam ~5 ms sürer; 10 ms içinde bitmezse okuma başarısız sayılır.
const READ_DEADLINE: Duration = Duration::from_millis(20);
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

// DHT22'nin 40 bitini ham darbe genişlikleri olarak okur.
// IoPin kullanılır: aynı pin hem çıkış (başlangıç sinyali) hem giriş
// (veri okuma) olarak kullanılır, mod set_mode ile değiştirilir.
// Dönen değer: (nem %, sıcaklık °C). Hata durumunda hata iletisi.
fn read_dht22(io: &mut rppal::gpio::IoPin) -> Result<(f32, f32), String> {
    // 1) Başlangıç: hattı 100 ms HIGH'da bekle, sonra 1 ms LOW çek, bırak.
    //    Python tarafındaki (adafruit_dht) sıra ile aynı: sensör LOW darbesini
    //    LOW'dan yüksek bir kenarın ardından görmek ister.
    io.set_mode(rppal::gpio::Mode::Output);
    io.set_high();
    sleep(Duration::from_millis(100));
    io.set_low();
    sleep(Duration::from_millis(1));
    io.set_mode(rppal::gpio::Mode::Input);
    // Girişte hattı kesin pull-up ile tut: modül kendi direnci zayıfsa hat
    // yüzmez, HIGH'a hızlı döner ve sensör yanıtı temiz okunur.
    io.set_bias(rppal::gpio::Bias::PullUp);

    // 2) Yanıt el sıkışması: sensör önce ~80 µs LOW, sonra ~80 µs HIGH basar.
    //    Bu iki aşamayı sırayla bekleyerek hat bırakma sıçramalarını atlarız;
    //    el sıkışma bittiğinde hat HIGH'dadır ve veri bölgesi başlamak üzeredir.
    let start = Instant::now();
    let deadline = start + READ_DEADLINE;
    while io.is_high() && Instant::now() < deadline {}
    while io.is_low() && Instant::now() < deadline {}
    if Instant::now() >= deadline {
        return Err("sensör yanıt vermedi".into());
    }

    // 3) Veri bölgesi: el sıkışmadan sonra her bit bir LOW (50 µs) + bir
    //    HIGH (26 µs = 0, 70 µs = 1) segmentidir. İlk kaydedilen geçiş,
    //    yanıt HIGH'ının bittiği düşüş kenarıdır. Bundan sonra yükselen
    //    kenarlar tek numaralı geçişlerdedir: bit k'nın HIGH'ı
    //    [2k+1, 2k+2] geçişleri arasında ölçülür.
    let mut t: Vec<u128> = Vec::with_capacity(96);
    let mut last = true;
    while t.len() < 160 && Instant::now() < deadline {
        let now = io.is_high();
        if now != last {
            t.push(start.elapsed().as_micros());
            last = now;
        }
    }

    // 4) 40 bit çöz. 40. bitin HIGH'ının sonundaki düşüş kenarı da kaydedilir;
    //    toplam 82 geçiş yeter (indeks 0..81).
    let mut bytes = [0u8; 5];
    let mut bit_idx = 0usize;
    while bit_idx < 40 {
        let (rise, fall) = match (t.get(2 * bit_idx + 1), t.get(2 * bit_idx + 2)) {
            (Some(a), Some(b)) => (*a, *b),
            _ => break,
        };
        if fall.saturating_sub(rise) > BIT_THRESHOLD_US as u128 {
            bytes[bit_idx / 8] |= 1 << (7 - bit_idx % 8);
        }
        bit_idx += 1;
    }
    if bit_idx < 40 {
        return Err("zaman aşımı: 40 bit okunamadı".into());
    }

    // 5) Sağlama: ilk 4 baytın toplamı (mod 256) 5. bayta eşit olmalı.
    let checksum = bytes[0].wrapping_add(bytes[1]).wrapping_add(bytes[2]).wrapping_add(bytes[3]);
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
    Ok((temperature, humidity))
}

fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn main() -> Result<(), Box<dyn Error>> {
    let gpio = Gpio::new()?;
    let mut io = gpio.get(PIN_BCM)?.into_io(rppal::gpio::Mode::Input);
    println!("[DHT22] GPIO4 üzerinden başlatıldı...");
    push_dev_log("info", "GPIO4 üzerinden başlatıldı", json!({"pin": "GPIO4", "status": "INIT"}));

    loop {
        match read_dht22(&mut io) {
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
                let tmp = format!("{}.tmp", STATE_FILE);
                fs::write(&tmp, payload.to_string())?;
                fs::rename(&tmp, STATE_FILE)?;

                let _ = ureq::post(BRIDGE_URL)
                    .timeout(Duration::from_secs(2))
                    .send_json(payload.clone());

                let msg = format!("{:.1}°C | %{:.1} nem", round1(temp), round1(hum));
                println!("[DHT22] {}", msg);
                push_dev_log("ok", &msg, payload);
            }
            Err(err) => {
                // Geçici hata: zamanlama seğirmesi olağandır, bir sonraki
                // çevrimde yeniden denenecek (Python'daki RuntimeError yolu).
                let msg = format!("Geçici okuma hatası: {}", err);
                println!("[DHT22] {}", msg);
                push_dev_log("warn", &msg, json!({"pin": "GPIO4", "status": "RETRY", "error": err}));
            }
        }
        sleep(Duration::from_secs(READ_INTERVAL_SEC));
    }
}
