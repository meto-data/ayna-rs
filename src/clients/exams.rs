use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use chrono::{Datelike, FixedOffset, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::courses::CourseManager;
use super::http::write_secret_atomic;

const API_URL: &str = "https://jeffkoljwryjjxqydfpn.supabase.co/rest/v1/rpc";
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

#[derive(Serialize, Deserialize)]
pub struct Schedule {
    owner: String,
    pub updated_at: i64,
    pub meta: Value,
    pub exams: Vec<Value>,
    pub personal: bool,
    #[serde(skip)]
    pub offline: bool,
}

pub struct ExamScheduleManager {
    cache_file: PathBuf,
    epoch: Mutex<u64>,
    http: reqwest::Client,
}

impl ExamScheduleManager {
    pub fn new(cache_file: PathBuf) -> Self {
        Self {
            cache_file,
            epoch: Mutex::new(0),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("exam client"),
        }
    }

    pub fn clear(&self) {
        let mut epoch = self.epoch.lock().unwrap();
        *epoch += 1;
        let _ = fs::remove_file(&self.cache_file);
    }

    async fn rpc(&self, method: &str, body: Value) -> Result<Value> {
        Ok(self
            .http
            .post(format!("{API_URL}/{method}"))
            .header("Content-Profile", "public")
            .header("apikey", API_KEY)
            .bearer_auth(API_KEY)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    async fn fetch(&self, no: &str, courses: &CourseManager) -> Result<Schedule> {
        let response = self
            .rpc("get_published", json!({"p_slug":"deuiibf"}))
            .await?;
        let data = response.get("data").context("missing publication")?;
        let mut schedule = Schedule {
            owner: owner_key(no),
            updated_at: Utc::now().timestamp(),
            meta: json!({
                "academicYear":data["meta"]["academicYear"],
                "term":data["meta"]["term"],
                "examType":data["meta"]["examType"]
            }),
            exams: Vec::new(),
            personal: false,
            offline: false,
        };
        if data.is_null() {
            return Ok(schedule);
        }
        let exams = data["exams"].as_array().context("missing exams")?;
        let lookup = match &data["studentLookup"] {
            Value::Bool(flag) => *flag,
            Value::String(version) => !version.is_empty(),
            Value::Null => false,
            _ => bail!("unsupported lookup version"),
        };
        let makeup = data["makeup"] == true;
        let mut assignments = None;
        if lookup {
            let seats = self
                .rpc(
                    "seat_lookup",
                    json!({"p_slug":"deuiibf","p_no":no,"p_path":null}),
                )
                .await?;
            if seats["ready"] == true {
                assignments = Some(read_seats(&seats["items"])?);
            } else if !makeup {
                bail!("seat list pending");
            }
        }
        if makeup && assignments.is_none() {
            let refs = self
                .rpc(
                    "makeup_lookup",
                    json!({"p_slug":"deuiibf","p_no":no,"p_path":null,"p_preview":null}),
                )
                .await?;
            assignments = Some(
                serde_json::from_value::<Vec<String>>(refs)?
                    .into_iter()
                    .map(|id| (id, Seat::default()))
                    .collect(),
            );
        }
        schedule.exams = if let Some(assignments) = assignments {
            schedule.personal = true;
            match_personal(exams, assignments)?
        } else {
            let enrolled = courses.get_enrolled_courses(false).await;
            let codes = CourseManager::extract_course_codes(&enrolled);
            let mut rows = Vec::new();
            for code in codes {
                let mut matches = exams.iter().filter(|e| {
                    text(&e["code"]).replace(' ', "").to_uppercase() == code.replace(' ', "")
                });
                if let (Some(exam), None) = (matches.next(), matches.next()) {
                    rows.push(project(exam, Seat::default())?);
                }
            }
            rows
        };
        schedule.exams.sort_by(|a, b| {
            text(&a["date"])
                .cmp(text(&b["date"]))
                .then(text(&a["start"]).cmp(text(&b["start"])))
        });
        Ok(schedule)
    }

    fn cached(&self, no: &str) -> Option<Schedule> {
        let cache: Schedule = serde_json::from_slice(&fs::read(&self.cache_file).ok()?).ok()?;
        let age = Utc::now().timestamp() - cache.updated_at;
        (cache.owner == owner_key(no) && (0..86400).contains(&age)).then_some(cache)
    }

    pub async fn get_student_exams(
        &self,
        no: &str,
        courses: &CourseManager,
        force: bool,
    ) -> Option<Schedule> {
        if no.len() != 10 || !no.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let epoch = *self.epoch.lock().unwrap();
        let cached = self.cached(no);
        if !force
            && cached
                .as_ref()
                .is_some_and(|s| Utc::now().timestamp() - s.updated_at < 600)
        {
            return cached;
        }
        match self.fetch(no, courses).await {
            Ok(schedule) => {
                let guard = self.epoch.lock().unwrap();
                if *guard != epoch {
                    return None;
                }
                if let Ok(bytes) = serde_json::to_vec(&schedule) {
                    if write_secret_atomic(&self.cache_file, &bytes).is_err() {
                        tracing::warn!("Sınav takvimi önbelleğe yazılamadı");
                    }
                }
                Some(schedule)
            }
            Err(err) => {
                tracing::warn!("Sınav takvimi güncellenemedi: {err}");
                cached.map(|mut s| {
                    s.offline = true;
                    s
                })
            }
        }
    }
}

fn owner_key(no: &str) -> String {
    hex::encode(Sha256::digest(format!("deuiibf:{no}")))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default().trim()
}

#[derive(Default)]
struct Seat {
    room: String,
    number: String,
}

fn read_seats(items: &Value) -> Result<HashMap<String, Seat>> {
    let mut map = HashMap::new();
    for row in items.as_array().context("missing seat rows")? {
        let id = row[0]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("missing reference")?;
        let number = match &row[2] {
            Value::Null => String::new(),
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => bail!("invalid seat number"),
        };
        let seat = Seat {
            room: text(&row[1]).to_owned(),
            number,
        };
        ensure!(
            map.insert(id.to_owned(), seat).is_none(),
            "duplicate reference"
        );
    }
    Ok(map)
}

fn match_personal(exams: &[Value], mut seats: HashMap<String, Seat>) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for exam in exams {
        if let Some(seat) = seats.remove(text(&exam["ref"])) {
            rows.push(project(exam, seat)?);
        }
    }
    ensure!(seats.is_empty(), "publication and seat list differ");
    Ok(rows)
}

fn project(exam: &Value, seat: Seat) -> Result<Value> {
    let date = NaiveDate::parse_from_str(text(&exam["date"]), "%Y-%m-%d")?;
    let start = NaiveTime::parse_from_str(text(&exam["start"]), "%H:%M")?;
    let end = text(&exam["end"]);
    let day = DAYS_TR[date.weekday().num_days_from_monday() as usize];
    let rooms: Vec<_> = exam["rooms"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| seat.room.is_empty() || text(&r["name"]) == seat.room)
        .map(|r| json!({"name":r["name"],"staff":r["staff"],"students":r["students"]}))
        .collect();
    let teachers = exam["teachers"].as_array().cloned().unwrap_or_default();
    let single = exam["sections"]
        .as_array()
        .filter(|a| a.len() == 1)
        .map(|a| &a[0]);
    Ok(json!({
        "code":text(&exam["code"]),"name":text(&exam["name"]),
        "date":date.to_string(),"day_of_week":day,
        "formatted_date":format!("{} {} {} {day}",date.day(),MONTHS_TR[date.month0() as usize],date.year()),
        "start":start.format("%H:%M").to_string(),"end":end,
        "teachers":teachers,"rooms":rooms,"count":exam["count"],
        "branch":single.map(|s|text(&s["branch"])).unwrap_or_default(),
        "year":single.map(|s|text(&s["year"])).unwrap_or_default(),
        "main_room":seat.room,"seat":seat.number
    }))
}

pub fn turkey_time() -> FixedOffset {
    FixedOffset::east_opt(3 * 3600).unwrap()
}

pub fn upcoming(exam: &mut Value, now: chrono::NaiveDateTime) -> bool {
    let Ok(date) = NaiveDate::parse_from_str(text(&exam["date"]), "%Y-%m-%d") else {
        return false;
    };
    let days = (date - now.date()).num_days();
    exam["days_until"] = json!(days);
    days > 0
        || (days == 0
            && NaiveTime::parse_from_str(text(&exam["end"]), "%H:%M")
                .map_or(true, |end| now.time() < end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exam(id: &str) -> Value {
        json!({"ref":id,"code":"XYZ 111","name":"Ders","date":"2027-01-04","start":"09:00","end":"10:30","rooms":[{"name":"S1"},{"name":"S2"}],"studentNos":["private"]})
    }

    #[test]
    fn personal_schedule_matches_reference_not_course_or_first_room() {
        let rows = match_personal(
            &[exam("a"), exam("b")],
            read_seats(&json!([["b", "S2", "3-2"]])).unwrap(),
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["main_room"], "S2");
        assert_eq!(rows[0]["seat"], "3-2");
        assert_eq!(rows[0]["rooms"].as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["rooms"][0]["name"], "S2");
        assert!(!rows[0].to_string().contains("private"));
    }

    #[test]
    fn missing_room_is_not_inferred_and_empty_results_are_authoritative() {
        let rows = match_personal(
            &[exam("a")],
            read_seats(&json!([["a", null, null]])).unwrap(),
        )
        .unwrap();
        assert_eq!(rows[0]["main_room"], "");
        assert_eq!(rows[0]["seat"], "");
        assert!(
            match_personal(&[exam("a")], read_seats(&json!([])).unwrap())
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            read_seats(&json!([["x", "A", 14]])).unwrap()["x"].number,
            "14"
        );
    }

    #[test]
    fn mismatched_publications_do_not_replace_cache() {
        assert!(match_personal(
            &[exam("a")],
            read_seats(&json!([["other", "B", 2]])).unwrap()
        )
        .is_err());
        assert!(read_seats(&json!([["a", "A", 1], ["a", "B", 2]])).is_err());
        assert!(read_seats(&json!([{}])).is_err());
    }

    #[test]
    fn countdown_is_recomputed_and_ends_on_time() {
        let mut ex = exam("a");
        let today = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        assert!(upcoming(
            &mut ex,
            today.pred_opt().unwrap().and_hms_opt(23, 59, 59).unwrap()
        ));
        assert_eq!(ex["days_until"], 1);
        assert!(upcoming(&mut ex, today.and_hms_opt(10, 29, 59).unwrap()));
        assert_eq!(ex["days_until"], 0);
        assert!(!upcoming(&mut ex, today.and_hms_opt(10, 30, 0).unwrap()));
    }

    #[test]
    fn private_cache_expires_and_is_never_shared() {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let manager = ExamScheduleManager::new(path.clone());
        let mut s = Schedule {
            owner: owner_key("student-a"),
            updated_at: Utc::now().timestamp(),
            meta: Value::Null,
            exams: vec![],
            personal: true,
            offline: false,
        };
        write_secret_atomic(&path, &serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(manager.cached("student-a").is_some());
        assert!(manager.cached("student-b").is_none());
        s.updated_at -= 86401;
        write_secret_atomic(&path, &serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(manager.cached("student-a").is_none());
        manager.clear();
        assert!(!path.exists());
    }
}
