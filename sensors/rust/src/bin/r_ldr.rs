// r_ldr — LM393 tabanlı LDR ışık modülünün Rust okuyucusu.
//
// sensors/ldr.py ile birebir aynı davranır: aynı uç noktalara POST atar,
// aynı log satırlarını basar. Oda karanlıksa ekran parlaklığını %50'ye,
// aydınlıksa %100'e çeker.
//
// Donanım: LM393 karşılaştırıcılı LDR modülü, DO çıkışı BCM GPIO17
// (fiziksel pin 11) üzerinde. Modül üzerindeki ayar vidası eşik değerini
// belirler; DO oda karanlıksa HIGH (1), aydınlıksa LOW (0) verir.
// Yani modül analog ışık bilgisini tek bitlik bir eşik kararına çevirir.
//
// Karar stratejisi (Python'dakiyle aynı): saniyede bir örnek alınır ve
// son 5 örneğin ÇOĞUNLUĞU oylamaya girer. Tek seferlik kararsızlıklar
// (gölge, el sallama) parlaklığı zıplatmaz; en az 3/5 karanlık örnek
// gerekiyor. Parlaklık değeri ancak değişirse köprüye bildirilir.

use rppal::gpio::Gpio;
use serde_json::json;
use std::collections::VecDeque;
use std::error::Error;
use std::thread::sleep;
use std::time::Duration;

const MIRROR_CFG_URL: &str = "http://127.0.0.1:5050/api/config/mirror";
const DEV_LOG_URL: &str = "http://127.0.0.1:5050/api/dev/sensor-log";
const PIN_BCM: u8 = 17;
// LM393 modüllerinde karanlık = 1 (HIGH), aydınlık = 0 (LOW).
const DARK_STATE: u8 = 1;
const BRIGHT_NIGHT: u8 = 50; // karanlıkta %50 parlaklık
const BRIGHT_DAY: u8 = 100; // aydınlıkta %100 parlaklık
const SAMPLE_WINDOW: usize = 5; // son 5 ölçüm çoğunluk oylaması
const POLL_SEC: Duration = Duration::from_secs(1);

fn push_dev_log(level: &str, message: &str, state: serde_json::Value) {
    let _ = ureq::post(DEV_LOG_URL)
        .timeout(Duration::from_millis(800))
        .send_json(json!({
            "sensor": "ldr",
            "level": level,
            "message": message,
            "state": state,
        }));
}

fn set_brightness(level: u8) -> bool {
    if let Err(err) = ureq::post(MIRROR_CFG_URL)
        .timeout(Duration::from_secs(2))
        .send_json(json!({ "brightness": level }))
    {
        println!("[LDR] Köprü hatası: {}", err);
        return false;
    }
    println!("[LDR] Parlaklık -> %{}", level);
    true
}

fn main() -> Result<(), Box<dyn Error>> {
    // RPi.GPIO BCM kipinin karşılığı: BCM numarası ile çekimsiz giriş.
    let gpio = Gpio::new()?;
    let pin = gpio.get(PIN_BCM)?.into_input();

    let mut samples: VecDeque<u8> = VecDeque::with_capacity(SAMPLE_WINDOW);
    let mut current_level: Option<u8> = None;
    println!("[LDR] GPIO{} ışık takibi aktif...", PIN_BCM);

    loop {
        let raw = if pin.is_high() { 1 } else { 0 };
        let is_dark = if raw == DARK_STATE { 1 } else { 0 };

        // Kayan pencere: en yeni örnek eklenir, 5'ten fazlası düşer.
        samples.push_back(is_dark);
        while samples.len() > SAMPLE_WINDOW {
            samples.pop_front();
        }

        // Pencere dolduğunda çoğunluk oylaması: yarıdan fazla karanlık
        // örneği varsa gece parlaklığı, yoksa gündüz parlaklığı hedeflenir.
        let dark_count: usize = samples.iter().map(|&x| x as usize).sum();
        let mut changed = false;
        if samples.len() == SAMPLE_WINDOW {
            let target = level_for(dark_count);
            if Some(target) != current_level && set_brightness(target) {
                current_level = Some(target);
                changed = true;
            }
        }

        // Henüz pencere dolmadıysa anlık kararı göstermek için ham değeri kullan.
        let level_now = current_level.unwrap_or(if is_dark == 1 {
            BRIGHT_NIGHT
        } else {
            BRIGHT_DAY
        });
        let mode_txt = if is_dark == 1 { "KARANLIK" } else { "AYDINLIK" };

        let mut msg = format!(
            "GPIO{}={} ({}) | Pencere {}/{} | Parlaklık %{}",
            PIN_BCM,
            raw,
            mode_txt,
            dark_count,
            samples.len(),
            level_now
        );
        if changed {
            msg = format!("DEĞİŞTİ -> Parlaklık %{} | {}", level_now, msg);
        }

        push_dev_log(
            if changed {
                "warn"
            } else if is_dark == 1 {
                "info"
            } else {
                "ok"
            },
            &msg,
            json!({
                "pin": format!("GPIO{}", PIN_BCM),
                "raw": raw,
                "is_dark": is_dark == 1,
                "brightness": level_now,
                "dark_samples": dark_count,
                "window": samples.len(),
            }),
        );
        sleep(POLL_SEC);
    }
}

fn level_for(count: usize) -> u8 {
    if count > SAMPLE_WINDOW / 2 {
        BRIGHT_NIGHT
    } else {
        BRIGHT_DAY
    }
}

#[test]
fn majority_threshold() {
    assert_eq!(level_for(2), 100);
    assert_eq!(level_for(3), 50);
}
