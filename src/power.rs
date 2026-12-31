use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

pub fn start(mut sleeping: watch::Receiver<bool>, port: u16) {
    let Some(dir) = std::env::var_os("AYNA_MANAGED_KIOSK").map(PathBuf::from) else {
        return;
    };
    let Some(delay) = std::env::var("DEU_DEEP_SLEEP_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| (1..=86400).contains(v))
    else {
        return;
    };
    tokio::spawn(async move {
        let url = format!("http://127.0.0.1:{port}/");
        let mut blank: Option<Child> = None;
        loop {
            let result = Command::new(dir.join("ayna-kiosk"))
                .arg(&url)
                .kill_on_drop(true)
                .spawn();
            let mut kiosk = match result {
                Ok(child) => child,
                Err(err) => {
                    tracing::error!("Kiosk başlatılamadı: {err}");
                    sleep(Duration::from_secs(3)).await;
                    continue;
                }
            };
            if blank.is_some() {
                sleep(Duration::from_secs(2)).await;
                if kiosk.try_wait().ok().flatten().is_some() {
                    continue;
                }
                blank.take();
            }
            loop {
                let asleep = *sleeping.borrow_and_update();
                tokio::select! {
                    status = kiosk.wait() => {
                        if status.is_ok_and(|s| s.success()) { return; }
                        sleep(Duration::from_secs(2)).await;
                        break;
                    }
                    changed = sleeping.changed() => {
                        if changed.is_err() { return; }
                    }
                    _ = sleep(Duration::from_secs(delay)), if asleep => {
                        let mut cmd = Command::new(dir.join("ayna-standby"));
                        cmd.env("GSK_RENDERER","cairo").stdout(Stdio::piped()).kill_on_drop(true);
                        let Ok(mut window) = cmd.spawn() else { continue; };
                        let Some(pipe) = window.stdout.take() else { continue; };
                        let mut lines = BufReader::new(pipe).lines();
                        let ready = timeout(Duration::from_secs(4), lines.next_line()).await;
                        if !matches!(ready,Ok(Ok(Some(line))) if line=="READY") || !*sleeping.borrow() {
                            continue;
                        }
                        let _ = kiosk.kill().await;
                        tracing::info!("GTK4 bekleme ekranı hazır");
                        tokio::select! {
                            _ = window.wait() => {}
                            _ = sleeping.changed() => { blank = Some(window); }
                        }
                        break;
                    }
                }
            }
        }
    });
}
