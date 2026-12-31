use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tower_http::services::ServeDir;

use super::config::{
    apply_placeholders, basepath_js, env_json, positions_from_index, positions_js, MM_VERSION,
};
use super::socketio::{self, SocketIoState};
use crate::state::AppState;

pub struct MirrorState {
    pub app: Arc<AppState>,
    pub io: Arc<SocketIoState>,
    pub mm_dir: PathBuf,
    pub config: Value,
    pub index_html: String,
    pub positions: Vec<String>,
}

pub fn router(app: Arc<AppState>, io: Arc<SocketIoState>) -> Router {
    let mm_dir = app.cfg.mm_dir.clone();
    let config = super::config::load_mm_config(&mm_dir);
    let index_html = fs::read_to_string(mm_dir.join("index.html"))
        .map(|s| apply_placeholders(&s))
        .unwrap_or_else(|_| apply_placeholders("<h1>MagicMirror index.html missing</h1>"));
    let positions = positions_from_index(&index_html);

    let state = Arc::new(MirrorState {
        app,
        io: io.clone(),
        mm_dir: mm_dir.clone(),
        config,
        index_html,
        positions,
    });

    Router::new()
        .route("/", get(index))
        .route("/config", get(config_json))
        .route("/config/", get(config_json))
        .route("/config/config.js", get(config_file_error_js))
        .route("/config/config.env", get(config_file_error_env))
        .route("/config/basepath.js", get(basepath))
        .route("/env", get(env))
        .route("/version", get(version))
        .route("/startup", get(startup))
        .route("/js/positions.js", get(positions_js_handler))
        .route("/socket.io/socket.io.esm.min.js", get(socket_esm))
        .route("/reload", axum::routing::post(reload))
        .route("/cors", get(cors_disabled))
        .with_state(state.clone())
        .merge(socketio::router(io))
        .fallback_service(ServeDir::new(mm_dir))
}

async fn index(State(state): State<Arc<MirrorState>>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        state.index_html.clone(),
    )
        .into_response()
}

async fn config_json(State(state): State<Arc<MirrorState>>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        serde_json::to_string(&state.config).unwrap_or_else(|_| "{}".into()),
    )
        .into_response()
}

async fn env(State(state): State<Arc<MirrorState>>) -> Json<Value> {
    Json(env_json(&state.config))
}

async fn version() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        MM_VERSION,
    )
        .into_response()
}

async fn startup(State(state): State<Arc<MirrorState>>) -> Json<Value> {
    Json(Value::String(
        state
            .app
            .started_at
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    ))
}

async fn basepath(State(state): State<Arc<MirrorState>>) -> Response {
    let base = state
        .config
        .get("basePath")
        .and_then(Value::as_str)
        .unwrap_or("/");
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        basepath_js(base),
    )
        .into_response()
}

async fn positions_js_handler(State(state): State<Arc<MirrorState>>) -> Response {
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        positions_js(&state.positions),
    )
        .into_response()
}

async fn socket_esm(State(state): State<Arc<MirrorState>>) -> Response {
    let path = state
        .mm_dir
        .join("vendor/socket.io/client-dist/socket.io.esm.min.js");
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            )],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "socket.io.esm.min.js missing").into_response(),
    }
}

async fn reload(State(state): State<Arc<MirrorState>>) -> Response {
    state.io.broadcast_root("RELOAD", json!(null));
    (StatusCode::OK, "OK").into_response()
}

async fn cors_disabled() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"error":"CORS proxy is disabled"})),
    )
        .into_response()
}

async fn config_file_error_js() -> Response {
    config_file_error("config.js")
}

async fn config_file_error_env() -> Response {
    config_file_error("config.env")
}

fn config_file_error(name: &str) -> Response {
    let body = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Cannot GET /config/{name}</pre>\n</body>\n</html>"
    );
    (StatusCode::NOT_FOUND, body).into_response()
}
