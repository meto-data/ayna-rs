use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Local;
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clients::http::add_deu_tls_roots;
use crate::state::{AppState, TunnelPhase};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceId {
    Debis,
    Obs,
    Sakai,
    Deysis,
    Ogrmail,
    Cafeteria,
    IibfNews,
    DeuNews,
    FacultyExams,
    Weather,
    Tunnel,
    SensorGpio,
    SysinfoNet,
}

impl SourceId {
    pub const ALL: &'static [SourceId] = &[
        SourceId::Debis,
        SourceId::Obs,
        SourceId::Sakai,
        SourceId::Deysis,
        SourceId::Ogrmail,
        SourceId::Cafeteria,
        SourceId::IibfNews,
        SourceId::DeuNews,
        SourceId::FacultyExams,
        SourceId::Weather,
        SourceId::Tunnel,
        SourceId::SensorGpio,
        SourceId::SysinfoNet,
    ];

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "debis" => Some(Self::Debis),
            "obs" => Some(Self::Obs),
            "sakai" => Some(Self::Sakai),
            "deysis" => Some(Self::Deysis),
            "ogrmail" | "mail" => Some(Self::Ogrmail),
            "cafeteria" => Some(Self::Cafeteria),
            "iibf_news" | "iibf" => Some(Self::IibfNews),
            "deu_news" | "deu" => Some(Self::DeuNews),
            "faculty_exams" | "exams" => Some(Self::FacultyExams),
            "weather" => Some(Self::Weather),
            "tunnel" => Some(Self::Tunnel),
            "sensor_gpio" | "sensor" => Some(Self::SensorGpio),
            "sysinfo_net" | "sysinfo" => Some(Self::SysinfoNet),
            _ => None,
        }
    }

    pub fn meta(self) -> SourceMeta {
        match self {
            Self::Debis => SourceMeta {
                name: "DEBİS Portal",
                short_name: "DEBİS",
                category: "university",
                endpoint: "debis.deu.edu.tr",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Cafeteria", "MMM-DEU-Auth"],
            },
            Self::Obs => SourceMeta {
                name: "OBS (Program & Notlar)",
                short_name: "OBS",
                category: "university",
                endpoint: "obs.deu.edu.tr",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Schedule", "MMM-DEU-Grades", "MMM-DEU-Gano"],
            },
            Self::Sakai => SourceMeta {
                name: "Sakai LMS",
                short_name: "Sakai",
                category: "university",
                endpoint: "online.deu.edu.tr",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Sakai", "MMM-DEU-Messages"],
            },
            Self::Deysis => SourceMeta {
                name: "DEYSİS E-Yoklama",
                short_name: "DEYSİS",
                category: "university",
                endpoint: "deysis.deu.edu.tr",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Sakai"],
            },
            Self::Ogrmail => SourceMeta {
                name: "DEÜ Öğrenci E-Posta",
                short_name: "Mail",
                category: "university",
                endpoint: "ogrmail.deu.edu.tr",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Mail"],
            },
            Self::Cafeteria => SourceMeta {
                name: "Yemekhane Menüsü",
                short_name: "Yemek",
                category: "campus",
                endpoint: "debis.deu.edu.tr/debis.php",
                requires_auth: true,
                slow_threshold_ms: 4000,
                probe_mode: "passive_only",
                affected_modules: &["MMM-DEU-Cafeteria"],
            },
            Self::IibfNews => SourceMeta {
                name: "İİBF Duyuruları",
                short_name: "İİBF",
                category: "campus",
                endpoint: "iibf.deu.edu.tr",
                requires_auth: false,
                slow_threshold_ms: 3500,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-IIBF"],
            },
            Self::DeuNews => SourceMeta {
                name: "DEÜ Genel Duyurular",
                short_name: "DEÜ RSS",
                category: "campus",
                endpoint: "www.deu.edu.tr/duyurular/feed/",
                requires_auth: false,
                slow_threshold_ms: 3500,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-IIBF"],
            },
            Self::FacultyExams => SourceMeta {
                name: "Fakülte Sınav Takvimi",
                short_name: "Sınav",
                category: "campus",
                endpoint: "supabase.co (deuiibf)",
                requires_auth: false,
                slow_threshold_ms: 2500,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Exams"],
            },
            Self::Weather => SourceMeta {
                name: "Open-Meteo Hava Durumu",
                short_name: "Hava",
                category: "external",
                endpoint: "api.open-meteo.com",
                requires_auth: false,
                slow_threshold_ms: 2500,
                probe_mode: "passive+active",
                affected_modules: &["MMM-DEU-Commute"],
            },
            Self::Tunnel => SourceMeta {
                name: "Cloudflare Uzak Tünel",
                short_name: "Tünel",
                category: "infra",
                endpoint: "trycloudflare.com",
                requires_auth: false,
                slow_threshold_ms: 2500,
                probe_mode: "local_state",
                affected_modules: &["MMM-DEU-Auth", "MMM-DEU-Net"],
            },
            Self::SensorGpio => SourceMeta {
                name: "Oda Sensörü (DHT22)",
                short_name: "DHT22",
                category: "local",
                endpoint: "GPIO4",
                requires_auth: false,
                slow_threshold_ms: 1000,
                probe_mode: "local_state",
                affected_modules: &["MMM-DEU-Sensor"],
            },
            Self::SysinfoNet => SourceMeta {
                name: "Sistem & Ağ Telemetrisi",
                short_name: "Sistem",
                category: "local",
                endpoint: "/proc + cloudflare",
                requires_auth: false,
                slow_threshold_ms: 2500,
                probe_mode: "local_state",
                affected_modules: &["MMM-DEU-SysRam", "MMM-DEU-Net"],
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct SourceMeta {
    pub name: &'static str,
    pub short_name: &'static str,
    pub category: &'static str,
    pub endpoint: &'static str,
    pub requires_auth: bool,
    pub slow_threshold_ms: u64,
    pub probe_mode: &'static str,
    pub affected_modules: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceStatus {
    Up,
    Degraded,
    AuthExpired,
    Down,
    Standby,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    None,
    Dns,
    Connect,
    Tls,
    Timeout,
    Http4xx,
    Http5xx,
    AuthRequired,
    ImapUnavailable,
    ParseChanged,
    ProcessDown,
    HardwareAbsent,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceHealth {
    pub id: SourceId,
    pub name: &'static str,
    pub short_name: &'static str,
    pub category: &'static str,
    pub endpoint: &'static str,
    pub status: SourceStatus,
    pub latency_ms: Option<u64>,
    pub http_status: Option<u16>,
    pub error_kind: ErrorKind,
    pub error_message: String,
    pub last_ok_at: Option<String>,
    pub last_err_at: Option<String>,
    pub last_checked_at: Option<String>,
    pub consecutive_failures: u32,
    pub serving_stale_cache: bool,
    pub cache_age_secs: Option<u64>,
    pub probe_mode: &'static str,
    pub affected_modules: &'static [&'static str],
}

#[derive(Debug, Clone)]
struct SourceRecord {
    health: SourceHealth,
    last_checked_inst: Option<Instant>,
}

const GLOBAL_PROBE_COOLDOWN: Duration = Duration::from_secs(15);
const SINGLE_PROBE_COOLDOWN: Duration = Duration::from_secs(10);
const BG_FRESHNESS_SKIP: Duration = Duration::from_secs(120);

pub struct HealthRegistry {
    entries: RwLock<HashMap<SourceId, SourceRecord>>,
    last_sig: Mutex<String>,
    last_global_probe: Mutex<Option<Instant>>,
    last_single_probe: Mutex<HashMap<SourceId, Instant>>,
    probe_inflight: tokio::sync::Mutex<()>,
    probe_http: reqwest::Client,
}

impl HealthRegistry {
    pub fn new() -> Arc<Self> {
        let mut entries = HashMap::new();
        for &id in SourceId::ALL {
            let meta = id.meta();
            let (init_status, init_err, init_msg) = match id {
                SourceId::SensorGpio => (
                    SourceStatus::Standby,
                    ErrorKind::HardwareAbsent,
                    "DHT22 / DS18B20 sensör bağlı değil (GPIO4)".to_string(),
                ),
                SourceId::SysinfoNet => (
                    SourceStatus::Up,
                    ErrorKind::None,
                    String::new(),
                ),
                _ => (
                    SourceStatus::Standby,
                    ErrorKind::None,
                    "İlk tarama bekleniyor".to_string(),
                ),
            };
            entries.insert(
                id,
                SourceRecord {
                    health: SourceHealth {
                        id,
                        name: meta.name,
                        short_name: meta.short_name,
                        category: meta.category,
                        endpoint: meta.endpoint,
                        status: init_status,
                        latency_ms: None,
                        http_status: None,
                        error_kind: init_err,
                        error_message: init_msg,
                        last_ok_at: None,
                        last_err_at: None,
                        last_checked_at: None,
                        consecutive_failures: 0,
                        serving_stale_cache: false,
                        cache_age_secs: None,
                        probe_mode: meta.probe_mode,
                        affected_modules: meta.affected_modules,
                    },
                    last_checked_inst: None,
                },
            );
        }

        let probe_http = add_deu_tls_roots(reqwest::Client::builder())
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("DEU-Mirror-HealthProbe/1.0")
            .build()
            .expect("health probe HTTP client");

        Arc::new(Self {
            entries: RwLock::new(entries),
            last_sig: Mutex::new(String::new()),
            last_global_probe: Mutex::new(None),
            last_single_probe: Mutex::new(HashMap::new()),
            probe_inflight: tokio::sync::Mutex::new(()),
            probe_http,
        })
    }

    fn now_str() -> String {
        Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    }

    fn compute_sig(entries: &HashMap<SourceId, SourceRecord>) -> String {
        let mut s = String::with_capacity(256);
        for id in SourceId::ALL {
            if let Some(rec) = entries.get(id) {
                let h = &rec.health;
                s.push_str(&format!(
                    "{:?}:{:?}:{:?}:{};",
                    h.id, h.status, h.error_kind, h.serving_stale_cache
                ));
            }
        }
        s
    }

    fn commit_change(&self) -> bool {
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        let sig = Self::compute_sig(&entries);
        drop(entries);
        let mut last = self.last_sig.lock().unwrap_or_else(|e| e.into_inner());
        if *last != sig {
            *last = sig;
            true
        } else {
            false
        }
    }

    pub fn record_ok(
        &self,
        id: SourceId,
        latency_ms: Option<u64>,
        http_status: Option<u16>,
        partial: bool,
        serving_stale_cache: bool,
        cache_age_secs: Option<u64>,
        note: &str,
    ) -> bool {
        let now_str = Self::now_str();
        let meta = id.meta();
        let slow = latency_ms.map(|ms| ms > meta.slow_threshold_ms).unwrap_or(false);
        let status = if serving_stale_cache || partial || slow {
            SourceStatus::Degraded
        } else {
            SourceStatus::Up
        };
        let msg = if !note.is_empty() {
            note.to_string()
        } else if serving_stale_cache {
            "Bayat önbellekten servis veriliyor".to_string()
        } else if slow {
            format!("Yavaş yanıt ({} ms)", latency_ms.unwrap_or(0))
        } else if partial {
            "Kısmi veri alındı".to_string()
        } else {
            String::new()
        };

        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.status = status;
                rec.health.latency_ms = latency_ms;
                rec.health.http_status = http_status;
                rec.health.error_kind = ErrorKind::None;
                rec.health.error_message = msg;
                rec.health.last_ok_at = Some(now_str.clone());
                rec.health.last_checked_at = Some(now_str);
                rec.health.consecutive_failures = 0;
                rec.health.serving_stale_cache = serving_stale_cache;
                rec.health.cache_age_secs = cache_age_secs;
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    pub fn record_auth_expired(
        &self,
        id: SourceId,
        latency_ms: Option<u64>,
        http_status: Option<u16>,
        reason: &str,
        serving_stale_cache: bool,
    ) -> bool {
        let now_str = Self::now_str();
        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.status = SourceStatus::AuthExpired;
                rec.health.latency_ms = latency_ms;
                rec.health.http_status = http_status;
                rec.health.error_kind = ErrorKind::AuthRequired;
                rec.health.error_message = if reason.is_empty() {
                    "Oturum süresi doldu; yeniden giriş gerekli".to_string()
                } else {
                    reason.to_string()
                };
                rec.health.last_err_at = Some(now_str.clone());
                rec.health.last_checked_at = Some(now_str);
                rec.health.consecutive_failures = rec.health.consecutive_failures.saturating_add(1);
                rec.health.serving_stale_cache = serving_stale_cache;
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    #[allow(dead_code)]
    pub fn record_parse_changed(
        &self,
        id: SourceId,
        latency_ms: Option<u64>,
        http_status: Option<u16>,
        reason: &str,
    ) -> bool {
        let now_str = Self::now_str();
        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.consecutive_failures = rec.health.consecutive_failures.saturating_add(1);
                rec.health.status = if rec.health.consecutive_failures >= 2 {
                    SourceStatus::Down
                } else {
                    SourceStatus::Degraded
                };
                rec.health.latency_ms = latency_ms;
                rec.health.http_status = http_status;
                rec.health.error_kind = ErrorKind::ParseChanged;
                rec.health.error_message = reason.to_string();
                rec.health.last_err_at = Some(now_str.clone());
                rec.health.last_checked_at = Some(now_str);
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    pub fn record_error(
        &self,
        id: SourceId,
        error_kind: ErrorKind,
        http_status: Option<u16>,
        latency_ms: Option<u64>,
        reason: &str,
        serving_stale_cache: bool,
        cache_age_secs: Option<u64>,
        confirmed_down: bool,
    ) -> bool {
        let now_str = Self::now_str();
        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.consecutive_failures = rec.health.consecutive_failures.saturating_add(1);
                let fails = rec.health.consecutive_failures;
                rec.health.status = if confirmed_down {
                    SourceStatus::Down
                } else if serving_stale_cache && fails < 3 {
                    SourceStatus::Degraded
                } else if fails >= 2 || !serving_stale_cache && rec.health.last_ok_at.is_none() {
                    SourceStatus::Down
                } else {
                    SourceStatus::Degraded
                };
                rec.health.latency_ms = latency_ms;
                rec.health.http_status = http_status;
                rec.health.error_kind = error_kind;
                rec.health.error_message = reason.to_string();
                rec.health.last_err_at = Some(now_str.clone());
                rec.health.last_checked_at = Some(now_str);
                rec.health.serving_stale_cache = serving_stale_cache;
                rec.health.cache_age_secs = cache_age_secs;
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    pub fn set_disabled(&self, id: SourceId, reason: &str) -> bool {
        let now_str = Self::now_str();
        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.status = SourceStatus::Disabled;
                rec.health.error_kind = ErrorKind::None;
                rec.health.error_message = reason.to_string();
                rec.health.last_checked_at = Some(now_str);
                rec.health.serving_stale_cache = false;
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    pub fn set_standby(&self, id: SourceId, latency_ms: Option<u64>, http_status: Option<u16>, reason: &str) -> bool {
        let now_str = Self::now_str();
        {
            let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
            if let Some(rec) = map.get_mut(&id) {
                rec.health.status = SourceStatus::Standby;
                rec.health.latency_ms = latency_ms;
                rec.health.http_status = http_status;
                rec.health.error_kind = if id == SourceId::SensorGpio {
                    ErrorKind::HardwareAbsent
                } else {
                    ErrorKind::None
                };
                rec.health.error_message = reason.to_string();
                rec.health.last_checked_at = Some(now_str);
                rec.health.consecutive_failures = 0;
                rec.health.serving_stale_cache = false;
                rec.last_checked_inst = Some(Instant::now());
            }
        }
        self.commit_change()
    }

    pub fn sync_tunnel(&self, phase: &TunnelPhase) -> bool {
        match phase {
            TunnelPhase::Disabled => self.set_disabled(SourceId::Tunnel, "DEU_TUNNEL=0 ile kapalı"),
            TunnelPhase::Starting => {
                self.set_standby(SourceId::Tunnel, None, None, "Cloudflare tüneli başlatılıyor")
            }
            TunnelPhase::Ready { public_url } => {
                self.record_ok(SourceId::Tunnel, None, Some(200), false, false, None, public_url)
            }
            TunnelPhase::Unavailable { last_error } => self.record_error(
                SourceId::Tunnel,
                ErrorKind::ProcessDown,
                None,
                None,
                if last_error.is_empty() {
                    "Cloudflare tüneli erişilemiyor (yerel LAN aktif)"
                } else {
                    last_error
                },
                false,
                None,
                true,
            ),
        }
    }

    pub fn sync_sysinfo(&self, has_net: bool, speed_ok: bool, latency_ms: Option<u64>) -> bool {
        if !has_net {
            self.record_error(
                SourceId::SysinfoNet,
                ErrorKind::Connect,
                None,
                latency_ms,
                "Aktif ağ arayüzü tespit edilemedi",
                false,
                None,
                true,
            )
        } else if !speed_ok {
            self.record_ok(
                SourceId::SysinfoNet,
                latency_ms,
                None,
                true,
                false,
                None,
                "İnternet hız ölçümü alınamadı",
            )
        } else {
            self.record_ok(SourceId::SysinfoNet, latency_ms, Some(200), false, false, None, "")
        }
    }

    fn is_fresh(&self, id: SourceId, max_age: Duration) -> bool {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .and_then(|r| r.last_checked_inst)
            .map(|t| t.elapsed() < max_age)
            .unwrap_or(false)
    }

    pub fn next_probe_allowed_in_secs(&self) -> u64 {
        self.last_global_probe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|t| GLOBAL_PROBE_COOLDOWN.saturating_sub(t.elapsed()).as_secs())
            .unwrap_or(0)
    }

    pub fn snapshot_json(&self) -> Value {
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        let mut sources = Vec::with_capacity(SourceId::ALL.len());
        let mut up = 0u32;
        let mut degraded = 0u32;
        let mut auth_expired = 0u32;
        let mut down = 0u32;
        let mut standby = 0u32;
        let mut disabled = 0u32;
        let mut issues = Vec::new();

        for id in SourceId::ALL {
            if let Some(rec) = entries.get(id) {
                let h = &rec.health;
                match h.status {
                    SourceStatus::Up => up += 1,
                    SourceStatus::Degraded => {
                        degraded += 1;
                        issues.push(json!({
                            "id": h.id,
                            "short_name": h.short_name,
                            "name": h.name,
                            "status": h.status,
                            "error_kind": h.error_kind,
                            "error_message": h.error_message,
                        }));
                    }
                    SourceStatus::AuthExpired => {
                        auth_expired += 1;
                        issues.push(json!({
                            "id": h.id,
                            "short_name": h.short_name,
                            "name": h.name,
                            "status": h.status,
                            "error_kind": h.error_kind,
                            "error_message": h.error_message,
                        }));
                    }
                    SourceStatus::Down => {
                        down += 1;
                        issues.push(json!({
                            "id": h.id,
                            "short_name": h.short_name,
                            "name": h.name,
                            "status": h.status,
                            "error_kind": h.error_kind,
                            "error_message": h.error_message,
                        }));
                    }
                    SourceStatus::Standby => standby += 1,
                    SourceStatus::Disabled => disabled += 1,
                }
                sources.push(h.clone());
            }
        }

        let overall = if down > 0 || auth_expired > 0 {
            "DOWN"
        } else if degraded > 0 {
            "DEGRADED"
        } else {
            "UP"
        };

        json!({
            "overall": overall,
            "counts": {
                "up": up,
                "degraded": degraded,
                "auth_expired": auth_expired,
                "down": down,
                "standby": standby,
                "disabled": disabled,
                "total": sources.len(),
            },
            "issues": issues,
            "sources": sources,
            "updated_at": Self::now_str(),
            "next_probe_allowed_in_secs": self.next_probe_allowed_in_secs(),
        })
    }

    pub fn summary_json(&self) -> Value {
        let snap = self.snapshot_json();
        json!({
            "overall": snap["overall"],
            "counts": snap["counts"],
            "issues": snap["issues"],
            "updated_at": snap["updated_at"],
        })
    }

    /// Güvenli hafif aktif tarama (asla parola POST etmez).
    /// `force=false` (arka plan döngüsü): son 120 sn'de pasif ölçüm görmüş kaynakları atlar.
    /// `force=true` (manuel "Şimdi Test Et"): 15 sn global / 10 sn tekil kaynak hız sınırı uygular.
    pub async fn run_safe_probes(
        &self,
        state: &AppState,
        force: bool,
        only: Option<SourceId>,
    ) -> (Value, bool) {
        let _guard = self.probe_inflight.lock().await;
        if force {
            if let Some(target) = only {
                let single_map = self.last_single_probe.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(at) = single_map.get(&target) {
                    if at.elapsed() < SINGLE_PROBE_COOLDOWN {
                        return (self.snapshot_json(), true);
                    }
                }
            } else if let Some(at) = *self.last_global_probe.lock().unwrap_or_else(|e| e.into_inner()) {
                if at.elapsed() < GLOBAL_PROBE_COOLDOWN {
                    return (self.snapshot_json(), true);
                }
            }
        }

        // Yerel durumları senkronize et (sıfır ağ yükü)
        {
            let phase = state.tunnel.read().unwrap_or_else(|e| e.into_inner()).phase.clone();
            self.sync_tunnel(&phase);
        }
        let _ = state.current_sensor_payload();

        let filters = state.auth.filter_settings();
        let authenticated = state.auth.is_authenticated();

        let targets: Vec<SourceId> = match only {
            Some(id) => vec![id],
            None => SourceId::ALL.to_vec(),
        };

        let mut to_probe = Vec::new();
        for id in targets {
            match id {
                SourceId::Tunnel | SourceId::SensorGpio | SourceId::SysinfoNet => continue,
                SourceId::Cafeteria => {
                    if !authenticated {
                        self.set_standby(SourceId::Cafeteria, None, None, "DEBİS girişi bekleniyor");
                    }
                    continue;
                }
                SourceId::IibfNews if !filters.faculty_news => {
                    self.set_disabled(SourceId::IibfNews, "Bildirim ayarından kapalı");
                    continue;
                }
                SourceId::DeuNews if !filters.deu_general_news => {
                    self.set_disabled(SourceId::DeuNews, "Bildirim ayarından kapalı");
                    continue;
                }
                _ => {}
            }
            if !force && self.is_fresh(id, BG_FRESHNESS_SKIP) {
                continue;
            }
            to_probe.push(id);
        }

        let probe_futs = to_probe.into_iter().map(|id| async move {
            self.probe_one(id, state, authenticated).await;
        });
        stream::iter(probe_futs).buffer_unordered(4).collect::<Vec<_>>().await;

        if force {
            if let Some(target) = only {
                self.last_single_probe
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(target, Instant::now());
            } else {
                *self.last_global_probe.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            }
        }

        (self.snapshot_json(), false)
    }

    async fn probe_one(&self, id: SourceId, state: &AppState, authenticated: bool) {
        let t0 = Instant::now();
        match id {
            SourceId::Debis => {
                if authenticated {
                    let res = state
                        .auth
                        .debis
                        .probe_debis_health()
                        .await;
                    let ms = t0.elapsed().as_millis() as u64;
                    match res {
                        ProbeOutcome::Up(code) => {
                            self.record_ok(id, Some(ms), Some(code), false, false, None, "");
                        }
                        ProbeOutcome::AuthExpired(code, msg) => {
                            self.record_auth_expired(id, Some(ms), Some(code), &msg, false);
                        }
                        ProbeOutcome::Err(kind, code, msg) => {
                            self.record_error(id, kind, code, Some(ms), &msg, false, None, true);
                        }
                    }
                } else {
                    self.probe_public_reachability(id, "https://debis.deu.edu.tr/debis.php", true).await;
                }
            }
            SourceId::Obs => {
                if authenticated {
                    let res = state.auth.debis.probe_obs_health().await;
                    let ms = t0.elapsed().as_millis() as u64;
                    match res {
                        ProbeOutcome::Up(code) => {
                            self.record_ok(id, Some(ms), Some(code), false, false, None, "");
                        }
                        ProbeOutcome::AuthExpired(code, msg) => {
                            self.record_auth_expired(id, Some(ms), Some(code), &msg, false);
                        }
                        ProbeOutcome::Err(kind, code, msg) => {
                            self.record_error(id, kind, code, Some(ms), &msg, false, None, true);
                        }
                    }
                } else {
                    self.probe_public_reachability(id, "https://obs.deu.edu.tr/login.php", true).await;
                }
            }
            SourceId::Sakai => {
                if authenticated {
                    let res = state.auth.sakai.probe_health().await;
                    let ms = t0.elapsed().as_millis() as u64;
                    match res {
                        ProbeOutcome::Up(code) => {
                            self.record_ok(id, Some(ms), Some(code), false, false, None, "");
                        }
                        ProbeOutcome::AuthExpired(code, msg) => {
                            self.record_auth_expired(id, Some(ms), Some(code), &msg, false);
                        }
                        ProbeOutcome::Err(kind, code, msg) => {
                            self.record_error(id, kind, code, Some(ms), &msg, false, None, true);
                        }
                    }
                } else {
                    self.probe_public_reachability(id, "https://online.deu.edu.tr/portal", true).await;
                }
            }
            SourceId::Deysis => {
                if authenticated {
                    let res = state.auth.deysis.probe_health().await;
                    let ms = t0.elapsed().as_millis() as u64;
                    match res {
                        ProbeOutcome::Up(code) => {
                            self.record_ok(id, Some(ms), Some(code), false, false, None, "");
                        }
                        ProbeOutcome::AuthExpired(code, msg) => {
                            self.record_auth_expired(id, Some(ms), Some(code), &msg, false);
                        }
                        ProbeOutcome::Err(kind, code, msg) => {
                            self.record_error(id, kind, code, Some(ms), &msg, false, None, true);
                        }
                    }
                } else {
                    self.probe_public_reachability(id, "https://deysis.deu.edu.tr/api/KeycloakConfig", true).await;
                }
            }
            SourceId::Ogrmail => {
                // Asla şifre POST etmeden yalnızca Roundcube erişilebilirliğini ölç.
                self.probe_public_reachability(id, "https://ogrmail.deu.edu.tr/?_task=login", !authenticated).await;
            }
            SourceId::IibfNews => {
                self.probe_public_reachability(id, "https://iibf.deu.edu.tr/category/flas-haber-duyuru/", false).await;
            }
            SourceId::DeuNews => {
                self.probe_public_reachability(id, "https://www.deu.edu.tr/duyurular/feed/", false).await;
            }
            SourceId::FacultyExams => {
                self.probe_public_reachability(id, "https://jeffkoljwryjjxqydfpn.supabase.co/rest/v1/", false).await;
            }
            SourceId::Weather => {
                self.probe_public_reachability(
                    id,
                    "https://api.open-meteo.com/v1/forecast?latitude=38.4192&longitude=27.1287&current_weather=true",
                    false,
                ).await;
            }
            _ => {}
        }
    }

    async fn probe_public_reachability(&self, id: SourceId, url: &str, standby_if_ok: bool) {
        let t0 = Instant::now();
        let res = match self.probe_http.head(url).send().await {
            Ok(r) if r.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED => {
                self.probe_http.get(url).header("Range", "bytes=0-0").send().await
            }
            other => other,
        };
        let ms = t0.elapsed().as_millis() as u64;
        match res {
            Ok(r) => {
                let code = r.status().as_u16();
                if r.status().is_server_error() {
                    self.record_error(
                        id,
                        ErrorKind::Http5xx,
                        Some(code),
                        Some(ms),
                        &format!("Sunucu hatası (HTTP {code})"),
                        false,
                        None,
                        true,
                    );
                } else if standby_if_ok {
                    self.set_standby(id, Some(ms), Some(code), "Sunucu açık • Giriş bekleniyor");
                } else {
                    // Supabase /rest/v1/ köküne HEAD 401/404 dönebilir ama sunucu erişilebilirdir
                    if code < 500 {
                        self.record_ok(id, Some(ms), Some(code), false, false, None, "");
                    }
                }
            }
            Err(e) => {
                let (kind, code, msg) = classify_reqwest_error(&e);
                self.record_error(id, kind, code, Some(ms), &msg, false, None, true);
            }
        }
    }
}

pub enum ProbeOutcome {
    Up(u16),
    AuthExpired(u16, String),
    Err(ErrorKind, Option<u16>, String),
}

pub fn classify_reqwest_error(err: &reqwest::Error) -> (ErrorKind, Option<u16>, String) {
    let status = err.status().map(|s| s.as_u16());
    if err.is_timeout() {
        return (ErrorKind::Timeout, status, "Yanıt zaman aşımına uğradı".into());
    }
    let msg_low = format!("{err:?}").to_ascii_lowercase();
    if msg_low.contains("certificate") || msg_low.contains("tls") || msg_low.contains("rustls") {
        return (ErrorKind::Tls, status, "TLS sertifika doğrulama hatası".into());
    }
    if msg_low.contains("dns") || msg_low.contains("lookup") || msg_low.contains("resolve") {
        return (ErrorKind::Dns, status, "DNS çözümleme hatası".into());
    }
    if err.is_connect() {
        return (ErrorKind::Connect, status, "Sunucuya bağlanılamadı".into());
    }
    if let Some(code) = status {
        if code >= 500 {
            return (ErrorKind::Http5xx, Some(code), format!("Sunucu hatası (HTTP {code})"));
        }
        if code == 401 || code == 403 {
            return (ErrorKind::AuthRequired, Some(code), format!("Yetkilendirme hatası (HTTP {code})"));
        }
        if code >= 400 {
            return (ErrorKind::Http4xx, Some(code), format!("İstemci hatası (HTTP {code})"));
        }
    }
    (ErrorKind::Unknown, status, "Ağ/bağlantı hatası".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_state_machine_transitions_and_rollup() {
        let reg = HealthRegistry::new();

        // Başlangıçta tüm kaynaklar STANDBY/UP → overall UP olmalı
        let snap0 = reg.snapshot_json();
        assert_eq!(snap0["overall"], "UP");

        // 1. başarılı kayıt → UP
        assert!(reg.record_ok(SourceId::Sakai, Some(180), Some(200), false, false, None, ""));
        // Aynı durum tekrar kaydedilince imza değişmez
        assert!(!reg.record_ok(SourceId::Sakai, Some(190), Some(200), false, false, None, ""));

        // Bayat önbellekle 1. hata → DEGRADED (DOWN değil)
        assert!(reg.record_error(
            SourceId::Sakai,
            ErrorKind::Timeout,
            None,
            Some(8000),
            "Zaman aşımı",
            true,
            Some(300),
            false
        ));
        let snap1 = reg.snapshot_json();
        assert_eq!(snap1["overall"], "DEGRADED");

        // Bayat önbellekle 3. ardışık hata → DOWN
        reg.record_error(SourceId::Sakai, ErrorKind::Timeout, None, Some(8000), "Zaman aşımı", true, Some(600), false);
        reg.record_error(SourceId::Sakai, ErrorKind::Timeout, None, Some(8000), "Zaman aşımı", true, Some(900), false);
        let snap2 = reg.snapshot_json();
        assert_eq!(snap2["overall"], "DOWN");
        assert_eq!(snap2["counts"]["down"], 1);

        // AUTH_EXPIRED ayrımı
        reg.record_auth_expired(SourceId::Debis, Some(120), Some(302), "Keycloak oturumu düştü", false);
        let snap3 = reg.snapshot_json();
        assert_eq!(snap3["counts"]["auth_expired"], 1);

        // DISABLED genel durumu bozmaz
        reg.set_disabled(SourceId::IibfNews, "Filtreden kapalı");
        assert_eq!(reg.snapshot_json()["counts"]["disabled"], 1);
    }
}
