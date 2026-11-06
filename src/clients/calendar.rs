use std::fs;
use std::path::PathBuf;

use chrono::{Datelike, Duration, Local};
use serde_json::{json, Value};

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

    let mut ics_content: Option<String> = None;
    let mut source_name = "Google Takvim".to_string();

    if let Ok(url) =
        std::env::var("GOOGLE_CALENDAR_URL").or_else(|_| std::env::var("GOOGLE_CALENDAR_ICAL_URL"))
    {
        if url.starts_with("http") {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .user_agent("Mozilla/5.0")
                .build()
            {
                if let Ok(res) = client.get(&url).send().await {
                    if let Ok(text) = res.text().await {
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
            let time_range = if let Some(start_t) = dtstart.split('T').nth(1) {
                let start_t = &start_t[..start_t.len().min(4)];
                let end_t = dtend
                    .split('T')
                    .nth(1)
                    .map(|s| &s[..s.len().min(4)])
                    .unwrap_or("");
                if !start_t.is_empty() && !end_t.is_empty() {
                    format!(
                        "{}:{} - {}:{}",
                        &start_t[..2],
                        &start_t[2..],
                        &end_t[..2],
                        &end_t[2..]
                    )
                } else {
                    "Tüm Gün".into()
                }
            } else {
                "Tüm Gün".into()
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
