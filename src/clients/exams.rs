use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, Local, NaiveDate};
use regex::Regex;
use serde_json::{json, Map, Value};

use super::courses::{Course, CourseManager};

const API_URL: &str = "https://jeffkoljwryjjxqydfpn.supabase.co/rest/v1/rpc/get_published";
const API_KEY: &str = "sb_publishable_MXl7jsSje1o0ZMlamFMruQ_TySt9tlK";
const MONTHS_TR: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];
const DAYS_TR: [&str; 7] = [
    "Pazartesi",
    "Salı",
    "Çarşamba",
    "Perşembe",
    "Cuma",
    "Cumartesi",
    "Pazar",
];

pub struct ExamScheduleManager {
    cache_file: PathBuf,
    meta: Mutex<Value>,
    exams: Mutex<Vec<Value>>,
    is_offline: AtomicBool,
    last_fetch_time: Mutex<String>,
    http: reqwest::Client,
}

impl ExamScheduleManager {
    pub fn new(cache_file: PathBuf) -> Self {
        Self {
            cache_file,
            meta: Mutex::new(Value::Object(Map::new())),
            exams: Mutex::new(Vec::new()),
            is_offline: AtomicBool::new(false),
            last_fetch_time: Mutex::new(String::new()),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
                .expect("exam client"),
        }
    }

    pub fn clear(&self) {
        *self.meta.lock().unwrap() = Value::Object(Map::new());
        self.exams.lock().unwrap().clear();
        self.is_offline.store(false, Ordering::Relaxed);
        *self.last_fetch_time.lock().unwrap() = String::new();
        let _ = fs::remove_file(&self.cache_file);
    }

    pub fn is_offline(&self) -> bool {
        self.is_offline.load(Ordering::Relaxed)
    }

    pub fn last_fetch_time(&self) -> String {
        self.last_fetch_time.lock().unwrap().clone()
    }

    pub fn meta(&self) -> Value {
        self.meta.lock().unwrap().clone()
    }

    pub async fn fetch_faculty_exams(&self, force_refresh: bool) -> Vec<Value> {
        if !force_refresh {
            if let Some((exams, meta, updated)) = self.load_cache_if_fresh() {
                *self.exams.lock().unwrap() = exams.clone();
                *self.meta.lock().unwrap() = meta;
                *self.last_fetch_time.lock().unwrap() = updated;
                // Diskten servis: is_offline bayrağına dokunmuyoruz (bilinmiyor);
                // ilk ağ fırsatında should_retry ayarları canlı get dener.
                return exams;
            }
        }

        let payload = json!({"p_slug": "deuiibf"});
        let response = self
            .http
            .post(API_URL)
            .header("Content-Type", "application/json")
            .header("Content-Profile", "public")
            .header("apikey", API_KEY)
            .header("Authorization", format!("Bearer {API_KEY}"))
            .header(
                "User-Agent",
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
            )
            .json(&payload)
            .send()
            .await;

        match response {
            Ok(res) if res.status().is_success() => {
                let raw: Value = res.json().await.unwrap_or(Value::Null);
                let data = raw.get("data").cloned().unwrap_or(Value::Null);
                let raw_exams = data
                    .get("exams")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let meta = data.get("meta").cloned().unwrap_or(Value::Null);
                let now = Local::now().to_rfc3339();
                let enriched: Vec<Value> = raw_exams
                    .into_iter()
                    .map(|item| enrich_exam(&item))
                    .collect();
                *self.meta.lock().unwrap() = meta;
                *self.last_fetch_time.lock().unwrap() = now.clone();
                self.is_offline.store(false, Ordering::Relaxed);
                *self.exams.lock().unwrap() = enriched.clone();
                self.save_cache(&enriched, &now.clone());
                enriched
            }
            _ => {
                self.is_offline.store(true, Ordering::Relaxed);
                if let Some((exams, meta, updated)) = self.load_cache_any() {
                    *self.exams.lock().unwrap() = exams.clone();
                    *self.meta.lock().unwrap() = meta;
                    *self.last_fetch_time.lock().unwrap() = updated;
                    exams
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn load_cache_any(&self) -> Option<(Vec<Value>, Value, String)> {
        let text = fs::read_to_string(&self.cache_file).ok()?;
        let data: Value = serde_json::from_str(&text).ok()?;
        let exams = data
            .get("exams")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let meta = data.get("meta").cloned().unwrap_or(Value::Null);
        let updated = data
            .get("updated_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Some((exams, meta, updated))
    }

    fn load_cache_if_fresh(&self) -> Option<(Vec<Value>, Value, String)> {
        let (exams, meta, updated) = self.load_cache_any()?;
        if exams.is_empty() || updated.is_empty() {
            return None;
        }
        let age = parse_datetime(&updated)?;
        let hours = (Local::now() - age).num_minutes() as f64 / 60.0;
        if hours < 4.0 {
            Some((exams, meta, updated))
        } else {
            None
        }
    }

    fn save_cache(&self, exams: &[Value], updated_at: &str) {
        let payload = json!({
            "updated_at": updated_at,
            "meta": self.meta(),
            "exams": exams,
        });
        if let Some(parent) = self.cache_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = fs::write(&self.cache_file, bytes);
        }
    }

    pub async fn get_student_exams(
        &self,
        courses: &[Course],
        department: &str,
        force_refresh: bool,
        allow_owner_fallback: bool,
    ) -> Vec<Value> {
        // OFFLINE kendini iyilestirme: son basarili fetch 30 dk'yi astiysa ve
        // hala offline bayragi asiliysa net'i yeniden dene (force olmadan).
        let should_retry = {
            let last = self.last_fetch_time.lock().unwrap().clone();
            let stale = !last.is_empty()
                && chrono::DateTime::parse_from_rfc3339(&last)
                    .map(|t| {
                        (chrono::Local::now() - t.with_timezone(&chrono::Local)).num_minutes() > 30
                    })
                    .unwrap_or(false);
            self.is_offline.load(Ordering::Relaxed) && stale
        };
        if self.exams.lock().unwrap().is_empty() || force_refresh || should_retry {
            self.fetch_faculty_exams(force_refresh || should_retry)
                .await;
        }
        // days_until servis aninda yeniden hesap (bayat onbellekte "bugun"
        // yazip gecmis tarihi gostermeyelim).
        let today = chrono::Local::now().date_naive();
        let mut exams = self.exams.lock().unwrap().clone();
        for ex in exams.iter_mut() {
            if let Some(d) = ex
                .get("date")
                .and_then(Value::as_str)
                .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            {
                if let Some(obj) = ex.as_object_mut() {
                    obj.insert("days_until".into(), json!((d - today).num_days()));
                }
            }
        }

        let mut target_codes = if courses.is_empty() {
            Vec::new()
        } else {
            CourseManager::extract_course_codes(courses)
        };
        if target_codes.is_empty() && courses.is_empty() && allow_owner_fallback {
            target_codes = vec![
                "IBF 1001".into(),
                "ISL 1003".into(),
                "YBS 1001".into(),
                "YBS 2017".into(),
                "YBS 2023".into(),
                "YBS 3017".into(),
                "YBS 3023".into(),
            ];
        }

        let dept = department.to_lowercase();
        let mut matched = Vec::new();
        for code in target_codes {
            let clean = code.replace(' ', "").to_uppercase();
            let mut candidates: Vec<Value> = exams
                .iter()
                .filter(|e| {
                    e.get("code")
                        .and_then(Value::as_str)
                        .map(|c| c.replace(' ', "").to_uppercase() == clean)
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if candidates.is_empty() {
                continue;
            }
            if candidates.len() == 1 {
                matched.push(candidates.remove(0));
            } else {
                let mut chosen = None;
                for cand in &candidates {
                    if let Some(sections) = cand.get("sections").and_then(Value::as_array) {
                        for s in sections {
                            let sd = s
                                .get("dept")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_lowercase();
                            if sd.contains(&dept) || sd.contains("bilişim") || sd.contains("ybs") {
                                chosen = Some(cand.clone());
                                break;
                            }
                        }
                    }
                    if chosen.is_some() {
                        break;
                    }
                }
                if chosen.is_none() {
                    candidates.sort_by_key(|c| {
                        std::cmp::Reverse(c.get("count").and_then(Value::as_i64).unwrap_or(0))
                    });
                    chosen = candidates.first().cloned();
                }
                if let Some(c) = chosen {
                    matched.push(c);
                }
            }
        }
        matched.sort_by(|a, b| {
            let da = a.get("date").and_then(Value::as_str).unwrap_or("");
            let db = b.get("date").and_then(Value::as_str).unwrap_or("");
            da.cmp(db).then_with(|| {
                let sa = a.get("start").and_then(Value::as_str).unwrap_or("");
                let sb = b.get("start").and_then(Value::as_str).unwrap_or("");
                sa.cmp(sb)
            })
        });
        matched
    }
}

fn parse_datetime(s: &str) -> Option<chrono::DateTime<Local>> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Local));
    }
    let naive = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Some(naive.and_local_timezone(Local).single()?)
}

pub fn normalize_person_name(name: &str) -> String {
    static RE_TITLE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)(prof|doç|dr|öğr|üyesi|arş|gör|görevlisi|uzm|okutman|\.|\s+)").unwrap()
    });
    let lower = name.to_lowercase();
    let clean = RE_TITLE.replace_all(&lower, "");
    clean
        .chars()
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' | 'i' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            other => other,
        })
        .collect()
}

fn enrich_exam(item: &Value) -> Value {
    let code = item
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let date_str = item
        .get("date")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let start = item
        .get("start")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let end = item.get("end").and_then(Value::as_str).unwrap_or("").trim();
    let teachers: Vec<String> = item
        .get("teachers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();
    let rooms = item
        .get("rooms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let sections = item
        .get("sections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let count = item.get("count").and_then(Value::as_i64).unwrap_or(0);

    let parsed = NaiveDate::parse_from_str(date_str, "%Y-%m-%d").ok();
    let (formatted_date, days_until, day_of_week) = if let Some(dt) = parsed {
        let today = Local::now().date_naive();
        let diff = (dt - today).num_days();
        let dow = DAYS_TR[dt.weekday().num_days_from_monday() as usize];
        (
            format!(
                "{} {} {} {}",
                dt.day(),
                MONTHS_TR[dt.month0() as usize],
                dt.year(),
                dow
            ),
            Value::from(diff),
            dow,
        )
    } else {
        (date_str.to_string(), Value::Null, "")
    };

    let norm_teachers: Vec<String> = teachers.iter().map(|t| normalize_person_name(t)).collect();
    let mut enriched_rooms = Vec::new();
    let mut main_room: Option<String> = None;

    for r in rooms {
        let r_name = r.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let r_students = r.get("students").and_then(Value::as_i64).unwrap_or(0);
        let staff: Vec<String> = r
            .get("staff")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let mut has_main = false;
        let mut matched_name = String::new();
        for s in &staff {
            let ns = normalize_person_name(s);
            for (orig, nt) in teachers.iter().zip(norm_teachers.iter()) {
                if !nt.is_empty() && (ns.contains(nt) || nt.contains(&ns)) {
                    has_main = true;
                    matched_name = orig.clone();
                    break;
                }
            }
            if has_main {
                break;
            }
        }
        if has_main && main_room.is_none() {
            main_room = Some(r_name.to_string());
        }
        enriched_rooms.push(json!({
            "name": r_name,
            "students": r_students,
            "staff": staff,
            "has_main_teacher": has_main,
            "matched_teacher": matched_name,
        }));
    }

    if main_room.is_none() {
        main_room = enriched_rooms
            .first()
            .and_then(|r| r.get("name"))
            .and_then(Value::as_str)
            .map(|s| s.to_string());
    }
    let rooms_summary = enriched_rooms
        .iter()
        .map(|r| {
            let name = r.get("name").and_then(Value::as_str).unwrap_or("");
            let students = r.get("students").and_then(Value::as_i64).unwrap_or(0);
            let badge = if r
                .get("has_main_teacher")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                " [ASIL HOCA]"
            } else {
                ""
            };
            format!("{name} ({students} öğr){badge}")
        })
        .collect::<Vec<_>>()
        .join(", ");

    json!({
        "code": code,
        "name": name,
        "date": date_str,
        "formatted_date": formatted_date,
        "day_of_week": day_of_week,
        "days_until": days_until,
        "start": start,
        "end": end,
        "time_range": format!("{start} - {end}"),
        "teachers": teachers,
        "teachers_str": if teachers.is_empty() { "Belirtilmemiş".to_string() } else { teachers.join(", ") },
        "rooms": enriched_rooms,
        "rooms_summary": if rooms_summary.is_empty() { "Salon belirtilmemiş".to_string() } else { rooms_summary },
        "main_room": main_room.unwrap_or_else(|| "Bilinmiyor".into()),
        "sections": sections,
        "count": count,
        "raw": item,
    })
}
