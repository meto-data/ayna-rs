//! Ayna önizlemesi — kioskun tam ekran çıktısının gerçek karesi.
//!
//! Mobil paneldeki mock önizleme aynadan sapıyordu; artık panel aynanın
//! birebir fotoğrafını görür. Yakalama `grim` (Wayland) veya `import`
//! (X11) ile yapılır, ImageMagick `magick` ile telefona uygun boyuta
//! küçültülür. Bellek içi ~6 sn tek-uçuş önbelleği: art arda gelen
//! istekler ekranı tekrar çekmez; ayar değişimi (SETTINGS_SYNC)
//! önbelleği düşürür.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::state::AppState;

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

/// Ekranı yakalar: Wayland'da grim, X11'de import; magick ile ölçekler.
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

async fn capture_inner(width: u32) -> anyhow::Result<Vec<u8>> {
    let width = width.clamp(240, 1080);
    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let x11 = std::env::var("DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if !wayland && !x11 {
        anyhow::bail!("görüntü oturumu yok (Wayland/X11 bulunamadı)");
    }

    use tokio::process::Command;

    // 1) Ham kareyi PNG olarak akıt.
    let mut raw = if wayland {
        let mut c = Command::new("grim")
            .args(["-t", "png", "-"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut out = Vec::with_capacity(1 << 21);
        c.stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("grim stdout alınamadı"))?
            .read_to_end(&mut out)
            .await?;
        let _ = c.wait().await;
        out
    } else {
        let mut c = Command::new("import")
            .args(["-window", "root", "png:-"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut out = Vec::with_capacity(1 << 21);
        c.stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("import stdout alınamadı"))?
            .read_to_end(&mut out)
            .await?;
        let _ = c.wait().await;
        out
    };
    if raw.is_empty() {
        anyhow::bail!("ekran yakalama boş döndü (kiosk/oturum kapalı olabilir)");
    }

    // 2) Ölçekle ve JPEG'e çevir (ffmpeg yerine tek magick çağrısı).
    let mut magick = Command::new("magick")
        .arg("png:-")
        .arg("-strip")
        .arg("-resize")
        .arg(format!("{width}x>"))
        .args(["-quality", "78", "jpg:-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = magick
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("magick stdin alınamadı"))?;
    // Küçük yazma yarışlarını tolere et: kısa süreli pipe dolu olabilir.
    if let Err(e) = stdin.write_all(&mut raw).await {
        // magick erken çıkarsa (ör. geçersiz png) yazma hatası olur,
        // sonucu stdout'tan okumadan anlamlı hata veremeyiz; devam.
        tracing::debug!("magick stdin yazma hatası: {e}");
    }
    drop(stdin);
    let mut jpeg = Vec::with_capacity(1 << 16);
    magick
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("magick stdout alınamadı"))?
        .read_to_end(&mut jpeg)
        .await?;
    let status = magick.wait().await?;
    if !status.success() || jpeg.is_empty() {
        anyhow::bail!("magick ölçekleme başarısız (kod {status})");
    }
    Ok(jpeg)
}

/// GET /api/preview/snapshot?token=…&w=720
///
/// Kare yanındadır kişisel tüm akademik veri — kamuya açık tünel yüzünden
/// yalnızca geçerli oturum token'ı ile servis edilir; kiosk/oturum yoksa
/// 503 döner, panel dürüstçe "önizleme yok" gösterir.
pub async fn api_preview_snapshot(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let token = q.get("token").cloned().unwrap_or_default();
    if !state.auth.is_token_valid(&token) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"detail": "Geçersiz veya süresi dolmuş token."})),
        )
            .into_response();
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
