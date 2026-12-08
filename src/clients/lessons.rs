//! Sakai Ders Takipçisi — ders takvimindeki Meeting etkinliklerinden
//! "HAFTA N" göstergesi ve "şu an canlı ders" tespiti (zaman penceresi esaslı,
//! tamamen pasif: sadece takvim JSON'ları okunur).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::sakai::SakaiClient;

const BASE: &str = "https://online.deu.edu.tr";
const REFRESH_EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LessonEvent {
    pub course: String,
    pub title: String,
    /// "2026-11-13T13:00:00"
    pub at: String,
    /// "1. Hafta-..." başlığından çözülen hafta numarası
    pub week: Option<u32>,
}

pub struct LessonTracker {
    sakai: Arc<SakaiClient>,
    cache_file: PathBuf,
    events: Mutex<Vec<LessonEvent>>,
    next_refresh_at: Mutex<Option<Instant>>,
}

impl LessonTracker {
    pub fn new(sakai: Arc<SakaiClient>, cache_file: PathBuf) -> Self {
        let events = std::fs::read_to_string(&cache_file)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<LessonEvent>>(&t).ok())
            .unwrap_or_default();
        Self {
            sakai,
            cache_file,
            events: Mutex::new(events),
            next_refresh_at: Mutex::new(None),
        }
    }

    pub fn clear(&self) {
        self.events.lock().unwrap().clear();
        *self.next_refresh_at.lock().unwrap() = None;
        let _ = std::fs::remove_file(&self.cache_file);
    }

    /// 6 saatte bir tüm ders takvimlerini yeniden çeker.
    pub async fn refresh_if_stale(&self, courses: &[(String, String)]) {
        {
            let mut next = self.next_refresh_at.lock().unwrap();
            let now = Instant::now();
            if let Some(t) = *next {
                if now < t {
                    return;
                }
            }
            *next = Some(now + REFRESH_EVERY);
        }

        let mut events = Vec::new();
        for (site_id, course) in courses {
            let Ok(res) = self
                .sakai
                .http
                .get(format!("{BASE}/direct/calendar/site/{site_id}.json"))
                .timeout(Duration::from_secs(12))
                .send()
                .await
            else {
                continue;
            };
            let Ok(body) = res.text().await else {
                continue;
            };
            let Ok(j) = serde_json::from_str::<serde_json::Value>(&body) else {
                continue;
            };
            let Some(coll) = j.get("calendar_collection").and_then(|v| v.as_array()) else {
                continue;
            };
            for ev in coll {
                let title = ev.get("title").and_then(|v| v.as_str()).unwrap_or("");
                if title.is_empty() {
                    continue;
                }
                let Some(at) = parse_sakai_time(ev) else {
                    continue;
                };
                let week = week_from_title(title);
                events.push(LessonEvent {
                    course: course.clone(),
                    title: title.to_string(),
                    at: at.format("%Y-%m-%dT%H:%M:%S").to_string(),
                    week,
                });
            }
        }

        if !events.is_empty() {
            if let Ok(data) = serde_json::to_vec_pretty(&events) {
                let _ = std::fs::write(&self.cache_file, data);
            }
            *self.events.lock().unwrap() = events;
            tracing::info!("[Ders-Takip] takvim etkinlikleri tazelendi");
        } else {
            // Bos takvim (olası ağ hatası) 6 saate mahkum edilmesin:
            // kelepçeyi 10 dakikaya ceker; bir sonraki cağri tekrar dener.
            *self.next_refresh_at.lock().unwrap() = Some(Instant::now() + Duration::from_secs(600));
            tracing::warn!("[Ders-Takip] takvim bos dondu; 10 dk icinde tekrar denenecek");
        }
    }

    /// Bugünün düştüğü dönem haftası ("HAFTA N"). En taze "1. Hafta" etkinliği
    /// çAPA kabul edilir; dönem başlangıcından itibaren 7 günlük adımlarla
    /// hesaplanır — eski yıllardan kalan münzevi etkinlikler elenir.
    pub fn current_week(&self) -> Option<u32> {
        let events = self.events.lock().unwrap();
        let now = chrono::Local::now().naive_local();
        let cografya: Vec<(NaiveDateTime, u32)> = events
            .iter()
            .filter_map(|e| {
                let at = NaiveDateTime::parse_from_str(&e.at, "%Y-%m-%dT%H:%M:%S").ok()?;
                Some((at, e.week?))
            })
            .filter(|(at, _)| *at <= now && (now - *at).num_days() <= 400)
            .collect();
        // En gec tarihli HAFTA-1 etkinligi donem baslangici olsun.
        let anchor = cografya
            .iter()
            .filter(|(_, w)| *w == 1)
            .max_by_key(|(at, _)| *at)?;
        let gun = (now.date() - anchor.0.date()).num_days();
        let hafta = (gun / 7) + 1;
        if hafta >= 1 && hafta <= 30 {
            Some(hafta as u32)
        } else {
            None
        }
    }

    /// Şu an penceresinde (başlangıç + 90 dk) olan canlı ders.
    pub fn live_lesson(&self) -> Option<(String, String)> {
        let now = chrono::Local::now().naive_local();
        let events = self.events.lock().unwrap();
        for e in events.iter() {
            let Ok(at) = NaiveDateTime::parse_from_str(&e.at, "%Y-%m-%dT%H:%M:%S") else {
                continue;
            };
            let end = at + Duration::from_secs(90 * 60);
            if now >= at && now <= end {
                return Some((e.course.clone(), e.title.clone()));
            }
        }
        None
    }

    /// 10 dakikaya kadar başlayacak ders (haberci çipi için).
    pub fn upcoming_lesson(&self) -> Option<(String, String)> {
        let now = chrono::Local::now().naive_local();
        let events = self.events.lock().unwrap();
        events
            .iter()
            .filter_map(|e| {
                let at = NaiveDateTime::parse_from_str(&e.at, "%Y-%m-%dT%H:%M:%S").ok()?;
                if at > now && (at - now).num_minutes() <= 10 {
                    Some((at, e))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, e)| (e.course.clone(), e.title.clone()))
    }
}

/// Sakai takvim etkinliğinin ilk zamanını çözer:
/// `firstTime: {display: "23 Eyl 2026 13:00"}` benzeri alanlardan.
fn parse_sakai_time(ev: &serde_json::Value) -> Option<NaiveDateTime> {
    let ft = ev.get("firstTime")?;
    if let Some(disp) = ft.get("display").and_then(|v| v.as_str()) {
        if let Some(dt) = parse_display(disp) {
            return Some(dt);
        }
    }
    if let Some(sec) = ft.get("epochSecond").and_then(|v| v.as_i64()) {
        use chrono::TimeZone;
        if let Some(dt) = chrono::Local.timestamp_opt(sec, 0).single() {
            return Some(dt.naive_local());
        }
    }
    None
}

/// "23 Eyl 2026 13:00" → NaiveDateTime
fn parse_display(disp: &str) -> Option<NaiveDateTime> {
    let re = Regex::new(
        r"(\d{1,2})\s+([A-Za-zÇĞİÖŞÜçğıöşü]{3})[a-zçğıöşü]*\s+(\d{4})\s+(\d{1,2}):(\d{2})",
    )
    .unwrap();
    let c = re.captures(disp)?;
    let day: u32 = c[1].parse().ok()?;
    let ay: u32 = month_tr(&c[2])?;
    let yil: i32 = c[3].parse().ok()?;
    let hour: u32 = c[4].parse().ok()?;
    let min: u32 = c[5].parse().ok()?;
    chrono::NaiveDate::from_ymd_opt(yil, ay, day)?.and_hms_opt(hour, min, 0)
}

fn month_tr(m: &str) -> Option<u32> {
    let m = m.to_lowercase();
    Some(match m.as_str() {
        "oca" => 1,
        "şub" => 2,
        "mar" => 3,
        "nis" => 4,
        "may" => 5,
        "haz" => 6,
        "tem" => 7,
        "ağu" => 8,
        "eyl" => 9,
        "eki" => 10,
        "kas" => 11,
        "ara" => 12,
        _ => return None,
    })
}

/// "1. Hafta-YBS..." veya "Hafta_06.(19-23Ekim2026)" başlığından hafta numarası.
fn week_from_title(title: &str) -> Option<u32> {
    let noktali = Regex::new(r"(\d+)\.?\s*Hafta").unwrap();
    if let Some(c) = noktali.captures(title) {
        if let Ok(w) = c[1].parse::<u32>() {
            return Some(w);
        }
    }
    let altcizgi = Regex::new(r"(?i)Hafta[_ ]?\(?\d{1,2}").unwrap();
    if let Some(c) = altcizgi.captures(title) {
        let m = c[0].to_string();
        let digits: String = m.chars().filter(|ch| ch.is_ascii_digit()).collect();
        if let Ok(w) = digits.parse::<u32>() {
            if w > 0 && w <= 30 {
                return Some(w);
            }
        }
    }
    None
}
