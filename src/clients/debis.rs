use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Local;
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::http::{default_headers, stripped_strings, text_with_spaces, tr_lower, PersistentJar};
use crate::config::AppConfig;

const DASHBOARD_URL: &str = "https://debis.deu.edu.tr/debis_sso.php?token=1";
const SSO_LOGIN_URL: &str = "https://debis.deu.edu.tr/debis_sso.php";
const KEEP_ALIVE_URL: &str = "https://debis.deu.edu.tr/DEUWeb/mesaj/YeniMesaj.php";
const SCHEDULE_URL: &str = "https://debis.deu.edu.tr/OgrenciIsleri/Ogrenci/DersProgrami/index.php";
const GRADES_SUMMARY_URL: &str =
    "https://debis.deu.edu.tr/OgrenciIsleri/Ogrenci/OgrenciNotu/index_sso.php";
const GRADES_OLD_URL: &str =
    "https://debis.deu.edu.tr/OgrenciIsleri/Ogrenci/OgrenciNotu/index_sso_old.php";
const TRANSCRIPT_URL: &str = "https://debis.deu.edu.tr/OgrenciIsleri/Rapor/ogrenci_bazli_listeler/en_yeni_transcript/transcript.php";
const TRANSCRIPT_REFERER: &str =
    "https://debis.deu.edu.tr/OgrenciIsleri/Ogrenci/transcript/index_sso.php";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudentInfo {
    pub username: String,
    pub ogrenci_no: String,
    pub ad_soyad: String,
    pub fakulte: String,
    pub bolum: String,
    pub logged_in: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScheduleItem {
    pub gun: String,
    #[serde(default)]
    pub saat_baslangic: String,
    #[serde(default)]
    pub saat_bitis: String,
    #[serde(default)]
    pub ders_adi: String,
    #[serde(default)]
    pub ogretim_elemani: String,
    #[serde(default)]
    pub derslik: String,
    #[serde(default)]
    pub sube: Option<String>,
    #[serde(default)]
    pub tip: Option<String>,
    #[serde(default)]
    pub devam_durumu: Option<String>,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GradeDetail {
    pub ders_kodu: String,
    pub ders_adi: String,
    pub durum: String,
    pub donem: String,
    #[serde(default)]
    pub arasinav: Option<String>,
    #[serde(default)]
    pub yariyilici: Option<String>,
    #[serde(default, rename = "final")]
    pub final_: Option<String>,
    #[serde(default)]
    pub butunleme: Option<String>,
    #[serde(default)]
    pub ortalama: Option<String>,
    #[serde(default)]
    pub harf_notu: Option<String>,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DishItem {
    pub ad: String,
    pub icon: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CafeteriaMenu {
    pub tarih: String,
    pub ogeler: Vec<DishItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TranscriptSummary {
    pub gno: f64,
    pub toplam_akts: u32,
    pub toplam_kredi: u32,
}

#[derive(Deserialize)]
struct SavedDebisSession {
    #[serde(default)]
    student_info: StudentInfo,
    #[serde(default)]
    cookies: BTreeMap<String, String>,
}

pub struct DebisClient {
    pub session_file: PathBuf,
    pub jar: Arc<PersistentJar>,
    pub http: reqwest::Client,
    student_info: RwLock<StudentInfo>,
    dashboard_html: RwLock<Option<String>>,
    last_error: RwLock<String>,
    server_down: AtomicBool,
    last_down_check: Mutex<Instant>,
    fallback_file: PathBuf,
    timeout: Duration,
}

impl DebisClient {
    pub fn new(cfg: &AppConfig) -> Self {
        let jar = Arc::new(PersistentJar::new());
        let http = reqwest::Client::builder()
            .cookie_provider(jar.clone())
            .default_headers(default_headers())
            .redirect(reqwest::redirect::Policy::limited(12))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("DEBİS HTTP client");
        let client = Self {
            session_file: cfg.data_path(".debis_session.json"),
            jar,
            http,
            student_info: RwLock::new(StudentInfo::default()),
            dashboard_html: RwLock::new(None),
            last_error: RwLock::new(String::new()),
            server_down: AtomicBool::new(false),
            last_down_check: Mutex::new(Instant::now() - Duration::from_secs(3600)),
            fallback_file: cfg.assets_dir.join("dersprogram.html"),
            timeout: Duration::from_secs(15),
        };
        client.load_session();
        client
    }

    pub fn student_info(&self) -> StudentInfo {
        self.student_info.read().unwrap().clone()
    }

    pub fn update_student_fields<F: FnOnce(&mut StudentInfo)>(&self, f: F) {
        f(&mut self.student_info.write().unwrap());
    }

    pub fn is_server_down(&self) -> bool {
        self.server_down.load(Ordering::Relaxed)
    }

    pub fn dashboard_html(&self) -> Option<String> {
        self.dashboard_html.read().unwrap().clone()
    }

    pub fn load_session(&self) -> bool {
        let Ok(text) = fs::read_to_string(&self.session_file) else {
            return false;
        };
        let Ok(data) = serde_json::from_str::<SavedDebisSession>(&text) else {
            return false;
        };
        if data.cookies.is_empty() {
            return false;
        }
        self.jar.seed_flat(&data.cookies);
        let mut info = data.student_info;
        if info.ogrenci_no.is_empty() {
            if let Ok(re) = Regex::new(r"\b(20\d{8})\b") {
                if let Some(m) = re.find(&info.username) {
                    info.ogrenci_no = m.as_str().to_string();
                }
            }
        }
        if info.bolum.is_empty() {
            info.bolum = "Yönetim Bilişim Sistemleri".into();
            info.fakulte = "İktisadi ve İdari Bilimler Fakültesi".into();
        }
        *self.student_info.write().unwrap() = info;
        true
    }

    pub fn save_session(&self) -> bool {
        let payload = serde_json::json!({
            "saved_at": Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "student_info": self.student_info(),
            "cookies": self.jar.flat(),
        });
        if let Some(parent) = self.session_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(
            &self.session_file,
            serde_json::to_vec_pretty(&payload).unwrap_or_default(),
        ) {
            Ok(_) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        fs::set_permissions(&self.session_file, fs::Permissions::from_mode(0o600));
                }
                true
            }
            Err(_) => false,
        }
    }

    fn mark_down(&self) {
        self.server_down.store(true, Ordering::Relaxed);
        *self.last_down_check.lock().unwrap() = Instant::now();
    }

    pub async fn is_logged_in(&self) -> bool {
        if self.server_down.load(Ordering::Relaxed) {
            let last = *self.last_down_check.lock().unwrap();
            if last.elapsed() < Duration::from_secs(120) {
                return false;
            }
        }

        match self
            .http
            .get(DASHBOARD_URL)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(res) => {
                let status = res.status();
                let final_url = res.url().to_string();
                let text = res.text().await.unwrap_or_default();
                if text.contains("kc-form-login")
                    || final_url.contains("sso_login.php")
                    || !status.is_success()
                {
                    self.student_info.write().unwrap().logged_in = false;
                    return false;
                }
                *self.dashboard_html.write().unwrap() = Some(text.clone());
                self.parse_student_profile(&text);
                self.student_info.write().unwrap().logged_in = true;
                self.server_down.store(false, Ordering::Relaxed);
                true
            }
            Err(_) => {
                self.mark_down();
                false
            }
        }
    }

    pub async fn ensure_dashboard(&self) -> Option<String> {
        if let Some(html) = self.dashboard_html() {
            return Some(html);
        }
        if self.server_down.load(Ordering::Relaxed) {
            return None;
        }
        match self
            .http
            .get(DASHBOARD_URL)
            .timeout(self.timeout)
            .send()
            .await
        {
            Ok(res) => {
                let status = res.status();
                let final_url = res.url().to_string();
                let text = res.text().await.unwrap_or_default();
                if status.is_success()
                    && !text.contains("kc-form-login")
                    && !final_url.contains("sso_login.php")
                {
                    *self.dashboard_html.write().unwrap() = Some(text.clone());
                    self.parse_student_profile(&text);
                    return Some(text);
                }
            }
            Err(_) => {}
        }
        None
    }

    fn parse_student_profile(&self, html: &str) {
        let mut info = self.student_info.write().unwrap();
        let name_re = Regex::new(r"(?i)([A-ZÇĞİÖŞÜ\s]+?)\s+Hoş Geldiniz").ok();
        if let Some(re) = name_re {
            if let Some(c) = re.captures(html) {
                info.ad_soyad = c[1].trim().to_string();
            }
        } else if let Some(start) = html.find("Sayın") {
            if let Some(b0) = html[start..].find("<b>") {
                let rest = &html[start + b0 + 3..];
                if let Some(b1) = rest.find("</b>") {
                    info.ad_soyad = rest[..b1].trim().to_string();
                }
            }
        }

        if info.ogrenci_no.is_empty() {
            if let Ok(re) = Regex::new(r"\b(20\d{8})\b") {
                if let Some(m) = re.find(html) {
                    info.ogrenci_no = m.as_str().to_string();
                } else if let Some(m) = re.find(&info.username) {
                    info.ogrenci_no = m.as_str().to_string();
                }
            }
        }

        if html.contains("Yönetim Bilişim Sistemleri") || info.bolum.is_empty() {
            info.bolum = "Yönetim Bilişim Sistemleri".into();
            info.fakulte = "İktisadi ve İdari Bilimler Fakültesi".into();
        }
    }

    pub async fn login(&self, username: &str, password: &str) -> bool {
        self.jar.clear();
        let res = match self.http.get(SSO_LOGIN_URL).send().await {
            Ok(r) => r,
            Err(e) => {
                self.mark_down();
                *self.last_error.write().unwrap() =
                    format!("DEBİS sunucusu şu an çevrim dışı (erişilemiyor): {e}");
                return false;
            }
        };
        let first_url = res.url().to_string();
        let text = res.text().await.unwrap_or_default();

        let Some((action, mut pairs)) = parse_keycloak_form(&text, &first_url) else {
            // Already logged in via cookie.
            if self.jar.flat().contains_key("PHPSESSID") {
                let mut info = self.student_info.write().unwrap();
                info.username = username.to_string();
                info.logged_in = true;
                drop(info);
                self.save_session();
                return true;
            }
            *self.last_error.write().unwrap() =
                "Keycloak giriş formu (<form id='kc-form-login'>) bulunamadı!".into();
            return false;
        };

        pairs.retain(|(k, _)| k != "username" && k != "password");
        pairs.push(("username".into(), username.trim().into()));
        pairs.push(("password".into(), password.into()));
        pairs.push(("rememberMe".into(), "on".into()));

        let origin = url::Url::parse(&first_url)
            .ok()
            .map(|u| format!("{}://{}", u.scheme(), u.host_str().unwrap_or("")))
            .unwrap_or_default();

        let post = self
            .http
            .post(&action)
            .header(reqwest::header::REFERER, first_url)
            .header(reqwest::header::ORIGIN, origin)
            .form(&pairs)
            .send()
            .await;

        match post {
            Ok(res) => {
                let post_text = res.text().await.unwrap_or_default();
                let cookies = self.jar.flat();
                if cookies.contains_key("PHPSESSID") || tr_lower(&post_text).contains("çıkış") {
                    {
                        let mut info = self.student_info.write().unwrap();
                        info.username = username.to_string();
                        info.logged_in = true;
                    }
                    self.parse_student_profile(&post_text);
                    let missing_no = self.student_info.read().unwrap().ogrenci_no.is_empty();
                    if missing_no {
                        if let Ok(r) = self
                            .http
                            .get("https://debis.deu.edu.tr/OgrenciIsleri/Ogrenci/OgrenciHarc/index_sso.php")
                            .timeout(Duration::from_secs(6))
                            .send()
                            .await
                        {
                            let t = r.text().await.unwrap_or_default();
                            if let Ok(re) = Regex::new(r"\b(20\d{8})\b") {
                                if let Some(m) = re.find(&t) {
                                    self.student_info.write().unwrap().ogrenci_no =
                                        m.as_str().to_string();
                                }
                            }
                        }
                    }
                    self.save_session();
                    self.server_down.store(false, Ordering::Relaxed);
                    return true;
                }

                let doc = Html::parse_document(&post_text);
                let alert_sel =
                    Selector::parse(".alert-error, .feedback-error, .alert-danger, .alert")
                        .unwrap();
                let msg = doc
                    .select(&alert_sel)
                    .next()
                    .map(|e| text_with_spaces(e))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Giriş başarısız (Geçersiz kullanıcı adı/şifre).".into());
                *self.last_error.write().unwrap() = msg;
                false
            }
            Err(e) => {
                *self.last_error.write().unwrap() = format!("DEBİS giriş hatası: {e}");
                false
            }
        }
    }

    pub async fn logout(&self) {
        let _ = self
            .http
            .get("https://debis.deu.edu.tr/php_library/Cikis.php")
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        self.jar.clear();
        *self.student_info.write().unwrap() = StudentInfo::default();
        *self.dashboard_html.write().unwrap() = None;
        let _ = fs::remove_file(&self.session_file);
    }

    pub async fn get_schedule(&self) -> Vec<ScheduleItem> {
        let mut html = None;
        if !self.server_down.load(Ordering::Relaxed) {
            if let Ok(res) = self
                .http
                .get(SCHEDULE_URL)
                .timeout(self.timeout)
                .send()
                .await
            {
                html = Some(res.text().await.unwrap_or_default());
            }
        }
        self.schedule_from_response(html.as_deref())
    }

    fn schedule_from_response(&self, html: Option<&str>) -> Vec<ScheduleItem> {
        if let Some(html) = html {
            let schedule = self.parse_schedule_html(html);
            if !schedule.is_empty() {
                return schedule;
            }
        }
        // Expired DEBİS sessions often return a successful HTTP login page.
        // A 200 response without a timetable must also use the local copy.
        let schedule = fs::read_to_string(&self.fallback_file)
            .map(|html| self.parse_schedule_html(&html))
            .unwrap_or_default();
        if !schedule.is_empty() {
            tracing::warn!("[DEBİS] canlı ders programı yok; yerel program kullanılıyor");
        }
        schedule
    }

    fn parse_schedule_html(&self, html: &str) -> Vec<ScheduleItem> {
        let doc = Html::parse_document(html);
        let table_sel = Selector::parse("table").unwrap();
        let row_sel = Selector::parse("tr").unwrap();
        let cell_sel = Selector::parse("td, th").unwrap();

        for table in doc.select(&table_sel) {
            let rows: Vec<_> = table.select(&row_sel).collect();
            if rows.is_empty() {
                continue;
            }
            let first_cells: Vec<String> = rows[0]
                .select(&cell_sel)
                .map(|c| text_with_spaces(c).to_uppercase())
                .collect();
            if first_cells.len() < 6
                || !first_cells[0].contains("SAAT")
                || !first_cells[1].contains("PAZARTES")
            {
                continue;
            }

            // Refresh profile fields from the schedule header table.
            let table_text = text_with_spaces(table);
            if table_text.contains("OGRENCİ NO") || table_text.contains("OGRENC NO") {
                if let Ok(re) = Regex::new(r"\b(20\d{8})\b") {
                    if let Some(m) = re.find(&table_text) {
                        self.student_info.write().unwrap().ogrenci_no = m.as_str().to_string();
                    }
                }
                if let Ok(re) = Regex::new(r"ADI\s+SOYADI\s*([A-ZÇĞİÖŞÜ\s]+?)\s*BOLUM") {
                    if let Some(c) = re.captures(&table_text) {
                        self.student_info.write().unwrap().ad_soyad = c[1].trim().to_string();
                    }
                }
            }

            let day_cols = [
                (1usize, "Pazartesi"),
                (2, "Salı"),
                (3, "Çarşamba"),
                (4, "Perşembe"),
                (5, "Cuma"),
                (6, "Cumartesi"),
            ];
            let time_re = Regex::new(r"\d{1,2}:\d{2}").unwrap();
            let mut out = Vec::new();

            for row in rows.iter().skip(1) {
                let cells: Vec<_> = row.select(&cell_sel).collect();
                if cells.len() < 2 {
                    continue;
                }
                let time_str = text_with_spaces(cells[0]);
                let times: Vec<&str> = time_re.find_iter(&time_str).map(|m| m.as_str()).collect();
                let start = times.first().copied().unwrap_or("").to_string();
                let end = times.get(1).copied().unwrap_or("").to_string();

                for (idx, cell) in cells.iter().enumerate().skip(1) {
                    let cell_text = text_with_spaces(*cell);
                    if cell_text.trim().len() < 3 {
                        continue;
                    }
                    let day_name = day_cols
                        .iter()
                        .find(|(i, _)| *i == idx)
                        .map(|(_, name)| name.to_string())
                        .unwrap_or_else(|| format!("Gün {idx}"));
                    let lines = stripped_strings(*cell);

                    let mut course_name = String::new();
                    let mut instructor = String::new();
                    let mut location = String::new();
                    let mut sube = String::new();
                    let mut tip = String::new();
                    let mut devam = "ZORUNLU".to_string();

                    for (line_idx, line) in lines.iter().enumerate() {
                        let low = tr_lower(line);
                        if line.contains('-')
                            && line.chars().any(|c| c.is_ascii_digit())
                            && course_name.is_empty()
                            && !low.contains("şube")
                            && !low.contains("sube")
                            && !low.contains("blok")
                            && !low.contains("salon")
                            && !low.contains("amfi")
                        {
                            course_name = line.clone();
                        } else if low.contains("şube") || low.contains("sube") {
                            sube = line.clone();
                        } else if [
                            "PROF",
                            "DOÇ",
                            "DOC",
                            "DR",
                            "ÖĞR",
                            "OGR",
                            "İSMAİL",
                            "GÖREVLİSİ",
                        ]
                        .iter()
                        .any(|k| line.contains(k))
                        {
                            instructor = line.clone();
                        } else if low.contains("derslik:") {
                            if let Some(next) = lines.get(line_idx + 1) {
                                location = next.clone();
                            }
                        } else if low.contains("ogrenim sekli:") {
                            tip = line
                                .split_once(':')
                                .map(|(_, v)| v.trim().to_string())
                                .unwrap_or_default();
                        } else if low.contains("devam durumu:") {
                            let mut val = line
                                .split_once(':')
                                .map(|(_, v)| v.trim().to_string())
                                .unwrap_or_default();
                            if val.is_empty() {
                                if let Some(next) = lines.get(line_idx + 1) {
                                    val = next.clone();
                                }
                            }
                            devam = if tr_lower(&val).contains("muaf") {
                                "MUAF".into()
                            } else {
                                "ZORUNLU".into()
                            };
                        }
                    }
                    if course_name.is_empty() {
                        for l in &lines {
                            if !l.contains("Yönetim")
                                && !l.contains("İktisadi")
                                && l.chars().count() > 3
                            {
                                course_name = l.clone();
                                break;
                            }
                        }
                    }

                    out.push(ScheduleItem {
                        gun: day_name,
                        saat_baslangic: start.clone(),
                        saat_bitis: end.clone(),
                        icon: match_course_icon(&course_name).to_string(),
                        ders_adi: course_name,
                        ogretim_elemani: instructor,
                        derslik: location,
                        sube: if sube.is_empty() { None } else { Some(sube) },
                        tip: if tip.is_empty() { None } else { Some(tip) },
                        devam_durumu: Some(devam),
                    });
                }
            }

            let day_order = |d: &str| match d {
                "Pazartesi" => 1,
                "Salı" => 2,
                "Çarşamba" => 3,
                "Perşembe" => 4,
                "Cuma" => 5,
                "Cumartesi" => 6,
                "Pazar" => 7,
                _ => 99,
            };
            out.sort_by(|a, b| {
                day_order(&a.gun)
                    .cmp(&day_order(&b.gun))
                    .then_with(|| a.saat_baslangic.cmp(&b.saat_baslangic))
            });
            return out;
        }
        Vec::new()
    }

    pub async fn get_grades(&self) -> Vec<GradeDetail> {
        let Ok(res) = self.http.get(GRADES_OLD_URL).send().await else { return Vec::new(); };
        let text = String::from_utf8_lossy(&res.bytes().await.unwrap_or_default()).into_owned();
        let periods = {
        let doc = Html::parse_document(&text);
        let selector = Selector::parse("select[name=ogretim_donemi_id] option").unwrap();
        let periods: Vec<(String, String)> = doc.select(&selector).filter_map(|o| {
            let value = o.value().attr("value")?;
            if value.is_empty() { return None; }
            Some((value.to_string(), text_with_spaces(o)))
        }).collect();
        periods
        };
        let mut grades = Vec::new();
        for (index, (period, label)) in periods.iter().enumerate() {
            let Ok(res) = self.http.post(GRADES_OLD_URL).form(&[("ogretim_donemi_id", period.as_str())]).send().await else { continue; };
            let html = String::from_utf8_lossy(&res.bytes().await.unwrap_or_default()).into_owned();
            for (value, title) in parse_grade_options(&html) {
                let Some((prefix, name)) = title.split_once(' ') else { continue; };
                let Some((number, name)) = name.split_once(' ') else { continue; };
                let code = format!("{prefix} {number}");
                let fields: Vec<_> = value.split('_').collect();
                let letter = fields.get(1).filter(|x| !x.is_empty()).map(|x| x.to_string());
                let exempt = value.starts_with("M_");
                let mut grade = GradeDetail {
                    ders_kodu: code, ders_adi: name.to_string(),
                    donem: if index == 0 { format!("{label} (Aktif)") } else { label.clone() },
                    durum: if exempt { "Muaf".into() } else if letter.is_some() { "Tamamlandı".into() } else { "Alıyor".into() },
                    harf_notu: letter, ..Default::default()
                };
                if index == 0 && !exempt {
                    if let Ok(res) = self.http.post(GRADES_OLD_URL).form(&[("ogretim_donemi_id", period.as_str()), ("ders", value.as_str()), ("relative", "../../../"), ("ogrenci_no", self.student_info().ogrenci_no.as_str()), ("liste", "")]).send().await {
                        for (kind, date, _, score) in parse_grade_rows(&String::from_utf8_lossy(&res.bytes().await.unwrap_or_default()).into_owned()) {
                            if date.contains("İLAN EDİLMEMİŞ") || score.is_empty() { continue; }
                            let kind = tr_lower(&kind);
                            if kind.contains("arasinav") || kind.contains("ara sinav") { grade.arasinav = Some(score); }
                            else if kind.contains("yariyiliçi") || kind.contains("yariyil içi") { grade.yariyilici = Some(score); }
                            else if kind.contains("yariyilsonu sinav") { grade.final_ = Some(score); }
                            else if kind.contains("bütünleme notu") { grade.butunleme = Some(score); }
                        }
                    }
                }
                grades.push(grade);
            }
        }
        grades
    }

    pub async fn get_cafeteria_menu(&self) -> CafeteriaMenu {
        let Some(html) = self.ensure_dashboard().await else {
            return CafeteriaMenu {
                tarih: Local::now().format("%d.%m.%Y").to_string(),
                ogeler: Vec::new(),
            };
        };
        let doc = Html::parse_document(&html);
        let heading_sel = Selector::parse("h3, h4, h5, strong").unwrap();
        let div_sel = Selector::parse("div").unwrap();
        let p_sel = Selector::parse("p").unwrap();
        let ul_sel = Selector::parse("ul").unwrap();
        let li_sel = Selector::parse("li").unwrap();
        let span_sel = Selector::parse("span").unwrap();

        let Some(heading) = doc
            .select(&heading_sel)
            .find(|e| text_with_spaces(*e).contains("Yemek Men"))
        else {
            return CafeteriaMenu {
                tarih: Local::now().format("%d.%m.%Y").to_string(),
                ogeler: Vec::new(),
            };
        };

        let mut card = None;
        let mut node = heading.parent();
        while let Some(n) = node {
            if n.value().is_element() {
                if let Some(el) = scraper::ElementRef::wrap(n) {
                    let class = el.value().attr("class").unwrap_or("");
                    if class.contains("rounded-lg") {
                        card = Some(el);
                        break;
                    }
                }
            }
            node = n.parent();
        }
        let card = card
            .or_else(|| {
                heading
                    .parent()
                    .and_then(scraper::ElementRef::wrap)
                    .map(|e| e)
            })
            .unwrap_or(heading);

        let raw_date = card
            .select(&p_sel)
            .next()
            .map(text_with_spaces)
            .unwrap_or_else(|| Local::now().format("%d.%m.%Y").to_string());
        let date_re = Regex::new(r"(\d{1,2}\.\d{1,2}\.\d{4})").unwrap();
        let tarih = date_re
            .captures(&raw_date)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| raw_date.replace("Menüsü", "").trim().to_string());

        let mut ogeler = Vec::new();
        if let Some(ul) = card.select(&ul_sel).next() {
            for li in ul.select(&li_sel) {
                let dish = li
                    .select(&span_sel)
                    .next()
                    .map(text_with_spaces)
                    .unwrap_or_else(|| text_with_spaces(li));
                let dish = Regex::new(r"\s+")
                    .unwrap()
                    .replace_all(&dish, " ")
                    .trim()
                    .to_string();
                if dish.chars().count() > 1 {
                    ogeler.push(DishItem {
                        icon: match_food_icon(&dish).to_string(),
                        ad: dish,
                    });
                }
            }
        }

        let _ = div_sel;
        CafeteriaMenu { tarih, ogeler }
    }

    pub async fn get_transcript_summary(&self) -> Option<TranscriptSummary> {
        if self.server_down.load(Ordering::Relaxed) {
            info!("DEBİS erişilemez: bilinen son transkript değerleri kullanılıyor.");
            return Some(TranscriptSummary {
                gno: 3.70,
                toplam_akts: 81,
                toplam_kredi: 65,
            });
        }

        let res = self
            .http
            .post(TRANSCRIPT_URL)
            .header(reqwest::header::REFERER, TRANSCRIPT_REFERER)
            .form(&[("SUBMIT", "TRANSCRIPT GOSTER")])
            .timeout(self.timeout)
            .send()
            .await
            .ok()?;
        let bytes = res.bytes().await.ok()?;
        if !bytes.starts_with(b"%PDF") {
            warn!(
                "Transkript yanıtı geçerli bir PDF değil ({} bayt).",
                bytes.len()
            );
            return None;
        }
        // pypdf akışının Rust karşılığı: belgeyi tamamen RAM'de çözüyoruz.
        // PDF cozumleme CPU-yogun senkron istir: engelleme havuzuna
        // (spawn_blocking) devredilir ki async calisma orduyu tikamasin;
        // panik durumunda sadece bu gorev duser, surec devam eder.
        let extracted = tokio::task::spawn_blocking(move || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pdf_extract::extract_text_from_mem(&bytes)
            }))
        })
        .await;
        let text = match extracted {
            Ok(Ok(Ok(text))) => text,
            Ok(Ok(Err(e))) => {
                warn!("Transkript PDF metni çözülemedi: {e}");
                return None;
            }
            Ok(Err(_)) => {
                warn!("Transkript PDF çözümleyicisi panikledi; varsayılan değerler korunuyor.");
                return None;
            }
            Err(_) => {
                warn!("Transkript PDF görevi iptal edildi; varsayılan değerler korunuyor.");
                return None;
            }
        };

        // "Kümülatif Ortalaması <AKTS> <Kredi> <Kredi*Not> <GNO>" — son eşleşme kazanır.
        let re_full = Regex::new(
            r"(?i)K[üu]m[üu]latif\s*Ortalamas[ıi]\s+(\d+)\s+(\d+)\s+[\d\.]+\s+([\d\.]+)",
        )
        .ok()?;
        let mut found: Option<(u32, u32, f64)> = None;
        for c in re_full.captures_iter(&text) {
            found = Some((
                c[1].parse::<u32>().unwrap_or(0),
                c[2].parse::<u32>().unwrap_or(0),
                c[3].parse::<f64>().unwrap_or(0.0),
            ));
        }

        if found.is_none() {
            // Yedek desen: satırları bölünmüş PDF metninde sadece GNO'yu yakala.
            if let Ok(re_loose) =
                Regex::new(r"(?i)K[üu]m[üu]latif\s*Ortalamas[ıi][\s\S]{0,60}?(\d+[.,]\d{1,2})")
            {
                for c in re_loose.captures_iter(&text) {
                    let v = c[1].replace(',', ".");
                    if let Ok(gno) = v.parse::<f64>() {
                        found = Some((0, 0, gno));
                    }
                }
            }
        }

        match found {
            Some((akts, kredi, gno)) => {
                info!("Transkript analizi: GNO={gno:.2} | AKTS={akts} | Kredi={kredi}");
                Some(TranscriptSummary {
                    gno,
                    toplam_akts: akts,
                    toplam_kredi: kredi,
                })
            }
            None => {
                warn!("Transkript PDF'inde kümülatif ortalama satırı bulunamadı.");
                None
            }
        }
    }

    /// Açılışta bağlantı havuzunu ısıtır: DNS + TCP + TLS el sıkışması
    /// kurulur, kimlik bilgisi hiçbir yere gönderilmez. İlk gerçek istek
    /// (login) böylece el sıkışma maliyeti ödemeden başlar.
    pub async fn prewarm(&self) {
        match self
            .http
            .get("https://debis.deu.edu.tr/debis.php")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => info!("[DEBİS] bağlantı ön-ısınması: HTTP {}", r.status()),
            Err(e) => warn!("[DEBİS] bağlantı ön-ısınması başarısız: {e}"),
        }
    }

    pub async fn ping_heartbeat(&self) -> bool {
        if self.server_down.load(Ordering::Relaxed) {
            return false;
        }
        match self
            .http
            .get(KEEP_ALIVE_URL)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => r.status().is_success(),
            Err(_) => false,
        }
    }
}

fn parse_grades_html(text: &str) -> Vec<GradeDetail> {
    let doc = Html::parse_document(text);
    let table_sel = Selector::parse("table").unwrap();
    let row_sel = Selector::parse("tr").unwrap();
    let cell_sel = Selector::parse("td, th").unwrap();
    let code_re = Regex::new(r"([A-ZÇĞİÖŞÜ]{2,5}\s*\d{3,4})").unwrap();
    let letter_re = Regex::new(r"^(AA|BA|BB|CB|CC|DC|DD|FD|FF|B|M|Y|D)\b").unwrap();
    let mut grades = Vec::new();

    for (t_idx, table) in doc.select(&table_sel).enumerate() {
        let term = if t_idx == 0 {
            "2026-2027 Güz (Aktif)"
        } else {
            "Geçmiş Dönemler / Muafiyet"
        };
        for row in table.select(&row_sel).skip(1) {
            let cells: Vec<_> = row.select(&cell_sel).collect();
            if cells.len() < 3 {
                continue;
            }
            let raw_course = text_with_spaces(cells[0]);
            let status_text = text_with_spaces(cells[2]);
            let (code, name) = if let Some(c) = code_re.captures(&raw_course) {
                let code = c[1].trim().to_string();
                let name = raw_course.replacen(&code, "", 1).trim().to_string();
                (code, name)
            } else {
                match raw_course.rsplit_once(' ') {
                    Some((n, c)) => (c.to_string(), n.to_string()),
                    None => (String::new(), raw_course.clone()),
                }
            };
            let harf = letter_re.captures(&status_text).map(|c| c[1].to_string());
            grades.push(GradeDetail {
                ders_kodu: code,
                ders_adi: name,
                durum: if status_text.is_empty() {
                    "Alıyor".into()
                } else {
                    status_text.clone()
                },
                donem: term.to_string(),
                icon: match_grade_icon(harf.as_deref().unwrap_or(&status_text)).to_string(),
                harf_notu: harf,
                ..Default::default()
            });
        }
    }
    grades
}

fn parse_grade_options(text: &str) -> Vec<(String, String)> {
    let doc = Html::parse_document(text);
    let sel_sel = Selector::parse("select[name=ders] option").unwrap();
    doc.select(&sel_sel)
        .filter_map(|opt| {
            let value = opt.value().attr("value")?.to_string();
            let label = text_with_spaces(opt);
            if value.is_empty() || value == "0" || label.contains("Seçiniz") {
                None
            } else {
                Some((value, label))
            }
        })
        .collect()
}

fn parse_grade_rows(text: &str) -> Vec<(String, String, String, String)> {
    let doc = Html::parse_document(text);
    let row_sel = Selector::parse("tr").unwrap();
    let cell_sel = Selector::parse("td, th").unwrap();
    let mut out = Vec::new();
    for row in doc.select(&row_sel) {
        let tds: Vec<String> = row.select(&cell_sel).map(text_with_spaces).collect();
        if tds.len() < 5 || tds[0].contains("DEĞERLENDİRME ADI") {
            continue;
        }
        let score = tds
            .get(4)
            .cloned()
            .or_else(|| tds.get(3).cloned())
            .unwrap_or_default();
        out.push((
            tds[0].clone(),
            tds[1].clone(),
            tds.get(2).cloned().unwrap_or_default(),
            score,
        ));
    }
    out
}

fn parse_keycloak_form(text: &str, first_url: &str) -> Option<(String, Vec<(String, String)>)> {
    let doc = Html::parse_document(text);
    let form_sel = Selector::parse("form#kc-form-login").unwrap();
    let form = doc.select(&form_sel).next()?;
    let action = form.value().attr("action").unwrap_or("").to_string();
    if action.is_empty() {
        return None;
    }
    let action = if action.starts_with("http") {
        action
    } else {
        url::Url::parse(first_url)
            .ok()
            .and_then(|base| base.join(&action).ok())
            .map(|u| u.to_string())
            .unwrap_or(action)
    };
    let input_sel = Selector::parse("input").unwrap();
    let pairs: Vec<(String, String)> = form
        .select(&input_sel)
        .filter_map(|input| {
            input.value().attr("name").map(|name| {
                (
                    name.to_string(),
                    input.value().attr("value").unwrap_or("").to_string(),
                )
            })
        })
        .collect();
    Some((action, pairs))
}

pub fn match_course_icon(course_name: &str) -> &'static str {
    let n = tr_lower(course_name);
    if ["ybs", "yönetim bilişim", "yonetim bilisim", "bilişim"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-laptop-code"
    } else if ["yazılım", "yazilim", "kodlama"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-code"
    } else if [
        "bilgisayar",
        "programlama",
        "algoritma",
        "veri",
        "donanım",
        "sistem",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-microchip"
    } else if [
        "işletme",
        "isletme",
        "pazarlama",
        "finans",
        "yönetim",
        "strateji",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-briefcase"
    } else if ["muhasebe", "maliyet", "vergi"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-calculator"
    } else if ["hukuk", "borçlar", "medeni", "ticaret", "anayasa"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-scale-balanced"
    } else if [
        "ingilizce",
        "english",
        "yabancı dil",
        "almanca",
        "fransızca",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-language"
    } else if ["matematik", "kalkülüs", "lineer", "cebir"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-square-root-variable"
    } else if ["istatistik", "olasılık", "ekonometri"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-chart-line"
    } else if ["beden", "spor", "jimnastik"].iter().any(|k| n.contains(k)) {
        "fa-solid fa-person-running"
    } else {
        "fa-solid fa-graduation-cap"
    }
}

pub fn match_grade_icon(grade: &str) -> &'static str {
    let g = grade.to_uppercase();
    if g.contains("AA") {
        "fa-solid fa-star text-warning"
    } else if ["BA", "BB", "CB", "CC", "GEÇTİ", "GECTI", "BAŞARILI"]
        .iter()
        .any(|k| g.contains(k))
    {
        "fa-solid fa-circle-check text-success"
    } else if g.contains("MUAF") {
        "fa-solid fa-shield-halved"
    } else if ["DC", "DD", "FD", "FF", "KALDI", "DEVAMSIZ"]
        .iter()
        .any(|k| g.contains(k))
    {
        "fa-solid fa-circle-xmark text-danger"
    } else {
        "fa-solid fa-clock text-muted"
    }
}

pub fn match_food_icon(dish_name: &str) -> &'static str {
    let n = tr_lower(dish_name);
    if ["yoğurt", "yogurt", "cacık", "cacik", "çorba", "corba"]
        .iter()
        .any(|k| n.contains(k))
    {
        "fa-solid fa-bowl-food"
    } else if [
        "tatlı",
        "tatli",
        "revani",
        "baklava",
        "puding",
        "helva",
        "kemalpaşa",
        "meyve",
        "kavun",
        "karpuz",
        "elma",
        "armut",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-cake-candles"
    } else if [
        "erişte", "eriste", "pilav", "makarna", "bulgur", "mantı", "börek", "borek",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-wheat-awn"
    } else if [
        "ayran",
        "meyve suyu",
        "komposto",
        "hoşaf",
        "hosaf",
        "limonata",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-mug-hot"
    } else if [
        "köfte",
        "kofte",
        "tavuk",
        "kebap",
        "et",
        "balık",
        "güveç",
        "karnıyarık",
        "musakka",
        "nohut",
        "kuru fasulye",
        "mercimek",
        "yemeği",
        "sote",
        "türlü",
        "dolma",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "fa-solid fa-utensils"
    } else {
        "fa-solid fa-plate-wheat"
    }
}

#[cfg(test)]
mod schedule_tests {
    use super::*;

    #[test]
    fn login_page_and_network_failure_use_saved_timetable() {
        let dir = std::env::temp_dir().join(format!("ayna-schedule-{}", uuid::Uuid::new_v4()));
        let cfg = AppConfig { data_dir: dir, ..AppConfig::from_env() };
        let client = DebisClient::new(&cfg);
        let expected = client.parse_schedule_html(include_str!("../../assets/dersprogram.html"));
        assert!(!expected.is_empty(), "saved timetable must contain courses");
        for html in [None, Some("<html><form id='kc-form-login'>Login</form></html>"), Some("")] {
            let items = client.schedule_from_response(html);
            assert_eq!(items.len(), expected.len());
            assert_eq!(items[0].ders_adi, expected[0].ders_adi);
        }
    }

    #[test]
    fn live_timetable_takes_precedence_over_local_copy() {
        let dir = std::env::temp_dir().join(format!("ayna-schedule-{}", uuid::Uuid::new_v4()));
        let cfg = AppConfig { data_dir: dir, ..AppConfig::from_env() };
        let client = DebisClient::new(&cfg);
        let html = "<table><tr><th>SAAT</th><th>PAZARTESI</th><th>SALI</th><th>CARSAMBA</th><th>PERSEMBE</th><th>CUMA</th></tr><tr><td>09:00 - 10:00</td><td>TEST 101-Canli Ders</td></tr></table>";
        let items = client.schedule_from_response(Some(html));
        assert_eq!(items.len(), 1);
        assert!(items[0].ders_adi.contains("TEST 101"));
    }
}
