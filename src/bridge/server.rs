use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

use super::auth::AuthService;
use crate::clients::health::SourceId;
use crate::settings::{
    merge_patch, default_settings, patch_keys, reset_settings, save_settings,
};
use crate::state::AppState;

pub fn router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list([
            HeaderValue::from_static("http://127.0.0.1:8080"),
            HeaderValue::from_static("http://localhost:8080"),
            HeaderValue::from_static("http://127.0.0.1:5050"),
            HeaderValue::from_static("http://localhost:5050"),
        ]))
        .allow_methods(AllowMethods::list([Method::GET, Method::POST, Method::OPTIONS]))
        .allow_headers(AllowHeaders::list([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static("x-mirror-token"),
        ]));

    Router::new()
        .route("/", get(setup_page))
        .route("/setup", get(setup_page))
        .route("/study", get(super::study::page))
        .route("/api/study/history", get(super::study::history).post(super::study::answer))
        .route("/api/study/reset", post(super::study::reset_history))
        .route("/api/study/review", get(super::study::review_questions))
        .route("/api/study/test/{id}", get(super::study::test_content))
        .route("/api/study/ref/{id}", get(super::study::ref_content))
        .route("/api/study/media/{name}", get(super::study::media_content))
        .route("/api/study/{id}", get(super::study::content))
        .route("/healthz", get(api_healthz))
        .route("/api/status", get(api_status))
        .route("/api/health/sources", get(api_health_sources))
        .route("/api/health/sources/probe", post(api_health_probe))
        .route("/api/debis/schedule", get(api_schedule))
        .route("/api/debis/academic", get(api_academic))
        .route("/api/sakai/assignments", get(api_assignments))
        .route("/api/sakai/courses", get(api_sakai_courses))
        .route("/api/exams", get(api_exams))
        .route("/api/preview/snapshot", get(super::snapshot::api_preview_snapshot))
        .route("/api/sakai/resources", get(api_sakai_resources))
        .route("/api/sakai/resources/download", post(api_sakai_resources_download))
        .route("/api/mail/latest", get(api_mail_latest))
        .route("/api/mail/mark", post(api_mail_mark))
        .route("/api/iibf/news", get(api_iibf))
        .route("/api/sensor/temperature", get(api_sensor).post(api_sensor_post))
        .route("/api/dev/sensor-log", post(api_dev_sensor_log_post))
        .route("/api/dev/sensor-logs", get(api_dev_sensor_logs_get))
        .route("/api/system/telemetry", get(api_system_telemetry))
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
        .nest_service(
            "/vendor/fontawesome",
            tower_http::services::ServeDir::new(
                state
                    .cfg
                    .mm_dir
                    .join("vendor/@fortawesome/fontawesome-free"),
            ),
        )
        .nest_service(
            "/bridge-assets",
            tower_http::services::ServeDir::new(state.cfg.bridge_assets.join("static")),
        )
        .layer(cors)
        .with_state(state)
}

/// Fiziksel ayna kiosku (doğrudan loopback, Cloudflare/proxy başlığı yok) ile
/// uzaktan gelen istekleri (Cloudflare tüneli / LAN) kesin ayırır.
pub(crate) fn is_direct_local_kiosk(headers: &HeaderMap, addr: Option<SocketAddr>) -> bool {
    let Some(sock) = addr else {
        return false;
    };
    if !sock.ip().is_loopback() {
        return false;
    }
    for proxy_hdr in [
        "cf-connecting-ip",
        "cf-ray",
        "x-forwarded-for",
        "x-forwarded-host",
        "forwarded",
    ] {
        if headers.contains_key(proxy_hdr) {
            return false;
        }
    }
    match headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        Some(h) => {
            let host_only = h.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
            host_only == "127.0.0.1" || host_only == "localhost" || host_only == "::1"
        }
        None => true,
    }
}

pub(crate) fn extract_token(
    headers: &HeaderMap,
    query: Option<&HashMap<String, String>>,
    body: Option<&Value>,
) -> String {
    if let Some(t) = headers
        .get("x-mirror-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return t.to_string();
    }
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(rest) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            let t = rest.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    if let Some(q) = query {
        if let Some(t) = q.get("token").map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return t.to_string();
        }
    }
    if let Some(b) = body {
        if let Some(t) = b.get("token").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            return t.to_string();
        }
    }
    String::new()
}

pub(crate) fn is_authorized(
    state: &AppState,
    headers: &HeaderMap,
    addr: Option<SocketAddr>,
    query: Option<&HashMap<String, String>>,
    body: Option<&Value>,
) -> bool {
    if is_direct_local_kiosk(headers, addr) {
        return true;
    }
    let token = extract_token(headers, query, body);
    state.auth.is_token_valid(&token)
}

fn forbidden_response() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"detail": "Geçersiz veya eksik oturum token'ı."})),
    )
        .into_response()
}

async fn api_healthz() -> Json<Value> {
    Json(json!({ "ok": true }))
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

async fn api_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    if is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        Json(state.status_payload())
    } else {
        Json(state.status_payload_public())
    }
}

async fn api_health_sources(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(state.health.snapshot_json()).into_response()
}

async fn api_health_probe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, Some(&body)) {
        return forbidden_response();
    }
    let only = body
        .get("source")
        .and_then(Value::as_str)
        .and_then(SourceId::from_str);
    let (mut snap, throttled) = state.health.run_safe_probes(&state, true, only).await;
    snap["throttled"] = json!(throttled);
    if !throttled {
        state.broadcast(state.health_sync_payload());
    }
    Json(snap).into_response()
}

async fn api_schedule(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(state.auth.get_formatted_schedule().await).into_response()
}

async fn api_academic(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(state.auth.get_academic_data().await).into_response()
}

async fn api_assignments(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 20);
    Json(state.auth.get_formatted_assignments(limit).await).into_response()
}

async fn api_sakai_courses(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(state.auth.get_enrolled_courses_summary().await).into_response()
}

async fn api_exams(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let refresh = q
        .get("refresh")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let payload = state.auth.get_formatted_exams(refresh).await;
    sync_pages_availability(&state, &payload);
    Json(payload).into_response()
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
    match state.auth.ensure_sakai().await {
        Ok(true) => {}
        Ok(false) => return (StatusCode::UNAUTHORIZED,Json(json!({"success":false,"detail":"Sakai oturumu yenilenemedi. Okul hesabınızla yeniden giriş yapın."}))).into_response(),
        Err(()) => return (StatusCode::SERVICE_UNAVAILABLE,Json(json!({"success":false,"detail":"Sakai şu anda yanıt vermiyor. Tekrar deneyin."}))).into_response(),
    }
    let force = q
        .get("force")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false);
    let courses = state.auth.courses.get_enrolled_courses(force).await;
    let site_ids: Vec<(String, String)> = courses
        .iter()
        .map(|c| (c.id.clone(), c.title.clone()))
        .collect();
    let list = state
        .auth
        .resources
        .courses_listing(site_ids, force)
        .await;
    Json(json!({ "success": true, "authenticated": true, "courses": list }))
        .into_response()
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

/// POST /api/mail/mark {token, uids:[…]} → iletileri OKUNDU sayar.
/// `uids` boşsa kutudaki tüm iletiler okundu sayılır; yanıt güncel özettir.
async fn api_mail_mark(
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
    let limit = req
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 10) as usize;
    let uids: Vec<u64> = req
        .get("uids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64())
                .take(200)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let body = state.auth.mail_mark_and_refresh(&uids, limit).await;
    // Aynadaki mail kartı da taze veriyi alsın.
    state.broadcast(json!({
        "event": "DATA_REFRESH",
        "type": "DATA_REFRESH",
    }));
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
    match state.auth.ensure_sakai().await {
        Ok(true) => {}
        Ok(false) => return (StatusCode::UNAUTHORIZED,Json(json!({"success":false,"detail":"Sakai oturumu yenilenemedi. Okul hesabınızla yeniden giriş yapın."}))).into_response(),
        Err(()) => return (StatusCode::SERVICE_UNAVAILABLE,Json(json!({"success":false,"detail":"Sakai şu anda yanıt vermiyor. Tekrar deneyin."}))).into_response(),
    }
    // SSRF kilidi: yalnız Sakai içerik adresleri. "Kaynaklar" (content) ve
    // "Ders İçerikleri" (lessonbuilder) ikisi de online.deu.edu.tr altında.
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
        let parsed = match url::Url::parse(u) {
            Ok(p) => p,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"detail": "Geçersiz kaynak URL'si."})),
                )
                    .into_response();
            }
        };
        let path_low = parsed.path().to_ascii_lowercase();
        let valid_origin = parsed.scheme() == "https" && parsed.host_str() == Some("online.deu.edu.tr");
        let valid_prefix = parsed.path().starts_with("/access/content/")
            || parsed.path().starts_with("/access/lessonbuilder/");
        let has_traversal = path_low.contains("..") || path_low.contains("%2e%2e");
        if !valid_origin || !valid_prefix || has_traversal {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"detail": "Yalnız Sakai ders kaynakları indirilebilir."})),
            )
                .into_response();
        }
        urls.push(u.to_string());
    }

    // Paralel indirme (aynı anda 4), istek başına izole geçici klasörde:
    // eşzamanlı indirmeler çakışmaz ve akış bittiğinde klasör otomatik silinir.
    use futures_util::stream::{self, StreamExt};
    use tokio::io::AsyncWriteExt;
    let client = state.auth.sakai.http.clone();
    let per_file_max: u64 = 500 * 1024 * 1024;
    let total_max: u64 = 1024 * 1024 * 1024;
    let spool_dir = std::env::temp_dir().join(format!("deu-kaynak-{}", uuid::Uuid::new_v4().simple()));
    if let Err(e) = tokio::fs::create_dir_all(&spool_dir).await {
        tracing::warn!("[Kaynaklar] geçici klasör açılamadı: {e}");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"detail": "Geçici indirme klasörü oluşturulamadı."})),
        )
            .into_response();
    }
    struct DirCleanupGuard(Option<std::path::PathBuf>);
    impl Drop for DirCleanupGuard {
        fn drop(&mut self) {
            if let Some(dir) = self.0.take() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    let mut cleanup_guard = DirCleanupGuard(Some(spool_dir.clone()));

    let titles = state.auth.resources.url_title_map();
    let dl = |url: String| {
        let c = client.clone();
        let dir = spool_dir.clone();
        let title = titles.get(&url).cloned();
        async move {
            let res = match c
                .get(&url)
                .timeout(std::time::Duration::from_secs(600))
                .send()
                .await
            {
                Ok(r)
                    if r.status().is_success()
                        && r.url().host_str() == Some("online.deu.edu.tr")
                        && !r.url().path().starts_with("/portal/") =>
                {
                    r
                }
                _ => return (url, None::<(String, std::path::PathBuf)>),
            };
            let path = dir.join(format!("item-{}", short_hash(&url)));
            let zip_name = title
                .map(|t| sanitize_zip_name(&t.replace(['/', '\\', ':', '?'], "_")))
                .unwrap_or_else(|| url_file_name(&url));
            let mut file = match tokio::fs::File::create(&path).await {
                Ok(f) => f,
                Err(_) => return (url, None),
            };
            let mut res = res;
            let mut total: u64 = 0;
            let mut failed = false;
            loop {
                match res.chunk().await {
                    Ok(Some(chunk)) => {
                        total += chunk.len() as u64;
                        if total > per_file_max || file.write_all(&chunk).await.is_err() {
                            failed = true;
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed || total == 0 {
                let _ = tokio::fs::remove_file(&path).await;
                return (url, None::<(String, std::path::PathBuf)>);
            }
            (url, Some((zip_name, path)))
        }
    };
    let futs = urls.into_iter().map(dl).collect::<Vec<_>>();
    let pairs: Vec<(String, Option<(String, std::path::PathBuf)>)> =
        stream::iter(futs).buffer_unordered(4).collect().await;
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut total_bytes: u64 = 0;
    for (url, entry) in pairs {
        match entry {
            Some((name, p)) => {
                let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                if total_bytes + len > total_max {
                    let _ = std::fs::remove_file(&p);
                    skipped.push(url);
                } else {
                    total_bytes += len;
                    files.push((name, p));
                }
            }
            None => skipped.push(url),
        }
    }
    if files.is_empty() {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"detail": "Kaynaklar Sakai'den indirilemedi; oturum tazelemeyi deneyin."})),
        )
            .into_response();
    }

    // ZIP diskte biriktirilir (bloklama havuzu), sonra dosya akışla yanıtlanır.
    let zip_path = spool_dir.join(format!(
        "deu-kaynaklar-{}.zip",
        chrono::Local::now().format("%d%m%Y-%H%M%S")
    ));
    let zf = files.clone();
    let zs = skipped.clone();
    let zp = zip_path.clone();
    let zip_task = tokio::task::spawn_blocking(move || build_zip_on_disk(zf, &zp, &zs));
    let (zip_len, file_count) = match zip_task.await {
        Ok(Ok(m)) => m,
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
    tracing::info!(
        "[Kaynaklar] ZIP hazır: {file_count} dosya, {zip_len} bayt, {} atlandı",
        skipped.len()
    );
    let file = match tokio::fs::File::open(&zip_path).await {
        Ok(f) => f,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"detail": "ZIP açılamadı."})),
            )
                .into_response();
        }
    };
    let stream_dir = cleanup_guard.0.take();
    let reader = tokio_util::io::ReaderStream::with_capacity(file, 256 * 1024);
    let guarded_stream = futures_util::stream::unfold(
        (reader, DirCleanupGuard(stream_dir)),
        |(mut r, g)| async move { r.next().await.map(|item| (item, (r, g))) },
    );
    let body = axum::body::Body::from_stream(guarded_stream);
    let cd = "attachment; filename=\"deu-kaynaklar.zip\"".to_string();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/zip"),
            (header::CONTENT_DISPOSITION, &cd),
            (header::CONTENT_LENGTH, &zip_len.to_string()),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}


/// URL son segmentinden dosya adı üretir; ;jsessionid ve ?sorgu
/// kalıntıları temizlenir (LB kayıt bağlantılarında bu kalır).
fn url_file_name(url: &str) -> String {
    let raw = url.rsplit('/').next().unwrap_or("kaynak");
    let stem = raw.split(';').next().unwrap_or(raw);
    let stem = stem.split('?').next().unwrap_or(stem);
    let decoded = percent_encoding::percent_decode_str(stem)
        .decode_utf8_lossy()
        .to_string();
    sanitize_zip_name(&decoded.replace(['/', '\\', ':', '?'], "_"))
}

/// URL için 8 hekslik kısa kimlik (birikim dosya adı çakışmasın diye).
fn short_hash(url: &str) -> String {
    use sha2::Digest;
    hex::encode(&sha2::Sha256::digest(url.as_bytes())[..4])
}

/// ZIP adını kırpıp zararlı karakterlerden arındırır.
fn sanitize_zip_name(name: &str) -> String {
    let cut: String = name.trim().chars().take(120).collect();
    if cut.is_empty() {
        "kaynak".into()
    } else {
        cut
    }
}

/// Birikim dosyalarından ZIP yazar; ad çakışmaları numaralanır, atlananlar
/// ATLANANLAR.txt olarak zip içine not edilir.
fn build_zip_on_disk(
    files: Vec<(String, std::path::PathBuf)>,
    out_path: &std::path::Path,
    skipped: &[String],
) -> anyhow::Result<(u64, usize)> {
    use std::io::{BufReader, Write};
    let out = std::fs::File::create(out_path)?;
    let mut w = zip::ZipWriter::new(std::io::BufWriter::new(out));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut count = 0usize;
    for (base, path) in &files {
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
        let src = std::fs::File::open(path)?;
        std::io::copy(&mut BufReader::new(src), &mut w)?;
        count += 1;
        let _ = std::fs::remove_file(path);
    }
    if !skipped.is_empty() {
        let mut note =
            String::from("Asagidaki kaynaklar indirilemedi (boyut/erisim):
");
        for u in skipped {
            note.push_str(&format!("- {u}
"));
        }
        w.start_file("ATLANANLAR.txt", opts)?;
        w.write_all(note.as_bytes())?;
    }
    w.finish()?;
    let len = std::fs::metadata(out_path)?.len();
    Ok((len, count))
}



async fn api_iibf(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5)
        .clamp(1, 30);
    Json(state.auth.get_news_payload(limit, false).await).into_response()
}

async fn api_sensor(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(state.current_sensor_payload()).into_response()
}

async fn api_sensor_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, Some(&body)) {
        return forbidden_response();
    }
    let updated = state.update_sensor_reading(body);
    Json(updated).into_response()
}

async fn api_dev_sensor_log_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, Some(&body)) {
        return forbidden_response();
    }
    let sensor = body
        .get("sensor")
        .and_then(Value::as_str)
        .unwrap_or("system");
    let level = body.get("level").and_then(Value::as_str).unwrap_or("info");
    let message = body
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let extra_state = body.get("state").cloned();
    state.push_sensor_log(sensor, level, message, extra_state);
    Json(json!({"status": "ok"})).into_response()
}

async fn api_dev_sensor_logs_get(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let filter = q.get("sensor").map(String::as_str);
    Json(state.get_sensor_logs(filter)).into_response()
}

async fn api_system_telemetry(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let tunnel_active = matches!(
        state.tunnel.read().unwrap().phase,
        crate::state::TunnelPhase::Ready { .. }
    );
    let snap = state.sysinfo.snapshot(tunnel_active).await;
    let has_net = snap
        .get("network")
        .and_then(|n| n.get("connected"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let speed_ok = snap
        .get("speed")
        .and_then(|s| s.get("download_mbps"))
        .and_then(Value::as_f64)
        .map(|v| v > 0.0)
        .unwrap_or(false)
        || snap
            .get("speed")
            .and_then(|s| s.get("probing"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let ping_ms = snap
        .get("speed")
        .and_then(|s| s.get("latency_ms"))
        .and_then(Value::as_u64);
    state.health.sync_sysinfo(has_net, speed_ok, ping_ms);
    Json(snap).into_response()
}

async fn api_cafeteria(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    if !state.auth.is_authenticated() {
        return Json(json!({
            "success": false,
            "authenticated": false,
            "dishes": [],
            "items": [],
        }))
        .into_response();
    }
    let mut data = state.auth.cafeteria.get_upcoming_menu().await;
    data["authenticated"] = json!(true);
    Json(data).into_response()
}

async fn api_commute(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    if !state.auth.is_authenticated() {
        return Json(json!({"success": false, "authenticated": false, "has_rain": false}))
            .into_response();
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
    Json(body).into_response()
}

async fn perform_logout(state: &Arc<AppState>) {
    state.study_activity.lock().unwrap().take();
    state.auth.logout().await;
    let refreshed_settings = {
        let _guard = state.settings_write_lock();
        let mut settings = crate::settings::load_settings(&state.cfg);
        settings["sleeping"] = state.settings()["sleeping"].clone();
        state.set_settings(settings.clone());
        settings
    };
    state.broadcast(json!({
        "event": "SETTINGS_SYNC",
        "type": "SETTINGS_SYNC",
        "payload": refreshed_settings,
    }));
    if state.set_exams_available(false) {
        state.broadcast(json!({
            "event": "PAGES_SYNC",
            "type": "PAGES_SYNC",
            "pages": state.pages_payload(),
        }));
    }
    let setup_url = state.setup_url();
    let qr = AuthService::generate_qr_data_uri(&setup_url);
    state.broadcast(json!({
        "event": "AUTH_LOGOUT",
        "type": "AUTH_LOGOUT",
        "authenticated": false,
        "status": "WAITING_DEBIS",
        "qr_data_uri": qr,
        "setup_url": setup_url,
    }));
}

async fn api_logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    perform_logout(&state).await;
    Json(json!({
        "success": true,
        "message": "Oturum sonlandırıldı. Ayna QR kod moduna geçti.",
        "setup_url": state.setup_url(),
    }))
    .into_response()
}

async fn get_mirror_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    Json(json!({
        "status": "ok",
        "settings": state.settings(),
        "defaults": default_settings(),
    }))
    .into_response()
}

async fn update_mirror_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(mut body): Json<Value>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, Some(&body)) {
        return forbidden_response();
    }
    // Parlaklık politikası:
    // - Sensör daemon'ları loopback'ten tokensız POST atar (PIR/LDR/APDS).
    //   Otomatik parlaklık kapalıyken bu yazımlar yok sayılır; kullanıcının
    //   elle seçtiği parlaklık LDR'nin karanlık okumasıyla ezilmez.
    // - Panel/kullanıcı geçerli token ile parlaklık yazarsa otomatik mod
    //   kapanır ve diske yazılır: manuel seçim kazanır, ayakta kalır.
    let token = extract_token(&headers, None, Some(&body));
    let user_token_valid = state.auth.is_token_valid(&token);
    let sensor_origin = !user_token_valid && is_direct_local_kiosk(&headers, Some(addr));
    let has_brightness = body.get("brightness").is_some();
    if sensor_origin && has_brightness {
        let auto = state
            .settings()
            .get("autoBrightness")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !auto {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("brightness");
            }
        }
    } else if user_token_valid && has_brightness && body.get("autoBrightness").is_none() {
        if let Some(obj) = body.as_object_mut() {
            obj.insert("autoBrightness".into(), json!(false));
        }
    }
    if body["sleeping"] == true && sensor_origin {
        if let Some(retry_in_sec) = state.sleep_suppression_remaining() {
            return Json(json!({
                "status": "ok",
                "suppressed": true,
                "retry_in_sec": retry_in_sec,
                "settings": state.settings(),
            }))
            .into_response();
        }
    }
    let keys = patch_keys(&body);
    let current = {
        let _rw = state.settings_write_lock();
        let previous = state.settings();
        let c = merge_patch(previous.clone(), &body);
        if previous == c {
            return Json(json!({"status":"ok","settings":c})).into_response();
        }
        if keys.iter().any(|key| key != "sleeping" && key != "token")
            && save_settings(&state.cfg, &c).is_err()
        {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        state.set_settings(c.clone());
        c
    };
    state.broadcast(json!({
        "event": "SETTINGS_SYNC",
        "type": "SETTINGS_SYNC",
        "payload": current,
        "patch_keys": keys,
    }));
    let affects_data = keys.iter().any(|k| {
        matches!(
            k.as_str(),
            "hideExemptCourses" | "notificationFilters" | "mutedCourses"
        )
    });
    if affects_data {
        state.auth.invalidate_data_caches();
        state.broadcast(json!({
            "event": "FORCE_REFRESH",
            "type": "FORCE_REFRESH",
        }));
        let st = state.clone();
        tokio::spawn(async move {
            let (exams, data) = tokio::join!(
                st.auth.get_formatted_exams(false),
                st.auth.get_formatted_assignments(5),
            );
            sync_pages_availability(&st, &exams);
            let badge = data.get("notification_badge").cloned().unwrap_or(json!({}));
            st.broadcast(json!({
                "event": "DATA_REFRESH",
                "type": "DATA_REFRESH",
                "notification_badge": badge,
            }));
        });
    }
    Json(json!({"status": "ok", "settings": current})).into_response()
}

async fn reset_mirror_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    let defaults = {
        let _rw = state.settings_write.lock().unwrap();
        let d = reset_settings(&state.cfg);
        state.set_settings(d.clone());
        d
    };
    state.auth.invalidate_data_caches();
    state.broadcast(json!({
        "event": "SETTINGS_SYNC",
        "type": "SETTINGS_SYNC",
        "payload": defaults.clone(),
    }));
    state.broadcast(json!({
        "event": "FORCE_REFRESH",
        "type": "FORCE_REFRESH",
    }));
    Json(json!({"status": "ok", "settings": defaults})).into_response()
}

async fn remote_action(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, Some(&body)) {
        return forbidden_response();
    }
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    if action.starts_with("STUDY_") {
        let value = body["value"].as_str().unwrap_or_default();
        let valid = match action {
            "STUDY_OPEN" => super::study::valid_note(value),
            "STUDY_TEST" => super::study::valid_test_id(value),
            "STUDY_HUB" | "STUDY_QUIZ" | "STUDY_REVIEW" | "STUDY_EXPLAIN" | "STUDY_SCROLL_DOWN"
            | "STUDY_SCROLL_UP" | "STUDY_EXIT" | "STUDY_NEXT" | "STUDY_PREV" | "STUDY_CONFIRM"
            | "STUDY_MENU" | "STUDY_BACK" => true,
            "STUDY_PICK" => matches!(value, "A" | "B" | "C" | "D" | "E"),
            _ => false,
        };
        if !valid {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if matches!(action, "STUDY_HUB" | "STUDY_OPEN" | "STUDY_QUIZ" | "STUDY_TEST" | "STUDY_REVIEW") {
            let first = state.study_activity.lock().unwrap().replace(std::time::Instant::now()).is_none();
            if first {
                let state = state.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        let _settings = state.settings_write_lock();
                        let mut activity = state.study_activity.lock().unwrap();
                        let Some(at) = *activity else { break; };
                        if at.elapsed().as_secs() >= 900 {
                            *activity = None;
                            let mut settings = state.settings();
                            settings["sleeping"] = json!(true);
                            state.set_settings(settings);
                            state.broadcast(state.settings_sync_payload());
                            break;
                        }
                    }
                });
            }
            let _settings = state.settings_write_lock();
            let mut settings = state.settings();
            settings["sleeping"] = json!(false);
            state.set_settings(settings);
            state.broadcast(state.settings_sync_payload());
        } else if action == "STUDY_EXIT" {
            state.study_activity.lock().unwrap().take();
        } else {
            state.record_input_activity();
            let mut activity = state.study_activity.lock().unwrap();
            if activity.is_some() { *activity = Some(std::time::Instant::now()); }
        }
        if matches!(action, "STUDY_HUB" | "STUDY_OPEN" | "STUDY_QUIZ" | "STUDY_TEST" | "STUDY_REVIEW") {
            state.record_input_activity();
        }
        state.broadcast(json!({"event":"REMOTE_ACTION","payload":{"action":action,"value":value}}));
        return Json(json!({"status":"ok"})).into_response();
    }
    if action == "LOGOUT" {
        perform_logout(&state).await;
        return Json(json!({"status":"ok","action":action})).into_response();
    }
    state.record_input_activity();
    if matches!(action, "NAV_NEXT" | "NAV_PREV" | "TOGGLE_TERMINAL" | "FORCE_REFRESH") {
        let mut activity = state.study_activity.lock().unwrap();
        if activity.is_some() {
            *activity = Some(std::time::Instant::now());
            state.broadcast(json!({"event":"REMOTE_ACTION","payload":{"action":if action=="FORCE_REFRESH" {"STUDY_MENU"} else {action}}}));
            return Json(json!({"status":"ok"})).into_response();
        }
    }
    if action == "FORCE_REFRESH" {
        let token = state.auth.token();
        tokio::spawn(async move {
            let Ok(_guard) = state.refresh_lock.try_lock() else { return; };
            if token != state.auth.token() { return; }
            state.auth.invalidate_data_caches();
            let (data, exams, _) = tokio::join!(
                state.auth.get_formatted_assignments(5),
                state.auth.get_formatted_exams(true),
                state.auth.get_news_payload(5, true),
            );
            if token != state.auth.token() { return; }
            sync_pages_availability(&state, &exams);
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
        });
        return Json(json!({"status":"ok","action":action})).into_response();
    }
    state.broadcast(json!({
        "event": "REMOTE_ACTION",
        "type": "REMOTE_ACTION",
        "payload": body,
    }));
    Json(json!({"status":"ok","action":action})).into_response()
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
    let refreshed_settings = {
        let _guard = state.settings_write_lock();
        let mut settings = crate::settings::load_settings(&state.cfg);
        settings["sleeping"] = state.settings()["sleeping"].clone();
        state.set_settings(settings.clone());
        settings
    };
    let st = state.auth.status();
    let pages = state.pages_payload();
    let payload = json!({
        "event": "AUTH_SUCCESS",
        "type": "AUTH_SUCCESS",
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": refreshed_settings,
        "pages": pages,
    });
    state.broadcast(payload);
    // Cevabi bloklamadan tum veri kaynaklarini arka planda isit ve sınav sayfasını senkronize et.
    let st_bg = state.clone();
    tokio::spawn(async move {
        st_bg.auth.warm_caches().await;
        let exams = st_bg.auth.get_formatted_exams(false).await;
        sync_pages_availability(&st_bg, &exams);
    });
    Json(json!({
        "success": true,
        "message": message,
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
        "pages": pages,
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
    let pages = state.pages_payload();
    state.broadcast(json!({
        "event": "AUTH_SUCCESS",
        "type": "AUTH_SUCCESS",
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
        "pages": pages,
    }));
    let st_bg = state.clone();
    tokio::spawn(async move {
        st_bg.auth.warm_caches().await;
        let exams = st_bg.auth.get_formatted_exams(false).await;
        sync_pages_availability(&st_bg, &exams);
    });
    Json(json!({
        "success": true,
        "message": message,
        "student_name": st.student_name,
        "student_no": st.student_no,
        "student_number": st.student_no,
        "settings": state.settings(),
        "pages": pages,
    }))
    .into_response()
}

async fn favicon_no_content() -> StatusCode {
    // Tarayıcı faviconu sormasın; 404 konsol hatası üretmesin.
    StatusCode::NO_CONTENT
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return forbidden_response();
    }
    ws.on_upgrade(move |socket| bridge_ws(socket, state))
}

async fn bridge_ws(socket: WebSocket, state: Arc<AppState>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.bridge_tx.subscribe();

    let init = state.status_init_payload();
    let settings = state.settings_sync_payload();
    let health = state.health_sync_payload();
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
    let _ = sender
        .send(Message::Text(health.to_string().into()))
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
                                if let Some(p) = new_page {
                                    if (1..=5).contains(&p) {
                                        let _rw = state.settings_write_lock();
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
