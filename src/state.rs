use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::bridge::auth::AuthService;
use crate::bridge::snapshot::SnapshotCache;
use crate::clients::health::HealthRegistry;
use crate::clients::sysinfo::SystemTelemetryManager;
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

#[derive(Debug, Clone, Serialize)]
pub struct SensorLogEntry {
    pub ts_ms: i64,
    pub time_str: String,
    pub sensor: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct SensorLogStore {
    pub entries: VecDeque<SensorLogEntry>,
    pub latest_states: HashMap<String, Value>,
}

pub const INPUT_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub struct AppState {
    pub cfg: AppConfig,
    pub settings: Arc<RwLock<Value>>,
    pub study_activity: std::sync::Mutex<Option<std::time::Instant>>,
    pub last_input_activity: std::sync::Mutex<Option<std::time::Instant>>,
    pub sleeping: tokio::sync::watch::Sender<bool>,
    pub refresh_lock: tokio::sync::Mutex<()>,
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
    /// RAM, aktif ağ ve internet hız telemetrisi (4. sayfa QR HUD için).
    pub sysinfo: Arc<SystemTelemetryManager>,
    /// Tüm harici ve yerel veri kaynaklarının sağlık/durum sicili.
    pub health: Arc<HealthRegistry>,
    /// Yerel DHT22/DS18B20 sensöründen son alınan okuma (POST veya /tmp/ayna_dht22.json).
    pub sensor_reading: RwLock<Option<(std::time::Instant, Value)>>,
    /// Geliştirici seçenekleri için son 2 dakikalık canlı sensör logları ve anlık durumlar.
    pub sensor_logs: RwLock<SensorLogStore>,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        Self::from_config(AppConfig::from_env())
    }

    pub fn from_config(cfg: AppConfig) -> Arc<Self> {
        let settings = Arc::new(RwLock::new(load_settings(&cfg)));
        let local_ip = local_ip_address::local_ip()
            .map(|ip| ip.to_string())
            .unwrap_or_else(|_| "127.0.0.1".into());
        let local_url = format!("http://{local_ip}:{}", cfg.bridge_port);
        let tunnel_phase = if cfg.tunnel_enabled {
            TunnelPhase::Starting
        } else {
            TunnelPhase::Disabled
        };
        let health = HealthRegistry::new();
        health.sync_tunnel(&tunnel_phase);
        let auth = AuthService::new_with_shared(cfg.clone(), settings.clone(), health.clone());
        let (bridge_tx, _) = broadcast::channel(128);
        Arc::new(Self {
            cfg,
            settings,
            study_activity: std::sync::Mutex::new(None),
            last_input_activity: std::sync::Mutex::new(None),
            sleeping: tokio::sync::watch::channel(false).0,
            refresh_lock: tokio::sync::Mutex::new(()),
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
            sysinfo: SystemTelemetryManager::new(),
            health,
            sensor_reading: RwLock::new(None),
            sensor_logs: RwLock::new(SensorLogStore::default()),
        })
    }

    pub fn push_sensor_log(
        &self,
        sensor: &str,
        level: &str,
        message: String,
        state: Option<Value>,
    ) {
        let now = Local::now();
        let now_ms = now.timestamp_millis();
        let cutoff_ms = now_ms - 120_000; // Maksimum 2 dakika (120 sn)
        let time_str = now.format("%H:%M:%S").to_string();
        let sensor_key = sensor.trim().to_ascii_lowercase();
        let level_key = match level.trim().to_ascii_lowercase().as_str() {
            "ok" | "warn" | "error" => level.trim().to_ascii_lowercase(),
            _ => "info".to_string(),
        };

        let mut store = self.sensor_logs.write().unwrap_or_else(|e| e.into_inner());
        while let Some(front) = store.entries.front() {
            if front.ts_ms < cutoff_ms || store.entries.len() >= 600 {
                store.entries.pop_front();
            } else {
                break;
            }
        }
        store.entries.push_back(SensorLogEntry {
            ts_ms: now_ms,
            time_str: time_str.clone(),
            sensor: sensor_key.clone(),
            level: level_key.clone(),
            message: message.clone(),
        });
        store.latest_states.insert(
            sensor_key,
            json!({
                "ts_ms": now_ms,
                "time_str": time_str,
                "level": level_key,
                "message": message,
                "state": state.unwrap_or_else(|| json!({})),
            }),
        );
    }

    pub fn get_sensor_logs(&self, sensor_filter: Option<&str>) -> Value {
        let now = Local::now();
        let now_ms = now.timestamp_millis();
        let cutoff_ms = now_ms - 120_000;

        let mut store = self.sensor_logs.write().unwrap_or_else(|e| e.into_inner());
        while let Some(front) = store.entries.front() {
            if front.ts_ms < cutoff_ms {
                store.entries.pop_front();
            } else {
                break;
            }
        }

        let filter_norm = sensor_filter
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "all");

        let logs: Vec<SensorLogEntry> = store
            .entries
            .iter()
            .rev()
            .filter(|e| {
                filter_norm
                    .as_deref()
                    .map(|f| e.sensor == f)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();

        let latest = json!(store.latest_states);
        json!({
            "window_sec": 120,
            "server_time": now.format("%H:%M:%S").to_string(),
            "server_ts_ms": now_ms,
            "count": logs.len(),
            "latest": latest,
            "logs": logs,
        })
    }

    pub fn update_sensor_reading(&self, mut payload: Value) -> Value {
        if let Some(obj) = payload.as_object_mut() {
            obj.entry("unit").or_insert_with(|| json!("°C"));
            obj.entry("pin").or_insert_with(|| json!("GPIO4"));
            obj.entry("model").or_insert_with(|| json!("DHT22"));
            obj.entry("status").or_insert_with(|| json!("OK"));
        }
        *self.sensor_reading.write().unwrap_or_else(|e| e.into_inner()) =
            Some((std::time::Instant::now(), payload.clone()));
        self.health.record_ok(
            crate::clients::health::SourceId::SensorGpio,
            None,
            Some(200),
            false,
            false,
            None,
            "",
        );
        payload
    }

    pub fn current_sensor_payload(&self) -> Value {
        let authed = self.auth.is_authenticated();
        // 1) Bellek içi taze okuma (< 60 sn)
        if let Some((at, mut v)) = self.sensor_reading.read().unwrap_or_else(|e| e.into_inner()).clone() {
            if at.elapsed() < std::time::Duration::from_secs(60) {
                v["authenticated"] = json!(authed);
                return v;
            }
        }
        // 2) /tmp/ayna_dht22.json üzerinden dosya bazlı yedek okuma
        if let Ok(meta) = std::fs::metadata("/tmp/ayna_dht22.json") {
            let fresh = meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .map(|d| d < std::time::Duration::from_secs(60))
                .unwrap_or(false);
            if fresh {
                if let Ok(text) = std::fs::read_to_string("/tmp/ayna_dht22.json") {
                    if let Ok(mut v) = serde_json::from_str::<Value>(&text) {
                        v["authenticated"] = json!(authed);
                        self.health.record_ok(
                            crate::clients::health::SourceId::SensorGpio,
                            None,
                            Some(200),
                            false,
                            false,
                            None,
                            "",
                        );
                        return v;
                    }
                }
            }
        }
        self.health.set_standby(
            crate::clients::health::SourceId::SensorGpio,
            None,
            None,
            "DHT22 / DS18B20 sensör bağlı değil (GPIO4)",
        );
        json!({
            "status": "WAITING_SENSOR",
            "authenticated": authed,
            "temperature": "--",
            "humidity": "--",
            "unit": "°C",
            "pin": "GPIO4",
            "model": "DHT22 / DS18B20",
            "message": "Sensör Bekleniyor",
        })
    }

    pub fn record_input_activity(&self) {
        *self.last_input_activity.lock().unwrap() = Some(std::time::Instant::now());
    }

    pub fn sleep_suppression_remaining(&self) -> Option<f64> {
        let timeout = INPUT_IDLE_TIMEOUT.as_secs_f64();
        if self.study_activity.lock().unwrap().is_some() {
            return Some(timeout);
        }
        let last = (*self.last_input_activity.lock().unwrap())?;
        let elapsed = last.elapsed();
        if elapsed < INPUT_IDLE_TIMEOUT {
            Some((INPUT_IDLE_TIMEOUT - elapsed).as_secs_f64().clamp(1.0, timeout))
        } else {
            None
        }
    }

    pub fn settings(&self) -> Value {
        self.settings.read().unwrap().clone()
    }

    pub fn settings_write_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.settings_write.lock().unwrap()
    }

    pub fn set_settings(&self, value: Value) {
        if value["sleeping"].as_bool() != Some(*self.sleeping.borrow()) { self.snapshot.invalidate(); }
        let next = value["sleeping"].as_bool().unwrap_or(false);
        *self.settings.write().unwrap() = value;
        self.sleeping.send_if_modified(|old| {
            let changed = *old != next;
            *old = next;
            changed
        });
    }

    pub fn local_url(&self) -> String {
        self.tunnel.read().unwrap().local_url.clone()
    }

    pub fn active_url(&self) -> String {
        self.tunnel.read().unwrap().active_url()
    }

    pub fn set_public_url(&self, url: Option<String>) {
        let phase = match url {
            Some(public_url) => TunnelPhase::Ready { public_url },
            None => TunnelPhase::Starting,
        };
        self.health.sync_tunnel(&phase);
        self.tunnel.write().unwrap().phase = phase;
    }

    pub fn set_tunnel_error(&self, last_error: String) {
        let phase = TunnelPhase::Unavailable { last_error };
        self.health.sync_tunnel(&phase);
        self.tunnel.write().unwrap().phase = phase;
    }

    pub fn health_sync_payload(&self) -> Value {
        json!({
            "event": "HEALTH_SYNC",
            "type": "HEALTH_SYNC",
            "payload": self.health.snapshot_json(),
        })
    }

    pub fn status_payload_public(&self) -> Value {
        let st = self.auth.status();
        json!({
            "authenticated": st.status.is_authenticated(),
            "status": st.status,
            "tunnel": self.tunnel_payload(),
            "health_summary": self.health.summary_json(),
        })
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
            "health_summary": self.health.summary_json(),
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
            "health_summary": self.health.summary_json(),
        })
    }

    /// Ayna sayfaları — Mirror modülündeki Navigation tanımıyla birebir
    /// aynı sıra: [günlük, program, notlar, sınavlar?, terminal]. Sınav
    /// verisi yoksa "exams" düşer, terminal yeniden numaralanır.
    pub fn pages_payload(&self) -> Value {
        const PAGES: &[(&str, &str, &str)] = &[
            ("dashboard", "GÜNLÜK BAKIŞ", "Günlük"),
            ("schedule", "HAFTALIK DERS PROGRAMI", "Program"),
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
    fn input_activity_suppresses_sensor_sleep() {
        let state = AppState::from_config(AppConfig::from_env());
        assert!(state.sleep_suppression_remaining().is_none());
        state.record_input_activity();
        let rem = state.sleep_suppression_remaining().unwrap();
        assert!(rem >= 1.0 && rem <= INPUT_IDLE_TIMEOUT.as_secs_f64());
        *state.last_input_activity.lock().unwrap() =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(31));
        assert!(state.sleep_suppression_remaining().is_none());
        *state.study_activity.lock().unwrap() = Some(std::time::Instant::now());
        assert_eq!(
            state.sleep_suppression_remaining(),
            Some(INPUT_IDLE_TIMEOUT.as_secs_f64())
        );
    }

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
