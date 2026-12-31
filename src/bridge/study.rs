use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};

use super::server::is_authorized;
use crate::state::AppState;

#[derive(Debug, Clone, serde::Deserialize)]
struct KeyEntry {
    correct: String,
    #[serde(default)]
    test: String,
    #[serde(default)]
    module: String,
    #[serde(default)]
    axis: String,
    #[serde(default)]
    axis_order: i64,
}

#[derive(Default)]
struct AxisAccum {
    order: i64,
    total: u64,
    correct: u64,
}

#[derive(Default)]
struct ModuleAccum {
    total: u64,
    correct: u64,
    wrong: u64,
    review_count: u64,
    axes: HashMap<String, AxisAccum>,
}

#[derive(Default)]
struct TestAccum {
    answered: u64,
    correct: u64,
    wrong: u64,
    answers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResetScope {
    All,
    Module(String),
    Test(String),
}

impl ResetScope {
    fn as_str(&self) -> &'static str {
        match self {
            ResetScope::All => "all",
            ResetScope::Module(_) => "module",
            ResetScope::Test(_) => "test",
        }
    }
}

pub async fn page(State(state): State<Arc<AppState>>) -> Response {
    let path = state.cfg.bridge_assets.join("study.html");
    match tokio::fs::read_to_string(path).await {
        Ok(html) => ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn valid_prefixed_digits(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn valid_note(id: &str) -> bool {
    valid_prefixed_digits(id, "note-")
}

pub fn valid_ref(id: &str) -> bool {
    valid_prefixed_digits(id, "ref-")
}

pub fn valid_test_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn valid_module_id(id: &str) -> bool {
    valid_test_id(id)
}

pub fn valid_media_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name.contains('/') || name.contains('\\') || name.contains("..") {
        return false;
    }
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && matches!(ext, "webp" | "png" | "jpg" | "jpeg" | "gif" | "svg")
}

fn media_content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("webp") => "image/webp",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

pub async fn media_content(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(name): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&query), None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !valid_media_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(state.cfg.data_path(&format!("study/media/{name}"))).await {
        Ok(body) => (
            [
                (header::CONTENT_TYPE, media_content_type(&name)),
                (header::CACHE_CONTROL, "public, max-age=86400"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn load_answer_key(path: &std::path::Path) -> HashMap<String, KeyEntry> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub async fn content(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&query), None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(id.as_str(), "catalog" | "quiz" | "modules") && !valid_note(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(state.cfg.data_path(&format!("study/{id}.json"))).await {
        Ok(body) => (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn ref_content(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&query), None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !valid_ref(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(state.cfg.data_path(&format!("study/refs/{id}.json"))).await {
        Ok(body) => (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn test_content(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&query), None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !valid_test_id(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(state.cfg.data_path(&format!("study/tests/{id}.json"))).await {
        Ok(body) => (
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn load_review_questions(
    db_path: &std::path::Path,
    key_path: &std::path::Path,
    tests_dir: &std::path::Path,
    module_filter: Option<&str>,
) -> anyhow::Result<Vec<serde_json::Value>> {
    let db = open_history(db_path)?;
    let mut stmt = db.prepare("SELECT rowid, question, correct FROM answers ORDER BY rowid ASC")?;
    let mut latest: HashMap<String, (i64, bool)> = HashMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? != 0))
    })?;
    for row in rows {
        let (rowid, qid, is_correct) = row?;
        latest.insert(qid, (rowid, is_correct));
    }
    let mut wrong: Vec<(i64, String)> = latest
        .into_iter()
        .filter_map(|(qid, (rowid, ok))| (!ok).then_some((rowid, qid)))
        .collect();
    if wrong.is_empty() {
        return Ok(Vec::new());
    }
    wrong.sort_unstable_by(|a, b| b.0.cmp(&a.0));

    let key_map = load_answer_key(key_path);
    let mut needed_tests: HashSet<String> = HashSet::new();
    let mut filtered_ids: Vec<String> = Vec::with_capacity(wrong.len());
    for (_, qid) in wrong {
        let Some(entry) = key_map.get(&qid) else {
            continue;
        };
        if let Some(mod_id) = module_filter {
            if entry.module != mod_id {
                continue;
            }
        }
        if valid_test_id(&entry.test) {
            needed_tests.insert(entry.test.clone());
            filtered_ids.push(qid);
        }
    }
    if filtered_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut by_id: HashMap<String, serde_json::Value> = HashMap::new();
    for test_id in needed_tests {
        let path = tests_dir.join(format!("{test_id}.json"));
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(items) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) {
                for item in items {
                    if let Some(id) = item["id"].as_str() {
                        by_id.insert(id.to_string(), item);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for qid in filtered_ids {
        if let Some(q) = by_id.remove(&qid) {
            out.push(q);
        }
    }
    Ok(out)
}

pub async fn review_questions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), Some(&query), None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let module_filter = match query.get("module").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(m) if !valid_module_id(m) => return StatusCode::BAD_REQUEST.into_response(),
        Some(m) => Some(m.to_string()),
        None => None,
    };
    let db_path = state.cfg.data_path("study-history.sqlite3");
    let key_path = state.cfg.data_path("study/answer-key.json");
    let tests_dir = state.cfg.data_path("study/tests");
    let result = tokio::task::spawn_blocking(move || {
        load_review_questions(&db_path, &key_path, &tests_dir, module_filter.as_deref())
    })
    .await;
    match result {
        Ok(Ok(items)) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(items)).into_response(),
        _ => ([(header::CACHE_CONTROL, "no-store")], axum::Json(serde_json::json!([]))).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct Answer {
    attempt: String,
    question: String,
    choice: String,
    elapsed_ms: u32,
}

fn open_history(path: &std::path::Path) -> rusqlite::Result<rusqlite::Connection> {
    let db = rusqlite::Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS answers (
        attempt TEXT PRIMARY KEY, question TEXT NOT NULL, choice TEXT NOT NULL,
        correct INTEGER NOT NULL, elapsed_ms INTEGER NOT NULL,
        answered_at INTEGER NOT NULL DEFAULT (unixepoch())
    )",
    )?;
    Ok(db)
}

fn record_answer(
    db_path: &std::path::Path,
    key_path: &std::path::Path,
    bank_path: &std::path::Path,
    answer: &Answer,
) -> anyhow::Result<bool> {
    let mut correct_opt: Option<String> = None;
    let key_map = load_answer_key(key_path);
    if let Some(entry) = key_map.get(&answer.question) {
        correct_opt = Some(entry.correct.clone());
    }
    if correct_opt.is_none() && bank_path.exists() {
        let questions: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(bank_path)?)?;
        if let Some(question) = questions.iter().find(|q| q["id"] == answer.question) {
            if question["options"][&answer.choice].is_string() {
                correct_opt = question["correct_option"].as_str().map(str::to_string);
            }
        }
    }
    let Some(expected) = correct_opt else {
        return Ok(false);
    };
    let correct = expected == answer.choice;
    open_history(db_path)?.execute(
        "INSERT INTO answers (attempt,question,choice,correct,elapsed_ms)
         VALUES (?1,?2,?3,?4,?5) ON CONFLICT(attempt) DO NOTHING",
        rusqlite::params![
            answer.attempt,
            answer.question,
            answer.choice,
            correct,
            answer.elapsed_ms
        ],
    )?;
    Ok(true)
}

pub async fn answer(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    axum::Json(answer): axum::Json<Answer>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if uuid::Uuid::parse_str(&answer.attempt).is_err()
        || answer.question.len() > 80
        || !matches!(answer.choice.as_str(), "A" | "B" | "C" | "D" | "E")
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = state.cfg.data_path("study-history.sqlite3");
    let key_path = state.cfg.data_path("study/answer-key.json");
    let bank = state.cfg.data_path("study/quiz.json");
    let stored = tokio::task::spawn_blocking(move || record_answer(&path, &key_path, &bank, &answer)).await;
    match stored {
        Ok(Ok(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(false)) => StatusCode::NOT_FOUND.into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn compute_history(
    db_path: &std::path::Path,
    key_path: &std::path::Path,
) -> anyhow::Result<serde_json::Value> {
    let key_map = load_answer_key(key_path);
    let mut modules: BTreeMap<String, ModuleAccum> = BTreeMap::new();
    let mut test_totals: HashMap<String, u64> = HashMap::new();
    for entry in key_map.values() {
        if !entry.test.is_empty() {
            *test_totals.entry(entry.test.clone()).or_insert(0) += 1;
        }
        if entry.module.is_empty() || entry.axis.is_empty() {
            continue;
        }
        let mod_acc = modules.entry(entry.module.clone()).or_default();
        let axis_acc = mod_acc.axes.entry(entry.axis.clone()).or_default();
        axis_acc.order = entry.axis_order;
    }

    let db = open_history(db_path)?;
    let mut stmt = db.prepare(
        "SELECT rowid, question, choice, correct, elapsed_ms FROM answers ORDER BY rowid ASC",
    )?;
    let mut total_attempts: u64 = 0;
    let mut elapsed_total: u64 = 0;
    let mut latest: HashMap<String, (i64, String, bool)> = HashMap::new();

    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)? != 0,
            r.get::<_, u64>(4)?,
        ))
    })?;

    for row in rows {
        let (rowid, question, choice, is_correct, elapsed_ms) = row?;
        total_attempts += 1;
        elapsed_total += elapsed_ms;
        latest.insert(question, (rowid, choice, is_correct));
    }

    let mut unique_total: u64 = 0;
    let mut unique_correct: u64 = 0;
    let mut wrong_latest: Vec<(i64, String)> = Vec::new();
    let mut tests_acc: BTreeMap<String, TestAccum> = BTreeMap::new();

    for (qid, (rowid, choice, is_correct)) in latest {
        unique_total += 1;
        if is_correct {
            unique_correct += 1;
        } else {
            wrong_latest.push((rowid, qid.clone()));
        }
        if let Some(meta) = key_map.get(&qid) {
            if !meta.module.is_empty() {
                let mod_acc = modules.entry(meta.module.clone()).or_default();
                mod_acc.total += 1;
                if is_correct {
                    mod_acc.correct += 1;
                } else {
                    mod_acc.wrong += 1;
                    mod_acc.review_count += 1;
                }
                if !meta.axis.is_empty() {
                    let axis_acc = mod_acc.axes.entry(meta.axis.clone()).or_default();
                    axis_acc.order = meta.axis_order;
                    axis_acc.total += 1;
                    if is_correct {
                        axis_acc.correct += 1;
                    }
                }
            }
            if !meta.test.is_empty() {
                let test_acc = tests_acc.entry(meta.test.clone()).or_default();
                test_acc.answered += 1;
                if is_correct {
                    test_acc.correct += 1;
                } else {
                    test_acc.wrong += 1;
                }
                test_acc.answers.insert(qid, choice);
            }
        }
    }

    wrong_latest.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let review: Vec<String> = wrong_latest.into_iter().map(|(_, qid)| qid).collect();

    let mut modules_json = serde_json::Map::with_capacity(modules.len());
    for (mod_id, acc) in modules {
        let mut axes_vec: Vec<(i64, String, u64, u64)> = acc
            .axes
            .into_iter()
            .map(|(label, a)| (a.order, label, a.total, a.correct))
            .collect();
        axes_vec.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let axes_json: Vec<serde_json::Value> = axes_vec
            .into_iter()
            .map(|(order, label, ax_total, ax_correct)| {
                let pct = if ax_total == 0 {
                    0
                } else {
                    ((ax_correct as f64 * 100.0) / ax_total as f64).round() as u64
                };
                serde_json::json!({
                    "label": label,
                    "order": order,
                    "total": ax_total,
                    "correct": ax_correct,
                    "pct": pct
                })
            })
            .collect();
        modules_json.insert(
            mod_id,
            serde_json::json!({
                "total": acc.total,
                "correct": acc.correct,
                "wrong": acc.wrong,
                "review_count": acc.review_count,
                "axes": axes_json
            }),
        );
    }

    let mut tests_json = serde_json::Map::with_capacity(tests_acc.len());
    for (test_id, acc) in tests_acc {
        let test_total = test_totals.get(&test_id).copied().unwrap_or(acc.answered);
        tests_json.insert(
            test_id,
            serde_json::json!({
                "total": test_total,
                "answered": acc.answered,
                "correct": acc.correct,
                "wrong": acc.wrong,
                "answers": acc.answers
            }),
        );
    }

    Ok(serde_json::json!({
        "total": unique_total,
        "total_attempts": total_attempts,
        "correct": unique_correct,
        "elapsed_ms": elapsed_total,
        "review": review,
        "modules": modules_json,
        "tests": tests_json
    }))
}

pub async fn history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    if !is_authorized(&state, &headers, Some(addr), None, None) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = state.cfg.data_path("study-history.sqlite3");
    let key_path = state.cfg.data_path("study/answer-key.json");
    let history = tokio::task::spawn_blocking(move || compute_history(&path, &key_path)).await;
    match history {
        Ok(Ok(value)) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(value)).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn reset_answers(
    db_path: &std::path::Path,
    key_path: &std::path::Path,
    scope: &ResetScope,
) -> anyhow::Result<usize> {
    let mut db = open_history(db_path)?;
    let target_ids: Vec<String> = match scope {
        ResetScope::All => {
            let deleted = db.execute("DELETE FROM answers", [])?;
            return Ok(deleted);
        }
        ResetScope::Module(mod_id) => load_answer_key(key_path)
            .into_iter()
            .filter_map(|(qid, entry)| (entry.module == *mod_id).then_some(qid))
            .collect(),
        ResetScope::Test(test_id) => load_answer_key(key_path)
            .into_iter()
            .filter_map(|(qid, entry)| (entry.test == *test_id).then_some(qid))
            .collect(),
    };
    if target_ids.is_empty() {
        return Ok(0);
    }
    let tx = db.transaction()?;
    let mut deleted = 0usize;
    {
        let mut stmt = tx.prepare("DELETE FROM answers WHERE question = ?1")?;
        for qid in target_ids {
            deleted += stmt.execute(rusqlite::params![qid])?;
        }
    }
    tx.commit()?;
    Ok(deleted)
}

pub async fn reset_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let body_json: Option<serde_json::Value> = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => Some(v),
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        }
    };
    if !is_authorized(&state, &headers, Some(addr), Some(&query), body_json.as_ref()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let test_filter = body_json
        .as_ref()
        .and_then(|v| v.get("test"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let module_filter = body_json
        .as_ref()
        .and_then(|v| v.get("module"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let scope = match (test_filter, module_filter) {
        (Some(_), Some(_)) => return StatusCode::BAD_REQUEST.into_response(),
        (Some(t), None) if !valid_test_id(t) => return StatusCode::BAD_REQUEST.into_response(),
        (Some(t), None) => ResetScope::Test(t.to_string()),
        (None, Some(m)) if !valid_module_id(m) => return StatusCode::BAD_REQUEST.into_response(),
        (None, Some(m)) => ResetScope::Module(m.to_string()),
        (None, None) => ResetScope::All,
    };
    let scope_name = scope.as_str();
    let db_path = state.cfg.data_path("study-history.sqlite3");
    let key_path = state.cfg.data_path("study/answer-key.json");
    let result = tokio::task::spawn_blocking(move || {
        reset_answers(&db_path, &key_path, &scope)
    })
    .await;
    match result {
        Ok(Ok(deleted)) => (
            [(header::CACHE_CONTROL, "no-store")],
            axum::Json(serde_json::json!({ "ok": true, "deleted": deleted, "scope": scope_name })),
        )
            .into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("deu-study-test-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        dir
    }

    #[test]
    fn history_review_and_reset_per_module() {
        let dir = temp_dir("flow");
        let db_path = dir.join("study-history.sqlite3");
        let key_path = dir.join("answer-key.json");
        let bank_path = dir.join("quiz.json");
        let tests_dir = dir.join("tests");

        let answer_key = serde_json::json!({
            "q1": { "correct": "A", "test": "hukuk__1", "module": "hukuk", "axis": "H1", "axis_order": 1 },
            "q2": { "correct": "B", "test": "hukuk__1", "module": "hukuk", "axis": "H1", "axis_order": 1 },
            "q3": { "correct": "C", "test": "hukuk__vize", "module": "hukuk", "axis": "Vize", "axis_order": 100 },
            "q4": { "correct": "D", "test": "donanim__pdf1", "module": "bilgisayar-donanimi", "axis": "PDF 1", "axis_order": 1 },
            "q5": { "correct": "E", "test": "donanim__pdf2", "module": "bilgisayar-donanimi", "axis": "PDF 2", "axis_order": 2 }
        });
        std::fs::write(&key_path, serde_json::to_vec(&answer_key).unwrap()).unwrap();
        std::fs::write(
            tests_dir.join("hukuk__1.json"),
            serde_json::to_vec(&serde_json::json!([
                { "id": "q1", "question": "Q1" },
                { "id": "q2", "question": "Q2" }
            ]))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            tests_dir.join("donanim__pdf1.json"),
            serde_json::to_vec(&serde_json::json!([
                { "id": "q4", "question": "Q4" }
            ]))
            .unwrap(),
        )
        .unwrap();

        let answers = [
            ("q1", "A", 100),
            ("q2", "A", 200),
            ("q2", "B", 150),
            ("q2", "C", 180),
            ("q4", "A", 300),
        ];
        for (q, c, ms) in answers {
            let a = Answer {
                attempt: uuid::Uuid::new_v4().to_string(),
                question: q.to_string(),
                choice: c.to_string(),
                elapsed_ms: ms,
            };
            assert!(record_answer(&db_path, &key_path, &bank_path, &a).unwrap());
        }

        let hist = compute_history(&db_path, &key_path).unwrap();
        assert_eq!(hist["total"], 3);
        assert_eq!(hist["total_attempts"], 5);
        assert_eq!(hist["correct"], 1);
        assert_eq!(hist["elapsed_ms"], 930);
        assert_eq!(hist["review"], serde_json::json!(["q4", "q2"]));

        let hukuk = &hist["modules"]["hukuk"];
        assert_eq!(hukuk["total"], 2);
        assert_eq!(hukuk["correct"], 1);
        assert_eq!(hukuk["wrong"], 1);
        assert_eq!(hukuk["review_count"], 1);
        assert_eq!(
            hukuk["axes"],
            serde_json::json!([
                { "label": "H1", "order": 1, "total": 2, "correct": 1, "pct": 50 },
                { "label": "Vize", "order": 100, "total": 0, "correct": 0, "pct": 0 }
            ])
        );

        let donanim = &hist["modules"]["bilgisayar-donanimi"];
        assert_eq!(donanim["total"], 1);
        assert_eq!(donanim["correct"], 0);
        assert_eq!(donanim["wrong"], 1);
        assert_eq!(donanim["review_count"], 1);
        assert_eq!(
            donanim["axes"],
            serde_json::json!([
                { "label": "PDF 1", "order": 1, "total": 1, "correct": 0, "pct": 0 },
                { "label": "PDF 2", "order": 2, "total": 0, "correct": 0, "pct": 0 }
            ])
        );

        assert_eq!(
            hist["tests"]["hukuk__1"],
            serde_json::json!({
                "total": 2,
                "answered": 2,
                "correct": 1,
                "wrong": 1,
                "answers": { "q1": "A", "q2": "C" }
            })
        );
        assert_eq!(
            hist["tests"]["donanim__pdf1"],
            serde_json::json!({
                "total": 1,
                "answered": 1,
                "correct": 0,
                "wrong": 1,
                "answers": { "q4": "A" }
            })
        );
        assert!(hist["tests"].get("hukuk__vize").is_none());

        let all_review = load_review_questions(&db_path, &key_path, &tests_dir, None).unwrap();
        assert_eq!(all_review.len(), 2);
        assert_eq!(all_review[0]["id"], "q4");
        assert_eq!(all_review[1]["id"], "q2");

        let hukuk_review = load_review_questions(&db_path, &key_path, &tests_dir, Some("hukuk")).unwrap();
        assert_eq!(hukuk_review.len(), 1);
        assert_eq!(hukuk_review[0]["id"], "q2");

        let donanim_review = load_review_questions(&db_path, &key_path, &tests_dir, Some("bilgisayar-donanimi")).unwrap();
        assert_eq!(donanim_review.len(), 1);
        assert_eq!(donanim_review[0]["id"], "q4");

        let deleted_hukuk = reset_answers(&db_path, &key_path, &ResetScope::Module("hukuk".into())).unwrap();
        assert_eq!(deleted_hukuk, 4);

        let after_partial = compute_history(&db_path, &key_path).unwrap();
        assert_eq!(after_partial["total"], 1);
        assert_eq!(after_partial["total_attempts"], 1);
        assert_eq!(after_partial["review"], serde_json::json!(["q4"]));
        assert_eq!(after_partial["modules"]["hukuk"]["total"], 0);
        assert_eq!(after_partial["modules"]["hukuk"]["review_count"], 0);
        assert_eq!(after_partial["modules"]["bilgisayar-donanimi"]["total"], 1);
        assert!(after_partial["tests"].get("hukuk__1").is_none());
        assert!(after_partial["tests"].get("donanim__pdf1").is_some());

        let deleted_all = reset_answers(&db_path, &key_path, &ResetScope::All).unwrap();
        assert_eq!(deleted_all, 1);

        let after_full = compute_history(&db_path, &key_path).unwrap();
        assert_eq!(after_full["total"], 0);
        assert_eq!(after_full["total_attempts"], 0);
        assert_eq!(after_full["correct"], 0);
        assert_eq!(after_full["elapsed_ms"], 0);
        assert_eq!(after_full["review"], serde_json::json!([]));
        assert_eq!(after_full["tests"], serde_json::json!({}));
        assert_eq!(after_full["modules"]["bilgisayar-donanimi"]["axes"].as_array().unwrap().len(), 2);
        assert_eq!(after_full["modules"]["hukuk"]["axes"].as_array().unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_tracks_per_test_resume_and_latest_only() {
        let dir = temp_dir("resume");
        let db_path = dir.join("study-history.sqlite3");
        let key_path = dir.join("answer-key.json");
        let bank_path = dir.join("quiz.json");

        let answer_key = serde_json::json!({
            "q1": { "correct": "B", "test": "mod1__t1", "module": "mod1", "axis": "A1", "axis_order": 1 },
            "q2": { "correct": "C", "test": "mod1__t1", "module": "mod1", "axis": "A1", "axis_order": 1 }
        });
        std::fs::write(&key_path, serde_json::to_vec(&answer_key).unwrap()).unwrap();

        let attempts = [("q1", "A", 120), ("q1", "B", 80)];
        for (q, c, ms) in attempts {
            let a = Answer {
                attempt: uuid::Uuid::new_v4().to_string(),
                question: q.to_string(),
                choice: c.to_string(),
                elapsed_ms: ms,
            };
            assert!(record_answer(&db_path, &key_path, &bank_path, &a).unwrap());
        }

        let hist = compute_history(&db_path, &key_path).unwrap();
        assert_eq!(hist["total"], 1);
        assert_eq!(hist["total_attempts"], 2);
        assert_eq!(hist["correct"], 1);
        assert_eq!(hist["elapsed_ms"], 200);
        assert_eq!(hist["review"], serde_json::json!([]));

        let mod1 = &hist["modules"]["mod1"];
        assert_eq!(mod1["total"], 1);
        assert_eq!(mod1["correct"], 1);
        assert_eq!(mod1["wrong"], 0);
        assert_eq!(mod1["review_count"], 0);
        assert_eq!(
            mod1["axes"],
            serde_json::json!([{ "label": "A1", "order": 1, "total": 1, "correct": 1, "pct": 100 }])
        );

        assert_eq!(
            hist["tests"]["mod1__t1"],
            serde_json::json!({
                "total": 2,
                "answered": 1,
                "correct": 1,
                "wrong": 0,
                "answers": { "q1": "B" }
            })
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_single_test_preserves_other_tests_and_modules() {
        let dir = temp_dir("reset-test");
        let db_path = dir.join("study-history.sqlite3");
        let key_path = dir.join("answer-key.json");
        let bank_path = dir.join("quiz.json");

        let answer_key = serde_json::json!({
            "a1": { "correct": "A", "test": "test_a", "module": "mod1", "axis": "X", "axis_order": 1 },
            "a2": { "correct": "B", "test": "test_a", "module": "mod1", "axis": "X", "axis_order": 1 },
            "b1": { "correct": "C", "test": "test_b", "module": "mod1", "axis": "Y", "axis_order": 2 },
            "c1": { "correct": "D", "test": "test_c", "module": "other_mod", "axis": "Z", "axis_order": 1 }
        });
        std::fs::write(&key_path, serde_json::to_vec(&answer_key).unwrap()).unwrap();

        let attempts = [
            ("a1", "A", 100),
            ("a1", "C", 110),
            ("a2", "B", 120),
            ("b1", "C", 130),
            ("c1", "A", 140),
        ];
        for (q, c, ms) in attempts {
            let a = Answer {
                attempt: uuid::Uuid::new_v4().to_string(),
                question: q.to_string(),
                choice: c.to_string(),
                elapsed_ms: ms,
            };
            assert!(record_answer(&db_path, &key_path, &bank_path, &a).unwrap());
        }

        let deleted = reset_answers(&db_path, &key_path, &ResetScope::Test("test_a".into())).unwrap();
        assert_eq!(deleted, 3);

        let after = compute_history(&db_path, &key_path).unwrap();
        assert_eq!(after["total"], 2);
        assert_eq!(after["total_attempts"], 2);
        assert_eq!(after["correct"], 1);
        assert_eq!(after["review"], serde_json::json!(["c1"]));
        assert!(after["tests"].get("test_a").is_none());
        assert_eq!(
            after["tests"]["test_b"],
            serde_json::json!({
                "total": 1,
                "answered": 1,
                "correct": 1,
                "wrong": 0,
                "answers": { "b1": "C" }
            })
        );
        assert_eq!(
            after["tests"]["test_c"],
            serde_json::json!({
                "total": 1,
                "answered": 1,
                "correct": 0,
                "wrong": 1,
                "answers": { "c1": "A" }
            })
        );
        assert_eq!(after["modules"]["mod1"]["total"], 1);
        assert_eq!(after["modules"]["mod1"]["correct"], 1);
        assert_eq!(after["modules"]["mod1"]["wrong"], 0);
        assert_eq!(after["modules"]["mod1"]["review_count"], 0);
        assert_eq!(after["modules"]["other_mod"]["total"], 1);
        assert_eq!(after["modules"]["other_mod"]["wrong"], 1);
        assert_eq!(after["modules"]["other_mod"]["review_count"], 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_module_id_checks() {
        assert!(valid_module_id("bilgisayar-donanimi"));
        assert!(valid_module_id("ybs3003_test-1"));
        assert!(!valid_module_id(""));
        assert!(!valid_module_id("../etc"));
        assert!(!valid_module_id("hukuk;drop"));
        assert!(!valid_module_id(&"a".repeat(97)));
    }

    #[test]
    fn valid_ref_checks() {
        assert!(valid_ref("ref-0"));
        assert!(valid_ref("ref-42"));
        assert!(valid_ref("ref-123456"));
        assert!(!valid_ref(""));
        assert!(!valid_ref("ref-"));
        assert!(!valid_ref("ref-1234567"));
        assert!(!valid_ref("ref-abc"));
        assert!(!valid_ref("ref-1.json"));
        assert!(!valid_ref("note-0"));
        assert!(!valid_ref("../ref-1"));
    }

    #[test]
    fn valid_media_name_checks() {
        assert!(valid_media_name("img-0.webp"));
        assert!(valid_media_name("img-15.svg"));
        assert!(valid_media_name("a_B-9.png"));
        assert!(valid_media_name("photo.jpg"));
        assert!(valid_media_name("photo.jpeg"));
        assert!(valid_media_name("anim.gif"));
        assert!(valid_media_name(&format!("{}.webp", "a".repeat(59))));
        assert!(!valid_media_name(&format!("{}.webp", "a".repeat(60))));
        assert!(!valid_media_name(""));
        assert!(!valid_media_name(".webp"));
        assert!(!valid_media_name("../img-0.webp"));
        assert!(!valid_media_name("sub/img-0.webp"));
        assert!(!valid_media_name("sub\\img-0.webp"));
        assert!(!valid_media_name("img..0.webp"));
        assert!(!valid_media_name("img.0.webp"));
        assert!(!valid_media_name("img-0.html"));
        assert!(!valid_media_name("img-0.WEBP"));
        assert!(!valid_media_name("img-0.webp?x=1"));
        assert!(!valid_media_name("img 0.png"));
    }
}
