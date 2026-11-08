use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use chrono::{Datelike, Duration, Local};
use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::config::AppConfig;

/// Takvim ICS içeriği önbelleği: Google'ı her istekte boşu boşuna tırmalamak
/// yerine 2 dakika boyunca aynı çekim kullanılır; CALENDAR_SYNColveda
/// anında düşürülür.
static ICS_CACHE: Lazy<Mutex<Option<(String, String, Instant)>>> =
    Lazy::new(|| Mutex::new(None)); // (ics, source, at)

/// Takvim kaynağı: ortam değişkeni → panelin bağladığı dosya → yerel ics.
/// Panel "Bağla" akışı .calendar_url.json'a yazar; buradan okunur.
pub fn configured_url(cfg: &AppConfig) -> Option<String> {
    if let Ok(u) = std::env::var("GOOGLE_CALENDAR_URL")
        .or_else(|_| std::env::var("GOOGLE_CALENDAR_ICAL_URL"))
    {
        if u.starts_with("http") {
            return Some(u);
        }
    }
    let path = cfg.data_path(".calendar_url.json");
    let text = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let u = v.get("url")?.as_str()?.trim().to_string();
    if u.starts_with("http") {
        Some(u)
    } else {
        None
    }
}

/// Yeni bağlantı/koparma anında önbelleği düşürür.
pub fn invalidate_cache() {
    *ICS_CACHE.lock().unwrap() = None;
}

pub async fn today_calendar_events(authenticated: bool, data_dir: &PathBuf) -> Value {
    if !authenticated {
        return json!({
            "success": false,
            "authenticated": false,
            "target_day_name": "Günün Ajandası",
            "display_date": "",
            "source": "Google Takvim",
            "events": [],
        });
    }

    let now = Local::now();
    let weekday = now.weekday().num_days_from_monday() as i64;
    let (target_day_name, target_dt) = if weekday >= 5 {
        let days_ahead = 7 - weekday;
        ("Pazartesi", now + Duration::days(days_ahead))
    } else {
        (
            [
                "Pazartesi",
                "Salı",
                "Çarşamba",
                "Perşembe",
                "Cuma",
                "Cumartesi",
                "Pazar",
            ][weekday as usize],
            now,
        )
    };
    let target_date_str = target_dt.format("%Y%m%d").to_string();
    let display_date_str = target_dt.format("%d.%m.%Y").to_string();

    // cfg turetilemiyorsa (eski cagrilar) data_dir uzerinden de dosya
    // yolu denmesi icin ortak kaynak secimi burada;
    let cfg_like = AppConfig::from_env();
    let mut ics_content: Option<String> = None;
    let mut source_name = "Google Takvim".to_string();

    if let Some(url) = configured_url(&cfg_like) {
        // 2 dk TTL: ayni ICS'i panel ve ayna ayni cekimden okur.
        {
            let cached = ICS_CACHE.lock().unwrap().clone();
            if let Some((ics, src, at)) = cached {
                if at.elapsed() < std::time::Duration::from_secs(120) {
                    ics_content = Some(ics);
                    source_name = src;
                }
            }
        }
        if ics_content.is_none() {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .user_agent("Mozilla/5.0")
                .build()
            {
                if let Ok(res) = client.get(&url).send().await {
                    if let Ok(text) = res.text().await {
                        *ICS_CACHE.lock().unwrap() =
                            Some((text.clone(), "Google Takvim (Canlı)".into(), Instant::now()));
                        ics_content = Some(text);
                        source_name = "Google Takvim (Canlı)".into();
                    }
                }
            }
        }
    }

    if ics_content.is_none() {
        let mut candidates = Vec::new();
        if let Ok(p) = std::env::var("CALENDAR_FILE_PATH") {
            candidates.push(PathBuf::from(p));
        }
        candidates.push(data_dir.join("calendar.ics"));
        candidates.push(PathBuf::from("/mnt/Mythos/_projeler/deu-IoT/calendar.ics"));
        for p in candidates {
            if let Ok(text) = fs::read_to_string(&p) {
                ics_content = Some(text);
                source_name = "Google Takvim / Ajanda".into();
                break;
            }
        }
    }

    let mut events = Vec::new();
    if let Some(ics) = ics_content {
        for block in ics.split("BEGIN:VEVENT").skip(1) {
            let mut summary = String::new();
            let mut dtstart = String::new();
            let mut dtend = String::new();
            let mut description = String::new();
            let mut location = String::new();
            for line in block.lines() {
                let line = line.trim_end();
                if let Some(v) = line.strip_prefix("SUMMARY:") {
                    summary = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("DTSTART:") {
                    dtstart = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("DTEND:") {
                    dtend = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("DESCRIPTION:") {
                    description = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("LOCATION:") {
                    location = v.trim().to_string();
                }
            }
            if !dtstart.starts_with(&target_date_str) {
                continue;
            }
            let s4: Option<String> = dtstart
                .split('T')
                .nth(1)
                .map(|t| t.chars().take(4).collect::<String>())
                .filter(|t| t.len() == 4);
            let e4: Option<String> = dtend
                .split('T')
                .nth(1)
                .map(|t| t.chars().take(4).collect::<String>())
                .filter(|t| t.len() == 4);
            let time_range = match (s4, e4) {
                (Some(s), Some(e)) if s.len() == 4 && e.len() == 4 => {
                    format!("{}:{} - {}:{}", &s[..2], &s[2..], &e[..2], &e[2..])
                }
                _ => "Tüm Gün".into(),
            };
            events.push(json!({
                "title": if summary.is_empty() { "Etkinlik" } else { &summary },
                "description": description,
                "location": location,
                "time_range": time_range,
            }));
        }
    }

    json!({
        "success": true,
        "target_day_name": target_day_name,
        "display_date": display_date_str,
        "source": source_name,
        "events": events,
    })
}
