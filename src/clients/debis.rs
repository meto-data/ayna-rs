use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate, NaiveTime, Weekday};
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::http::{
    add_deu_tls_roots, decode_iso8859_9, default_headers, stripped_strings, text_with_spaces,
    tr_lower, PersistentJar,
};
use crate::config::AppConfig;

const DASHBOARD_URL: &str = "https://debis.deu.edu.tr/debis.php?token=1";
const SSO_LOGIN_URL: &str = "https://debis.deu.edu.tr/sso_login.php";
const LOGOUT_URL: &str = "https://debis.deu.edu.tr/sso_cikis.php";
const KEEP_ALIVE_URL: &str = "https://debis.deu.edu.tr/debis.php";
const OBS_BASE_URL: &str = "https://obs.deu.edu.tr";
const OBS_SSO_URL: &str = "https://obs.deu.edu.tr/sso_login.php";
const OBS_LOGIN_URL: &str = "https://obs.deu.edu.tr/login.php";
const OBS_LOGOUT_URL: &str = "https://obs.deu.edu.tr/logout.php";
const OBS_INDEX_URL: &str = "https://obs.deu.edu.tr/index.php";
const OBS_PING_URL: &str = "https://obs.deu.edu.tr/ping.php";
const OBS_SCHEDULE_URL: &str = "https://obs.deu.edu.tr/modules/ogrenci/dersprogramim/index.php";
const OBS_SCHEDULE_AJAX_URL: &str =
    "https://obs.deu.edu.tr/modules/ogrenci/dersprogramim/index.ajax.php";
const OBS_GRADES_URL: &str = "https://obs.deu.edu.tr/modules/ogrenci/notgoruntuleme/index.php";
const OBS_GRADES_AJAX_URL: &str =
    "https://obs.deu.edu.tr/modules/ogrenci/notgoruntuleme/index.ajax.php";
const OBS_COURSES_URL: &str = "https://obs.deu.edu.tr/modules/ogrenci/aldigimdersler/index.php";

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
pub struct ExamMeta {
    #[serde(default)]
    pub sinif_ort: Option<String>,
    #[serde(default)]
    pub ilan_tarihi: Option<String>,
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
    #[serde(default)]
    pub exam_meta: HashMap<String, ExamMeta>,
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
    #[serde(default)]
    domain_cookies: HashMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    exempt_codes: Vec<String>,
    #[serde(default)]
    exempt_names: Vec<String>,
}

pub struct DebisClient {
    pub session_file: PathBuf,
    pub jar: Arc<PersistentJar>,
    pub http: reqwest::Client,
    student_info: RwLock<StudentInfo>,
    dashboard_html: RwLock<Option<String>>,
    instructors_by_code: RwLock<HashMap<String, String>>,
    exempt_codes: RwLock<HashSet<String>>,
    exempt_names: RwLock<HashSet<String>>,
    exempt_checked: AtomicBool,
    last_error: RwLock<String>,
    debis_down: AtomicBool,
    last_debis_down_check: Mutex<Option<Instant>>,
    obs_down: AtomicBool,
    last_obs_down_check: Mutex<Option<Instant>>,
    allow_owner_fallback: AtomicBool,
    fallback_file: PathBuf,
    timeout: Duration,
}

impl DebisClient {
    pub fn new(cfg: &AppConfig) -> Self {
        let jar = Arc::new(PersistentJar::new());
        let http = add_deu_tls_roots(reqwest::Client::builder())
            .cookie_provider(jar.clone())
            .default_headers(default_headers())
            .redirect(reqwest::redirect::Policy::limited(12))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("DEBİS HTTP client");
        let allow_owner_fallback = !cfg.data_path(".owner_fallback_disabled").exists();
        let client = Self {
            session_file: cfg.data_path(".debis_session.json"),
            jar,
            http,
            student_info: RwLock::new(StudentInfo::default()),
            dashboard_html: RwLock::new(None),
            instructors_by_code: RwLock::new(HashMap::new()),
            exempt_codes: RwLock::new(HashSet::new()),
            exempt_names: RwLock::new(HashSet::new()),
            exempt_checked: AtomicBool::new(false),
            last_error: RwLock::new(String::new()),
            debis_down: AtomicBool::new(false),
            last_debis_down_check: Mutex::new(None),
            obs_down: AtomicBool::new(false),
            last_obs_down_check: Mutex::new(None),
            allow_owner_fallback: AtomicBool::new(allow_owner_fallback),
            fallback_file: cfg.assets_dir.join("dersprogram.html"),
            timeout: Duration::from_secs(15),
        };
        client.load_session();
        client
    }

    pub fn set_allow_owner_fallback(&self, allow: bool) {
        self.allow_owner_fallback.store(allow, Ordering::Relaxed);
    }

    pub fn student_info(&self) -> StudentInfo {
        self.student_info.read().unwrap().clone()
    }

    pub fn update_student_fields<F: FnOnce(&mut StudentInfo)>(&self, f: F) {
        f(&mut self.student_info.write().unwrap());
    }

    pub fn is_debis_down(&self) -> bool {
        self.debis_down.load(Ordering::Relaxed)
    }

    pub fn is_obs_down(&self) -> bool {
        self.obs_down.load(Ordering::Relaxed)
    }

    pub fn is_server_down(&self) -> bool {
        self.is_debis_down() && self.is_obs_down()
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
        if data.cookies.is_empty() && data.domain_cookies.is_empty() {
            return false;
        }
        if !data.domain_cookies.is_empty() {
            self.jar.seed_domains(&data.domain_cookies);
        } else {
            self.jar.seed_flat(&data.cookies);
        }
        let mut info = data.student_info;
        if info.ogrenci_no.is_empty() {
            if let Ok(re) = Regex::new(r"\b(20\d{8})\b") {
                if let Some(m) = re.find(&info.username) {
                    info.ogrenci_no = m.as_str().to_string();
                }
            }
        }
        if info.bolum.is_empty() && self.allow_owner_fallback.load(Ordering::Relaxed) {
            info.bolum = "Yönetim Bilişim Sistemleri".into();
            info.fakulte = "İktisadi ve İdari Bilimler Fakültesi".into();
        }
        *self.student_info.write().unwrap() = info;
        if !data.exempt_codes.is_empty() || !data.exempt_names.is_empty() {
            *self.exempt_codes.write().unwrap() = data.exempt_codes.into_iter().collect();
            *self.exempt_names.write().unwrap() = data.exempt_names.into_iter().collect();
            self.exempt_checked.store(true, Ordering::Relaxed);
        }
        true
    }

    pub fn save_session(&self) -> bool {
        let ex_codes: Vec<String> = self.exempt_codes.read().unwrap().iter().cloned().collect();
        let ex_names: Vec<String> = self.exempt_names.read().unwrap().iter().cloned().collect();
        let payload = serde_json::json!({
            "saved_at": Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "student_info": self.student_info(),
            "cookies": self.jar.flat(),
            "domain_cookies": self.jar.export_domains(),
            "exempt_codes": ex_codes,
            "exempt_names": ex_names,
        });
        match crate::clients::http::write_secret_atomic(
            &self.session_file,
            &serde_json::to_vec_pretty(&payload).unwrap_or_default(),
        ) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("[DEBİS] oturum kaydedilemedi: {e}");
                false
            }
        }
    }

    fn mark_debis_down(&self) {
        self.debis_down.store(true, Ordering::Relaxed);
        *self.last_debis_down_check.lock().unwrap() = Some(Instant::now());
    }

    fn clear_debis_down(&self) {
        self.debis_down.store(false, Ordering::Relaxed);
    }

    fn can_try_debis(&self) -> bool {
        if !self.debis_down.load(Ordering::Relaxed) {
            return true;
        }
        self.last_debis_down_check
            .lock()
            .unwrap()
            .map(|t| t.elapsed() >= Duration::from_secs(120))
            .unwrap_or(true)
    }

    fn mark_obs_down(&self) {
        self.obs_down.store(true, Ordering::Relaxed);
        *self.last_obs_down_check.lock().unwrap() = Some(Instant::now());
    }

    fn clear_obs_down(&self) {
        self.obs_down.store(false, Ordering::Relaxed);
    }

    fn can_try_obs(&self) -> bool {
        if !self.obs_down.load(Ordering::Relaxed) {
            return true;
        }
        self.last_obs_down_check
            .lock()
            .unwrap()
            .map(|t| t.elapsed() >= Duration::from_secs(120))
            .unwrap_or(true)
    }

    pub async fn is_logged_in(&self) -> bool {
        let debis_alive = if self.can_try_debis() {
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
                    let bytes = res.bytes().await.unwrap_or_default();
                    let text = decode_iso8859_9(&bytes);
                    if !text.contains("kc-form-login")
                        && !final_url.contains("sso_login.php")
                        && !final_url.contains("sso.deu.edu.tr")
                        && status.is_success()
                    {
                        *self.dashboard_html.write().unwrap() = Some(text.clone());
                        self.parse_student_profile(&text);
                        self.clear_debis_down();
                        true
                    } else {
                        false
                    }
                }
                Err(_) => {
                    self.mark_debis_down();
                    false
                }
            }
        } else {
            false
        };

        if debis_alive || self.ensure_obs_logged_in().await {
            self.student_info.write().unwrap().logged_in = true;
            return true;
        }

        self.student_info.write().unwrap().logged_in = false;
        false
    }

    pub async fn ensure_dashboard(&self) -> Option<String> {
        if let Some(html) = self.dashboard_html() {
            return Some(html);
        }
        if !self.can_try_debis() {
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
                let bytes = res.bytes().await.unwrap_or_default();
                let text = decode_iso8859_9(&bytes);
                if status.is_success()
                    && !text.contains("kc-form-login")
                    && !final_url.contains("sso_login.php")
                    && !final_url.contains("sso.deu.edu.tr")
                {
                    self.clear_debis_down();
                    *self.dashboard_html.write().unwrap() = Some(text.clone());
                    self.parse_student_profile(&text);
                    return Some(text);
                }
            }
            Err(_) => {
                self.mark_debis_down();
            }
        }
        None
    }

    async fn fetch_fresh_dashboard(&self) -> Option<String> {
        if !self.can_try_debis() {
            return None;
        }
        let res = match self
            .http
            .get(DASHBOARD_URL)
            .timeout(self.timeout)
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => {
                self.mark_debis_down();
                return None;
            }
        };
        let status = res.status();
        let final_url = res.url().to_string();
        let bytes = res.bytes().await.unwrap_or_default();
        let text = decode_iso8859_9(&bytes);
        if status.is_success()
            && !text.contains("kc-form-login")
            && !final_url.contains("sso_login.php")
            && !final_url.contains("sso.deu.edu.tr")
        {
            self.clear_debis_down();
            *self.dashboard_html.write().unwrap() = Some(text.clone());
            self.parse_student_profile(&text);
            return Some(text);
        }
        None
    }

    /// OBS oturumunun açık olmasını garanti eder; açıksa `true` döner.
    /// Kapalıysa (ve DEBİS ayaktaysa) Keycloak çerezleriyle `obs.deu.edu.tr/sso_login.php` dener.
    pub async fn ensure_obs_logged_in(&self) -> bool {
        if !self.can_try_obs() {
            return false;
        }
        match self
            .http
            .get(OBS_INDEX_URL)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            Ok(res) => {
                let status = res.status();
                let final_url = res.url().to_string();
                let bytes = res.bytes().await.unwrap_or_default();
                let text = decode_iso8859_9(&bytes);
                if status.is_success()
                    && !final_url.contains("login.php")
                    && (text.contains("Genel Bilgiler") || text.contains("Ders Program"))
                {
                    self.clear_obs_down();
                    self.parse_obs_profile(&text);
                    return true;
                }
            }
            Err(_) => {
                self.mark_obs_down();
                return false;
            }
        }
        if !self.is_debis_down() {
            if let Ok(res) = self
                .http
                .get(OBS_SSO_URL)
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                let status = res.status();
                let final_url = res.url().to_string();
                let bytes = res.bytes().await.unwrap_or_default();
                let text = decode_iso8859_9(&bytes);
                if status.is_success()
                    && !final_url.contains("login.php")
                    && !final_url.contains("sso_error")
                    && !text.contains("kc-form-login")
                    && (text.contains("Genel Bilgiler") || text.contains("Ders Program"))
                {
                    self.clear_obs_down();
                    self.parse_obs_profile(&text);
                    self.save_session();
                    return true;
                }
            }
        }
        false
    }

    fn parse_obs_profile(&self, html: &str) {
        let doc = Html::parse_document(html);
        let row_sel = Selector::parse("tr").unwrap();
        let cell_sel = Selector::parse("td, th").unwrap();
        let mut info = self.student_info.write().unwrap();
        for row in doc.select(&row_sel) {
            let cells: Vec<String> = row.select(&cell_sel).map(text_with_spaces).collect();
            if cells.len() < 2 {
                continue;
            }
            let key = tr_lower(&cells[0]);
            let val = cells[1].trim();
            if val.is_empty() {
                continue;
            }
            if key.contains("öğrenci no") || key.contains("ogrenci no") || key.contains("öğrenci numaras") {
                info.ogrenci_no = val.to_string();
            } else if key.contains("ad soyad") {
                info.ad_soyad = val.to_string();
            } else if key.contains("fakülte") || key.contains("fakulte") || key.contains("birim ad") {
                info.fakulte = val.to_string();
            } else if key.contains("bölüm") || key.contains("bolum") || key.contains("program ad") {
                info.bolum = val.to_string();
            }
        }
    }

    fn parse_student_profile(&self, html: &str) {
        let mut info = self.student_info.write().unwrap();
        let name_re = Regex::new(r"(?i)([A-ZÇĞİÖŞÜ\s]+?)\s+Hoş Geldiniz").ok();
        if let Some(re) = name_re {
            if let Some(c) = re.captures(html) {
                let candidate = c[1].trim();
                if candidate.chars().count() >= 3 && !candidate.contains('<') {
                    info.ad_soyad = candidate.to_string();
                }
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

        if html.contains("Yönetim Bilişim Sistemleri")
            || (info.bolum.is_empty() && self.allow_owner_fallback.load(Ordering::Relaxed))
        {
            info.bolum = "Yönetim Bilişim Sistemleri".into();
            if info.fakulte.is_empty() {
                info.fakulte = "İktisadi ve İdari Bilimler Fakültesi".into();
            }
        }
    }

    fn split_obs_credentials(login_user: &str) -> Option<(&str, String)> {
        let local = login_user.split('@').next().unwrap_or("").trim();
        if local.is_empty() || local.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let domain = login_user
            .split_once('@')
            .map(|(_, d)| format!("@{d}"))
            .unwrap_or_else(|| "@ogr.deu.edu.tr".to_string());
        Some((local, domain))
    }

    async fn try_obs_direct_fallback(&self, login_user: &str, password: &str) -> bool {
        let Some((local, domain)) = Self::split_obs_credentials(login_user) else {
            return false;
        };
        if !self.login_obs_direct(local, password, &domain).await {
            return false;
        }
        {
            let mut info = self.student_info.write().unwrap();
            info.username = login_user.to_string();
            info.logged_in = true;
        }
        self.save_session();
        warn!("[DEBİS→OBS] DEBİS SSO kapalı/başarısız ancak doğrudan OBS oturumu açıldı ({login_user}); program/notlar/GANO aktif");
        true
    }

    pub async fn login(&self, username: &str, password: &str) -> bool {
        self.jar.clear();
        let trimmed = username.trim();
        let login_user = if trimmed.contains('@') {
            trimmed.to_string()
        } else {
            format!("{trimmed}@ogr.deu.edu.tr")
        };

        let res = match self.http.get(SSO_LOGIN_URL).send().await {
            Ok(r) => r,
            Err(e) => {
                self.mark_debis_down();
                *self.last_error.write().unwrap() =
                    format!("DEBİS sunucusu şu an çevrim dışı (erişilemiyor): {e}");
                return self.try_obs_direct_fallback(&login_user, password).await;
            }
        };
        let first_url = res.url().to_string();
        let text = res.text().await.unwrap_or_default();

        let Some((action, mut pairs)) = parse_keycloak_form(&text, &first_url) else {
            if self.jar.flat().contains_key("PHPSESSID") {
                self.clear_debis_down();
                {
                    let mut info = self.student_info.write().unwrap();
                    info.username = login_user.clone();
                    info.logged_in = true;
                }
                if !self.ensure_obs_logged_in().await {
                    if let Some((local, domain)) = Self::split_obs_credentials(&login_user) {
                        let _ = self.login_obs_direct(local, password, &domain).await;
                    }
                }
                self.save_session();
                return true;
            }
            self.mark_debis_down();
            *self.last_error.write().unwrap() =
                "Keycloak giriş formu (<form id='kc-form-login'>) bulunamadı!".into();
            return self.try_obs_direct_fallback(&login_user, password).await;
        };

        pairs.retain(|(k, _)| k != "username" && k != "password" && k != "rememberMe");
        pairs.push(("username".into(), login_user.clone()));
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
                let final_url = res.url().to_string();
                let post_bytes = res.bytes().await.unwrap_or_default();
                let post_text = decode_iso8859_9(&post_bytes);
                let on_portal = final_url.contains("debis.deu.edu.tr/debis.php")
                    || (!final_url.contains("sso.deu.edu.tr")
                        && (self.jar.flat().contains_key("PHPSESSID")
                            || tr_lower(&post_text).contains("çıkış")));
                if on_portal && !post_text.contains("kc-form-login") {
                    self.clear_debis_down();
                    *self.dashboard_html.write().unwrap() = Some(post_text.clone());
                    {
                        let mut info = self.student_info.write().unwrap();
                        info.username = login_user.clone();
                        info.logged_in = true;
                    }
                    self.parse_student_profile(&post_text);

                    // OBS'ye SSO ile bağlan; öğrenci numarası ile girişte OBS
                    // `sso_error=account` döndürürse doğrudan ad.soyad formunu dene.
                    let mut obs_ok = self.ensure_obs_logged_in().await;
                    if !obs_ok {
                        if let Some((local, domain)) = Self::split_obs_credentials(&login_user) {
                            obs_ok = self.login_obs_direct(local, password, &domain).await;
                        }
                    }
                    if obs_ok {
                        info!("[DEBİS+OBS] SSO ve OBS oturumu açıldı ({login_user})");
                    } else {
                        warn!("[DEBİS] Portal açıldı ancak OBS SSO eşleşmedi ({login_user}); yerel önbellek devrede");
                    }

                    self.save_session();
                    return true;
                }

                let msg = {
                    let doc = Html::parse_document(&post_text);
                    let alert_sel =
                        Selector::parse(".alert-error, .feedback-error, .alert-danger, .alert")
                            .unwrap();
                    doc.select(&alert_sel)
                        .next()
                        .map(|e| text_with_spaces(e))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Giriş başarısız (Geçersiz kullanıcı adı/şifre).".into())
                };
                *self.last_error.write().unwrap() = msg;
                self.try_obs_direct_fallback(&login_user, password).await
            }
            Err(e) => {
                self.mark_debis_down();
                *self.last_error.write().unwrap() = format!("DEBİS giriş hatası: {e}");
                self.try_obs_direct_fallback(&login_user, password).await
            }
        }
    }

    async fn login_obs_direct(&self, mail_local: &str, password: &str, domain: &str) -> bool {
        let _ = self.http.get(OBS_LOGIN_URL).send().await;
        let Ok(res) = self
            .http
            .post(OBS_LOGIN_URL)
            .header(reqwest::header::REFERER, OBS_LOGIN_URL)
            .header(reqwest::header::ORIGIN, OBS_BASE_URL)
            .form(&[
                ("mail", mail_local),
                ("pass", password),
                ("mail_domain", domain),
            ])
            .send()
            .await
        else {
            self.mark_obs_down();
            return false;
        };
        let status = res.status();
        let final_url = res.url().to_string();
        let bytes = res.bytes().await.unwrap_or_default();
        let text = decode_iso8859_9(&bytes);
        if status.is_success()
            && !final_url.contains("login.php")
            && (text.contains("Genel Bilgiler") || text.contains("Ders Program"))
        {
            self.clear_obs_down();
            self.parse_obs_profile(&text);
            true
        } else {
            false
        }
    }

    pub async fn logout(&self) {
        let _ = tokio::join!(
            self.http
                .get(LOGOUT_URL)
                .timeout(Duration::from_secs(5))
                .send(),
            self.http
                .get(OBS_LOGOUT_URL)
                .timeout(Duration::from_secs(5))
                .send(),
        );
        self.jar.clear();
        self.clear_debis_down();
        self.clear_obs_down();
        *self.student_info.write().unwrap() = StudentInfo::default();
        *self.dashboard_html.write().unwrap() = None;
        self.instructors_by_code.write().unwrap().clear();
        self.exempt_codes.write().unwrap().clear();
        self.exempt_names.write().unwrap().clear();
        self.exempt_checked.store(false, Ordering::Relaxed);
        let _ = fs::remove_file(&self.session_file);
    }

    pub async fn ensure_exempt_loaded(&self) {
        if self.exempt_checked.load(Ordering::Relaxed)
            || !self.exempt_codes.read().unwrap().is_empty()
        {
            return;
        }
        if !self.can_try_obs() || !self.ensure_obs_logged_in().await {
            return;
        }
        let rows = self.fetch_aldigimdersler_rows().await;
        if !rows.is_empty() {
            let mut ex_c = self.exempt_codes.write().unwrap();
            let mut ex_n = self.exempt_names.write().unwrap();
            for r in &rows {
                if tr_lower(&r.durum).contains("muaf") {
                    if let Some(code) = extract_course_code(&r.ders_kodu) {
                        ex_c.insert(code);
                    }
                    let norm = normalize_course_name(&r.ders_adi);
                    if !norm.is_empty() {
                        ex_n.insert(norm);
                    }
                }
            }
            self.exempt_checked.store(true, Ordering::Relaxed);
            drop(ex_c);
            drop(ex_n);
            self.save_session();
        }
    }

    pub fn is_course_exempt(&self, code: &str, title: &str) -> bool {
        let ex_c = self.exempt_codes.read().unwrap();
        let ex_n = self.exempt_names.read().unwrap();

        if let Some(c) = extract_course_code(code).or_else(|| extract_course_code(title)) {
            if ex_c.contains(&c) {
                return true;
            }
            let compact = c.replace(' ', "");
            if ex_c.iter().any(|x| x.replace(' ', "") == compact) {
                return true;
            }
        }
        let norm_title = normalize_course_name(title);
        if !norm_title.is_empty() && ex_n.contains(&norm_title) {
            return true;
        }
        // Yalnızca OBS'den henüz hiç muafiyet listesi okunamadıysa ve sahip
        // fallback'i açıksa eski Yabancı Dil kuralına düş.
        if ex_c.is_empty()
            && ex_n.is_empty()
            && self.allow_owner_fallback.load(Ordering::Relaxed)
        {
            let low = tr_lower(title);
            return low.contains("yabanci dil") && !low.contains("mesleki");
        }
        false
    }

    async fn fetch_obs_schedule_html(&self) -> Option<String> {
        if !self.ensure_obs_logged_in().await {
            return None;
        }
        let res = self
            .http
            .get(OBS_SCHEDULE_URL)
            .timeout(self.timeout)
            .send()
            .await
            .ok()?;
        let page_html = decode_iso8859_9(&res.bytes().await.ok()?);
        let donem_options = parse_select_options(&page_html, "select#donem option");
        if donem_options.is_empty() {
            return None;
        }

        let now = Local::now();
        let today = now.date_naive();
        let target_date = match now.weekday() {
            Weekday::Sat => today + chrono::Duration::days(2),
            Weekday::Sun => today + chrono::Duration::days(1),
            Weekday::Fri
                if now.time()
                    >= NaiveTime::from_hms_opt(17, 0, 0).unwrap_or(NaiveTime::MIN) =>
            {
                today + chrono::Duration::days(3)
            }
            _ => today,
        };
        #[derive(Deserialize)]
        struct ObsOpt {
            #[serde(rename = "optionValue", default)]
            option_value: String,
        }

        // İlk geçiş: hedef tarih (hafta sonuysa gelecek Pazartesi) içeren haftayı bul.
        let mut fallback_pair: Option<(String, String)> = None;
        for (donem_val, _) in &donem_options {
            let Ok(wres) = self
                .http
                .post(OBS_SCHEDULE_AJAX_URL)
                .header("X-Requested-With", "XMLHttpRequest")
                .header(reqwest::header::REFERER, OBS_SCHEDULE_URL)
                .header(reqwest::header::ORIGIN, OBS_BASE_URL)
                .form(&[("islem", "haftalar"), ("donem", donem_val.as_str())])
                .timeout(self.timeout)
                .send()
                .await
            else {
                continue;
            };
            let wtext = decode_iso8859_9(&wres.bytes().await.unwrap_or_default());
            let Ok(weeks) = serde_json::from_str::<Vec<ObsOpt>>(&wtext) else {
                continue;
            };
            let valid_weeks: Vec<String> = weeks
                .into_iter()
                .map(|w| w.option_value)
                .filter(|v| !v.is_empty())
                .collect();
            if valid_weeks.is_empty() {
                continue;
            }
            if fallback_pair.is_none() {
                fallback_pair = Some((donem_val.clone(), valid_weeks[0].clone()));
            }
            if let Some(matched_idx) = valid_weeks
                .iter()
                .position(|w| week_contains_date(w, target_date))
            {
                let mut candidates = vec![valid_weeks[matched_idx].clone()];
                if let Some(next_w) = valid_weeks.get(matched_idx + 1) {
                    candidates.push(next_w.clone());
                }
                for cand in candidates {
                    if let Some(hdp) = self.fetch_obs_hdp_html(donem_val, &cand).await {
                        if !self.parse_schedule_html(&hdp).is_empty() {
                            return Some(hdp);
                        }
                    }
                }
            }
        }

        if let Some((donem_val, week_val)) = fallback_pair {
            return self.fetch_obs_hdp_html(&donem_val, &week_val).await;
        }
        None
    }

    async fn fetch_obs_hdp_html(&self, donem: &str, hafta: &str) -> Option<String> {
        let res = self
            .http
            .post(OBS_SCHEDULE_AJAX_URL)
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::REFERER, OBS_SCHEDULE_URL)
            .header(reqwest::header::ORIGIN, OBS_BASE_URL)
            .form(&[("islem", "hdp"), ("donem", donem), ("hafta", hafta)])
            .timeout(self.timeout)
            .send()
            .await
            .ok()?;
        let bytes = res.bytes().await.ok()?;
        Some(decode_iso8859_9(&bytes))
    }

    pub async fn get_schedule(&self) -> Vec<ScheduleItem> {
        let html = if self.can_try_obs() {
            self.fetch_obs_schedule_html().await
        } else {
            None
        };
        let mut items = self.schedule_from_response(html.as_deref());
        self.ensure_exempt_loaded().await;
        let inst_map = self.instructors_by_code.read().unwrap();
        for item in &mut items {
            let code_opt = extract_course_code(&item.ders_adi);
            if let Some(code) = &code_opt {
                if item.ogretim_elemani.is_empty() {
                    if let Some(inst) = inst_map.get(code) {
                        item.ogretim_elemani = inst.clone();
                    }
                }
            }
            if self.is_course_exempt(code_opt.as_deref().unwrap_or(""), &item.ders_adi) {
                item.devam_durumu = Some("MUAF".to_string());
            }
        }
        items
    }

    fn schedule_from_response(&self, html: Option<&str>) -> Vec<ScheduleItem> {
        if let Some(html) = html {
            let schedule = self.parse_schedule_html(html);
            if !schedule.is_empty() {
                return schedule;
            }
        }
        // Expired DEBİS sessions often return a successful HTTP login page.
        // Yalnızca çıkış yapılmamış sahip oturumunda yerel dersprogram.html yedeği kullanılır.
        if !self.allow_owner_fallback.load(Ordering::Relaxed) {
            return Vec::new();
        }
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
        let obs_card_sel = Selector::parse("div.elevation-1").unwrap();
        let obs_badge_sel = Selector::parse("div.badge").unwrap();
        let obs_loc_sel = Selector::parse("div.text-xs").unwrap();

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

                    // Yeni OBS ders kutucuğu formatı (.elevation-1 + .badge + .text-xs)
                    let obs_cards: Vec<_> = cell.select(&obs_card_sel).collect();
                    if !obs_cards.is_empty() {
                        for card in obs_cards {
                            let badge_lines = card
                                .select(&obs_badge_sel)
                                .next()
                                .map(stripped_strings)
                                .unwrap_or_default();
                            let course_name = badge_lines
                                .first()
                                .cloned()
                                .unwrap_or_else(|| text_with_spaces(card));
                            let sube_line = badge_lines.get(1).cloned().unwrap_or_default();
                            let tip = {
                                let low = tr_lower(&sube_line);
                                if low.contains("teo") {
                                    Some("Teorik".to_string())
                                } else if low.contains("uyg") {
                                    Some("Uygulamalı".to_string())
                                } else {
                                    None
                                }
                            };
                            let location = card
                                .select(&obs_loc_sel)
                                .next()
                                .map(text_with_spaces)
                                .unwrap_or_default();
                            let inst = extract_course_code(&course_name)
                                .and_then(|c| self.instructors_by_code.read().unwrap().get(&c).cloned())
                                .unwrap_or_default();

                            out.push(ScheduleItem {
                                gun: day_name.clone(),
                                saat_baslangic: start.clone(),
                                saat_bitis: end.clone(),
                                icon: match_course_icon(&course_name).to_string(),
                                ders_adi: course_name,
                                ogretim_elemani: inst,
                                derslik: location,
                                sube: if sube_line.is_empty() {
                                    None
                                } else {
                                    Some(sube_line)
                                },
                                tip,
                                devam_durumu: Some("ZORUNLU".to_string()),
                            });
                        }
                        continue;
                    }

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
        if !self.can_try_obs() || !self.ensure_obs_logged_in().await {
            return Vec::new();
        }
        let Ok(res) = self
            .http
            .get(OBS_GRADES_URL)
            .timeout(self.timeout)
            .send()
            .await
        else {
            return Vec::new();
        };
        let page_html = decode_iso8859_9(&res.bytes().await.unwrap_or_default());
        let periods = parse_select_options(&page_html, "select#donem option");
        if periods.is_empty() {
            return Vec::new();
        }

        // Aldığım Dersler tablosu geçmiş dönem notlarını ve muaf harf notlarını tek istekte sağlar.
        let aldigim_rows = self.fetch_aldigimdersler_rows().await;
        let active_label = periods[0].1.clone();
        let active_period = periods[0].0.clone();

        #[derive(Deserialize)]
        struct ObsOpt {
            #[serde(rename = "optionValue", default)]
            option_value: String,
            #[serde(rename = "optionDisplay", default)]
            option_display: String,
        }

        let mut grades = Vec::new();
        if let Ok(dg_res) = self
            .http
            .post(OBS_GRADES_AJAX_URL)
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::REFERER, OBS_GRADES_URL)
            .header(reqwest::header::ORIGIN, OBS_BASE_URL)
            .form(&[("islem", "dersgetir"), ("donem", active_period.as_str())])
            .timeout(self.timeout)
            .send()
            .await
        {
            let dg_text = decode_iso8859_9(&dg_res.bytes().await.unwrap_or_default());
            if let Ok(courses) = serde_json::from_str::<Vec<ObsOpt>>(&dg_text) {
                let mut set = tokio::task::JoinSet::new();
                for (seq, c) in courses
                    .into_iter()
                    .filter(|c| !c.option_value.is_empty())
                    .enumerate()
                {
                    let http = self.http.clone();
                    let period = active_period.clone();
                    let timeout = self.timeout;
                    set.spawn(async move {
                        let html = match http
                            .post(OBS_GRADES_AJAX_URL)
                            .header("X-Requested-With", "XMLHttpRequest")
                            .header(reqwest::header::REFERER, OBS_GRADES_URL)
                            .header(reqwest::header::ORIGIN, OBS_BASE_URL)
                            .form(&[
                                ("islem", "notgetir"),
                                ("donem", period.as_str()),
                                ("ders", c.option_value.as_str()),
                            ])
                            .timeout(timeout)
                            .send()
                            .await
                        {
                            Ok(r) => decode_iso8859_9(&r.bytes().await.unwrap_or_default()),
                            Err(_) => String::new(),
                        };
                        (seq, c.option_display, html)
                    });
                }

                let mut collected = Vec::new();
                while let Some(joined) = set.join_next().await {
                    if let Ok(item) = joined {
                        collected.push(item);
                    }
                }
                collected.sort_by_key(|(seq, _, _)| *seq);

                let active_term = format!("{active_label} (Aktif)");
                for (_, display_title, html) in collected {
                    let (mut detail, inst) = parse_obs_notgetir_html(&display_title, &html, &active_term);
                    if let Some(code) = extract_course_code(&detail.ders_kodu) {
                        if let Some(inst_name) = inst {
                            self.instructors_by_code
                                .write()
                                .unwrap()
                                .insert(code.clone(), inst_name);
                        }
                        if tr_lower(&detail.durum).contains("muaf") {
                            self.exempt_codes.write().unwrap().insert(code);
                            let norm = normalize_course_name(&detail.ders_adi);
                            if !norm.is_empty() {
                                self.exempt_names.write().unwrap().insert(norm);
                            }
                        }
                    }
                    // Muaf derslerin harf notu aldigimdersler tablosunda yer alir.
                    if detail.harf_notu.is_none() {
                        if let Some(m) = aldigim_rows.iter().find(|r| {
                            r.donem == active_label
                                && extract_course_code(&r.ders_kodu) == extract_course_code(&detail.ders_kodu)
                                && !r.notu.is_empty()
                        }) {
                            detail.harf_notu = Some(m.notu.clone());
                            detail.icon = match_grade_icon(&m.notu).to_string();
                        }
                    }
                    grades.push(detail);
                }
            }
        }

        // Geçmiş dönem derslerini Aldığım Dersler tablosundan ekle (tekrar etmeyenleri).
        for row in aldigim_rows {
            if row.donem == active_label && tr_lower(&row.durum).contains("alıyor") {
                continue;
            }
            let norm_code = extract_course_code(&row.ders_kodu);
            let already_added = grades.iter().any(|g| {
                g.donem.starts_with(&row.donem) && extract_course_code(&g.ders_kodu) == norm_code
            });
            if already_added {
                continue;
            }
            let harf = if row.notu.is_empty() {
                None
            } else {
                Some(row.notu.clone())
            };
            let clean_name = row
                .ders_adi
                .replace("(dbi)", "")
                .replace("(DBI)", "")
                .trim()
                .to_string();
            let icon = match_grade_icon(harf.as_deref().unwrap_or(&row.durum)).to_string();
            grades.push(GradeDetail {
                ders_kodu: row.ders_kodu,
                ders_adi: clean_name,
                durum: if row.durum.is_empty() {
                    "Tamamlandı".into()
                } else {
                    row.durum
                },
                donem: row.donem,
                harf_notu: harf,
                icon,
                ..Default::default()
            });
        }
        grades
    }

    pub async fn get_cafeteria_menu(&self) -> CafeteriaMenu {
        let today_str = Local::now().format("%d.%m.%Y").to_string();
        let cached = self.ensure_dashboard().await;
        let html = match cached {
            Some(h) if h.contains(&today_str) => h,
            _ => match self.fetch_fresh_dashboard().await {
                Some(fresh) => fresh,
                None => {
                    return CafeteriaMenu {
                        tarih: today_str,
                        ogeler: Vec::new(),
                    };
                }
            },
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
            .or_else(|| heading.parent().and_then(scraper::ElementRef::wrap))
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
                let dish = if tr_lower(&dish).contains("dalgıç püre") || tr_lower(&dish).contains("dalgic pure") {
                    "Dalyan Köfte / Püre".to_string()
                } else {
                    dish
                };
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

    async fn fetch_aldigimdersler_rows(&self) -> Vec<ObsCourseRow> {
        let Ok(res) = self
            .http
            .get(OBS_COURSES_URL)
            .timeout(self.timeout)
            .send()
            .await
        else {
            return Vec::new();
        };
        let final_url = res.url().to_string();
        if final_url.contains("login.php") {
            return Vec::new();
        }
        let html = decode_iso8859_9(&res.bytes().await.unwrap_or_default());
        parse_aldigimdersler_rows(&html)
    }

    pub async fn get_transcript_summary(&self) -> Option<TranscriptSummary> {
        if !self.can_try_obs() {
            if !self.allow_owner_fallback.load(Ordering::Relaxed) {
                return None;
            }
            info!("OBS erişilemez: bilinen son transkript değerleri kullanılıyor.");
            return Some(TranscriptSummary {
                gno: 3.70,
                toplam_akts: 81,
                toplam_kredi: 65,
            });
        }
        if !self.ensure_obs_logged_in().await {
            return None;
        }
        let rows = self.fetch_aldigimdersler_rows().await;
        let summary = compute_transcript_summary(&rows)?;
        info!(
            "OBS transkript analizi: GNO={:.2} | AKTS={} | Kredi={}",
            summary.gno, summary.toplam_akts, summary.toplam_kredi
        );
        Some(summary)
    }

    /// Açılışta bağlantı havuzunu ısıtır: DNS + TCP + TLS el sıkışması
    /// kurulur, kimlik bilgisi hiçbir yere gönderilmez. İlk gerçek istek
    /// (login) böylece el sıkışma maliyeti ödemeden başlar.
    pub async fn prewarm(&self) {
        let (r_debis, r_obs) = tokio::join!(
            self.http
                .get("https://debis.deu.edu.tr/debis.php")
                .timeout(Duration::from_secs(6))
                .send(),
            self.http
                .get(OBS_LOGIN_URL)
                .timeout(Duration::from_secs(6))
                .send(),
        );
        match r_debis {
            Ok(r) => info!("[DEBİS] bağlantı ön-ısınması: HTTP {}", r.status()),
            Err(e) => warn!("[DEBİS] bağlantı ön-ısınması başarısız: {e}"),
        }
        if let Ok(r) = r_obs {
            info!("[OBS] bağlantı ön-ısınması: HTTP {}", r.status());
        }
    }

    pub async fn ping_heartbeat(&self) -> bool {
        let debis_alive = if self.can_try_debis() {
            match self
                .http
                .get(KEEP_ALIVE_URL)
                .timeout(Duration::from_secs(6))
                .send()
                .await
            {
                Ok(r) => {
                    let u = r.url().as_str().to_string();
                    let ok = r.status().is_success()
                        && !u.contains("sso_login")
                        && !u.contains("sso.deu.edu.tr");
                    if r.status().is_success() {
                        self.clear_debis_down();
                    }
                    ok
                }
                Err(_) => {
                    self.mark_debis_down();
                    false
                }
            }
        } else {
            false
        };

        let obs_alive = if self.can_try_obs() {
            match self
                .http
                .get(OBS_PING_URL)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                Ok(r) => {
                    let u = r.url().as_str().to_string();
                    if r.status().is_success() {
                        self.clear_obs_down();
                    }
                    r.status().is_success() && !u.contains("login.php")
                }
                Err(_) => {
                    self.mark_obs_down();
                    false
                }
            }
        } else {
            false
        };

        debis_alive || obs_alive
    }

    pub async fn probe_debis_health(&self) -> crate::clients::health::ProbeOutcome {
        use crate::clients::health::{classify_reqwest_error, ErrorKind, ProbeOutcome};
        match self
            .http
            .get(KEEP_ALIVE_URL)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => {
                let code = r.status().as_u16();
                let u = r.url().as_str().to_string();
                if r.status().is_server_error() {
                    self.mark_debis_down();
                    ProbeOutcome::Err(ErrorKind::Http5xx, Some(code), format!("DEBİS sunucu hatası (HTTP {code})"))
                } else if u.contains("sso_login") || u.contains("sso.deu.edu.tr") {
                    self.clear_debis_down();
                    ProbeOutcome::AuthExpired(code, "DEBİS Keycloak oturumu düştü".into())
                } else if r.status().is_success() {
                    self.clear_debis_down();
                    ProbeOutcome::Up(code)
                } else {
                    ProbeOutcome::Err(ErrorKind::Http4xx, Some(code), format!("DEBİS HTTP {code}"))
                }
            }
            Err(e) => {
                self.mark_debis_down();
                let (kind, code, msg) = classify_reqwest_error(&e);
                ProbeOutcome::Err(kind, code, msg)
            }
        }
    }

    pub async fn probe_obs_health(&self) -> crate::clients::health::ProbeOutcome {
        use crate::clients::health::{classify_reqwest_error, ErrorKind, ProbeOutcome};
        match self
            .http
            .get(OBS_PING_URL)
            .timeout(Duration::from_secs(5))
            .send()
            .await
        {
            Ok(r) => {
                let code = r.status().as_u16();
                let u = r.url().as_str().to_string();
                if r.status().is_server_error() {
                    self.mark_obs_down();
                    ProbeOutcome::Err(ErrorKind::Http5xx, Some(code), format!("OBS sunucu hatası (HTTP {code})"))
                } else if u.contains("login.php") || u.contains("sso_login") || u.contains("sso.deu.edu.tr") {
                    self.clear_obs_down();
                    ProbeOutcome::AuthExpired(code, "OBS oturumu düştü".into())
                } else if r.status().is_success() {
                    self.clear_obs_down();
                    ProbeOutcome::Up(code)
                } else {
                    ProbeOutcome::Err(ErrorKind::Http4xx, Some(code), format!("OBS HTTP {code}"))
                }
            }
            Err(e) => {
                self.mark_obs_down();
                let (kind, code, msg) = classify_reqwest_error(&e);
                ProbeOutcome::Err(kind, code, msg)
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ObsCourseRow {
    donem: String,
    ders_kodu: String,
    ders_adi: String,
    teo: u32,
    uyg: u32,
    akts: u32,
    notu: String,
    durum: String,
}

fn parse_select_options(html: &str, selector: &str) -> Vec<(String, String)> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse(selector) else {
        return Vec::new();
    };
    doc.select(&sel)
        .filter_map(|opt| {
            let value = opt.value().attr("value")?.trim().to_string();
            let label = text_with_spaces(opt);
            if value.is_empty() || value == "0" {
                None
            } else {
                Some((value, label))
            }
        })
        .collect()
}

fn week_contains_date(range_str: &str, target: NaiveDate) -> bool {
    let Some((start_s, end_s)) = range_str.split_once('_') else {
        return false;
    };
    let (Ok(start), Ok(end)) = (
        NaiveDate::parse_from_str(start_s.trim(), "%d/%m/%Y"),
        NaiveDate::parse_from_str(end_s.trim(), "%d/%m/%Y"),
    ) else {
        return false;
    };
    target >= start && target <= end
}

pub fn normalize_course_name(s: &str) -> String {
    static RE_SUBE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"\s*\d+\.Sube.*$").unwrap());
    static RE_DEPT: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"\([^)]*\)").unwrap());
    static RE_CODE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^[A-ZÇĞİÖŞÜa-zçğıöşü]{2,5}\s*\d{3,4}\s*[-:]?\s*").unwrap()
    });
    let s = RE_SUBE.replace_all(s, "");
    let s = RE_DEPT.replace_all(&s, "");
    let s = RE_CODE.replace(&s, "");
    tr_lower(&s).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_course_code(title: &str) -> Option<String> {
    static RE_CODE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"([A-ZÇĞİÖŞÜ]{2,5})\s*(\d{3,4})").unwrap());
    let c = RE_CODE.captures(title)?;
    Some(format!("{} {}", &c[1], &c[2]))
}

fn split_obs_course_title(title: &str) -> (String, String) {
    let clean = title.trim();
    if let Some((prefix, rest)) = clean.split_once(' ') {
        if let Some((num, name)) = rest.split_once(' ') {
            if num.chars().all(|c| c.is_ascii_digit()) {
                let name = name
                    .replace("(dbi)", "")
                    .replace("(DBI)", "")
                    .trim()
                    .to_string();
                return (format!("{prefix} {num}"), name);
            }
        }
    }
    if let Some(code) = extract_course_code(clean) {
        let name = clean.replacen(&code, "", 1).trim().to_string();
        return (code, name);
    }
    (String::new(), clean.to_string())
}

fn parse_obs_notgetir_html(
    display_title: &str,
    html: &str,
    term_label: &str,
) -> (GradeDetail, Option<String>) {
    let (mut code, mut name) = split_obs_course_title(display_title);
    let doc = Html::parse_document(html);
    let row_sel = Selector::parse("tr").unwrap();
    let cell_sel = Selector::parse("td, th").unwrap();
    let letter_re = Regex::new(r"^(AA|BA|BB|CB|CC|DC|DD|FD|FF|B|M|Y|D)\b").unwrap();

    let mut instructor: Option<String> = None;
    let mut raw_status = String::new();

    for row in doc.select(&row_sel) {
        let cells: Vec<String> = row.select(&cell_sel).map(text_with_spaces).collect();
        if cells.len() == 2 {
            let k = tr_lower(&cells[0]);
            let v = cells[1].trim();
            if v.is_empty() {
                continue;
            }
            if k.contains("ders ad") && (code.is_empty() || name.is_empty()) {
                let (c, n) = split_obs_course_title(v);
                if code.is_empty() {
                    code = c;
                }
                if name.is_empty() {
                    name = n;
                }
            } else if k.contains("öğretim eleman") || k.contains("ogretim eleman") {
                instructor = Some(v.to_string());
            }
        } else if cells.len() == 1 {
            let td = row.select(&cell_sel).next();
            let is_colspan5 = td.and_then(|e| e.value().attr("colspan")) == Some("5");
            if is_colspan5 {
                let val = cells[0].trim();
                if !val.is_empty() && !val.starts_with('*') {
                    raw_status = val.to_string();
                }
            }
        }
    }

    let status_low = tr_lower(&raw_status);
    let harf = letter_re
        .captures(&raw_status.trim().to_uppercase())
        .map(|c| c[1].to_string());
    let durum = if status_low.contains("muaf") {
        "Muaf".to_string()
    } else if status_low.contains("alıyor") || status_low.contains("aliyor") || raw_status.is_empty() {
        "Alıyor".to_string()
    } else if harf.is_some() || status_low.contains("geç") || status_low.contains("kald") {
        "Tamamlandı".to_string()
    } else {
        raw_status.clone()
    };

    let mut grade = GradeDetail {
        ders_kodu: code,
        ders_adi: name,
        durum: durum.clone(),
        donem: term_label.to_string(),
        icon: match_grade_icon(harf.as_deref().unwrap_or(&durum)).to_string(),
        harf_notu: harf,
        ..Default::default()
    };

    if let Some(not_table) = doc
        .select(&Selector::parse("table#ogrnottable").unwrap())
        .next()
    {
        for (kind, date, class_avg, score) in parse_grade_rows(&not_table.html()) {
            if date.contains("İLAN EDİLMEMİŞ") || score.is_empty() {
                continue;
            }
            let kind_l = tr_lower(&kind);
            let meta_key = if kind_l.contains("arasinav")
                || kind_l.contains("ara sinav")
                || kind_l.contains("ara sınav")
                || kind_l.contains("vize")
            {
                grade.arasinav = Some(score);
                Some("arasinav")
            } else if kind_l.contains("yariyiliçi")
                || kind_l.contains("yariyil içi")
                || kind_l.contains("yarıyıl içi")
            {
                grade.yariyilici = Some(score);
                Some("yariyilici")
            } else if kind_l.contains("yariyilsonu")
                || kind_l.contains("yarıyıl sonu")
                || kind_l.contains("final")
            {
                grade.final_ = Some(score);
                Some("final")
            } else if kind_l.contains("bütünleme") || kind_l.contains("butunleme") {
                grade.butunleme = Some(score);
                Some("butunleme")
            } else {
                None
            };
            if let Some(key) = meta_key {
                let sinif_ort = clean_exam_stat(&class_avg);
                let ilan_tarihi = clean_exam_date(&date);
                if sinif_ort.is_some() || ilan_tarihi.is_some() {
                    grade.exam_meta.insert(
                        key.to_string(),
                        ExamMeta {
                            sinif_ort,
                            ilan_tarihi,
                        },
                    );
                }
            }
        }
    }

    (grade, instructor)
}

fn clean_exam_stat(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty()
        || matches!(t, "-" | "--" | "—")
        || !t.chars().any(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(t.to_string())
}

fn clean_exam_date(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty()
        || matches!(t, "-" | "--" | "—")
        || tr_lower(t).contains("ilan edilmemiş")
        || !t.chars().any(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(t.to_string())
}

fn parse_aldigimdersler_rows(html: &str) -> Vec<ObsCourseRow> {
    let doc = Html::parse_document(html);
    let table_sel = Selector::parse("table#dersler tbody tr").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let mut out = Vec::new();
    for tr in doc.select(&table_sel) {
        let tds: Vec<String> = tr.select(&td_sel).map(text_with_spaces).collect();
        if tds.len() < 9 {
            continue;
        }
        out.push(ObsCourseRow {
            donem: tds[0].clone(),
            ders_kodu: tds[1].clone(),
            ders_adi: tds[2].clone(),
            teo: tds[4].parse::<u32>().unwrap_or(0),
            uyg: tds[5].parse::<u32>().unwrap_or(0),
            akts: tds[6].parse::<u32>().unwrap_or(0),
            notu: tds[7].trim().to_uppercase(),
            durum: tds[8].clone(),
        });
    }
    out
}

fn grade_point(letter: &str) -> Option<f64> {
    match letter.trim().to_uppercase().as_str() {
        "AA" => Some(4.0),
        "BA" => Some(3.5),
        "BB" => Some(3.0),
        "CB" => Some(2.5),
        "CC" => Some(2.0),
        "DC" => Some(1.5),
        "DD" => Some(1.0),
        "FD" => Some(0.5),
        "FF" => Some(0.0),
        _ => None,
    }
}

fn compute_transcript_summary(rows: &[ObsCourseRow]) -> Option<TranscriptSummary> {
    if rows.is_empty() {
        return None;
    }
    let mut total_akts = 0u32;
    let mut total_kredi = 0u32;
    let mut gpa_kredi = 0u32;
    let mut gpa_points = 0.0f64;

    for row in rows {
        let kredi = row.teo + row.uyg;
        if let Some(pts) = grade_point(&row.notu) {
            total_akts += row.akts;
            total_kredi += kredi;
            gpa_kredi += kredi;
            gpa_points += (kredi as f64) * pts;
        } else if matches!(row.notu.as_str(), "B" | "G" | "M") {
            total_akts += row.akts;
            total_kredi += kredi;
        }
    }

    if total_akts == 0 && gpa_kredi == 0 {
        return None;
    }
    let gno = if gpa_kredi > 0 {
        ((gpa_points / (gpa_kredi as f64)) * 100.0).round() / 100.0
    } else {
        0.0
    };
    Some(TranscriptSummary {
        gno,
        toplam_akts: total_akts,
        toplam_kredi: total_kredi,
    })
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

    #[test]
    fn obs_schedule_and_grades_parse_cleanly() {
        let dir = std::env::temp_dir().join(format!("ayna-obs-{}", uuid::Uuid::new_v4()));
        let cfg = AppConfig { data_dir: dir, ..AppConfig::from_env() };
        let client = DebisClient::new(&cfg);
        let hdp = r##"
        <table><thead><tr>
            <th>Saat / Gün</th><th>Pazartesi</th><th>Salı</th><th>Çarşamba</th><th>Perşembe</th><th>Cuma</th><th>Cumartesi</th>
        </tr></thead><tbody><tr>
            <td><b>08:30 - 09:15</b></td><td></td><td></td>
            <td><a href="#"><div class="p-2 rounded elevation-1 text-white bg-info">
                <div class="font-weight-bold small">İİBF<br/>YBS</div>
                <div class="badge badge-light text-dark my-1">BDE 1001 Beden Eğitimi I<br/>1.Şube Teo.</div>
                <div class="text-xs">Spor Salonu-Z-05-Spor Sahası</div>
            </div></a></td>
            <td></td><td></td><td></td>
        </tr></tbody></table>"##;
        let items = client.parse_schedule_html(hdp);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].gun, "Çarşamba");
        assert_eq!(items[0].saat_baslangic, "08:30");
        assert_eq!(items[0].saat_bitis, "09:15");
        assert_eq!(items[0].ders_adi, "BDE 1001 Beden Eğitimi I");
        assert_eq!(items[0].derslik, "Spor Salonu-Z-05-Spor Sahası");
        assert_eq!(items[0].tip.as_deref(), Some("Teorik"));

        let not_html = r#"
        <table class='table table-bordered'>
            <tr><td><b>Ders Adı</b></td><td>YBS 3023 BİLİŞİM SİSTEMLERİ ANALİZİ</td></tr>
            <tr><td><b>Öğretim Elemanı</b></td><td>PROF.DR. ALİ VELİ</td></tr>
        </table>
        <table id='ogrnottable'><tbody>
            <tr><td>Ara Sınav</td><td>10/11/2026</td><td>65</td><td>65</td><td>85</td></tr>
        </tbody></table>
        <table class='table'><tr><td colspan='5'><b>ALIYOR</b></td></tr></table>"#;
        let (grade, inst) = parse_obs_notgetir_html("YBS 3023 BİLİŞİM SİSTEMLERİ ANALİZİ", not_html, "2026-2027 Güz (Aktif)");
        assert_eq!(grade.ders_kodu, "YBS 3023");
        assert_eq!(grade.durum, "Alıyor");
        assert_eq!(grade.arasinav.as_deref(), Some("85"));
        let meta = grade.exam_meta.get("arasinav").expect("exam_meta arasinav");
        assert_eq!(meta.sinif_ort.as_deref(), Some("65"));
        assert_eq!(meta.ilan_tarihi.as_deref(), Some("10/11/2026"));
        assert_eq!(inst.as_deref(), Some("PROF.DR. ALİ VELİ"));

        let iso_bytes = [0xD0, 0xDD, 0xDE, 0xF0, 0xFD, 0xFE];
        assert_eq!(decode_iso8859_9(&iso_bytes), "ĞİŞğış");
        assert!(week_contains_date("09/11/2026_15/11/2026", NaiveDate::from_ymd_opt(2026, 11, 15).unwrap()));
    }

    #[test]
    fn debis_and_obs_down_flags_are_independent_and_obs_splits_email() {
        let dir = std::env::temp_dir().join(format!("ayna-down-{}", uuid::Uuid::new_v4()));
        let cfg = AppConfig { data_dir: dir, ..AppConfig::from_env() };
        let client = DebisClient::new(&cfg);

        assert!(!client.is_debis_down());
        assert!(!client.is_obs_down());
        assert!(!client.is_server_down());

        client.mark_debis_down();
        assert!(client.is_debis_down());
        assert!(!client.is_obs_down());
        assert!(!client.can_try_debis());
        assert!(client.can_try_obs());
        assert!(!client.is_server_down());

        client.mark_obs_down();
        assert!(client.is_obs_down());
        assert!(client.is_server_down());

        client.clear_obs_down();
        assert!(!client.is_server_down());
        assert!(client.can_try_obs());

        assert_eq!(
            DebisClient::split_obs_credentials("ad.soyad@ogr.deu.edu.tr"),
            Some(("ad.soyad", "@ogr.deu.edu.tr".to_string()))
        );
        assert_eq!(DebisClient::split_obs_credentials("2024000001@ogr.deu.edu.tr"), None);
    }
}
