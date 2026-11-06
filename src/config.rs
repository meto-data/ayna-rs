use std::env;
use std::path::{Path, PathBuf};

/// Runtime paths and ports. Everything is overridable from the environment so the
/// same binary can run from a development checkout or a deployed /opt tree.
#[derive(Clone, Debug)]
pub struct AppConfig {
    pub root: PathBuf,
    pub assets_dir: PathBuf,
    pub mm_dir: PathBuf,
    pub bridge_assets: PathBuf,
    pub data_dir: PathBuf,
    pub bridge_bind: String,
    pub bridge_port: u16,
    pub mirror_bind: String,
    pub mirror_port: u16,
    pub tunnel_enabled: bool,
    pub cloudflared_bin: String,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let root = env::var_os("DEU_IOT_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                env::current_dir().unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
            });
        let assets_dir = env_path("DEU_ASSETS_DIR", &root.join("assets"));
        let mm_dir = env_path("DEU_MM_DIR", &assets_dir.join("magicmirror"));
        let bridge_assets = env_path("DEU_BRIDGE_ASSETS", &assets_dir.join("bridge"));
        let data_dir = env_path("DEU_DATA_DIR", &root.join("data"));

        Self {
            root,
            assets_dir,
            mm_dir,
            bridge_assets,
            data_dir,
            bridge_bind: env::var("DEU_BRIDGE_BIND").unwrap_or_else(|_| "0.0.0.0".into()),
            bridge_port: env::var("DEU_BRIDGE_PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5050),
            mirror_bind: env::var("DEU_MIRROR_BIND").unwrap_or_else(|_| "0.0.0.0".into()),
            mirror_port: env::var("DEU_MIRROR_PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8080),
            tunnel_enabled: env::var("DEU_TUNNEL")
                .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
                .unwrap_or(true),
            cloudflared_bin: env::var("DEU_CLOUDFLARED").unwrap_or_else(|_| "cloudflared".into()),
        }
    }

    pub fn bridge_local_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.bridge_port)
    }

    pub fn data_path(&self, name: &str) -> PathBuf {
        self.data_dir.join(name)
    }
}

fn env_path(key: &str, fallback: &Path) -> PathBuf {
    match env::var_os(key) {
        Some(v) => {
            let p = PathBuf::from(v);
            if p.is_absolute() {
                p
            } else {
                fallback
                    .parent()
                    .map(|parent| parent.join(&p))
                    .unwrap_or(p)
            }
        }
        None => fallback.to_path_buf(),
    }
}
