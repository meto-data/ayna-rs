use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};


use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::state::AppState;

const KIOSK_SNAPSHOT_PATH: &str = "/tmp/ayna_kiosk_snapshot.png";

/// Önbellek ~6 sn: sık dokunmada ekran tekrar kazınmaz.
const CACHE_TTL: Duration = Duration::from_secs(6);
/// Yakalama bütçesi: donanım/yavaş compositor durumunda takılıp kalmaz.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct SnapshotState {
    generation: u64,
    cached: Option<(u32, Instant, Arc<Vec<u8>>)>,
}

pub struct SnapshotCache {
    inner: std::sync::Mutex<SnapshotState>,
    inflight: tokio::sync::Mutex<()>,
}

impl SnapshotCache {
    pub fn new() -> Self {
        Self {
            inner: std::sync::Mutex::new(SnapshotState::default()),
            inflight: tokio::sync::Mutex::new(()),
        }
    }

    /// Ayar değişince (tema, sayfa, parlaklık...) kare eskimiştir.
    pub fn invalidate(&self) {
        let mut state = self.inner.lock().unwrap();
        state.generation = state.generation.wrapping_add(1);
        state.cached = None;
    }

    pub async fn get_or_capture(&self, width: u32) -> anyhow::Result<Arc<Vec<u8>>> {
        self.get_or_capture_with(width, capture).await
    }

    async fn get_or_capture_with<F, Fut>(
        &self,
        width: u32,
        capture_frame: F,
    ) -> anyhow::Result<Arc<Vec<u8>>>
    where
        F: FnOnce(u32) -> Fut,
        Fut: Future<Output = anyhow::Result<Vec<u8>>>,
    {
        let width = width.clamp(240, 1080);
        if let Some((w, at, data)) = self.inner.lock().unwrap().cached.clone() {
            if w == width && at.elapsed() < CACHE_TTL {
                return Ok(data);
            }
        }
        // Tek-uçuş: paralel isteklerden yalnızca biri yakalar; diğerleri
        // kilidi alınca taze önbelleği okur (o da yoksa kendisi yakalar).
        let _guard = self.inflight.lock().await;
        if let Some((w, at, data)) = self.inner.lock().unwrap().cached.clone() {
            if w == width && at.elapsed() < CACHE_TTL {
                return Ok(data);
            }
        }
        let generation = self.inner.lock().unwrap().generation;
        let bytes = Arc::new(capture_frame(width).await?);
        let mut state = self.inner.lock().unwrap();
        if state.generation != generation {
            anyhow::bail!("Ayna ayarları yakalama sırasında değişti; önizlemeyi yeniden deneyin.");
        }
        state.cached = Some((width, Instant::now(), bytes.clone()));
        Ok(bytes)
    }
}


async fn capture(width: u32) -> anyhow::Result<Vec<u8>> {
    let future = capture_inner(width);
    match tokio::time::timeout(CAPTURE_TIMEOUT, future).await {
        Ok(res) => res,
        Err(_) => anyhow::bail!(
            "ekran yakalama zaman aşımı ({} sn)",
            CAPTURE_TIMEOUT.as_secs()
        ),
    }
}

fn resolve_kiosk_snapshot_path() -> std::path::PathBuf {
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
        let p = std::path::PathBuf::from(rt.trim());
        if !rt.trim().is_empty() && p.is_dir() {
            return p.join("ayna_kiosk_snapshot.png");
        }
    }
    std::path::PathBuf::from(KIOSK_SNAPSHOT_PATH)
}

async fn capture_kiosk_via_signal() -> Option<Vec<u8>> {
    use tokio::process::Command;

    let out = Command::new("pgrep")
        .args(["-x", "ayna-kiosk"])
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let pid = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    if pid.is_empty() {
        return None;
    }

    let snap_path = resolve_kiosk_snapshot_path();
    let _ = tokio::fs::remove_file(&snap_path).await;

    let status = Command::new("kill")
        .args(["-USR1", &pid])
        .kill_on_drop(true)
        .status()
        .await
        .ok()?;
    if !status.success() {
        return None;
    }

    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2200) {
        if let Ok(bytes) = tokio::fs::read(&snap_path).await {
            if bytes.len() > 128 {
                let _ = tokio::fs::remove_file(&snap_path).await;
                return Some(bytes);
            }
        }
        tokio::time::sleep(Duration::from_millis(45)).await;
    }
    None
}

fn encode_preview(raw: &[u8], width: u32) -> anyhow::Result<Vec<u8>> {
    use image::{ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder};
    let mut reader = ImageReader::with_format(std::io::Cursor::new(raw), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let frame = reader.decode()?;
    let scaled = if frame.width() > width {
        frame.thumbnail(width, frame.height())
    } else {
        frame
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 78).encode_image(&scaled.into_rgb8())?;
    Ok(out)
}

async fn capture_inner(width: u32) -> anyhow::Result<Vec<u8>> {
    let raw = capture_kiosk_via_signal().await
        .ok_or_else(|| anyhow::anyhow!("Kiosk karesi alınamadı"))?;
    tokio::task::spawn_blocking(move || encode_preview(&raw, width)).await?
}

/// GET /api/preview/snapshot?token=…&w=720
///
/// Kare yanındadır kişisel tüm akademik veri — kamuya açık tünel yüzünden
/// yalnızca geçerli oturum token'ı ile servis edilir; kiosk/oturum yoksa
/// 503 döner, panel dürüstçe "önizleme yok" gösterir.
pub async fn api_preview_snapshot(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !crate::bridge::server::is_authorized(&state, &headers, Some(addr), Some(&q), None) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"detail": "Geçersiz veya süresi dolmuş token."})),
        )
            .into_response();
    }
    if *state.sleeping.borrow() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let width = q
        .get("w")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(720);
    match state.snapshot.get_or_capture(width).await {
        Ok(jpeg) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (header::CACHE_CONTROL, "no-store, max-age=0"),
            ],
            jpeg.as_ref().clone(),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            axum::Json(json!({
                "detail": "Ayna önizlemesi alınamadı (kiosk veya görüntü oturumu kapalı).",
                "error": e.to_string(),
            })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_preserves_aspect_ratio_and_rejects_bad_input() {
        let mut raw = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(640, 360).write_to(&mut raw, image::ImageFormat::Png).unwrap();
        for (width, expected) in [(320, 320), (720, 640)] {
            let jpeg = encode_preview(raw.get_ref(), width).unwrap();
            assert_eq!(image::guess_format(&jpeg).unwrap(), image::ImageFormat::Jpeg);
            let img = image::load_from_memory(&jpeg).unwrap();
            assert_eq!((img.width(), img.height()), (expected, expected * 9 / 16));
        }
        assert!(encode_preview(b"broken", 720).is_err());
    }

    #[tokio::test]
    async fn invalidation_during_capture_discards_old_frame() {
        let cache = SnapshotCache::new();
        let result = cache
            .get_or_capture_with(720, |_| async {
                cache.invalidate();
                Ok(vec![1])
            })
            .await;
        assert!(result.is_err());
        assert!(cache.inner.lock().unwrap().cached.is_none());
        let fresh = cache
            .get_or_capture_with(720, |_| async { Ok(vec![2]) })
            .await
            .unwrap();
        assert_eq!(*fresh, vec![2]);
    }

    #[tokio::test]
    async fn normalized_width_reuses_cache_and_invalidation_refreshes_it() {
        let cache = SnapshotCache::new();
        cache
            .get_or_capture_with(2000, |w| async move {
                assert_eq!(w, 1080);
                Ok(vec![1])
            })
            .await
            .unwrap();
        let hit = cache
            .get_or_capture_with(1080, |_| async {
                panic!("normalized width must hit cache");
            })
            .await
            .unwrap();
        assert_eq!(*hit, vec![1]);
        cache.invalidate();
        let fresh = cache
            .get_or_capture_with(1080, |_| async { Ok(vec![2]) })
            .await
            .unwrap();
        assert_eq!(*fresh, vec![2]);
    }

    #[tokio::test]
    async fn failed_capture_can_be_retried() {
        let cache = SnapshotCache::new();
        assert!(cache
            .get_or_capture_with(720, |_| async { anyhow::bail!("capture failed") })
            .await
            .is_err());
        assert!(cache
            .get_or_capture_with(720, |_| async { Ok(vec![1]) })
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn concurrent_requests_share_one_capture() {
        let cache = SnapshotCache::new();
        let first = cache.get_or_capture_with(720, |_| async {
            tokio::task::yield_now().await;
            Ok(vec![1])
        });
        let second = cache.get_or_capture_with(720, |_| async {
            panic!("second request must reuse first frame");
        });
        let (a, b) = tokio::join!(first, second);
        assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
    }
}
