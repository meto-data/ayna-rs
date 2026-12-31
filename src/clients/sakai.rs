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

    pub fn confirm(&self, id: String) {
        let mut user = self.user.write().unwrap();
        user.id = id;
        user.logged_in = true;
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

    pub async fn session_user(&self) -> Result<Option<String>, ()> {
        let res = self.http.get(format!("{BASE_URL}/direct/session/current.json"))
            .timeout(self.timeout).send().await.map_err(|_| ())?;
        if res.status().as_u16() == 401 || res.url().path().ends_with("/xlogin") {
            return Ok(None);
        }
        let data = res.error_for_status().map_err(|_| ())?.json::<Value>().await.map_err(|_| ())?;
        session_id(&data)
    }

    pub async fn is_valid(&self) -> bool {
        match self.session_user().await {
            Ok(Some(uid)) => {
                let mut user = self.user.write().unwrap();
                user.id = uid;
                user.logged_in = true;
                true
            }
            Ok(None) => { self.mark_expired(); false }
            Err(()) => false,
        }
    }

    pub async fn login(&self, eid: &str, password: &str) -> bool {
        let raw = eid.trim().split('@').next().unwrap_or("").trim();
        let formatted_eid = format!("{raw}@ogr.deu.edu.tr");
        self.last_error.write().unwrap().clear();
        self.jar.clear();

        self.mark_expired();
        let form_url = format!("{BASE_URL}/portal/xlogin");
        let token = match self.http.get(&form_url).send().await {
            Ok(r) if r.status().is_success() && r.url().host_str() == Some("online.deu.edu.tr") =>
                login_token(&r.text().await.unwrap_or_default()),
            _ => None,
        };
        let Some(token) = token else {
            *self.last_error.write().unwrap() = "Sakai giriş formu doğrulanamadı.".into();
            return false;
        };

        let res = self
            .http
            .post(format!("{BASE_URL}/portal/xlogin"))
            .header(reqwest::header::REFERER, &form_url)
            .header(reqwest::header::ORIGIN, BASE_URL)
            .form(&[("eid", formatted_eid.as_str()), ("pw", password), ("sakai_login_csrf", token.as_str())])
            .timeout(self.timeout)
            .send()
            .await;

        let Ok(res) = res else {
            let err = "Sakai sunucusuna bağlanılamadı".to_string();
            *self.last_error.write().unwrap() = err;
            return false;
        };

        let status = res.status();
        let html = res.text().await.unwrap_or_default();
        if status.is_success() && self.is_valid().await {
            self.user.write().unwrap().eid = formatted_eid;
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

fn login_token(html: &str) -> Option<String> {
    let document = Html::parse_document(html);
    let selector = Selector::parse("form input[name=sakai_login_csrf]").unwrap();
    document.select(&selector).find_map(|el| el.value().attr("value"))
        .map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn session_id(body: &Value) -> Result<Option<String>, ()> {
    if body.get("id").is_some_and(Value::is_null) || body.get("userId").is_some_and(Value::is_null) {
        return Ok(None);
    }
    let id = body["userId"].as_str().ok_or(())?;
    Ok((!id.is_empty() && body["active"] != false).then(|| id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn anonymous_sessions_can_be_active() {
        assert_eq!(session_id(&json!({"active":true,"id":null,"userId":null})),Ok(None));
        assert!(session_id(&json!({"error":"offline"})).is_err());
        assert_eq!(session_id(&json!({"active":true,"id":"s","userId":"u"})),Ok(Some("u".into())));
    }
    #[test]
    fn token_belongs_to_login_form() {
        assert_eq!(login_token("<form><input value='a&amp;b' type=hidden name='sakai_login_csrf'></form>").as_deref(),Some("a&b"));
        assert_eq!(login_token("<form></form>"),None);
    }
}
