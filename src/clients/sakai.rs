use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::Local;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http::{add_deu_tls_roots, default_headers, PersistentJar};
use crate::config::AppConfig;

const BASE_URL: &str = "https://online.deu.edu.tr";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SakaiUser {
    #[serde(default)]
    pub eid: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub logged_in: bool,
}

#[derive(Deserialize, Default)]
struct SavedSakaiSession {
    #[serde(default)]
    user: SakaiUser,
    #[serde(default)]
    cookies: BTreeMap<String, String>,
}

pub struct SakaiClient {
    pub session_file: PathBuf,
    pub creds_file: PathBuf,
    pub jar: Arc<PersistentJar>,
    pub http: reqwest::Client,
    user: RwLock<SakaiUser>,
    last_error: RwLock<String>,
    timeout: Duration,
}

/// Otomatik yeniden-giriş kımlik bilgisi (data/.sakai_creds.json, chmod 600).
#[derive(Debug, Default, Deserialize, Clone)]
pub struct SakaiCredentials {
    #[serde(default)]
    pub eid: String,
    #[serde(default)]
    pub password: String,
}

impl SakaiClient {
    pub fn new(cfg: &AppConfig) -> Self {
        let jar = Arc::new(PersistentJar::new());
        let http = add_deu_tls_roots(reqwest::Client::builder())
            .cookie_provider(jar.clone())
            .default_headers(default_headers())
            .redirect(reqwest::redirect::Policy::limited(12))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("Sakai HTTP client");
        let client = Self {
            session_file: cfg.data_path("sakai_session.json"),
            creds_file: cfg.data_path(".sakai_creds.json"),
            jar,
            http,
            user: RwLock::new(SakaiUser::default()),
            last_error: RwLock::new(String::new()),
            timeout: Duration::from_secs(15),
        };
        client.load_session();
        client
    }

    pub fn user(&self) -> SakaiUser {
        self.user.read().unwrap().clone()
    }

    pub fn is_logged_in(&self) -> bool {
        self.user.read().unwrap().logged_in
    }

    pub fn last_error(&self) -> String {
        self.last_error.read().unwrap().clone()
    }

    pub fn load_session(&self) -> bool {
        let Ok(text) = fs::read_to_string(&self.session_file) else {
            return false;
        };
        let Ok(data) = serde_json::from_str::<SavedSakaiSession>(&text) else {
            return false;
        };
        if data.cookies.is_empty() {
            return false;
        }
        self.jar.seed_flat(&data.cookies);
        *self.user.write().unwrap() = data.user;
        true
    }

    pub fn save_session(&self) -> bool {
        let payload = serde_json::json!({
            "saved_at": Local::now().to_rfc3339(),
            "user": self.user(),
            "cookies": self.jar.flat(),
        });
        match crate::clients::http::write_secret_atomic(
            &self.session_file,
            &serde_json::to_vec_pretty(&payload).unwrap_or_default(),
        ) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("[Sakai] oturum kaydedilemedi: {e}");
                false
            }
        }
    }

    pub fn mark_expired(&self) {
        self.user.write().unwrap().logged_in = false;
    }

    fn parse_user_info(&self, html: &str) {
        let mut user = self.user.write().unwrap();
        for line in html.lines() {
            let c = line.trim();
            if c.starts_with("\"eid\":") {
                user.eid = c
                    .split_once(':')
                    .map(|(_, v)| v.trim().trim_matches('"').trim_end_matches(',').to_string())
                    .unwrap_or_default();
            } else if c.starts_with("\"id\":") {
                user.id = c
                    .split_once(':')
                    .map(|(_, v)| v.trim().trim_matches('"').trim_end_matches(',').to_string())
                    .unwrap_or_default();
            } else if c.starts_with("\"siteRole\":") {
                user.role = c
                    .split_once(':')
                    .map(|(_, v)| v.trim().trim_matches('"').trim_end_matches(',').to_string())
                    .unwrap_or_default();
            }
        }
    }

    pub async fn is_valid(&self) -> bool {
        let Ok(res) = self
            .http
            .get(format!("{BASE_URL}/portal"))
            .timeout(self.timeout)
            .send()
            .await
        else {
            // Ağ kesintisinde oturumu "süresi doldu" diye işaretleme; sunucu geçici kapalı olabilir.
            return false;
        };
        if res.status().is_server_error() {
            return false;
        }
        if res.status() != reqwest::StatusCode::OK {
            self.mark_expired();
            return false;
        }
        let html = res.text().await.unwrap_or_default();
        if html.contains("is-logged-out")
            || html.contains("\"loggedIn\": false")
            || html.contains("\"loggedIn\":false")
        {
            self.mark_expired();
            return false;
        }
        if !self.jar.flat().contains_key("SAKAI2SESSIONID") {
            self.mark_expired();
            return false;
        }
        self.parse_user_info(&html);
        if self.user.read().unwrap().id.is_empty() {
            self.mark_expired();
            return false;
        }
        self.user.write().unwrap().logged_in = true;
        true
    }

    pub async fn login(&self, eid: &str, password: &str) -> bool {
        let raw = eid.trim().split('@').next().unwrap_or("").trim();
        let formatted_eid = format!("{raw}@ogr.deu.edu.tr");
        self.last_error.write().unwrap().clear();
        self.jar.clear();

        // Warm up the portal and obtain any initial cookies.
        let _ = self
            .http
            .get(format!("{BASE_URL}/portal"))
            .timeout(self.timeout)
            .send()
            .await;

        let res = self
            .http
            .post(format!("{BASE_URL}/portal/xlogin"))
            .header(reqwest::header::REFERER, format!("{BASE_URL}/portal"))
            .header(reqwest::header::ORIGIN, BASE_URL)
            .form(&[("eid", formatted_eid.as_str()), ("pw", password)])
            .timeout(self.timeout)
            .send()
            .await;

        let Ok(res) = res else {
            let err = "Sakai sunucusuna bağlanılamadı".to_string();
            *self.last_error.write().unwrap() = err;
            return false;
        };

        let status = res.status();
        let final_url = res.url().to_string();
        let html = res.text().await.unwrap_or_default();
        let cookies = self.jar.flat();
        let has_session = cookies.contains_key("SAKAI2SESSIONID");
        let is_xlogin = final_url.contains("/portal/xlogin");

        let doc = Html::parse_document(&html);
        let pw_sel = Selector::parse("input[name=pw]").unwrap();
        let has_pw = doc.select(&pw_sel).next().is_some();

        let alert_sel = Selector::parse("div.alert").unwrap();
        let auth_alert = doc.select(&alert_sel).find(|e| {
            let class = e.value().attr("class").unwrap_or("");
            !class.contains("js-warn-no-js")
        });
        if let Some(alert) = auth_alert {
            *self.last_error.write().unwrap() = alert
                .text()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }

        let success = status == reqwest::StatusCode::OK
            && has_session
            && !is_xlogin
            && !has_pw
            && auth_alert.is_none();

        if success {
            {
                let mut u = self.user.write().unwrap();
                u.eid = formatted_eid;
                u.logged_in = true;
            }
            self.parse_user_info(&html);
            self.save_session();
            true
        } else {
            if self.last_error.read().unwrap().is_empty() {
                *self.last_error.write().unwrap() = "Kullanıcı adı yada şifreniz hatalı!".into();
            }
            false
        }
    }

    pub async fn logout(&self) {
        let _ = self
            .http
            .get(format!("{BASE_URL}/portal/logout"))
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        self.jar.clear();
        *self.user.write().unwrap() = SakaiUser::default();
        let _ = fs::remove_file(&self.session_file);
    }

    pub async fn session_expired(&self) -> bool {
        let Ok(res) = self.http.get(format!("{BASE_URL}/direct/site.json"))
            .timeout(self.timeout).send().await else { return false; };
        if res.status() == reqwest::StatusCode::UNAUTHORIZED || res.url().path().ends_with("/xlogin") {
            return true;
        }
        if !res.status().is_success() { return false; }
        let Ok(body) = res.json::<Value>().await else { return false; };
        if !body["site_collection"].as_array().is_some_and(Vec::is_empty) { return false; }
        let Ok(portal) = self.http.get(format!("{BASE_URL}/portal"))
            .timeout(self.timeout).send().await else { return false; };
        if !portal.status().is_success() { return false; }
        let html = portal.text().await.unwrap_or_default();
        html.contains("is-logged-out") || html.contains("\"loggedIn\": false")
            || html.contains("\"loggedIn\":false")
    }

    pub fn read_creds(&self) -> Option<SakaiCredentials> {
        let text = std::fs::read_to_string(&self.creds_file).ok()?;
        let creds: SakaiCredentials = serde_json::from_str(&text).ok()?;
        if creds.eid.trim().is_empty() || creds.password.is_empty() {
            return None;
        }
        Some(creds)
    }

    /// Kayıtlı kimlikle oturumu tazeler (data/.sakai_creds.json olmalı).
    pub async fn relogin_from_creds(&self) -> bool {
        let Some(creds) = self.read_creds() else {
            return false;
        };
        let ok = self.login(&creds.eid, &creds.password).await;
        if ok {
            tracing::info!("[Sakai-Oturum] otomatik yeniden giriş tamamlandı");
        } else {
            tracing::warn!("[Sakai-Oturum] otomatik yeniden giriş başarısız");
        }
        ok
    }

    /// Açılışta bağlantı havuzunu ısıtır: DNS + TCP + TLS el sıkışması
    /// kurulur, kimlik bilgisi hiçbir yere gönderilmez.
    pub async fn prewarm(&self) {
        match self
            .http
            .get("https://online.deu.edu.tr/portal")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => tracing::info!("[Sakai] bağlantı ön-ısınması: HTTP {}", r.status()),
            Err(e) => tracing::warn!("[Sakai] bağlantı ön-ısınması başarısız: {e}"),
        }
    }

    pub async fn ping_heartbeat(&self) -> bool {
        match self
            .http
            .get(format!("{BASE_URL}/portal/timeout?auto=true"))
            .timeout(self.timeout)
            .send()
            .await
        {
            Ok(r) => r.status() == reqwest::StatusCode::OK,
            Err(_) => false,
        }
    }

    pub async fn probe_health(&self) -> crate::clients::health::ProbeOutcome {
        use crate::clients::health::{classify_reqwest_error, ErrorKind, ProbeOutcome};
        match self
            .http
            .get(format!("{BASE_URL}/direct/site.json"))
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => {
                let code = r.status().as_u16();
                let u = r.url().as_str().to_string();
                if r.status().is_server_error() {
                    ProbeOutcome::Err(ErrorKind::Http5xx, Some(code), format!("Sakai sunucu hatası (HTTP {code})"))
                } else if code == 401 || code == 403 || u.contains("xlogin") {
                    ProbeOutcome::AuthExpired(code, "Sakai oturumu düştü".into())
                } else if r.status().is_success() {
                    let body = r.text().await.unwrap_or_default();
                    if body.contains("\"site_collection\"") {
                        ProbeOutcome::Up(code)
                    } else {
                        ProbeOutcome::AuthExpired(code, "Sakai oturumu geçersiz".into())
                    }
                } else {
                    ProbeOutcome::Err(ErrorKind::Http4xx, Some(code), format!("Sakai HTTP {code}"))
                }
            }
            Err(e) => {
                let (kind, code, msg) = classify_reqwest_error(&e);
                ProbeOutcome::Err(kind, code, msg)
            }
        }
    }

    pub async fn get_json(&self, path: &str) -> Option<Value> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{BASE_URL}{path}")
        };
        let res = self
            .http
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
            .header(reqwest::header::REFERER, format!("{BASE_URL}/portal"))
            .timeout(self.timeout)
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json::<Value>().await.ok()
    }

    pub async fn get_text(&self, path: &str) -> Option<String> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{BASE_URL}{path}")
        };
        let res = self.http.get(url).timeout(self.timeout).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.text().await.ok()
    }

    pub async fn post_form(&self, path: &str, pairs: &[(String, String)]) -> Option<String> {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{BASE_URL}{path}")
        };
        let res = self
            .http
            .post(url)
            .header(reqwest::header::REFERER, format!("{BASE_URL}/portal"))
            .form(pairs)
            .timeout(self.timeout)
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.text().await.ok()
    }
}
