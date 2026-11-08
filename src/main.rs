mod bridge;
mod clients;
mod config;
mod mirror;
mod settings;
mod state;

use std::time::Duration;

use serde_json::json;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::state::AppState;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,deu_iot=debug,html5ever=error")),
        )
        .with_target(false)
        .with_thread_ids(false)
        .init();

    let state = AppState::new();
    info!(
        "DEÜ IoT Rust backend starting (bridge {}:{}, mirror {}:{})",
        state.cfg.bridge_bind, state.cfg.bridge_port, state.cfg.mirror_bind, state.cfg.mirror_port
    );

    // Açılışta hemen (sıralı değil, bekleme yok): geçerlilik gerektirmeyen
    // kaynaklar — hava durumu (open-meteo), yemekhane menüsü ve İİBF
    // duyuruları — önceden çekilir. Bu sırada DNS+TCP+TLS bağlantıları da
    // havuzda kurulur; QR okutulduğunda ilk kart istekleri sıfır el sıkışma
    // ile, sıcak önbellekten döner.
    {
        let state = state.clone();
        tokio::spawn(async move {
            let (a, b, c, d, e) = tokio::join!(
                state.auth.debis.prewarm(),
                state.auth.sakai.prewarm(),
                state.auth.weather.analyze_status(),
                state.auth.cafeteria.get_upcoming_menu(),
                state.auth.iibf.get_all_news(5, true),
            );
            let _ = (a, b, c, d, e);
            info!("[On-isitma] açılış: bağlantılar + hava + yemekhane + İİBF hazır");
        });
    }

    // Sıcak tutma döngüsü: hava 10 dk, İİBF duyuruları 10 dk'da bir yenilenir;
    // yalnızca giriş yapılmışsa yemekhane sayfası tazelenir. Böylece bir
    // sonraki modül isteği ağ yerine sıcak bellekten döner.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(600)).await;
                let _ = state.auth.weather.analyze_status().await;
                let _ = state.auth.iibf.get_all_news(5, true).await;
                if state.auth.is_authenticated() {
                    let _ = state.auth.cafeteria.get_upcoming_menu().await;
                }
            }
        });
    }

    // Refresh or discover existing DEÜ sessions without blocking startup.
    {
        let state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let ok = state.auth.check_existing_sessions(true).await;
            if !ok && !state.auth.debis.is_server_down() {
                state.auth.expire_sessions();
            }
            if ok {
                // Oturum taze ise verileri ayna ilk istekten once isit;
                // ardindan sayfa listesi (sınav sayfası var mı) kesinlesir.
                let auth = state.auth.clone();
                let st = state.clone();
                tokio::spawn(async move {
                    auth.warm_caches().await;
                    let exams = auth.get_formatted_exams(false).await;
                    crate::bridge::server::sync_pages_availability(&st, &exams);
                });
            }
            state.broadcast(state.status_init_payload());
            state.broadcast(state.settings_sync_payload());
        });
    }

    // Two-minute liveness and data refresh loop, mirroring the original bridge.
    {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(120)).await;
                let alive_debis = state.auth.debis.ping_heartbeat().await;
                let alive_sakai = state.auth.sakai.ping_heartbeat().await;
                let live_ok = state.auth.check_existing_sessions(false).await;
                if state.auth.is_authenticated()
                    && !live_ok
                    && !alive_debis
                    && !alive_sakai
                    && !state.auth.debis.is_server_down()
                {
                    tracing::warn!("[Auth] heartbeat: tüm oturumlar ölü; ayna QR moduna düşüyor");
                    state.auth.expire_sessions();
                    state.broadcast(state.status_init_payload());
                }
                let _ = state.auth.sakai.ping_heartbeat().await;
                if state.auth.is_authenticated() {
                    // Sınav sayfası var/yok durumu 2 dakikada bir teyit edilir:
                    // son sınav geçtiğinde sayfa panelle birlikte düşer.
                    let exams = state.auth.get_formatted_exams(false).await;
                    crate::bridge::server::sync_pages_availability(&state, &exams);
                    let data = state.auth.get_formatted_assignments(5).await;
                    let badge = data
                        .get("notification_badge")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    state.broadcast(json!({
                        "event": "DATA_REFRESH",
                        "notification_badge": badge,
                    }));
                }
            }
        });
    }

    // Sakai oturumu: 60 saniyede bir sağlık teyidi; bayatladığında kayıtlı
    // kimlikle (data/.sakai_creds.json, chmod 600) kendiliğinden yeniden girer.
    {
        let state = state.clone();
        tokio::spawn(async move {
            if state.auth.sakai.read_creds().is_none() {
                tracing::info!("[Sakai-Oturum] otomatik yenileme kapalı (creds dosyası yok)");
                return;
            }
            tracing::info!("[Sakai-Oturum] otomatik oturum yenileme aktif (60 sn teyit)");
            // Açılışta bir kez teyit; gerekirse hemen tazele.
            if !state.auth.sakai.session_alive().await {
                state.auth.sakai.relogin_from_creds().await;
            }
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                if !state.auth.sakai.session_alive().await {
                    tracing::warn!("[Sakai-Oturum] oturum bayatladı; yeniden giriş deneniyor");
                    if state.auth.sakai.relogin_from_creds().await {
                        state.broadcast(state.status_init_payload());
                    }
                }
            }
        });
    }

    bridge::tunnel::spawn(state.clone());

    let io = mirror::socketio::SocketIoState::new(state.clone());

    let bridge_app = bridge::server::router(state.clone());
    let mirror_app = mirror::server::router(state.clone(), io);

    let bridge_addr = format!("{}:{}", state.cfg.bridge_bind, state.cfg.bridge_port);
    let mirror_addr = format!("{}:{}", state.cfg.mirror_bind, state.cfg.mirror_port);

    let bridge_listener = tokio::net::TcpListener::bind(&bridge_addr).await?;
    let mirror_listener = tokio::net::TcpListener::bind(&mirror_addr).await?;
    info!("Bridge listening on http://{bridge_addr}");
    info!("MagicMirror host listening on http://{mirror_addr}");

    let bridge_task = tokio::spawn(async move {
        if let Err(e) = axum::serve(bridge_listener, bridge_app).await {
            warn!("Bridge server stopped: {e}");
        }
    });
    let mirror_task = tokio::spawn(async move {
        if let Err(e) = axum::serve(mirror_listener, mirror_app).await {
            warn!("Mirror server stopped: {e}");
        }
    });

    let _ = tokio::try_join!(bridge_task, mirror_task);
    Ok(())
}
