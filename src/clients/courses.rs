use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use scraper::Html;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sakai::SakaiClient;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Course {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub contact_name: String,
    #[serde(default)]
    pub contact_email: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub short_description: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub course_code: String,
}

pub struct CourseManager {
    sakai: Arc<SakaiClient>,
    cache_file: PathBuf,
    cached: Mutex<Option<Vec<Course>>>,
}

/// JSON ağacındaki tüm null'ları boş dizgeye çevirir.
fn normalize_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                normalize_nulls(v);
            }
        }
        Value::Array(items) => {
            for v in items.iter_mut() {
                normalize_nulls(v);
            }
        }
        Value::Null => *value = Value::String(String::new()),
        _ => {}
    }
}

impl CourseManager {
    pub fn new(sakai: Arc<SakaiClient>, cache_file: PathBuf) -> Self {
        Self {
            sakai,
            cache_file,
            cached: Mutex::new(None),
        }
    }

    pub fn clear(&self) {
        self.cached.lock().unwrap().take();
        let _ = fs::remove_file(&self.cache_file);
    }

    pub async fn get_enrolled_courses(&self, force_refresh: bool) -> Vec<Course> {
        if !force_refresh {
            if let Some(c) = self.cached.lock().unwrap().clone() {
                return c;
            }
        }
        if let Some(courses) = self.fetch_online().await {
            if courses.is_empty() {
                // Sakai kimi zaman site.json'i oturum açıkken bile boş döndürüyor
                // (sunucu tarafı davranış değişikliği). Ayna kesintisiz çalışsın
                // diye disk önbelleği (son dönem dersleri) esas alınır.
                let cached = self.load_cache();
                if !cached.is_empty() {
                    tracing::warn!(
                        "[Sakai-Kurs] canlı ders listesi boş döndü; diskteki {} kurs kullanılıyor",
                        cached.len()
                    );
                    return cached;
                }
                if !self.sakai.is_valid().await {
                    return self.load_cache();
                }
                return courses;
            }
            self.save_cache(&courses);
            self.cached.lock().unwrap().replace(courses.clone());
            return courses;
        }
        self.load_cache()
    }

    async fn fetch_online(&self) -> Option<Vec<Course>> {
        let data = self.sakai.get_json("/direct/site.json").await?;
        let sites = data
            .get("site_collection")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if sites.is_empty() {
            return Some(Vec::new());
        }
        let mut courses = Vec::new();
        for site in sites {
            let id = site.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || id.starts_with('~') || id.starts_with('!') {
                continue;
            }
            let description_html = site
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            let clean_desc = if description_html.is_empty() {
                String::new()
            } else {
                let doc = Html::parse_fragment(description_html);
                doc.root_element()
                    .text()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let title = site
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("İsimsiz Ders")
                .to_string();
            let course_code = Self::extract_code_from_title(&title);
            courses.push(Course {
                id: id.to_string(),
                title,
                contact_name: site
                    .get("contactName")
                    .and_then(Value::as_str)
                    .unwrap_or("Belirtilmemiş")
                    .to_string(),
                contact_email: site
                    .get("contactEmail")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                description: clean_desc,
                short_description: site
                    .get("shortDescription")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: format!("https://online.deu.edu.tr/portal/site/{id}"),
                course_code,
            });
        }
        Some(courses)
    }

    fn load_cache(&self) -> Vec<Course> {
        let Ok(text) = fs::read_to_string(&self.cache_file) else {
            return Vec::new();
        };
        // Python tarafı null yazabiliyor (ör. short_description: null); serde
        // String alanlarında null'ı reddettiği için tüm liste boşa düşer.
        // null'ları boş dizgeye normalize edip öylece ayrıştır.
        let mut payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        normalize_nulls(&mut payload);
        let mut courses: Vec<Course> = serde_json::from_value(payload).unwrap_or_default();
        for c in &mut courses {
            if c.url.is_empty() && !c.id.is_empty() {
                c.url = format!("https://online.deu.edu.tr/portal/site/{}", c.id);
            }
            if c.course_code.is_empty() && !c.title.is_empty() {
                c.course_code = Self::extract_code_from_title(&c.title);
            }
        }
        if !courses.is_empty() {
            self.cached.lock().unwrap().replace(courses.clone());
        }
        courses
    }

    fn save_cache(&self, courses: &[Course]) {
        if let Some(parent) = self.cache_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(data) = serde_json::to_vec_pretty(courses) {
            let _ = fs::write(&self.cache_file, data);
        }
    }

    pub fn extract_code_from_title(title: &str) -> String {
        let re = regex::Regex::new(r"([A-ZÇĞİÖŞÜa-zçğıöşü]{2,5})\s*(\d{3,4})").unwrap();
        if let Some(c) = re.captures(title) {
            format!("{} {}", c[1].to_uppercase(), &c[2])
        } else {
            String::new()
        }
    }

    pub fn extract_course_codes(courses: &[Course]) -> Vec<String> {
        let re = regex::Regex::new(r"^([A-ZÇĞİÖŞÜa-zçğıöşü]{2,5}\s+\d{3,4})").unwrap();
        let mut codes = Vec::new();
        for c in courses {
            let code = c.course_code.trim();
            if code.len() >= 4 {
                let upper = code.to_uppercase();
                if !codes.contains(&upper) {
                    codes.push(upper);
                }
                continue;
            }
            if let Some(m) = re.captures(&c.title) {
                let extracted = m[1].to_uppercase();
                if !codes.contains(&extracted) {
                    codes.push(extracted);
                }
            }
        }
        codes
    }
}
