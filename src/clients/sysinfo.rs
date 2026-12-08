use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::process::Command;

const SPEED_PING_URL: &str = "https://speed.cloudflare.com/__down?bytes=0";
const SPEED_PROBE_URL: &str = "https://speed.cloudflare.com/__down?bytes=25000000";
const CF_TRACE_URL: &str = "https://speed.cloudflare.com/cdn-cgi/trace";
const SPEED_TTL: Duration = Duration::from_secs(180);
const SPEED_FAIL_RETRY: Duration = Duration::from_secs(30);
const NET_TTL: Duration = Duration::from_secs(10);
const WARMUP_SECS: f64 = 0.4;
const TOTAL_TEST_SECS: f64 = 2.4;
const PARALLEL_STREAMS: usize = 4;

#[derive(Debug, Clone)]
pub struct MemSummary {
    pub total_mb: u64,
    pub used_mb: u64,
    pub percent: u64,
    pub mirror_mb: u64,
    pub backend_mb: u64,
    pub kiosk_mb: u64,
    pub tunnel_mb: u64,
}

#[derive(Debug, Clone)]
pub struct NetSummary {
    pub connected: bool,
    pub kind: String,
    pub interface: String,
    pub network_name: String,
    pub local_ip: String,
    pub gateway_ip: String,
    pub signal_dbm: Option<i32>,
    pub link_mbps: Option<f64>,
}

#[derive(Debug, Clone)]
struct SpeedSample {
    mbps: Option<f64>,
    latency_ms: Option<u64>,
    edge_region: String,
    measured_at: Instant,
    ok: bool,
}

#[derive(Debug, Clone)]
struct NetCache {
    summary: NetSummary,
    captured_at: Instant,
}

pub struct SystemTelemetryManager {
    speed_cache: Arc<Mutex<Option<SpeedSample>>>,
    speed_probing: Arc<AtomicBool>,
    net_cache: Arc<Mutex<Option<NetCache>>>,
    http: reqwest::Client,
}

impl SystemTelemetryManager {
    pub fn new() -> Arc<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent("deu-iot-ayna/1.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Arc::new(Self {
            speed_cache: Arc::new(Mutex::new(None)),
            speed_probing: Arc::new(AtomicBool::new(false)),
            net_cache: Arc::new(Mutex::new(None)),
            http,
        })
    }

    pub async fn snapshot(&self, tunnel_active: bool) -> Value {
        let mem = read_memory_summary();
        let net = self.read_network_cached().await;

        let (speed_mbps, latency_ms, edge_region, speed_pending, age_secs) = {
            let guard = self.speed_cache.lock().unwrap();
            match guard.as_ref() {
                Some(s) => {
                    let age = s.measured_at.elapsed();
                    let stale = if s.ok {
                        age >= SPEED_TTL
                    } else {
                        age >= SPEED_FAIL_RETRY
                    };
                    (
                        s.mbps,
                        s.latency_ms,
                        s.edge_region.clone(),
                        stale,
                        Some(age.as_secs()),
                    )
                }
                None => (None, None, String::new(), true, None),
            }
        };

        if net.connected && speed_pending {
            self.trigger_speed_probe_if_idle();
        }

        let probing = self.speed_probing.load(Ordering::Relaxed);
        json!({
            "ok": true,
            "ram": {
                "used_mb": mem.used_mb,
                "total_mb": mem.total_mb,
                "percent": mem.percent,
                "mirror_mb": mem.mirror_mb,
                "backend_mb": mem.backend_mb,
                "kiosk_mb": mem.kiosk_mb,
                "tunnel_mb": mem.tunnel_mb,
            },
            "network": {
                "connected": net.connected,
                "kind": net.kind,
                "interface": net.interface,
                "name": net.network_name,
                "local_ip": net.local_ip,
                "gateway_ip": net.gateway_ip,
                "signal_dbm": net.signal_dbm,
                "link_mbps": net.link_mbps,
                "tunnel_active": tunnel_active,
                "edge_region": edge_region,
            },
            "speed": {
                "download_mbps": speed_mbps,
                "latency_ms": latency_ms,
                "probing": probing || (net.connected && speed_mbps.is_none() && age_secs.is_none()),
                "age_secs": age_secs,
            }
        })
    }

    async fn read_network_cached(&self) -> NetSummary {
        if let Some(cached) = self.net_cache.lock().unwrap().as_ref() {
            if cached.captured_at.elapsed() < NET_TTL {
                return cached.summary.clone();
            }
        }
        let summary = read_network_summary().await;
        *self.net_cache.lock().unwrap() = Some(NetCache {
            summary: summary.clone(),
            captured_at: Instant::now(),
        });
        summary
    }

    fn trigger_speed_probe_if_idle(&self) {
        if self
            .speed_probing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let http = self.http.clone();
        let cache = self.speed_cache.clone();
        let flag = self.speed_probing.clone();
        tokio::spawn(async move {
            let sample = probe_internet_speed(&http).await;
            *cache.lock().unwrap() = Some(sample);
            flag.store(false, Ordering::SeqCst);
        });
    }
}

async fn probe_internet_speed(ping_client: &reqwest::Client) -> SpeedSample {
    // 1. Gecikme (ping) ölçümü — sıcak TCP bağlantısı üzerinde en düşük 3 örnekten min RTT
    let mut best_ms: Option<u64> = None;
    for _ in 0..3 {
        let t0 = Instant::now();
        if let Ok(r) = ping_client.get(SPEED_PING_URL).send().await {
            if r.status().is_success() {
                let _ = r.bytes().await;
                let ms = t0.elapsed().as_millis() as u64;
                best_ms = Some(best_ms.map_or(ms, |prev| prev.min(ms)));
            }
        }
    }

    // 2. Çıkış bölgesi (ör. "TR • IST") — kişisel IP saklanmaz
    let edge_region = match ping_client.get(CF_TRACE_URL).send().await {
        Ok(r) if r.status().is_success() => match r.text().await {
            Ok(txt) => parse_cf_trace(&txt),
            Err(_) => String::new(),
        },
        _ => String::new(),
    };

    // 3. Çoklu paralel TCP akışıyla gerçek sürekli indirme hızı (4 x HTTP/1.1 stream,
    //    ilk 0.4 sn slow-start ısınması hariç, sonraki 2.0 sn sabit pencere ölçümü)
    let steady_bytes = Arc::new(AtomicU64::new(0));
    let t_start = Instant::now();
    let mut handles = Vec::with_capacity(PARALLEL_STREAMS);

    for _ in 0..PARALLEL_STREAMS {
        let counter = steady_bytes.clone();
        handles.push(tokio::spawn(async move {
            let Ok(client) = reqwest::Client::builder()
                .http1_only()
                .timeout(Duration::from_secs(6))
                .user_agent("deu-iot-ayna/1.0")
                .build()
            else {
                return;
            };
            let Ok(mut res) = client.get(SPEED_PROBE_URL).send().await else {
                return;
            };
            if !res.status().is_success() {
                return;
            }
            while let Ok(Some(chunk)) = tokio::time::timeout(
                Duration::from_millis(1200),
                res.chunk(),
            )
            .await
            .unwrap_or(Ok(None))
            {
                let elapsed = t_start.elapsed().as_secs_f64();
                if elapsed >= WARMUP_SECS && elapsed <= TOTAL_TEST_SECS + 0.1 {
                    counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                }
                if elapsed >= TOTAL_TEST_SECS {
                    break;
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    let bytes = steady_bytes.load(Ordering::Relaxed);
    let measure_window = TOTAL_TEST_SECS - WARMUP_SECS;
    if bytes >= 65_536 && measure_window > 0.1 {
        let raw_mbps = (bytes as f64 * 8.0) / (measure_window * 1_000_000.0);
        let rounded = (raw_mbps * 10.0).round() / 10.0;
        SpeedSample {
            mbps: Some(rounded),
            latency_ms: best_ms,
            edge_region,
            measured_at: Instant::now(),
            ok: true,
        }
    } else {
        SpeedSample {
            mbps: None,
            latency_ms: best_ms,
            edge_region,
            measured_at: Instant::now(),
            ok: false,
        }
    }
}

pub fn parse_cf_trace(raw: &str) -> String {
    let mut loc = "";
    let mut colo = "";
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("loc=") {
            loc = v.trim();
        } else if let Some(v) = line.strip_prefix("colo=") {
            colo = v.trim();
        }
    }
    match (loc.is_empty(), colo.is_empty()) {
        (false, false) => format!("{loc} / {colo}"),
        (false, true) => loc.to_string(),
        (true, false) => colo.to_string(),
        (true, true) => String::new(),
    }
}

pub fn read_memory_summary() -> MemSummary {
    let raw = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let (total_kb, used_kb) = parse_meminfo(&raw);
    let total_mb = total_kb / 1024;
    let used_mb = used_kb / 1024;
    let percent = if total_kb > 0 {
        ((used_kb.saturating_mul(100)) / total_kb).min(100)
    } else {
        0
    };
    let (backend_kb, kiosk_kb, tunnel_kb) = read_mirror_rss_breakdown_kb();
    let backend_mb = backend_kb / 1024;
    let kiosk_mb = kiosk_kb / 1024;
    let tunnel_mb = tunnel_kb / 1024;
    let mirror_mb = (backend_kb + kiosk_kb + tunnel_kb) / 1024;
    MemSummary {
        total_mb,
        used_mb,
        percent,
        mirror_mb,
        backend_mb,
        kiosk_mb,
        tunnel_mb,
    }
}

pub fn parse_meminfo(raw: &str) -> (u64, u64) {
    let mut total_kb = 0u64;
    let mut avail_kb: Option<u64> = None;
    let mut free_kb = 0u64;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;

    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match key {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = Some(val),
            "MemFree:" => free_kb = val,
            "Buffers:" => buffers_kb = val,
            "Cached:" => cached_kb = val,
            _ => {}
        }
    }
    let avail = avail_kb.unwrap_or_else(|| free_kb + buffers_kb + cached_kb);
    let used = total_kb.saturating_sub(avail);
    (total_kb, used)
}

fn read_mirror_rss_breakdown_kb() -> (u64, u64, u64) {
    let Ok(entries) = fs::read_dir("/proc") else {
        return (0, 0, 0);
    };
    let mut backend_kb = 0u64;
    let mut kiosk_kb = 0u64;
    let mut tunnel_kb = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let comm_path = entry.path().join("comm");
        let Ok(comm) = fs::read_to_string(&comm_path) else {
            continue;
        };
        let comm = comm.trim();
        let bucket = if comm == "deu-iot" {
            0
        } else if comm == "ayna-kiosk" || comm.starts_with("WebKit") {
            1
        } else if comm == "cloudflared" {
            2
        } else {
            continue;
        };
        if let Ok(status) = fs::read_to_string(entry.path().join("status")) {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    if let Some(kb) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        match bucket {
                            0 => backend_kb += kb,
                            1 => kiosk_kb += kb,
                            _ => tunnel_kb += kb,
                        }
                    }
                    break;
                }
            }
        }
    }
    (backend_kb, kiosk_kb, tunnel_kb)
}

async fn read_network_summary() -> NetSummary {
    let local_ip = local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_default();

    let route_raw = fs::read_to_string("/proc/net/route").unwrap_or_default();
    let Some((iface, gateway_ip)) = parse_default_route(&route_raw) else {
        return NetSummary {
            connected: false,
            kind: "Çevrimdışı".into(),
            interface: String::new(),
            network_name: "Ağ Bağlantısı Yok".into(),
            local_ip,
            gateway_ip: String::new(),
            signal_dbm: None,
            link_mbps: None,
        };
    };

    let is_wireless = Path::new(&format!("/sys/class/net/{iface}/wireless")).exists()
        || iface.starts_with("wl");

    if is_wireless {
        let (ssid, signal_dbm, link_mbps) = query_wifi_details(&iface).await;
        let network_name = if ssid.is_empty() {
            format!("Wi-Fi ({iface})")
        } else {
            ssid
        };
        NetSummary {
            connected: true,
            kind: "Wi-Fi".into(),
            interface: iface,
            network_name,
            local_ip,
            gateway_ip,
            signal_dbm,
            link_mbps,
        }
    } else {
        let link_mbps = fs::read_to_string(format!("/sys/class/net/{iface}/speed"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .filter(|&v| v > 0)
            .map(|v| v as f64);
        NetSummary {
            connected: true,
            kind: "Kablolu".into(),
            network_name: format!("Ethernet ({iface})"),
            interface: iface,
            local_ip,
            gateway_ip,
            signal_dbm: None,
            link_mbps,
        }
    }
}

pub fn parse_default_route(raw: &str) -> Option<(String, String)> {
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 && cols[1] == "00000000" {
            let iface = cols[0].to_string();
            let gw = u32::from_str_radix(cols[2], 16)
                .ok()
                .map(|val| {
                    let b = val.to_ne_bytes();
                    Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()
                })
                .unwrap_or_default();
            return Some((iface, gw));
        }
    }
    None
}

async fn run_cmd_stdout(bin: &str, args: &[&str]) -> Option<String> {
    let out = tokio::time::timeout(
        Duration::from_millis(1200),
        Command::new(bin).args(args).kill_on_drop(true).output(),
    )
    .await
    .ok()?
    .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn query_wifi_details(iface: &str) -> (String, Option<i32>, Option<f64>) {
    let mut ssid = String::new();
    let mut signal_dbm = None;
    let mut link_mbps = None;

    if let Some(out) = run_cmd_stdout("iw", &["dev", iface, "link"]).await {
        let (s, sig, rate) = parse_iw_link(&out);
        if !s.is_empty() {
            ssid = s;
        }
        signal_dbm = sig;
        link_mbps = rate;
    }

    if ssid.is_empty() {
        if let Some(out) = run_cmd_stdout("iwgetid", &["-r"]).await {
            let s = out.trim();
            if !s.is_empty() {
                ssid = s.to_string();
            }
        }
    }

    if ssid.is_empty() {
        if let Some(out) = run_cmd_stdout("nmcli", &["-t", "-f", "ACTIVE,SSID", "dev", "wifi"]).await
        {
            for line in out.lines() {
                if let Some(rest) = line.strip_prefix("yes:") {
                    let s = rest.trim();
                    if !s.is_empty() {
                        ssid = s.to_string();
                        break;
                    }
                }
            }
        }
    }

    if ssid.is_empty() {
        if let Some(out) = run_cmd_stdout("wpa_cli", &["-i", iface, "status"]).await {
            if let Some(s) = parse_wpa_status(&out) {
                ssid = s;
            }
        }
    }

    (ssid, signal_dbm, link_mbps)
}

pub fn parse_iw_link(raw: &str) -> (String, Option<i32>, Option<f64>) {
    let mut ssid = String::new();
    let mut signal_dbm = None;
    let mut link_mbps = None;

    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("SSID:") {
            ssid = rest.trim().to_string();
        } else if let Some(rest) = t.strip_prefix("signal:") {
            signal_dbm = rest.split_whitespace().next().and_then(|v| v.parse::<i32>().ok());
        } else if let Some(rest) = t.strip_prefix("rx bitrate:") {
            link_mbps = rest.split_whitespace().next().and_then(|v| v.parse::<f64>().ok());
        }
    }
    (ssid, signal_dbm, link_mbps)
}

pub fn parse_wpa_status(raw: &str) -> Option<String> {
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("ssid=") {
            let s = rest.trim();
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_meminfo_and_fallback() {
        let sample = "\
MemTotal:        7430516 kB
MemFree:          208068 kB
MemAvailable:     268888 kB
Buffers:           13648 kB
Cached:           490224 kB
";
        let (total, used) = parse_meminfo(sample);
        assert_eq!(total, 7_430_516);
        assert_eq!(used, 7_430_516 - 268_888);

        let old_kernel = "\
MemTotal:        1024000 kB
MemFree:          200000 kB
Buffers:           24000 kB
Cached:           100000 kB
";
        let (t2, u2) = parse_meminfo(old_kernel);
        assert_eq!(t2, 1_024_000);
        assert_eq!(u2, 700_000);
    }

    #[test]
    fn parses_default_route_gateway() {
        let sample = "\
Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000
wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF
";
        let parsed = parse_default_route(sample).unwrap();
        assert_eq!(parsed.0, "wlan0");
        assert_eq!(parsed.1, "192.168.1.1");
    }

    #[test]
    fn parses_iw_and_wpa_output() {
        let iw = "\
Connected to 5c:63:bf:42:22:7f (on wlan0)
\tSSID: sselayet
\tsignal: -56 dBm
\trx bitrate: 150.0 MBit/s MCS 7 40MHz short GI
";
        let (ssid, sig, rate) = parse_iw_link(iw);
        assert_eq!(ssid, "sselayet");
        assert_eq!(sig, Some(-56));
        assert_eq!(rate, Some(150.0));

        let wpa = "bssid=aa:bb:cc\nssid=DietPiMirror\nkey_mgmt=WPA2-PSK\n";
        assert_eq!(parse_wpa_status(wpa).as_deref(), Some("DietPiMirror"));
    }

    #[test]
    fn parses_cf_trace_location() {
        let sample = "fl=11f2\nh=speed.cloudflare.com\nip=1.2.3.4\nloc=TR\ncolo=IST\n";
        assert_eq!(parse_cf_trace(sample), "TR / IST");
    }
}
