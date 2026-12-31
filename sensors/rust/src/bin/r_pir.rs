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

enum SleepResult {
    Confirmed,
    Suppressed(f64),
    Failed,
}

fn reset_motion_for_retry(now: Instant, retry_in_sec: f64) -> Instant {
    let clamped = retry_in_sec.clamp(1.0, IDLE_TIMEOUT_SEC);
    let elapsed = (IDLE_TIMEOUT_SEC - clamped).max(0.0);
    now.checked_sub(Duration::from_secs_f64(elapsed)).unwrap_or(now)
}

fn bridge_is_awake() -> bool {
    let Ok(resp) = ureq::get(MIRROR_CFG_URL)
        .timeout(Duration::from_millis(800))
        .call()
    else {
        return false;
    };
    let Ok(body) = resp.into_json::<serde_json::Value>() else {
        return false;
    };
    body.get("settings")
        .and_then(|s| s.get("sleeping"))
        .and_then(|v| v.as_bool())
        == Some(false)
}

fn set_sleeping(sleeping: bool, idle_sec: f64) -> SleepResult {
    let resp = match ureq::post(MIRROR_CFG_URL)
        .timeout(Duration::from_secs(2))
        .send_json(json!({ "sleeping": sleeping }))
    {
        Ok(r) => r,
        Err(err) => {
            println!("[PIR] Köprü hatası: {}", err);
            return SleepResult::Failed;
        }
    };
    if sleeping {
        if let Ok(body) = resp.into_json::<serde_json::Value>() {
            if body.get("suppressed").and_then(|v| v.as_bool()).unwrap_or(false) {
                let retry = body
                    .get("retry_in_sec")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(IDLE_TIMEOUT_SEC)
                    .clamp(1.0, IDLE_TIMEOUT_SEC);
                let msg = format!(
                    "Uyku ertelendi (aktif giriş; {:.0}s sonra tekrar kontrol)",
                    retry
                );
                println!("[PIR] {}", msg);
                push_dev_log(
                    "info",
                    &msg,
                    json!({
                        "pin": PIR_PIN_NAME,
                        "raw": 0,
                        "sleeping": false,
                        "suppressed": true,
                        "retry_in_sec": (retry * 10.0).round() / 10.0,
                        "idle_sec": (idle_sec * 10.0).round() / 10.0,
                        "timeout_sec": IDLE_TIMEOUT_SEC,
                    }),
                );
                return SleepResult::Suppressed(retry);
            }
        }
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
    SleepResult::Confirmed
}

fn main() -> Result<(), Box<dyn Error>> {
    let gpio = Gpio::new()?;
    let pin = gpio.get(PIN_BCM)?.into_input();

    let mut last_motion = Instant::now();
    let mut is_sleeping = false;
    let mut sleep_poll_tick = 0u8;

    let mut confirmed = matches!(set_sleeping(false, 0.0), SleepResult::Confirmed);
    println!("[PIR] {} dinleniyor (zaman aşımı: 30 sn)...", PIR_PIN_NAME);

    loop {
        let mut hits = 0usize;
        let mut last_raw = 0u8;
        for _ in 0..SAMPLE_HZ {
            let raw = if pin.is_high() { 1 } else { 0 };
            last_raw = raw;
            if raw == 1 {
                hits += 1;
                last_motion = Instant::now();
                if is_sleeping {
                    confirmed = matches!(set_sleeping(false, 0.0), SleepResult::Confirmed);
                    is_sleeping = false;
                    sleep_poll_tick = 0;
                }
            }
            sleep(SAMPLE_DT);
        }

        if is_sleeping && confirmed {
            sleep_poll_tick = sleep_poll_tick.wrapping_add(1);
            if sleep_poll_tick >= 3 {
                sleep_poll_tick = 0;
                if bridge_is_awake() {
                    is_sleeping = false;
                    last_motion = Instant::now();
                    println!("[PIR] Dışarıdan uyandırıldı; 30s sayaç sıfırlandı");
                }
            }
        }

        let mut idle_sec = if hits > 0 {
            0.0
        } else {
            last_motion.elapsed().as_secs_f64()
        };
        if !is_sleeping && idle_timeout(hits, idle_sec) {
            confirmed = false;
            is_sleeping = true;
            sleep_poll_tick = 0;
        }

        if !confirmed {
            match set_sleeping(is_sleeping, idle_sec) {
                SleepResult::Confirmed => {
                    confirmed = true;
                }
                SleepResult::Suppressed(retry) => {
                    is_sleeping = false;
                    confirmed = true;
                    last_motion = reset_motion_for_retry(Instant::now(), retry);
                    idle_sec = last_motion.elapsed().as_secs_f64();
                }
                SleepResult::Failed => {
                    confirmed = false;
                }
            }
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

#[test]
fn retry_rewind_matches_remaining_timeout() {
    let now = Instant::now();
    let rewound = reset_motion_for_retry(now, 24.0);
    let elapsed = now.duration_since(rewound).as_secs_f64();
    assert!((elapsed - 6.0).abs() < 0.05);
    let full = reset_motion_for_retry(now, 99.0);
    assert!(now.duration_since(full).as_secs_f64() < 0.05);
}
