use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use chrono::{DateTime, Local};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::bridge::auth::AuthService;
use crate::config::AppConfig;
use crate::settings::load_settings;

#[derive(Debug, Clone)]
pub struct TunnelInfo {
    pub public_url: Option<String>,
    pub local_url: String,
    pub running: bool,
    pub last_error: Option<String>,
}

pub struct AppState {
    pub cfg: AppConfig,
    pub settings: RwLock<Value>,
    pub auth: Arc<AuthService>,
    pub tunnel: RwLock<TunnelInfo>,
    pub bridge_tx: broadcast::Sender<Value>,
    pub started_at: DateTime<Local>,
    pub boot_time: SystemTime,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        let cfg = AppConfig::from_env();
        let settings = load_settings(&cfg);
        let local_ip = local_ip_address::local_ip()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|_| "127.0.0.1".into());
        let local_url = format!("http://{local_ip}:{}", cfg.bridge_port);
        let auth = AuthService::new(cfg.clone());
        let (bridge_tx, _) = broadcast::channel(128);
        Arc::new(Self {
            cfg,
            settings: RwLock::new(settings),
            auth,
            tunnel: RwLock::new(TunnelInfo {
                public_url: None,
                local_url,
                running: false,
                last_error: None,
            }),
            bridge_tx,
            started_at: Local::now(),
            boot_time: SystemTime::now(),
        })
    }

    pub fn settings(&self) -> Value {
        self.settings.read().unwrap().clone()
    }

    pub fn set_settings(&self, value: Value) {
        *self.settings.write().unwrap() = value;
    }

    pub fn local_url(&self) -> String {
        self.tunnel.read().unwrap().local_url.clone()
    }

    pub fn active_url(&self) -> String {
        let t = self.tunnel.read().unwrap();
        t.public_url.clone().unwrap_or_else(|| t.local_url.clone())
    }

    pub fn tunnel_url(&self) -> Option<String> {
        self.tunnel.read().unwrap().public_url.clone()
    }

    pub fn set_public_url(&self, url: Option<String>) {
        let mut t = self.tunnel.write().unwrap();
        t.public_url = url;
        t.running = t.public_url.is_some();
        t.last_error = None;
    }

    pub fn set_tunnel_error(&self, err: String) {
        let mut t = self.tunnel.write().unwrap();
        t.last_error = Some(err);
        t.running = false;
    }

    pub fn setup_url(&self) -> String {
        format!("{}/setup?token={}", self.active_url(), self.auth.token())
    }

    pub fn local_setup_url(&self) -> String {
        format!("{}/setup?token={}", self.local_url(), self.auth.token())
    }

    pub fn status_payload(&self) -> Value {
        let st = self.auth.status();
        let setup_url = self.setup_url();
        json!({
            "authenticated": st.status == "COMPLETED",
            "status": st.status,
            "tunnel_url": self.active_url(),
            "local_url": self.local_url(),
            "local_setup_url": self.local_setup_url(),
            "setup_url": setup_url,
            "qr_data_uri": AuthService::generate_qr_data_uri(&setup_url),
            "student_name": st.student_name,
            "student_no": st.student_no,
            "student_number": st.student_no,
            "settings": self.settings(),
        })
    }

    pub fn status_init_payload(&self) -> Value {
        let st = self.auth.status();
        let setup_url = self.setup_url();
        json!({
            "event": "STATUS_INIT",
            "type": "STATUS_INIT",
            "authenticated": st.status == "COMPLETED",
            "status": st.status,
            "student_name": st.student_name,
            "student_no": st.student_no,
            "student_number": st.student_no,
            "qr_data_uri": AuthService::generate_qr_data_uri(&setup_url),
            "setup_url": setup_url,
            "settings": self.settings(),
        })
    }

    pub fn settings_sync_payload(&self) -> Value {
        json!({
            "event": "SETTINGS_SYNC",
            "type": "SETTINGS_SYNC",
            "payload": self.settings(),
        })
    }

    pub fn broadcast(&self, payload: Value) {
        let _ = self.bridge_tx.send(payload);
    }
}
