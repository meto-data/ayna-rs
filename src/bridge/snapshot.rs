//! Ayna önizlemesi — yalnızca `ayna-kiosk` penceresinin gerçek karesi.
//!
//! Öncelikli olarak `ayna-kiosk`'a `SIGUSR1` gönderip WebKitWebView'un kendi
//! iç karesini (`/tmp/ayna_kiosk_snapshot.png`) alır; böylece kullanıcı tarayıcı
//! veya başka bir çalışma alanındayken asla tarayıcı ekranını sızdırmaz.
//! Yalnızca kiosk penceresi gerçekten odakta/görünürken compositor yakalamasına
//! (`xdotool`/`import` veya Hyprland+`grim`) düşer.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
                return Some(bytes);
            }
        }
        tokio::time::sleep(Duration::from_millis(45)).await;
    }
    None
}

async fn hyprland_kiosk_foreground_monitor() -> Option<(bool, Option<String>)> {
    use tokio::process::Command;
    if std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .map(|v| v.is_empty())
        .unwrap_or(true)
    {
        return None;
    }
    let out = Command::new("hyprctl")
        .args(["activewindow", "-j"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return Some((false, None));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let cls = v.get("class").and_then(|x| x.as_str()).unwrap_or("");
    let is_kiosk = cls == "ayna-kiosk";
    if !is_kiosk {
        return Some((false, None));
    }
    let mon_id = v.get("monitor").and_then(|x| x.as_i64());
    let mon_name = if let Some(id) = mon_id {
        let m_out = Command::new("hyprctl")
            .args(["monitors", "-j"])
            .output()
            .await
            .ok();
        m_out.and_then(|mo| {
            let arr: serde_json::Value = serde_json::from_slice(&mo.stdout).ok()?;
            arr.as_array()?
                .iter()
                .find(|m| m.get("id").and_then(|x| x.as_i64()) == Some(id))
                .and_then(|m| m.get("name").and_then(|x| x.as_str()).map(|s| s.to_string()))
        })
    } else {
        None
    };
    Some((true, mon_name))
}

async fn capture_inner(width: u32) -> anyhow::Result<Vec<u8>> {
    let width = width.clamp(240, 1080);
    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let x11 = std::env::var("DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);

    use tokio::process::Command;

    // 1) Öncelik: ayna-kiosk WebView'una doğrudan SIGUSR1 ile kare çektir
    //    (pencere arka planda veya başka çalışma alanında olsa bile çalışır,
    //    asla kullanıcının tarayıcısını çekmez).
    let raw = if let Some(bytes) = capture_kiosk_via_signal().await {
        bytes
    } else if wayland {
        if let Some((is_kiosk, mon_name)) = hyprland_kiosk_foreground_monitor().await {
            if !is_kiosk {
                anyhow::bail!(
                    "Kiosk penceresi arka planda veya başka çalışma alanında (tarayıcı görüntüsü gizlilik gereği çekilmedi)"
                );
            }
            let mut cmd = Command::new("grim");
            if let Some(m) = mon_name {
                cmd.args(["-o", &m]);
            }
            let mut c = cmd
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
            // Saf kiosk Wayland oturumu (ör. DietPi cage): tek tam ekran pencere kiosk.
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
        }
    } else if x11 {
        // X11: masaüstü kökünü değil, yalnızca "DEÜ Akıllı Ayna" pencere ID'sini yakala.
        let wid_out = Command::new("xdotool")
            .args(["search", "--name", "DEÜ Akıllı Ayna"])
            .output()
            .await
            .ok();
        let wid = wid_out
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("ayna-kiosk X11 penceresi bulunamadı"))?;
        let mut c = Command::new("import")
            .args(["-window", &wid, "png:-"])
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
    } else {
        anyhow::bail!("görüntü oturumu yok (Wayland/X11 bulunamadı)");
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
    let mut stdout = magick
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("magick stdout alınamadı"))?;
    let mut jpeg = Vec::with_capacity(1 << 16);
    // Stdin yazma ve stdout okumayı eşzamanlı yürüt (büyük PNG'de pipe kilitlenmesi önlenir).
    let (write_res, read_res) = tokio::join!(
        async {
            let r = stdin.write_all(&raw).await;
            drop(stdin);
            r
        },
        stdout.read_to_end(&mut jpeg),
    );
    if let Err(e) = write_res {
        tracing::debug!("magick stdin yazma hatası: {e}");
    }
    read_res?;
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
