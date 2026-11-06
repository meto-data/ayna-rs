use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};

use super::http::text_with_spaces;

const FLASH_NEWS_URL: &str = "https://iibf.deu.edu.tr/category/flas-haber-duyuru/";
const STUDENT_AFFAIRS_URL: &str = "https://iibf.deu.edu.tr/category/ogrenci-isleri/";

pub struct IibfNewsClient {
    cache: Mutex<HashMap<String, (Instant, Vec<Value>)>>,
    http: reqwest::Client,
}

impl IibfNewsClient {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
                .build()
                .expect("IIBF client"),
        }
    }

    async fn fetch_category(
        &self,
        url: &str,
        category: &str,
        icon: &str,
        limit: usize,
    ) -> Vec<Value> {
        let Ok(res) = self.http.get(url).send().await else {
            return Vec::new();
        };
        if !res.status().is_success() {
            return Vec::new();
        }
        let html = res.text().await.unwrap_or_default();
        let doc = Html::parse_document(&html);

        let div_sel = Selector::parse("div").unwrap();
        let id_sel = Selector::parse("[id]").unwrap();
        let mut posts: Vec<ElementRef> = doc
            .select(&div_sel)
            .filter(|d| {
                let class = d.value().attr("class").unwrap_or("");
                class.split_whitespace().any(|c| c == "post")
                    && class.split_whitespace().any(|c| c == "type-post")
            })
            .collect();
        if posts.is_empty() {
            posts = doc
                .select(&id_sel)
                .filter(|d| d.value().attr("id").unwrap_or("").starts_with("post-"))
                .collect();
        }

        let day_sel = Selector::parse("[class]").unwrap();
        let h2_sel = Selector::parse("h2").unwrap();
        let a_sel = Selector::parse("a").unwrap();
        let p_sel = Selector::parse("p").unwrap();
        let mut items = Vec::new();

        for post in posts.into_iter().take(limit) {
            let day = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-day"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let month = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-month"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let year = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-year"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let date_str = format!("{day} {month} {year}").trim().to_string();

            let (title, link) = if let Some(h2) = post.select(&h2_sel).next() {
                if let Some(a) = h2.select(&a_sel).next() {
                    (
                        text_with_spaces(a),
                        a.value().attr("href").unwrap_or("").to_string(),
                    )
                } else {
                    (text_with_spaces(h2), String::new())
                }
            } else if let Some(a) = post.select(&a_sel).next() {
                (
                    text_with_spaces(a),
                    a.value().attr("href").unwrap_or("").to_string(),
                )
            } else {
                (String::new(), String::new())
            };
            if title.chars().count() < 3 {
                continue;
            }

            let desc = post
                .select(&p_sel)
                .find(|p| {
                    let class = p.value().attr("class").unwrap_or("");
                    !class.contains("post-")
                })
                .map(text_with_spaces)
                .unwrap_or_else(|| title.clone());

            let recent = check_is_recent(&date_str, 3);
            items.push(json!({
                "tarih": if date_str.is_empty() { Local::now().format("%d.%m.%Y").to_string() } else { date_str },
                "kategori": category,
                "baslik": title,
                "link": link,
                "ozet": desc,
                "icon": icon,
                "is_recent": recent,
            }));
        }
        items
    }

    async fn get_category(
        &self,
        key: &str,
        url: &str,
        category: &str,
        icon: &str,
        limit: usize,
        force_refresh: bool,
    ) -> Vec<Value> {
        if !force_refresh {
            if let Some((at, items)) = self.cache.lock().unwrap().get(key) {
                if at.elapsed() < Duration::from_secs(900) && !items.is_empty() {
                    return items.iter().take(limit).cloned().collect();
                }
            }
        }
        let items = self.fetch_category(url, category, icon, limit).await;
        if !items.is_empty() {
            self.cache
                .lock()
                .unwrap()
                .insert(key.to_string(), (Instant::now(), items.clone()));
        }
        items.into_iter().take(limit).collect()
    }

    pub async fn get_all_news(&self, limit: usize, force_refresh: bool) -> Vec<Value> {
        let flash = self
            .get_category(
                "flash",
                FLASH_NEWS_URL,
                "Flaş Haber",
                "fa-solid fa-bolt",
                limit * 2,
                force_refresh,
            )
            .await;
        let student = self
            .get_category(
                "student",
                STUDENT_AFFAIRS_URL,
                "Öğrenci İşleri",
                "fa-solid fa-graduation-cap",
                limit * 2,
                force_refresh,
            )
            .await;

        let mut seen = std::collections::HashSet::new();
        let mut merged = Vec::new();
        for it in flash.iter().chain(student.iter()) {
            let title = it
                .get("baslik")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let link = it.get("link").and_then(Value::as_str).unwrap_or("");
            let key = format!("{title}|{link}");
            if seen.insert(key) {
                merged.push(it.clone());
            }
        }
        merged.sort_by(|a, b| {
            let da = parse_tr_date(a.get("tarih").and_then(Value::as_str).unwrap_or(""));
            let db = parse_tr_date(b.get("tarih").and_then(Value::as_str).unwrap_or(""));
            db.cmp(&da)
        });
        merged.into_iter().take(limit).collect()
    }
}

fn month_number(month: &str) -> Option<u32> {
    match month.to_lowercase().as_str() {
        "oca" | "ocak" => Some(1),
        "şub" | "şubat" => Some(2),
        "mar" | "mart" => Some(3),
        "nis" | "nisan" => Some(4),
        "may" | "mayıs" => Some(5),
        "haz" | "haziran" => Some(6),
        "tem" | "temmuz" => Some(7),
        "ağu" | "ağustos" => Some(8),
        "eyl" | "eylül" => Some(9),
        "eki" | "ekim" => Some(10),
        "kas" | "kasım" => Some(11),
        "ara" | "aralık" => Some(12),
        _ => None,
    }
}

fn parse_tr_date(date: &str) -> NaiveDate {
    let parts: Vec<&str> = date.split_whitespace().collect();
    if parts.len() >= 3 {
        if let (Ok(day), Some(month), Ok(year)) = (
            parts[0].parse::<u32>(),
            month_number(parts[1]),
            parts[2].parse::<i32>(),
        ) {
            if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
                return d;
            }
        }
    }
    NaiveDate::from_ymd_opt(2000, 1, 1).unwrap()
}

fn check_is_recent(date: &str, max_days: i64) -> bool {
    let d = parse_tr_date(date);
    let today = Local::now().date_naive();
    let diff = (today - d).num_days();
    diff >= 0 && diff <= max_days
}
