use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;

use super::auth::AuthService;
use crate::clients::calendar::today_calendar_events;
use crate::settings::{
    apply_settings_patch, default_settings, patch_keys, reset_settings, save_settings,
};
use crate::state::AppState;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(setup_page))
        .route("/setup", get(setup_page))
        .route("/api/status", get(api_status))
        .route("/api/debis/schedule", get(api_schedule))
        .route("/api/debis/academic", get(api_academic))
        .route("/api/sakai/assignments", get(api_assignments))
        .route("/api/exams", get(api_exams))
        .route("/api/calendar/today", get(api_calendar))
    .route("/api/preview/snapshot", get(super::snapshot::api_preview_snapshot))
    .route("/api/sakai/resources", get(api_sakai_resources))
    .route("/api/sakai/resources/download", post(api_sakai_resources_download))
    .route("/api/mail/latest", get(api_mail_latest))
        .route("/api/iibf/news", get(api_iibf))
        .route("/api/sensor/temperature", get(api_sensor))
        .route("/api/cafeteria/menu", get(api_cafeteria))
        .route("/api/commute/status", get(api_commute))
        .route("/api/logout", post(api_logout))
        .route(
            "/api/config/mirror",
            get(get_mirror_config).post(update_mirror_config),
        )
        .route("/api/config/reset", post(reset_mirror_config))
        .route("/api/mirror/remote-action", post(remote_action))
        .route("/api/login", post(api_login))
        .route("/api/login/debis", post(api_login))
        .route("/api/auth/unified", post(api_login))
        .route("/api/auth/login", post(api_login))
        .route("/api/login/sakai", post(api_login_sakai))
        .route("/ws", get(ws_handler))
        .route("/favicon.ico", get(favicon_no_content))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn setup_page(State(state): State<Arc<AppState>>) -> Response {
    let path = state.cfg.bridge_assets.join("setup.html");
    match tokio::fs::read_to_string(path).await {
        Ok(html) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (
                    header::CACHE_CONTROL,
                    "no-store, no-cache, must-revalidate, max-age=0",
                ),
                (header::PRAGMA, "no-cache"),
                (header::EXPIRES, "0"),
            ],
            html,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Arayüz şablonu bulunamadı.").into_response(),
    }
}

async fn api_status(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(state.status_payload())
}

async fn api_schedule(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(state.auth.get_formatted_schedule().await)
}

#[axum::debug_handler]
async fn api_academic(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(state.auth.get_academic_data().await)
}

async fn api_assignments(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 20);
    Json(state.auth.get_formatted_assignments(limit).await)
}

async fn api_exams(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let refresh = q
        .get("refresh")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let payload = state.auth.get_formatted_exams(refresh).await;
    sync_pages_availability(&state, &payload);
    Json(payload)
}

/// Sınav sayfasının varlığını hem `pages` listesine hem (değişirse)
/// PAGES_SYNC yayınına işler. Panel ile ayna tek doğruluk kaynağını
/// paylaşır: sınavlar bitince "4. Sınavlar" düğmesi kendiliğinden kalkar.
pub fn sync_pages_availability(state: &Arc<AppState>, exams_payload: &Value) {
    let has = exams_payload.get("available").and_then(Value::as_bool) == Some(true)
        && exams_payload
            .get("exams")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
    if state.set_exams_available(has) {
        tracing::info!(
            "[Sayfalar] sınav sayfası {}: ayna artık {} sayfa",
            if has { "VAR" } else { "YOK" },
            if has { 5 } else { 4 }
        );
        state.broadcast(json!({
            "event": "PAGES_SYNC",
            "type": "PAGES_SYNC",
            "pages": state.pages_payload(),
        }));
    }
}

/// GET /api/sakai/resources?token=… — ders başına indirilebilir dosyalar.
async fn api_sakai_resources(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let token = q.get("token").cloned().unwrap_or_default();
    if !state.auth.is_token_valid(&token) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail": "Geçersiz veya süresi dolmuş token."})),
        )
            .into_response();
    }
    if !state.auth.is_authenticated() {
        return Json(json!({
            "success": false,
            "authenticated": false,
            "locked": true,
            "courses": [],
        }))
        .into_response();
    }
    let courses = state.auth.courses.get_enrolled_courses(false).await;
    use futures_util::stream::{self, StreamExt};
    let resources = &state.auth.resources;
    let site_ids: Vec<(String, String)> = courses
        .iter()
        .map(|c| (c.id.clone(), c.title.clone()))
        .collect();
    let futs = site_ids
        .into_iter()
        .map(|(id, title)| {
            let r = resources.clone();
            async move {
                let files = r.course_files(&id).await;
                json!({
                    "id": id,
                    "title": title,
                    "code": course_code_prefix(&title),
                    "count": files.len(),
                    "total_size": files.iter().filter_map(|f| f.get("size").and_then(Value::as_i64)).sum::<i64>(),
                    "items": files,
                })
            }
        })
        .collect::<Vec<_>>();
    let list: Vec<Value> = stream::iter(futs)
        .buffer_unordered(4)
        .collect()
        .await;
    Json(json!({ "success": true, "authenticated": true, "courses": list }))
        .into_response()
}

fn course_code_prefix(title: &str) -> String {
    title
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// GET /api/mail/latest?token=… — ogrmail (Roundcube) gelen kutusu özeti.
async fn api_mail_latest(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let token = q.get("token").cloned().unwrap_or_default();
    if !state.auth.is_token_valid(&token) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail": "Geçersiz veya süresi dolmuş token."})),
        )
            .into_response();
    }
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 10);
    let body = state.auth.mail_summary(limit).await;
    Json(body).into_response()
}

/// POST /api/sakai/resources/download {token, items:[url,…]} → ZIP.
async fn api_sakai_resources_download(
    State(state): State<Arc<AppState>>,
    Json(req): Json<Value>,
) -> Response {
    let token = req.get("token").and_then(Value::as_str).unwrap_or("");
    if !state.auth.is_token_valid(token) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail": "Geçersiz veya süresi dolmuş token."})),
        )
            .into_response();
    }
    if !state.auth.is_authenticated() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail": "Oturum kapalı; lütfen QR ile giriş yapın."})),
        )
            .into_response();
    }
    // SSRF kilidi: yalnız Sakai içerik adresleri indirilir; liste istemci
    // gelirse de taşıyıcı doğrulanır, kapalı alan adı kabul edilmez.
    const ALLOWED: &str = "https://online.deu.edu.tr/access/content/";
    let Some(items) = req.get("items").and_then(Value::as_array) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"detail": "items dizisi gerekli."})))
            .into_response();
    };
    if items.is_empty() || items.len() > 200 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"detail": "1 ile 200 arasında kaynak seçilebilir."})),
        )
            .into_response();
    }
    let mut urls: Vec<String> = Vec::with_capacity(items.len());
    for it in items {
        let Some(u) = it.as_str() else {
            return (StatusCode::BAD_REQUEST, Json(json!({"detail": "Geçersiz öğe."})))
                .into_response();
        };
        if !u.starts_with(ALLOWED) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"detail": "Yalnız Sakai ders kaynakları indirilebilir."})),
            )
                .into_response();
        }
        urls.push(u.to_string());
    }

    // Paralel indirme (aynı anda 4) + boyut sınırları.
    use futures_util::stream::{self, StreamExt};
    let client = state.auth.sakai.http.clone();
    let per_file_max: u64 = 150 * 1024 * 1024;
    let total_max: u64 = 600 * 1024 * 1024;
    let dl = |url: String| {
        let c = client.clone();
        async move {
            let res = c
                .get(&url)
                .timeout(std::time::Duration::from_secs(60))
                .send()
                .await;
            match res {
                Ok(r) if r.status().is_success()
                    && r.content_length().unwrap_or(0) <= per_file_max =>
                {
                    match r.bytes().await {
                        Ok(b) => (url, b.to_vec()),
                        Err(_) => (url, Vec::new()),
                    }
                }
                _ => (url, Vec::new()),
            }
        }
    };
    let futs = urls.into_iter().map(dl).collect::<Vec<_>>();
    let files: Vec<(String, Vec<u8>)> =
        stream::iter(futs).buffer_unordered(4).collect().await;
    let mut total: u64 = 0;
    for (_, data) in &files {
        total += data.len() as u64;
    }
    if total > total_max {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"detail": "Seçim 600 MB sınırını aşıyor; daha az kaynak seçin."})),
        )
            .into_response();
    }
    if files.iter().all(|(_, d)| d.is_empty()) {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"detail": "Kaynaklar Sakai'den indirilemedi; oturum tazelemeyi deneyin."})),
        )
            .into_response();
    }

    // ZIP oluşturma (CPU-yoğun, bloklama havuzu).
    let zip_task = tokio::task::spawn_blocking(move || build_zip(files));
    let zip_bytes = match zip_task.await {
        Ok(Ok(z)) => z,
        Ok(Err(e)) => {
            tracing::warn!("[Kaynaklar] ZIP derlenemedi: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"detail": "ZIP oluşturulamadı."})),
            )
                .into_response();
        }
        Err(e) => {
            tracing::warn!("[Kaynaklar] ZIP görevi düştü: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"detail": "ZIP görevi tamamlanamadı."})),
            )
                .into_response();
        }
    };
    let stamp = chrono::Local::now().format("%d%m%Y");
    let cd = format!("attachment; filename=\"deu-kaynaklar-{stamp}.zip\"");
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/zip"),
            (header::CONTENT_DISPOSITION, &cd),
            (header::CACHE_CONTROL, "no-store"),
        ],
        zip_bytes,
    )
        .into_response()
}

/// İndirilen dosyaları tek ZIP'e yazar; adlar çakışırsa numaralanır.
fn build_zip(files: Vec<(String, Vec<u8>)>) -> anyhow::Result<Vec<u8>> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::with_capacity(1 << 20)));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut count_skipped = 0usize;
    for (url, data) in files {
        if data.is_empty() {
            count_skipped += 1;
            tracing::warn!("[Kaynaklar] boş/indirilemeyen öğe: {url}");
            continue;
        }
        let raw = url.rsplit('/').next().unwrap_or("dosya");
        let decoded = percent_encoding::percent_decode_str(raw)
            .decode_utf8_lossy()
            .to_string();
        // ZIP içinde yol ayracı enjeksiyonu temizlenir.
        let base = decoded.replace(['/', '\\', ':'], "_");
        let mut name = base.clone();
        let mut n = 2;
        while used.contains(&name) {
            if let Some((stem, ext)) = base.rsplit_once('.') {
                name = format!("{stem} ({n}).{ext}");
            } else {
                name = format!("{base} ({n})");
            }
            n += 1;
        }
        used.insert(name.clone());
        w.start_file(&name, opts)?;
        w.write_all(&data)?;
    }
    let cursor = w.finish()?;
    tracing::info!(
        "[Kaynaklar] ZIP hazır: {} dosya ({} atlandı)",
        used.len(),
        count_skipped
    );
    Ok(cursor.into_inner())
}

async fn api_calendar(State(state): State<Arc<AppState>>) -> Json<Value> {
    let authed = state.auth.is_authenticated();
    Json(today_calendar_events(authed, &state.cfg.data_dir).await)
}

async fn api_iibf(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    if !state.auth.is_authenticated() {
        return Json(json!({"success": false, "authenticated": false, "items": []}));
    }
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 30);
    let items = state.auth.iibf.get_all_news(limit, false).await;
    Json(json!({"success": true, "authenticated": true, "items": items}))
}

async fn api_sensor(State(state): State<Arc<AppState>>) -> Json<Value> {
    if !state.auth.is_authenticated() {
        return Json(json!({
            "success": false,
            "authenticated": false,
            "status": "LOCKED",
            "temperature": "--",
            "humidity": "--",
        }));
    }
    Json(json!({
        "status": "WAITING_SENSOR",
        "authenticated": true,
        "temperature": "--",
        "humidity": "--",
        "unit": "°C",
        "pin": "GPIO4",
        "model": "DHT22 / DS18B20",
        "message": "Sensör Bekleniyor",
    }))
}

async fn api_cafeteria(State(state): State<Arc<AppState>>) -> Json<Value> {
    if !state.auth.is_authenticated() {
        return Json(json!({
            "success": false,
            "authenticated": false,
            "dishes": [],
            "items": [],
        }));
    }
    let mut data = state.auth.cafeteria.get_upcoming_menu().await;
    data["authenticated"] = json!(true);
    Json(data)
}

async fn api_commute(State(state): State<Arc<AppState>>) -> Json<Value> {
    if !state.auth.is_authenticated() {
        return Json(json!({"success": false, "authenticated": false, "has_rain": false}));
    }
    let mut body = state.auth.weather.analyze_status().await;
    let badge = state
        .auth
        .get_formatted_assignments(5)
        .await
        .get("notification_badge")
        .cloned()
        .unwrap_or_else(
            || json!({"alert_level":"normal","pulse":false,"alert_text":"SİSTEM GÜNCEL"}),
        );
    body["notification_badge"] = badge;
    body["authenticated"] = json!(true);
    Json(body)
}

async fn api_logout(State(state): State<Arc<AppState>>) -> Json<Value> {
    state.auth.logout().await;
    // Ayna oturumda sınav modülü kullanılabilirliği false'a çeker
    // (DEU_AUTH_LOGOUT); panel de pages listesiyle aynı davransın.
    if state.set_exams_available(false) {
        state.broadcast(json!({
            "event": "PAGES_SYNC",
            "type": "PAGES_SYNC",
            "pages": state.pages_payload(),
        }));
    }
    let setup_url = state.setup_url();
    let qr = AuthService::generate_qr_data_uri(&setup_url);
    let payload = json!({
        "event": "AUTH_LOGOUT",
        "type": "AUTH_LOGOUT",
        "authenticated": false,
        "status": "WAITING_DEBIS",
        "qr_data_uri": qr,
        "setup_url": setup_url,
    });
    state.broadcast(payload);
    Json(json!({
        "success": true,
        "message": "Oturum sonlandırıldı. Ayna QR kod moduna geçti.",
        "setup_url": state.setup_url(),
    }))
}

async fn get_mirror_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "settings": state.settings(),
        "defaults": default_settings(),
    }))
}

async fn update_mirror_config(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Response {
    let keys = patch_keys(&body);
    let current = apply_settings_patch(&state.cfg, &body);
    state.set_settings(current.clone());
    state.broadcast(json!({
        "event": "SETTINGS_SYNC",
        "type": "SETTINGS_SYNC",
        "payload": current,
        "patch_keys": keys,
    }));
    Json(json!({"status": "ok", "settings": current})).into_response()
}

async fn reset_mirror_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let defaults = reset_settings(&state.cfg);
    state.set_settings(defaults.clone());
    state.broadcast(json!({
        "event": "SETTINGS_SYNC",
        "type": "SETTINGS_SYNC",
        "payload": defaults,
    }));
    Json(json!({"status": "ok", "settings": defaults}))
}

async fn remote_action(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    if action == "LOGOUT" {
        state.auth.logout().await;
        let setup_url = state.setup_url();
        state.broadcast(json!({
            "event": "AUTH_LOGOUT",
            "type": "AUTH_LOGOUT",
            "authenticated": false,
            "status": "WAITING_DEBIS",
            "qr_data_uri": AuthService::generate_qr_data_uri(&setup_url),
            "setup_url": setup_url,
        }));
        return Json(json!({"status":"ok","action":action}));
    }
    if action == "FORCE_REFRESH" {
        let data = state.auth.get_formatted_assignments(5).await;
        let badge = data.get("notification_badge").cloned().unwrap_or(json!({}));
        // DATA_REFRESH: mobil panelin kendi arabirimini günceller.
        state.broadcast(json!({
            "event": "DATA_REFRESH",
            "type": "DATA_REFRESH",
            "notification_badge": badge,
        }));
        // FORCE_REFRESH: Auth modülü bunu DEU_FORCE_REFRESH olarak ayna
        // modüllerine aktarır; her modül kendi kaynağını taze veriyle çeker.
        state.broadcast(json!({
            "event": "FORCE_REFRESH",
            "type": "FORCE_REFRESH",
        }));
        return Json(json!({"status":"ok","action":action}));
    }
    state.broadcast(json!({
        "event": "REMOTE_ACTION",
        "type": "REMOTE_ACTION",
        "payload": body,
    }));
    Json(json!({"status":"ok","action":action}))
}

#[derive(Deserialize, Default)]
struct UnifiedLogin {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    session_token: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    debis_username: Option<String>,
    #[serde(default)]
    password: String,
    #[serde(default)]
    student_no: Option<String>,
    #[serde(default)]
    student_number: Option<String>,
}

impl UnifiedLogin {
    fn username(&self) -> String {
        self.username
            .clone()
            .or_else(|| self.debis_username.clone())
            .unwrap_or_default()
    }
    fn token(&self) -> String {
        self.token
            .clone()
            .or_else(|| self.session_token.clone())
            .unwrap_or_default()
    }
    fn student_no(&self) -> Option<String> {
        self.student_no
            .clone()
            .or_else(|| self.student_number.clone())
    }
}

#[axum::debug_handler]
async fn api_login(State(state): State<Arc<AppState>>, Json(req): Json<UnifiedLogin>) -> Response {
    if !state.auth.is_token_valid(&req.token()) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail":"Oturum süresi dolmuş veya geçersiz. Lütfen QR kodu tekrar okutun."})),
        )
            .into_response();
    }
    let (ok, message) = state
        .auth
        .handle_unified_login(&req.username(), &req.password, req.student_no().as_deref())
        .await;
    if !ok {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "message": message})),
        )
            .into_response();
    }
    let st = state.auth.status();
    let payload = json!({
        "event": "AUTH_SUCCESS",
        "type": "AUTH_SUCCESS",
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
    });
    state.broadcast(payload);
    // Cevabi bloklamadan tum veri kaynaklarini arka planda isit.
    let auth = state.auth.clone();
    tokio::spawn(async move {
        auth.warm_caches().await;
    });
    Json(json!({
        "success": true,
        "message": message,
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SakaiLogin {
    #[serde(default)]
    token: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    student_no: Option<String>,
}

async fn api_login_sakai(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SakaiLogin>,
) -> Response {
    if !state.auth.is_token_valid(&req.token) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"detail":"Oturum süresi dolmuş veya geçersiz. Lütfen QR kodu tekrar okutun."})),
        )
            .into_response();
    }
    let (ok, message) = state
        .auth
        .handle_sakai_login(&req.password, req.student_no.as_deref())
        .await;
    if !ok {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "message": message})),
        )
            .into_response();
    }
    let st = state.auth.status();
    state.broadcast(json!({
        "event": "AUTH_SUCCESS",
        "type": "AUTH_SUCCESS",
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
    }));
    let auth = state.auth.clone();
    tokio::spawn(async move {
        auth.warm_caches().await;
    });
    Json(json!({
        "success": true,
        "message": message,
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
    }))
    .into_response()
}

async fn favicon_no_content() -> StatusCode {
    // Tarayıcı faviconu sormasın; 404 konsol hatası üretmesin.
    StatusCode::NO_CONTENT
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<Arc<AppState>>) -> Response {
    ws.on_upgrade(move |socket| bridge_ws(socket, state))
}

async fn bridge_ws(socket: WebSocket, state: Arc<AppState>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.bridge_tx.subscribe();

    let init = state.status_init_payload();
    let settings = state.settings_sync_payload();
    if sender
        .send(Message::Text(init.to_string().into()))
        .await
        .is_err()
    {
        return;
    }
    let _ = sender
        .send(Message::Text(settings.to_string().into()))
        .await;

    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.to_string();
                        if text == "ping" {
                            let _ = sender.send(Message::Text("pong".into())).await;
                            continue;
                        }
                        if let Ok(payload) = serde_json::from_str::<Value>(&text) {
                            let evt = payload.get("event").or_else(|| payload.get("type")).and_then(Value::as_str).unwrap_or("");
                            if evt == "PAGE_CHANGED" {
                                let new_page = payload.get("activePage").and_then(Value::as_i64);
                                let page_id = payload.get("pageId").and_then(Value::as_str);
                                let is_connect = match page_id {
                                    Some(id) => id == "connect",
                                    None => new_page == Some(4),
                                };
                                if let Some(p) = new_page {
                                    if (1..=5).contains(&p) && !is_connect {
                                        let mut current = state.settings();
                                        current["activePage"] = json!(p);
                                        // Kimlik de taşınır: sınav sayfası
                                        // düşerse indeks kayarken sayfanın
                                        // kimliği ayarlarda korunur.
                                        if let Some(id) = page_id {
                                            current["activePageId"] = json!(id);
                                        }
                                        let _ = save_settings(&state.cfg, &current);
                                        state.set_settings(current.clone());
                                        state.broadcast(json!({
                                            "event": "SETTINGS_SYNC",
                                            "type": "SETTINGS_SYNC",
                                            "payload": current,
                                            "patch_keys": ["activePage", "activePageId"],
                                        }));
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sender.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            evt = rx.recv() => {
                match evt {
                    Ok(payload) => {
                        if sender.send(Message::Text(payload.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }
}
