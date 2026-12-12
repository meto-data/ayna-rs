// r_pir — HC-SR501 hareket (PIR) sensörünün Rust okuyucusu.
//
// sensors/pir.py ile birebir aynı davranır: aynı uç noktalara POST atar,
// aynı log satırlarını basar. Hareket görürse aynayı uyandırır (uykudan
// çıkarır), 30 saniye hareketsizlikte uyku moduna alır.
//
// Donanım: HC-SR501, çıkış ucu BCM GPIO23 (fiziksel pin 16) üzerinde.
// Sensör dijital çalışır: hareket varken çıkış HIGH (1), yokken LOW (0).
// Modül kendi içindeki ayar vidalarıyla sinyal süresini ve menzilini
// belirler; biz burada yalnızca çıkışı okuruz.
//
// Örnekleme stratejisi (Python'dakiyle aynı): saniyede 20 kez okuma
// (50 ms aralık). HC-SR501 kısa hareket darbeleri de üretebildiği için
// tek bir okumaya güvenmek yanlış alarm üretir; 1 saniyelik pencerede
// kaç örneğin HIGH olduğunu sayıp kararı pencere sonunda veriyoruz.

use rppal::gpio::Gpio;
use serde_json::json;
use std::error::Error;
use std::thread::sleep;
use std::time::{Duration, Instant};

const MIRROR_CFG_URL: &str = "http://127.0.0.1:5050/api/config/mirror";
const DEV_LOG_URL: &str = "http://127.0.0.1:5050/api/dev/sensor-log";
const PIR_PIN_NAME: &str = "GPIO23 (Pin 16)";
const PIN_BCM: u8 = 23;
const IDLE_TIMEOUT_SEC: f64 = 30.0;
const SAMPLE_HZ: usize = 20; // 50 ms aralıkla örnekleme
const SAMPLE_DT: Duration = Duration::from_millis(50);

fn push_dev_log(level: &str, message: &str, state: serde_json::Value) {
    let _ = ureq::post(DEV_LOG_URL)
        .timeout(Duration::from_millis(800))
        .send_json(json!({
            "sensor": "pir",
            "level": level,
            "message": message,
            "state": state,
        }));
}

// Uyku durumunu köprüye bildirir. Köprü aynanın tüm arayüzüne
// "sleeping" durumunu iletir (ekran karartılır). Bu istek başarısız
// olursa ekran durumu değişmez; hata yalnızca konsola basılır.
fn set_sleeping(sleeping: bool, idle_sec: f64) -> bool {
    if let Err(err) = ureq::post(MIRROR_CFG_URL)
        .timeout(Duration::from_secs(2))
        .send_json(json!({ "sleeping": sleeping }))
    {
        println!("[PIR] Köprü hatası: {}", err);
        return false;
    }
    let msg = if sleeping {
        "Ekran durumu -> UYKU (30s hareketsizlik)".to_string()
    } else {
        "Ekran durumu -> UYANIK (hareket algılandı)".to_string()
    };
    println!("[PIR] {}", msg);
    push_dev_log(
        if sleeping { "warn" } else { "ok" },
        &msg,
        json!({
            "pin": PIR_PIN_NAME,
            "raw": if sleeping { 0 } else { 1 },
            "sleeping": sleeping,
            "idle_sec": (idle_sec * 10.0).round() / 10.0,
            "timeout_sec": IDLE_TIMEOUT_SEC,
        }),
    );
    true
}

fn main() -> Result<(), Box<dyn Error>> {
    let gpio = Gpio::new()?;
    // digitalio pull=None karşılığı: çekimsiz (floating) giriş.
    // Modül kendi pull-up'ını taşır.
    let pin = gpio.get(PIN_BCM)?.into_input();

    let mut last_motion = Instant::now();
    let mut is_sleeping = false;

    // Başlangıçta ekranın uyku modunda kilitli kalmaması için uyanık duruma çek.
    let mut confirmed = set_sleeping(false, 0.0);
    println!("[PIR] {} dinleniyor (zaman aşımı: 30 sn)...", PIR_PIN_NAME);

    loop {
        // 1 saniyelik pencere: 20 örnek topla, HIGH sayısını say.
        let mut hits = 0usize;
        let mut last_raw = 0u8;
        for _ in 0..SAMPLE_HZ {
            let raw = if pin.is_high() { 1 } else { 0 };
            last_raw = raw;
            if raw == 1 {
                hits += 1;
                last_motion = Instant::now();
                // Uykudayken hareket görüldü: hemen uyandır.
                if is_sleeping {
                    confirmed = set_sleeping(false, 0.0);
                    is_sleeping = false;
                }
            }
            sleep(SAMPLE_DT);
        }

        // Pencere sonunda boşta geçen süreyi hesapla ve uyku kararını ver.
        let idle_sec = if hits > 0 {
            0.0
        } else {
            last_motion.elapsed().as_secs_f64()
        };
        if !is_sleeping && idle_timeout(hits, idle_sec) {
            confirmed = false;
            is_sleeping = true;
        }

        // Saniyelik durum günlüğü (Python'dakiyle aynı üç durum).
        // Başarısız iletimde eski komutu değil, o an istenen son durumu gönder.
        if !confirmed {
            confirmed = set_sleeping(is_sleeping, idle_sec);
        }
        let (state_label, lvl) = if hits > 0 {
            (format!("HAREKET ({}/{})", hits, SAMPLE_HZ), "ok")
        } else if is_sleeping {
            (format!("UYKUDA ({:.0}s)", idle_sec), "warn")
        } else {
            (
                format!("BEKLEME ({:.0}/{:.0}s)", idle_sec, IDLE_TIMEOUT_SEC),
                "info",
            )
        };

        push_dev_log(
            lvl,
            &format!("{}={} | {}", PIR_PIN_NAME, last_raw, state_label),
            json!({
                "pin": PIR_PIN_NAME,
                "raw": last_raw,
                "hits": hits,
                "sleeping": is_sleeping,
                "idle_sec": (idle_sec * 10.0).round() / 10.0,
                "timeout_sec": IDLE_TIMEOUT_SEC,
            }),
        );
    }
}

fn idle_timeout(hits: usize, idle: f64) -> bool {
    hits == 0 && idle >= IDLE_TIMEOUT_SEC
}

#[test]
fn movement_cancels_sleep() {
    assert!(!idle_timeout(1, 30.0));
    assert!(!idle_timeout(0, 29.99));
    assert!(idle_timeout(0, 30.0));
}
