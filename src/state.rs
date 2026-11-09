use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::bridge::auth::AuthService;
use crate::bridge::snapshot::SnapshotCache;
use crate::config::AppConfig;
use crate::settings::load_settings;

/// Only a verified tunnel carries a public URL. All other phases use LAN.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TunnelPhase {
    Disabled,
    Starting,
    Ready { public_url: String },
    Unavailable { last_error: String },
}

#[derive(Debug, Clone)]
pub struct TunnelInfo {
    pub local_url: String,
    pub phase: TunnelPhase,
}

impl TunnelInfo {
    fn active_url(&self) -> String {
        match &self.phase {
            TunnelPhase::Ready { public_url } => public_url.clone(),
            _ => self.local_url.clone(),
        }
    }
}

pub struct AppState {
    pub cfg: AppConfig,
    pub settings: RwLock<Value>,
    /// Ayarlar oku-değiştir-yaz döngüsünü serileştirir: WS sayfa değişimi ile
    /// REST yaması eşzamanlı gelirse son yazan kazanmaz, ikisi de korunur.
    pub settings_write: std::sync::Mutex<()>,
    pub auth: Arc<AuthService>,
    pub tunnel: RwLock<TunnelInfo>,
    pub bridge_tx: broadcast::Sender<Value>,
    pub started_at: DateTime<Local>,
    /// Ayna sayfa listesi "exams" kullanılabilirliğine bağlıdır (panel ile
    /// tek doğruluk kaynağı). Sınavlar bitince sayfa otomatik düşer.
    pub exams_available: AtomicBool,
    /// Kiosk ekranının gerçek karesi (mobil panel önizlemesi).
    pub snapshot: SnapshotCache,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        Self::from_config(AppConfig::from_env())
    }

    pub fn from_config(cfg: AppConfig) -> Arc<Self> {
        let settings = load_settings(&cfg);
        let local_ip = local_ip_address::local_ip()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|_| "127.0.0.1".into());
        let local_url = format!("http://{local_ip}:{}", cfg.bridge_port);
        let tunnel_phase = if cfg.tunnel_enabled {
            TunnelPhase::Starting
        } else {
            TunnelPhase::Disabled
        };
        let auth = AuthService::new(cfg.clone());
        let (bridge_tx, _) = broadcast::channel(128);
        Arc::new(Self {
            cfg,
            settings: RwLock::new(settings),
            settings_write: std::sync::Mutex::new(()),
            auth,
            tunnel: RwLock::new(TunnelInfo {
                local_url,
                phase: tunnel_phase,
            }),
            bridge_tx,
            started_at: Local::now(),
            exams_available: AtomicBool::new(false),
            snapshot: SnapshotCache::new(),
        })
    }

    pub fn settings(&self) -> Value {
        self.settings.read().unwrap().clone()
    }

    pub fn settings_write_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.settings_write.lock().unwrap()
    }

    pub fn set_settings(&self, value: Value) {
        *self.settings.write().unwrap() = value;
    }

    pub fn local_url(&self) -> String {
        self.tunnel.read().unwrap().local_url.clone()
    }

    pub fn active_url(&self) -> String {
        self.tunnel.read().unwrap().active_url()
    }

    pub fn set_public_url(&self, url: Option<String>) {
        self.tunnel.write().unwrap().phase = match url {
            Some(public_url) => TunnelPhase::Ready { public_url },
            None => TunnelPhase::Starting,
        };
    }

    pub fn set_tunnel_error(&self, last_error: String) {
        self.tunnel.write().unwrap().phase = TunnelPhase::Unavailable { last_error };
    }

    fn tunnel_payload(&self) -> Value {
        serde_json::to_value(&self.tunnel.read().unwrap().phase).unwrap()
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
            "authenticated": st.status.is_authenticated(),
            "status": st.status,
            "tunnel": self.tunnel_payload(),
            "tunnel_url": self.active_url(),
            "local_url": self.local_url(),
            "local_setup_url": self.local_setup_url(),
            "setup_url": setup_url,
            "qr_data_uri": AuthService::generate_qr_data_uri(&setup_url),
            "student_name": st.student_name,
            "student_no": st.student_no,
            "student_number": st.student_no,
            "settings": self.settings(),
            "pages": self.pages_payload(),
        })
    }

    pub fn status_init_payload(&self) -> Value {
        let st = self.auth.status();
        let setup_url = self.setup_url();
        json!({
            "event": "STATUS_INIT",
            "type": "STATUS_INIT",
            "authenticated": st.status.is_authenticated(),
            "status": st.status,
            "tunnel": self.tunnel_payload(),
            "student_name": st.student_name,
            "student_no": st.student_no,
            "student_number": st.student_no,
            "qr_data_uri": AuthService::generate_qr_data_uri(&setup_url),
            "setup_url": setup_url,
            "settings": self.settings(),
            "pages": self.pages_payload(),
        })
    }

    /// Ayna sayfaları — Mirror modülündeki Navigation tanımıyla birebir
    /// aynı sıra: [günlük, program, notlar, sınavlar?, terminal]. Sınav
    /// verisi yoksa "exams" düşer, terminal yeniden numaralanır.
    pub fn pages_payload(&self) -> Value {
        const PAGES: &[(&str, &str, &str)] = &[
            ("dashboard", "GÜNLÜK BAKIŞ", "Günlük"),
            ("schedule", "DERS PROGRAMI & DUYURULAR", "Program"),
            ("grades", "AKADEMİK NOTLAR", "Notlar"),
            ("exams", "SINAV TAKVİMİ", "Sınavlar"),
            ("connect", "KONTROL TERMİNALİ", "QR Bağlantı"),
        ];
        let exams = self
            .exams_available
            .load(std::sync::atomic::Ordering::Relaxed);
        let mut arr = Vec::new();
        let mut index = 1;
        for (id, name, short) in PAGES {
            if *id == "exams" && !exams {
                continue;
            }
            arr.push(json!({
                "id": id,
                "name": name,
                "short": short,
                "index": index,
            }));
            index += 1;
        }
        json!(arr)
    }

    /// Sınav kullanılabilirliğini günceller; değiştiyse `true` döner ki
    /// çağıran taraf PAGES_SYNC yayınlayabilsin.
    pub fn set_exams_available(&self, available: bool) -> bool {
        self.exams_available
            .compare_exchange(
                !available,
                available,
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    }

    pub fn settings_sync_payload(&self) -> Value {
        json!({
            "event": "SETTINGS_SYNC",
            "type": "SETTINGS_SYNC",
            "payload": self.settings(),
        })
    }

    pub fn broadcast(&self, payload: Value) {
        // Ayar değişti (sayfa, tema, parlaklık...): panelin gördüğü son
        // kare eski aynayı temsil eder — bir sonraki istekte taze çekilir.
        let kind = payload
            .get("event")
            .or_else(|| payload.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if kind == "SETTINGS_SYNC" {
            self.snapshot.invalidate();
        }
        let _ = self.bridge_tx.send(payload);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_only_uses_public_url_after_verification() {
        let mut tunnel = TunnelInfo {
            local_url: "http://192.0.2.1:5050".into(),
            phase: TunnelPhase::Disabled,
        };
        assert_eq!(tunnel.active_url(), tunnel.local_url);
        tunnel.phase = TunnelPhase::Ready {
            public_url: "https://example.trycloudflare.com".into(),
        };
        assert_eq!(tunnel.active_url(), "https://example.trycloudflare.com");
        tunnel.phase = TunnelPhase::Unavailable {
            last_error: "disconnected".into(),
        };
        assert_eq!(tunnel.active_url(), tunnel.local_url);
        let error = serde_json::to_value(&tunnel.phase).unwrap();
        assert_eq!(error["status"], "unavailable");
        assert!(error.get("public_url").is_none());
        tunnel.phase = TunnelPhase::Starting;
        assert_eq!(tunnel.active_url(), tunnel.local_url);
    }
}
