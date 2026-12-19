use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use regex::Regex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tracing::{info, warn};

use crate::state::AppState;

pub fn spawn(state: Arc<AppState>) {
    if !state.cfg.tunnel_enabled {
        info!("Cloudflare tunnel disabled (DEU_TUNNEL=0); using local LAN URL.");
        return;
    }
    tokio::spawn(async move {
        let mut backoff_secs: u64 = 10;
        let mut announced_unavailable = false;
        loop {
            let Some(bin) = find_cloudflared(&state.cfg.cloudflared_bin) else {
                warn!("cloudflared bulunamadı; 60 sn sonra tekrar denenecek.");
                state.set_tunnel_error("cloudflared bulunamadı".into());
                if !announced_unavailable {
                    state.broadcast(state.status_init_payload());
                    announced_unavailable = true;
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
                continue;
            };

            let had_public = state.active_url().contains("trycloudflare.com");
            if had_public {
                state.set_public_url(None);
                state.broadcast(state.status_init_payload());
            }
            match run_once(state.clone(), &bin).await {
                Ok(()) => {
                    info!("Cloudflare tunnel process exited; restarting in 5s.");
                    backoff_secs = 10;
                    announced_unavailable = false;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                Err(e) => {
                    let msg = e.to_string();
                    let rate_limited = msg.contains("429");
                    let wait = if rate_limited {
                        backoff_secs.max(120).min(300)
                    } else {
                        backoff_secs
                    };
                    warn!("Cloudflare tunnel error: {msg} ({wait}s sonra tekrar denenecek)");
                    state.set_tunnel_error(msg);
                    if had_public || !announced_unavailable {
                        state.broadcast(state.status_init_payload());
                        announced_unavailable = true;
                    }
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    backoff_secs = (wait * 2).min(300);
                }
            }
        }
    });
}

fn find_cloudflared(configured: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let cfg_path = PathBuf::from(configured);
    if cfg_path.is_file() {
        return Some(cfg_path);
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            candidates.push(PathBuf::from(home.trim()).join(".local/bin/cloudflared"));
        }
    }
    candidates.push(PathBuf::from("/usr/local/bin/cloudflared"));
    candidates.push(PathBuf::from("/usr/bin/cloudflared"));
    if let Some(path_env) = std::env::var_os("PATH") {
        let bin_name = cfg_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("cloudflared");
        for dir in std::env::split_paths(&path_env) {
            candidates.push(dir.join(bin_name));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

async fn run_once(state: Arc<AppState>, bin: &PathBuf) -> anyhow::Result<()> {
    let mut child = Command::new(bin)
        .arg("tunnel")
        .arg("--url")
        .arg(format!("http://127.0.0.1:{}", state.cfg.bridge_port))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;

    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("no stderr"))?;
    let stdout = child.stdout.take();
    let mut lines = BufReader::new(stderr).lines();
    let url_re = Regex::new(r"https://[a-zA-Z0-9-]+\.trycloudflare\.com").unwrap();
    let started = Instant::now();
    let mut discovered: Option<String> = None;
    let mut saw_rate_limit = false;

    while started.elapsed() < Duration::from_secs(20) {
        let next = tokio::time::timeout(Duration::from_secs(2), lines.next_line()).await;
        match next {
            Ok(Ok(Some(line))) => {
                if line.contains("429") || line.to_ascii_lowercase().contains("rate limit") {
                    saw_rate_limit = true;
                }
                if let Some(m) = url_re.find(&line) {
                    discovered = Some(m.as_str().to_string());
                    break;
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(_)) => break,
            Err(_) => {
                if child.try_wait()?.is_some() {
                    break;
                }
            }
        }
    }

    if let Some(reader) = stdout {
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(_)) = lines.next_line().await {}
        });
    }
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

    let Some(url) = discovered else {
        let _ = child.kill().await;
        if saw_rate_limit {
            return Err(anyhow::anyhow!("trycloudflare hız sınırı (429); yerel ağ adresi kullanılıyor"));
        }
        return Err(anyhow::anyhow!("tünel URL'si loglarda bulunamadı"));
    };

    info!("Cloudflare tunnel URL discovered: {url}");
    if !verify_reachable(&url, Duration::from_secs(25)).await {
        let _ = child.kill().await;
        return Err(anyhow::anyhow!("tünel internetten doğrulanamadı"));
    }

    state.set_public_url(Some(url.clone()));
    state.broadcast(state.status_init_payload());
    info!("Cloudflare tunnel verified: {url}");

    let verify_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()?;

    loop {
        tokio::select! {
            status = child.wait() => {
                let _ = status;
                state.set_public_url(None);
                state.broadcast(state.status_init_payload());
                return Ok(());
            }
            _ = tokio::time::sleep(Duration::from_secs(30)) => {
                let alive = verify_client
                    .get(format!("{url}/healthz"))
                    .send()
                    .await
                    .map(|r| r.status().is_success())
                    .unwrap_or(false);
                if !alive {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    let retry = verify_client
                        .get(format!("{url}/healthz"))
                        .send()
                        .await
                        .map(|r| r.status().is_success())
                        .unwrap_or(false);
                    if !retry {
                        warn!("Cloudflare tunnel stopped responding; restarting.");
                        let _ = child.kill().await;
                        state.set_public_url(None);
                        state.broadcast(state.status_init_payload());
                        return Ok(());
                    }
                }
            }
        }
    }
}

async fn verify_reachable(url: &str, timeout: Duration) -> bool {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    tokio::time::sleep(Duration::from_secs(2)).await;
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(res) = client.get(format!("{url}/healthz")).send().await {
            if res.status().is_success() {
                return true;
            }
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    false
}
