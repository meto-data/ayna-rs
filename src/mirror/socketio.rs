use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{body::Bytes, Router};
use serde_json::{json, Value};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::state::AppState;

pub struct EngineSession {
    packets: Mutex<VecDeque<String>>,
    notify: Notify,
    last_seen: Mutex<Instant>,
    closed: AtomicBool,
    namespaces: Mutex<HashMap<String, String>>,
}

const MAX_SESSIONS: usize = 32;
const MAX_QUEUED_PACKETS: usize = 256;
const MAX_NAMESPACES: usize = 32;
const MAX_POST_PACKETS: usize = 64;

impl EngineSession {
    fn new() -> Self {
        Self {
            packets: Mutex::new(VecDeque::new()),
            notify: Notify::new(),
            last_seen: Mutex::new(Instant::now()),
            closed: AtomicBool::new(false),
            namespaces: Mutex::new(HashMap::new()),
        }
    }

    pub fn push(&self, packet: String) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let mut q = self.packets.lock().unwrap();
        if q.len() >= MAX_QUEUED_PACKETS {
            q.pop_front();
        }
        q.push_back(packet);
        drop(q);
        self.notify.notify_one();
    }

    fn drain_payload(&self) -> String {
        let mut q = self.packets.lock().unwrap();
        let mut out = Vec::new();
        while let Some(p) = q.pop_front() {
            out.push(p);
        }
        out.join("\u{1e}")
    }

    fn is_empty(&self) -> bool {
        self.packets.lock().unwrap().is_empty()
    }

    fn touch(&self) {
        *self.last_seen.lock().unwrap() = Instant::now();
    }

    fn idle_for(&self) -> Duration {
        self.last_seen.lock().unwrap().elapsed()
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.notify.notify_one();
    }
}

pub struct SocketIoState {
    pub sessions: Mutex<HashMap<String, Arc<EngineSession>>>,
    pub app: Arc<AppState>,
}

impl SocketIoState {
    pub fn new(app: Arc<AppState>) -> Arc<Self> {
        let io = Arc::new(Self {
            sessions: Mutex::new(HashMap::new()),
            app,
        });
        // Oturum hasatı: kapalı ya da 10 dakikadır sessiz kalmış engine
        // oturumlarını haritadan düşürür (kiosk yenilemeleri/çöken
        // istemciler bellek sızıntısı biriktirmesin).
        let weak = Arc::downgrade(&io);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(120)).await;
                let Some(state) = weak.upgrade() else { break };
                state.sessions.lock().unwrap().retain(|_, s| {
                    !s.closed.load(Ordering::Relaxed) && s.idle_for() < Duration::from_secs(600)
                });
            }
        });
        io
    }

    fn session(&self, sid: &str) -> Option<Arc<EngineSession>> {
        self.sessions.lock().unwrap().get(sid).cloned()
    }

    pub fn broadcast_root(&self, event: &str, payload: Value) {
        let packet = format!(
            "42{}",
            serde_json::to_string(&json!([event, payload])).unwrap_or_else(|_| "[]".into())
        );
        let sessions: Vec<Arc<EngineSession>> =
            self.sessions.lock().unwrap().values().cloned().collect();
        for session in sessions {
            if session.namespaces.lock().unwrap().contains_key("/") {
                session.push(packet.clone());
            }
        }
    }
}

pub fn router(io: Arc<SocketIoState>) -> Router {
    Router::new()
        .route("/socket.io/", get(engine_get).post(engine_post))
        .route("/socket.io", get(engine_get).post(engine_post))
        .route("/socket.io/{*rest}", get(engine_get).post(engine_post))
        .with_state(io)
}

async fn engine_get(
    State(io): State<Arc<SocketIoState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let transport = params
        .get("transport")
        .map(|s| s.as_str())
        .unwrap_or("polling");

    if transport == "websocket" {
        // The browser client never upgrades because the handshake advertises
        // no websocket upgrade. If a client insists, return a clean error
        // rather than a half-open connection.
        return (StatusCode::BAD_REQUEST, "websocket transport disabled").into_response();
    }

    let Some(sid) = params.get("sid") else {
        let mut sessions = io.sessions.lock().unwrap();
        sessions.retain(|_, s| {
            !s.closed.load(Ordering::Relaxed) && s.idle_for() < Duration::from_secs(600)
        });
        if sessions.len() >= MAX_SESSIONS {
            return (StatusCode::SERVICE_UNAVAILABLE, "Too many sessions").into_response();
        }
        let id = Uuid::new_v4().to_string();
        let session = Arc::new(EngineSession::new());
        sessions.insert(id.clone(), session.clone());
        drop(sessions);
        let open = json!({
            "sid": id,
            "upgrades": [],
            "pingInterval": 120000,
            "pingTimeout": 120000,
            "maxPayload": 1000000,
        });
        return text_response(format!("0{}", open));
    };

    let Some(session) = io.session(sid) else {
        return (StatusCode::BAD_REQUEST, "Session ID unknown").into_response();
    };
    session.touch();

    // Poll requests may come with a body-less GET; wait briefly for events.
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if session.closed.load(Ordering::Relaxed) {
            io.sessions.lock().unwrap().remove(sid);
            return (StatusCode::BAD_REQUEST, "Session closed").into_response();
        }
        if !session.is_empty() {
            return text_response(session.drain_payload());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            session.push("2".to_string());
            continue;
        }
        let _ = tokio::time::timeout(remaining, session.notify.notified()).await;
    }
}

async fn engine_post(
    State(io): State<Arc<SocketIoState>>,
    Query(params): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let Some(sid) = params.get("sid") else {
        return (StatusCode::BAD_REQUEST, "Session ID unknown").into_response();
    };
    let Some(session) = io.session(sid) else {
        return (StatusCode::BAD_REQUEST, "Session ID unknown").into_response();
    };
    session.touch();
    let payload = String::from_utf8_lossy(&body);
    for packet in payload.split('\u{1e}').take(MAX_POST_PACKETS) {
        if packet.is_empty() {
            continue;
        }
        handle_engine_packet(&io, &session, packet).await;
    }
    if session.closed.load(Ordering::Relaxed) {
        io.sessions.lock().unwrap().remove(sid);
    }
    text_response("ok".to_string())
}

async fn handle_engine_packet(io: &Arc<SocketIoState>, session: &Arc<EngineSession>, packet: &str) {
    let mut chars = packet.chars();
    let Some(kind) = chars.next() else {
        return;
    };
    if session.closed.load(Ordering::Relaxed) {
        return;
    }
    match kind {
        '1' => session.close(),
        '2' => session.push("3".to_string()),
        '3' => {}
        '4' => {
            let rest = &packet[1..];
            handle_socketio_packet(io, session, rest).await;
        }
        _ => {}
    }
}

async fn handle_socketio_packet(io: &Arc<SocketIoState>, session: &Arc<EngineSession>, rest: &str) {
    if rest.is_empty() {
        return;
    }
    let mut chars = rest.char_indices();
    let Some((_, kind)) = chars.next() else {
        return;
    };
    let mut idx = kind.len_utf8();
    let mut namespace = "/".to_string();
    if rest[idx..].starts_with('/') {
        if let Some(comma) = rest[idx..].find(',') {
            namespace = rest[idx..idx + comma].to_string();
            idx += comma + 1;
        }
    }
    let data = &rest[idx..];

    match kind {
        '0' => {
            // Socket.IO CONNECT
            let mut ns = session.namespaces.lock().unwrap();
            if ns.len() >= MAX_NAMESPACES && !ns.contains_key(&namespace) {
                return;
            }
            let socket_sid = Uuid::new_v4().to_string();
            ns.insert(namespace.clone(), socket_sid.clone());
            drop(ns);
            let prefix = ns_prefix(&namespace);
            let ack = json!({ "sid": socket_sid });
            session.push(format!("40{prefix}{}", ack));
        }
        '1' => {
            session.namespaces.lock().unwrap().remove(&namespace);
        }
        '2' => {
            // EVENT
            let payload: Value = serde_json::from_str(data).unwrap_or(Value::Null);
            if let Some(arr) = payload.as_array() {
                if let Some(name) = arr.first().and_then(Value::as_str) {
                    let body = arr.get(1).cloned().unwrap_or(json!({}));
                    // Socket.IO multiplexes every module over one Engine.IO POST.
                    // Acknowledge the event immediately; slow university requests
                    // must not hold up the transport or unrelated card requests.
                    let io = io.clone();
                    let session = session.clone();
                    let name = name.to_owned();
                    tokio::spawn(async move {
                        handle_notification(&io, &session, &namespace, &name, body).await;
                    });
                }
            }
        }
        '3' => {}
        '4' => {
            // CONNECT_ERROR from client should not happen
        }
        _ => {}
    }
}

async fn handle_notification(
    io: &Arc<SocketIoState>,
    session: &Arc<EngineSession>,
    namespace: &str,
    name: &str,
    payload: Value,
) {
    let app = &io.app;
    let auth = &app.auth;
    let session_token = auth.token();
    let ns_lower = namespace.to_lowercase();

    let (event, body): (&str, Value) = match name {
        "FETCH_CAFETERIA_MENU" => {
            let body = if auth.is_authenticated() {
                let t0 = Instant::now();
                let res = auth.cafeteria.get_upcoming_menu().await;
                let ms = t0.elapsed().as_millis() as u64;
                let has_items = res
                    .get("dishes")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
                    || res
                        .get("items")
                        .and_then(Value::as_array)
                        .map(|a| !a.is_empty())
                        .unwrap_or(false);
                if has_items {
                    app.health.record_ok(
                        crate::clients::health::SourceId::Cafeteria,
                        Some(ms),
                        Some(200),
                        false,
                        false,
                        None,
                        "",
                    );
                } else if auth.debis.is_debis_down() {
                    app.health.record_error(
                        crate::clients::health::SourceId::Cafeteria,
                        crate::clients::health::ErrorKind::Connect,
                        None,
                        Some(ms),
                        "DEBİS erişilemediği için menü alınamadı",
                        false,
                        None,
                        false,
                    );
                } else {
                    app.health.record_ok(
                        crate::clients::health::SourceId::Cafeteria,
                        Some(ms),
                        Some(200),
                        false,
                        false,
                        None,
                        "Haftanın menüsü henüz yayınlanmadı",
                    );
                }
                res
            } else {
                json!({"success": false, "authenticated": false, "dishes": [], "items": []})
            };
            ("CAFETERIA_MENU_DATA", body)
        }
        "FETCH_COMMUTE_STATUS" => {
            if !auth.is_authenticated() {
                (
                    "COMMUTE_STATUS_DATA",
                    json!({"success": false, "authenticated": false, "has_rain": false}),
                )
            } else {
                let mut body = auth.weather.analyze_status().await;
                let badge = auth
                    .get_formatted_assignments(5)
                    .await
                    .get("notification_badge")
                    .cloned()
                    .unwrap_or_else(|| {
                        json!({"alert_level":"normal","pulse":false,"alert_text":"SİSTEM GÜNCEL"})
                    });
                body["notification_badge"] = badge;
                body["authenticated"] = json!(true);
                ("COMMUTE_STATUS_DATA", body)
            }
        }
        "FETCH_ACADEMIC_DATA" => ("ACADEMIC_DATA", auth.get_academic_data().await),
        "FETCH_GRADES_DATA" => ("GRADES_DATA", auth.get_academic_data().await),
        "FETCH_SAKAI_ASSIGNMENTS" => {
            let limit = payload
                .get("maxAssignments")
                .and_then(Value::as_u64)
                .unwrap_or(5) as usize;
            (
                "SAKAI_ASSIGNMENTS_DATA",
                auth.get_formatted_assignments(limit).await,
            )
        }
        "FETCH_MESSAGES_DATA" => ("MESSAGES_DATA", auth.get_formatted_assignments(5).await),
        "FETCH_IIBF_NEWS" => {
            let limit = payload.get("limit").and_then(Value::as_u64).unwrap_or(5) as usize;
            ("IIBF_NEWS_DATA", auth.get_news_payload(limit, false).await)
        }
        "FETCH_MAIL_DATA" => {
            let max = payload
                .get("maxItems")
                .and_then(Value::as_u64)
                .unwrap_or(3) as usize;
            ("MAIL_DATA", app.auth.mail_summary(max.min(10)).await)
        }
        "FETCH_HEALTH_DATA" => ("HEALTH_DATA", app.health.snapshot_json()),
        "FETCH_SENSOR_DATA" => ("SENSOR_DATA", app.current_sensor_payload()),
        "REFRESH_SCHEDULE" => ("DEU_SCHEDULE_DATA", auth.get_formatted_schedule().await),
        "REFRESH_EXAMS" => {
            let force = payload
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let body = auth.get_formatted_exams(force).await;
            // Sınav sayfası var/yok durumu panelle paylaşılır (tek doğruluk kaynağı).
            crate::bridge::server::sync_pages_availability(&app, &body);
            ("DEU_EXAMS_DATA", body)
        }
        "CONFIG" => {
            if ns_lower.contains("schedule") {
                ("DEU_SCHEDULE_DATA", auth.get_formatted_schedule().await)
            } else if ns_lower.contains("exams") {
                let body = auth.get_formatted_exams(false).await;
                crate::bridge::server::sync_pages_availability(&app, &body);
                ("DEU_EXAMS_DATA", body)
            } else {
                return;
            }
        }
        _ => return,
    };

    if session_token != auth.token() { return; }
    let prefix = ns_prefix(namespace);
    let packet = format!(
        "42{prefix}{}",
        serde_json::to_string(&json!([event, body])).unwrap_or_else(|_| "[]".into())
    );
    session.push(packet);
}

fn ns_prefix(ns: &str) -> String {
    if ns == "/" {
        String::new()
    } else {
        format!("{ns},")
    }
}

fn text_response(body: String) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/plain; charset=UTF-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn packet_arriving_before_wait_preserves_wakeup() {
        let session = EngineSession::new();
        // Producer runs between the poll's empty check and its first await.
        assert!(session.is_empty());
        session.push("42[\"data\",{}]".into());
        tokio::time::timeout(Duration::from_millis(100), session.notify.notified())
            .await
            .expect("packet wakeup must not be lost");
        assert_eq!(session.drain_payload(), "42[\"data\",{}]");
    }

    #[tokio::test]
    async fn closing_before_wait_preserves_wakeup() {
        let session = EngineSession::new();
        session.close();
        tokio::time::timeout(Duration::from_millis(100), session.notify.notified())
            .await
            .expect("close wakeup must not be lost");
        assert!(session.closed.load(Ordering::Relaxed));
    }
}
