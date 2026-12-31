use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Local;
use serde_json::{json, Value};

use super::http::{add_deu_tls_roots, PersistentJar};
use crate::config::AppConfig;

const BASE_URL: &str = "https://deysis.deu.edu.tr";

pub struct DeysisBridge {
    base_url: String,
    jar: Arc<PersistentJar>,
    http: reqwest::Client,
    no_redirect: reqwest::Client,
    is_logged_in: AtomicBool,
    user_info: RwLock<Option<Value>>,
    session_file: PathBuf,
    attendance_file: PathBuf,
    last_attempt: Mutex<Option<Instant>>,
    last_sync: RwLock<String>,
    allow_owner_fallback: AtomicBool,
}

impl DeysisBridge {
    pub fn new(cfg: &AppConfig) -> Self {
        let jar = Arc::new(PersistentJar::new());
        let base = add_deu_tls_roots(reqwest::Client::builder())
            .cookie_provider(jar.clone())
            .redirect(reqwest::redirect::Policy::limited(10))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("DEYSİS client");
        let no_redirect = add_deu_tls_roots(reqwest::Client::builder())
            .cookie_provider(jar.clone())
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .expect("DEYSİS redirect client");
        let allow_owner_fallback = !cfg.data_path(".owner_fallback_disabled").exists();
        Self {
            base_url: BASE_URL.to_string(),
            jar,
            http: base,
            no_redirect,
            is_logged_in: AtomicBool::new(false),
            user_info: RwLock::new(None),
            session_file: cfg.data_path(".deysis_session.json"),
            attendance_file: cfg.data_path(".attendance.json"),
            last_attempt: Mutex::new(None),
            last_sync: RwLock::new(String::new()),
            allow_owner_fallback: AtomicBool::new(allow_owner_fallback),
        }
    }

    pub fn set_allow_owner_fallback(&self, allow: bool) {
        self.allow_owner_fallback.store(allow, Ordering::Relaxed);
    }

    pub fn is_logged_in(&self) -> bool {
        self.is_logged_in.load(Ordering::Relaxed)
    }

    /// Oturum öldüğünde/logoutta flag'i düşürür; böylece "DEYSİS Girişi
    /// Bekleniyor" pathway'i yeniden seçilebilir hale gelir.
    pub fn mark_logged_out(&self) {
        self.is_logged_in.store(false, Ordering::Relaxed);
    }

    /// Çıkış / hesap değişiminde tüm DEYSİS oturum ve yerel yoklama izlerini siler.
    pub fn clear_all(&self) {
        self.is_logged_in.store(false, Ordering::Relaxed);
        self.jar.clear();
        *self.user_info.write().unwrap() = None;
        *self.last_attempt.lock().unwrap() = None;
        *self.last_sync.write().unwrap() = String::new();
        let _ = fs::remove_file(&self.session_file);
        let _ = fs::remove_file(&self.attendance_file);
    }

    fn headers(&self) -> reqwest::header::HeaderMap {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        h.insert(
            reqwest::header::ORIGIN,
            reqwest::header::HeaderValue::from_static(BASE_URL),
        );
        h.insert(
            reqwest::header::REFERER,
            reqwest::header::HeaderValue::from_static("https://deysis.deu.edu.tr/ogrenci"),
        );
        h.insert(
            reqwest::header::USER_AGENT,
            reqwest::header::HeaderValue::from_static(
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
            ),
        );
        h.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static("application/json, text/plain, */*"),
        );
        h
    }

    pub async fn try_load_session(&self) -> bool {
        let Ok(text) = fs::read_to_string(&self.session_file) else {
            return false;
        };
        let Ok(data) = serde_json::from_str::<Value>(&text) else {
            return false;
        };
        if let Some(cookies) = data.get("cookies").and_then(Value::as_object) {
            let flat: BTreeMap<String, String> = cookies
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            self.jar.seed_flat(&flat);
        }
        let Ok(res) = self
            .http
            .get(format!("{}/api/User", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(5))
            .send()
            .await
        else {
            return false;
        };
        let Ok(body) = res.json::<Value>().await else {
            return false;
        };
        if body.get("sonuc").and_then(Value::as_bool).unwrap_or(false) {
            let info = parse_data(body.get("data"));
            *self.user_info.write().unwrap() = info;
            self.is_logged_in.store(true, Ordering::Relaxed);
            tracing::info!("[DEYSİS] kayıtlı oturum geçerli; e-yoklama canlı");
            return true;
        }
        false
    }

    pub async fn probe_health(&self) -> crate::clients::health::ProbeOutcome {
        use crate::clients::health::{classify_reqwest_error, ErrorKind, ProbeOutcome};
        match self
            .http
            .get(format!("{}/api/User", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(5))
            .send()
            .await
        {
            Ok(r) => {
                let code = r.status().as_u16();
                if r.status().is_server_error() {
                    ProbeOutcome::Err(ErrorKind::Http5xx, Some(code), format!("DEYSİS sunucu hatası (HTTP {code})"))
                } else if code == 401 || code == 403 {
                    ProbeOutcome::AuthExpired(code, "DEYSİS oturumu düştü".into())
                } else if r.status().is_success() {
                    let body = r.json::<Value>().await.ok();
                    if body
                        .as_ref()
                        .and_then(|v| v.get("sonuc"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        ProbeOutcome::Up(code)
                    } else {
                        ProbeOutcome::AuthExpired(code, "DEYSİS oturumu geçersiz".into())
                    }
                } else {
                    ProbeOutcome::Err(ErrorKind::Http4xx, Some(code), format!("DEYSİS HTTP {code}"))
                }
            }
            Err(e) => {
                let (kind, code, msg) = classify_reqwest_error(&e);
                ProbeOutcome::Err(kind, code, msg)
            }
        }
    }

    /// Canlı oturum teyidi: /api/User sonuc=true ise bayrağı ve kullanıcı
    /// bilgisini tazeler; 401/403 veya sonuc=false ise bayrağı düşürür.
    /// Ağ/sunucu hatasında kararsız (None) döner ve bayrağa dokunmaz.
    pub async fn confirm_session(&self) -> Option<bool> {
        let res = self
            .http
            .get(format!("{}/api/User", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()?;
        let code = res.status().as_u16();
        if code == 401 || code == 403 {
            self.mark_logged_out();
            return Some(false);
        }
        if !res.status().is_success() {
            return None;
        }
        let body = res.json::<Value>().await.ok()?;
        if body
            .get("sonuc")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let info = parse_data(body.get("data"));
            *self.user_info.write().unwrap() = info;
            self.is_logged_in.store(true, Ordering::Relaxed);
            Some(true)
        } else {
            self.mark_logged_out();
            Some(false)
        }
    }

    fn save_session(&self) {
        let payload = json!({
            "cookies": self.jar.flat(),
            "user_info": self.user_info.read().unwrap().clone(),
        });
        if let Ok(bytes) = serde_json::to_vec_pretty(&payload) {
            if let Err(e) = crate::clients::http::write_secret_atomic(&self.session_file, &bytes) {
                tracing::warn!("[DEYSİS] oturum kaydedilemedi: {e}");
            }
        }
    }

    pub async fn ensure_login(&self, debis_cookies: &BTreeMap<String, String>) -> bool {
        if self.is_logged_in.load(Ordering::Relaxed) {
            return true;
        }
        if debis_cookies.is_empty() {
            tracing::debug!("[DEYSİS] DEBİS çerezi yok; e-yoklama girişi ertelendi");
            return false;
        }
        {
            let mut last = self.last_attempt.lock().unwrap();
            if let Some(at) = *last {
                if at.elapsed() < Duration::from_secs(20) {
                    tracing::debug!("[DEYSİS] giriş kelepçesi (20 sn) devrede; bekleniyor");
                    return false;
                }
            }
            *last = Some(Instant::now());
        }
        if self.try_load_session().await {
            tracing::info!("[DEYSİS] kayıtlı oturumdan devam; SSO gerekmedi");
            return true;
        }
        let ok = self.login_with_keycloak(debis_cookies).await;
        if !ok {
            tracing::warn!("[DEYSİS] SSO girişi başarısız; e-yoklama yerel önbellekten okunacak");
        }
        ok
    }

    pub async fn login_with_keycloak(&self, debis_cookies: &BTreeMap<String, String>) -> bool {
        self.jar.seed_flat(debis_cookies);
        let Ok(conf_res) = self
            .http
            .get(format!("{}/api/KeycloakConfig", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(6))
            .send()
            .await
        else {
            tracing::warn!("[DEYSİS] KeycloakConfig isteği başarısız (deysis.deu.edu.tr erişilemiyor?)");
            return false;
        };
        let Ok(conf) = conf_res.json::<Value>().await else {
            tracing::warn!("[DEYSİS] KeycloakConfig yanıtı JSON değil");
            return false;
        };
        if !conf.get("sonuc").and_then(Value::as_bool).unwrap_or(false) {
            tracing::warn!("[DEYSİS] KeycloakConfig başarısız döndü");
            return false;
        }
        let Some(auth_url) = conf
            .get("data")
            .and_then(|d| d.get("authorizationUrl"))
            .and_then(Value::as_str)
        else {
            return false;
        };

        let Ok(auth_res) = self
            .no_redirect
            .get(auth_url)
            .headers(self.headers())
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            tracing::warn!("[DEYSİS] SSO auth URL isteği başarısız (sso.deu.edu.tr erişilemiyor?)");
            return false;
        };
        let Some(location) = auth_res
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
        else {
            tracing::warn!("[DEYSİS] SSO yanıtında Location başlığı yok (HTTP {})", auth_res.status());
            return false;
        };
        if !location.contains("code=") {
            tracing::warn!(
                "[DEYSİS] SSO kod vermedi (redirect: {})",
                crate::clients::http::truncate_utf8(location, 80)
            );
            return false;
        }
        let Ok(loc_url) = url::Url::parse(location) else {
            return false;
        };
        let mut code = None;
        let mut state = None;
        for (k, v) in loc_url.query_pairs() {
            if k == "code" {
                code = Some(v.to_string());
            } else if k == "state" {
                state = Some(v.to_string());
            }
        }
        let (Some(code), Some(state)) = (code, state) else {
            tracing::warn!(
                "[DEYSİS] SSO redirectinde code/state eksik (location: {})",
                crate::clients::http::truncate_utf8(location, 100)
            );
            return false;
        };

        // Basliklar tek degerli ve acik kurulur: .json()/headers() zinciri
        // cift baslik uretip IIS'in 400'üne takilmasin (canlicurl ile
        // birebir kopya: Content-Type/Origin/Referer/UA/Accept tek sefer).
        let payload = json!({"code": code, "state": state}).to_string();
        let Ok(token_res) = self
            .http
            .post(format!("{}/api/KeycloakAuth", self.base_url))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ORIGIN, BASE_URL)
            .header(
                reqwest::header::REFERER,
                format!("{BASE_URL}/callback"),
            )
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
            )
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/plain, */*",
            )
            .body(payload)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        else {
            tracing::warn!("[DEYSİS] KeycloakAuth isteği başarısız (ağ hatası)");
            return false;
        };
        let (token_status, token_url) = (token_res.status(), token_res.url().clone());
        let token_body = match token_res.text().await {
            Ok(t) => match serde_json::from_str::<Value>(&t) {
                Ok(v) => v,
                Err(_) => {
                    tracing::warn!(
                        "[DEYSİS] KeycloakAuth yanıtı JSON değil (HTTP {token_status}, url: {token_url}) gövde: {}",
                        crate::clients::http::truncate_utf8(&t, 160)
                    );
                    return false;
                }
            },
            Err(e) => {
                tracing::warn!("[DEYSİS] KeycloakAuth gövdesi okunamadı: {e}");
                return false;
            }
        };
        if !token_body
            .get("sonuc")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            tracing::warn!("[DEYSİS] KeycloakAuth kodu reddetti (SSO çerezleri bayat olabilir)");
            self.mark_logged_out();
            return false;
        }
        tracing::info!("[DEYSİS] SSO girişi tamamlandı; e-yoklama artık canlı");

        self.is_logged_in.store(true, Ordering::Relaxed);
        if let Ok(user_res) = self
            .http
            .get(format!("{}/api/User", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(5))
            .send()
            .await
        {
            if let Ok(body) = user_res.json::<Value>().await {
                *self.user_info.write().unwrap() = parse_data(body.get("data"));
            }
        }
        self.save_session();
        true
    }

    pub async fn get_course_attendance(
        &self,
        course_code: &str,
        debis_cookies: &BTreeMap<String, String>,
    ) -> Option<Value> {
        if self.ensure_login(debis_cookies).await && self.is_logged_in() {
            if let Some(v) = self.live_attendance(course_code).await {
                // Canlı veri geldi: yerel önbelleği de tazele. Sunucu bir
                // sonraki sefere erişilemezse bayat bir "ÇEVRİM DIŞI (eski
                // tarih)" değil, son canlı durum gösterilir.
                self.persist_live(course_code, &v);
                return Some(v);
            }
            // Canlı yol yanıt vermedi: oturum bayatlamıştır. Bayrağı
            // düşür ki bir sonraki istek SSO zincirini baştan tazesin;
            // ölü oturumla "CANLI" söylemi sürmesin.
            tracing::warn!("[DEYSİS] canlı yoklama alınamadı; oturum düşürülüp sonraki istekte SSO tazelenecek");
            self.mark_logged_out();
        }
        self.get_local_attendance(course_code)
    }

    /// Canlı yoklamayı yerel önbelleğe (data/.attendance.json) yazar.
    fn persist_live(&self, course_query: &str, v: &Value) {
        let clean = clean_key(course_query);
        if clean.is_empty() {
            return;
        }
        let mut map = fs::read_to_string(&self.attendance_file)
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, Value>>(&t).ok())
            .unwrap_or_default();
        let key = map
            .keys()
            .find(|k| {
                let ck = clean_key(k);
                clean.contains(&ck) || ck.contains(&clean)
            })
            .cloned()
            .unwrap_or_else(|| course_query.to_string());
        let attended = v.get("attended").and_then(Value::as_i64).unwrap_or(0);
        let total = v.get("total_held").and_then(Value::as_i64).unwrap_or(0);
        let pct = v.get("percentage").and_then(Value::as_i64).unwrap_or(0);
        let remaining = v
            .get("remaining_absence")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        map.insert(
            key,
            json!({
                "attended": attended,
                "total_held": total,
                "max_absence": 4,
                "remaining": remaining,
                "absent": (total - attended).max(0),
                "pct": pct,
            }),
        );
        if let Ok(bytes) = serde_json::to_vec_pretty(&map) {
            let _ = fs::write(&self.attendance_file, bytes);
        }
    }

    async fn live_attendance(&self, course_code: &str) -> Option<Value> {
        let res = match self
            .http
            .get(format!("{}/api/Ogrenci/DersGecmis", self.base_url))
            .headers(self.headers())
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("[DEYSİS] DersGecmis isteği hata: {e}");
                return None;
            }
        };
        if !res.status().is_success() {
            tracing::warn!("[DEYSİS] DersGecmis HTTP {}", res.status());
            return None;
        }
        let body: Value = match res.json().await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("[DEYSİS] DersGecmis gövdesi JSON değil: {e}");
                return None;
            }
        };
        let data = parse_data(body.get("data"))?;
        let lessons = data.get("öğrenci_ders_getir")?.as_array()?.clone();
        let clean_query = clean_key(course_code);

        for d in lessons {
            let kod = d
                .get("DERS_OZEL_KODU")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .or_else(|| {
                    d.get("DERS_KODU").map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                })
                .unwrap_or_default();
            let ad = d.get("DERS_ADI").and_then(Value::as_str).unwrap_or("");
            let clean_kod = clean_key(&kod);
            let clean_ad = clean_key(ad);
            if clean_query.is_empty()
                || !(clean_query.contains(&clean_kod)
                    || clean_kod.contains(&clean_query)
                    || clean_query.contains(&clean_ad)
                    || clean_ad.contains(&clean_query))
            {
                continue;
            }

            let payload = json!({
                "OGR_BIRIM_KODU": d.get("OGR_BIRIM_KODU"),
                "DERS_KODU": d.get("DERS_KODU"),
                "SUBE_KODU": d.get("SUBE_KODU"),
                "OGRETIM_DONEMI_KODU": d.get("OGRETIM_DONEMI_KODU"),
            });
            let y_res = self
                .http
                .post(format!("{}/api/Ogrenci/DersYoklama", self.base_url))
                .headers(self.headers())
                .json(&payload)
                .timeout(Duration::from_secs(8))
                .send()
                .await
                .ok()?;
            let y_body: Value = y_res.json().await.ok()?;
            let y_data = parse_data(y_body.get("data"))?;
            let slots = y_data
                .get("öğrenci_ders_yoklama_getir")?
                .as_array()?
                .clone();

            let mut week_map: HashMap<String, Vec<String>> = HashMap::new();
            for s in slots {
                let raw_date = s
                    .get("DERS_TARIHI")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .split('T')
                    .next()
                    .unwrap_or("")
                    .to_string();
                if raw_date.is_empty() {
                    continue;
                }
                week_map.entry(raw_date).or_default().push(
                    s.get("KATILIM_DURUM")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
            }

            let total_weeks = week_map.len();
            let mut attended = 0;
            let mut absent = 0;
            for statuses in week_map.values() {
                if statuses.iter().any(|s| s.contains('K')) {
                    attended += 1;
                } else if statuses.iter().any(|s| s.contains('X'))
                    && !statuses.iter().any(|s| s.contains('K') || s.contains('M'))
                {
                    absent += 1;
                }
            }
            let remaining = (4 - absent).max(0);
            let pct = if total_weeks > 0 {
                ((attended as f64 / total_weeks as f64) * 100.0).round() as i64
            } else {
                100
            };
            *self.last_sync.write().unwrap() = Local::now().format("%H:%M").to_string();
            return Some(json!({
                "attended": attended,
                "total_held": total_weeks,
                "percentage": pct,
                "remaining_absence": remaining,
                "summary_text": format!("Katılım: {attended}/{total_weeks} Hafta (%{pct})"),
                "remaining_text": format!("Kalan Hak: {remaining} Hafta"),
                "source": "DEYSİS Resmi Sistem",
                "is_local": false,
                "is_offline": false,
                "status_badge": "CANLI",
                "last_sync": Local::now().format("%H:%M").to_string(),
            }));
        }
        None
    }

    pub fn get_local_attendance(&self, course_query: &str) -> Option<Value> {
        let mut data = BTreeMap::new();
        let mut found = None;
        let mut paths = vec![self.attendance_file.clone()];
        if self.allow_owner_fallback.load(Ordering::Relaxed) {
            paths.push(PathBuf::from("/mnt/Mythos/_projeler/deu-IoT/.attendance.json"));
        }
        for path in paths {
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<BTreeMap<String, Value>>(&text) {
                    if !v.is_empty() {
                        data = v;
                        found = Some(path);
                        break;
                    }
                }
            }
        }
        let last_sync = found
            .as_ref()
            .map(|p| format_cache_time(p))
            .unwrap_or_default();
        let clean = clean_key(course_query);
        if clean.is_empty() {
            return None;
        }
        for (k, v) in data {
            let ck = clean_key(&k);
            if clean.contains(&ck) || ck.contains(&clean) {
                let attended = v.get("attended").and_then(Value::as_i64).unwrap_or(1);
                let total = v.get("total_held").and_then(Value::as_i64).unwrap_or(1);
                let max_abs = v.get("max_absence").and_then(Value::as_i64).unwrap_or(4);
                let pct = v.get("pct").and_then(Value::as_i64).unwrap_or_else(|| {
                    if total > 0 {
                        ((attended as f64 / total as f64) * 100.0).round() as i64
                    } else {
                        100
                    }
                });
                let remaining = v
                    .get("remaining")
                    .and_then(Value::as_i64)
                    .unwrap_or_else(|| (max_abs - (total - attended)).max(0));
                return Some(json!({
                    "course_name": k,
                    "attended": attended,
                    "total_held": total,
                    "percentage": pct,
                    "remaining_absence": remaining,
                    "summary_text": format!("Katılım: {attended}/{total} Hafta (%{pct})"),
                    "remaining_text": format!("Kalan Hak: {remaining} Hafta"),
                    "source": "DEYSİS Şecere Kaydı (Çevrim Dışı)",
                    "is_local": true,
                    "is_offline": true,
                    "status_badge": "ÇEVRİM DIŞI",
                    "last_sync": last_sync,
                }));
            }
        }
        None
    }
}

fn parse_data(value: Option<&Value>) -> Option<Value> {
    let v = value?;
    if let Some(s) = v.as_str() {
        serde_json::from_str(s).ok()
    } else if v.is_null() {
        None
    } else {
        Some(v.clone())
    }
}

fn clean_key(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

fn format_cache_time(path: &PathBuf) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let Ok(modified) = meta.modified() else {
        return String::new();
    };
    let dt: chrono::DateTime<Local> = modified.into();
    let months = [
        "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
    ];
    format!(
        "{} {} {}",
        dt.format("%d"),
        months[dt.format("%m").to_string().parse::<usize>().unwrap_or(1) - 1],
        dt.format("%H:%M")
    )
}
