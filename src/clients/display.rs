use serde_json::{json, Value};
use std::env;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DisplayInfo {
    pub width_cm: u32,
    pub height_cm: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub diagonal_inches: f64,
    pub auto_orientation: String,
    pub detected: bool,
    pub connector: String,
    pub os_name: String,
    pub device_model: String,
    pub is_sbc: bool,
    pub rotated_portrait: bool,
}

impl Default for DisplayInfo {
    fn default() -> Self {
        let (os_name, device_model, is_sbc) = detect_os_and_device();
        let default_diag = if is_sbc { 7.0 } else { 15.6 };
        let auto_orient = if default_diag < 12.0 { "9:16" } else { "16:9" };
        Self {
            width_cm: 0,
            height_cm: 0,
            width_px: 0,
            height_px: 0,
            diagonal_inches: default_diag,
            auto_orientation: auto_orient.to_string(),
            detected: false,
            connector: "default".to_string(),
            os_name,
            device_model,
            is_sbc,
            rotated_portrait: false,
        }
    }
}

/// DietPi, Raspberry Pi OS (Raspbian), Debian, Arch/Hyprland vb. işletim sistemi
/// ve donanım modelini (Raspberry Pi 3/4/5, Zero, Desktop/Laptop) tespit eder.
pub fn detect_os_and_device() -> (String, String, bool) {
    let mut is_sbc = false;

    // 1. Cihaz modeli: Device Tree (Raspberry Pi / ARM SBC) veya DMI (x86_64)
    let dt_model = read_trimmed("/sys/firmware/devicetree/base/model")
        .or_else(|| read_trimmed("/proc/device-tree/model"));
    let dmi_model = read_trimmed("/sys/devices/virtual/dmi/id/product_name");

    let device_model = if let Some(m) = dt_model {
        is_sbc = true;
        m
    } else if let Some(m) = dmi_model {
        m
    } else {
        "Linux Sistem".to_string()
    };

    // 2. İşletim sistemi: DietPi, Raspbian / Raspberry Pi OS, ya da standart /etc/os-release
    let is_dietpi = Path::new("/boot/dietpi/.version").exists()
        || Path::new("/boot/dietpi.txt").exists()
        || Path::new("/etc/dietpi").exists();

    let is_raspbian_issue = Path::new("/etc/rpi-issue").exists();

    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut pretty_name = String::new();
    let mut os_id = String::new();
    for line in os_release.lines() {
        if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            pretty_name = val.trim_matches('"').trim().to_string();
        } else if let Some(val) = line.strip_prefix("ID=") {
            os_id = val.trim_matches('"').trim().to_lowercase();
        }
    }

    if os_id.contains("raspbian")
        || pretty_name.to_lowercase().contains("raspberry")
        || pretty_name.to_lowercase().contains("raspbian")
        || is_raspbian_issue
        || is_dietpi
    {
        is_sbc = true;
    }

    let mut os_name = if is_dietpi {
        if let Some(ver) = read_dietpi_version() {
            format!("DietPi {ver}")
        } else {
            "DietPi".to_string()
        }
    } else if os_id == "raspbian"
        || pretty_name.to_lowercase().contains("raspberry pi os")
        || is_raspbian_issue
    {
        if pretty_name.is_empty() {
            "Raspberry Pi OS (Raspbian)".to_string()
        } else {
            pretty_name
        }
    } else if !pretty_name.is_empty() {
        pretty_name
    } else {
        "Linux".to_string()
    };

    // Masaüstü / Pencere yöneticisi bilgisini ekle (Hyprland, Wayland, X11, Kiosk)
    if env::var("HYPRLAND_INSTANCE_SIGNATURE").is_ok() {
        os_name = format!("{os_name} • Hyprland");
    } else if let Ok(desktop) = env::var("XDG_CURRENT_DESKTOP") {
        let d = desktop.trim();
        if !d.is_empty() && !os_name.to_lowercase().contains(&d.to_lowercase()) {
            os_name = format!("{os_name} • {d}");
        }
    }

    (os_name, device_model, is_sbc)
}

fn read_dietpi_version() -> Option<String> {
    let content = fs::read_to_string("/boot/dietpi/.version").ok()?;
    let mut core = None;
    let mut sub = None;
    for line in content.lines() {
        if let Some(v) = line.strip_prefix("G_DIETPI_VERSION_CORE=") {
            core = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("G_DIETPI_VERSION_SUB=") {
            sub = Some(v.trim().to_string());
        }
    }
    match (core, sub) {
        (Some(c), Some(s)) => Some(format!("v{c}.{s}")),
        _ => None,
    }
}

fn read_trimmed(path: &str) -> Option<String> {
    let raw = fs::read(path).ok()?;
    let s = String::from_utf8_lossy(&raw)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Raspberry Pi (`config.txt`) ve Linux çekirdek parametrelerinden (`cmdline`)
/// donanımsal dikey döndürme (90° veya 270°) olup olmadığını tespit eder.
fn detect_boot_portrait_rotation() -> bool {
    let paths = [
        "/proc/cmdline",
        "/boot/firmware/config.txt",
        "/boot/config.txt",
        "/boot/dietpi/config.txt",
    ];
    for p in paths {
        if let Ok(text) = fs::read_to_string(p) {
            for raw_line in text.lines() {
                let line = raw_line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                // Raspberry Pi config.txt: display_rotate=1 veya 3 (90° / 270°)
                for key in ["display_rotate=", "lcd_rotate=", "display_hdmi_rotate="] {
                    if let Some(rest) = line.strip_prefix(key) {
                        let val = rest.trim();
                        if val == "1" || val == "3" {
                            return true;
                        }
                    }
                }
                // Kernel cmdline veya dtoverlay: rotate=90 / rotate=270 / fbcon=rotate:1 / fbcon=rotate:3
                if line.contains("rotate=90")
                    || line.contains("rotate=270")
                    || line.contains("fbcon=rotate:1")
                    || line.contains("fbcon=rotate:3")
                    || line.contains("panel_orientation=left_side_up")
                    || line.contains("panel_orientation=right_side_up")
                {
                    return true;
                }
            }
        }
    }
    false
}

fn parse_resolution_str(s: &str) -> Option<(u32, u32)> {
    let first = s.lines().next()?.trim();
    let clean = first.split('@').next().unwrap_or(first).trim();
    let (w, h) = clean.split_once('x').or_else(|| clean.split_once(','))?;
    let w_px = w.trim().parse::<u32>().ok()?;
    let h_px = h.trim().parse::<u32>().ok()?;
    if w_px > 0 && h_px > 0 {
        Some((w_px, h_px))
    } else {
        None
    }
}

/// EDID verisinden milimetre/santimetre cinsinden fiziksel boyutu ve aktif piksel çözünürlüğünü çıkarır.
fn parse_edid_metrics(data: &[u8]) -> (u32, u32, Option<f64>, Option<(u32, u32)>) {
    if data.len() < 128 {
        return (0, 0, None, None);
    }

    let mut w_cm = data[21] as u32;
    let mut h_cm = data[22] as u32;
    let mut diag_in: Option<f64> = None;
    let mut dtd_res: Option<(u32, u32)> = None;

    // Detailed Timing Descriptor 1 (Bayt 54..71): Milimetre hassasiyetinde boyut ve piksel çözünürlüğü
    let dtd = &data[54..72];
    let pixel_clock = u16::from_le_bytes([dtd[0], dtd[1]]);
    if pixel_clock > 0 {
        let h_active = ((dtd[4] as u32 & 0xF0) << 4) | (dtd[2] as u32);
        let v_active = ((dtd[7] as u32 & 0xF0) << 4) | (dtd[5] as u32);
        if h_active > 0 && v_active > 0 {
            dtd_res = Some((h_active, v_active));
        }

        let w_mm = ((dtd[14] as u32 & 0xF0) << 4) | (dtd[12] as u32);
        let h_mm = ((dtd[14] as u32 & 0x0F) << 8) | (dtd[13] as u32);
        // Bazı ucuz kontrolcüler DTD içine sahte 16:9 oranı (ör. 160x90 mm) yazar;
        // EDID bayt 21-22 ile tutarlıysa veya bayt 21-22 sıfırsa DTD mm değerini kullan.
        if w_mm >= 50 && h_mm >= 40 {
            let d_mm = ((w_mm * w_mm + h_mm * h_mm) as f64).sqrt();
            let d_in = (d_mm / 25.4 * 10.0).round() / 10.0;
            if d_in >= 2.5 && d_in <= 110.0 {
                diag_in = Some(d_in);
                if w_cm == 0 || h_cm == 0 {
                    w_cm = ((w_mm as f64) / 10.0).round() as u32;
                    h_cm = ((h_mm as f64) / 10.0).round() as u32;
                }
            }
        }
    }

    if diag_in.is_none() && w_cm > 0 && h_cm > 0 {
        let diag_cm = ((w_cm * w_cm + h_cm * h_cm) as f64).sqrt();
        let d_in = (diag_cm / 2.54 * 10.0).round() / 10.0;
        if d_in >= 2.5 && d_in <= 110.0 {
            diag_in = Some(d_in);
        }
    }

    (w_cm, h_cm, diag_in, dtd_res)
}

/// EDID fiziksel boyutu olmayan küçük Raspberry Pi / DietPi DSI/GPIO/HDMI paneller için
/// çözünürlük ve bağlantı tipinden köşegen inç tahmini yapar.
fn estimate_diagonal_from_resolution(
    connector: &str,
    w_px: u32,
    h_px: u32,
    is_sbc: bool,
) -> Option<f64> {
    let max_dim = w_px.max(h_px);
    let min_dim = w_px.min(h_px);
    if max_dim == 0 || min_dim == 0 {
        return None;
    }

    let conn_upper = connector.to_uppercase();
    let is_embedded_panel = conn_upper.contains("DSI")
        || conn_upper.contains("DPI")
        || conn_upper.contains("SPI")
        || conn_upper.contains("COMPOSITE");

    // 480x320, 800x480, 1024x600, 1280x800 gibi tipik küçük dokunmatik/ayna ekranları
    if max_dim <= 480 {
        return Some(3.5);
    }
    if max_dim <= 800 && min_dim <= 600 {
        return Some(7.0);
    }
    if max_dim <= 1024 && min_dim <= 600 {
        return Some(7.0);
    }
    if (is_embedded_panel || is_sbc) && max_dim <= 1280 && min_dim <= 800 {
        return Some(10.1);
    }
    None
}

/// Linux DRM, EDID, Framebuffer ve Raspberry Pi / DietPi yapılandırmasını tarayarak
/// bağlı ekranın fiziksel boyutunu ve en uygun yönlendirmesini (<12" -> 9:16, >=12" -> 16:9) belirler.
pub fn detect_display_info() -> DisplayInfo {
    let (os_name, device_model, is_sbc) = detect_os_and_device();
    let rotated_portrait = detect_boot_portrait_rotation();

    let mut candidates: Vec<(i32, DisplayInfo)> = Vec::new();

    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let path = entry.path();
            let connector_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();

            // Sadece bağlantı noktalarına bak (card0-HDMI-A-1, card1-eDP-1, card0-DSI-1 vb.)
            if !connector_name.contains('-') || connector_name.starts_with("render") {
                continue;
            }

            let status = read_trimmed(&path.join("status").to_string_lossy()).unwrap_or_default();
            // "disconnected" olan boş portları kesinlikle atla
            if status.eq_ignore_ascii_case("disconnected") {
                continue;
            }

            let modes_str = read_trimmed(&path.join("modes").to_string_lossy()).unwrap_or_default();
            let mode_res = parse_resolution_str(&modes_str);

            let edid_data = fs::read(path.join("edid")).unwrap_or_default();
            let (mut w_cm, mut h_cm, mut diag_opt, dtd_res) = parse_edid_metrics(&edid_data);

            let (w_px, h_px) = mode_res.or(dtd_res).unwrap_or((0, 0));

            // Eğer EDID fiziksel boyut vermediyse (Raspberry Pi DSI / küçük HDMI ekranlar), çözünürlükten tahmin et
            if diag_opt.is_none() {
                diag_opt = estimate_diagonal_from_resolution(&connector_name, w_px, h_px, is_sbc);
                if let Some(d) = diag_opt {
                    if w_cm == 0 && h_cm == 0 {
                        w_cm = (d * 2.2).round() as u32;
                        h_cm = (d * 1.25).round() as u32;
                    }
                }
            }

            // Ne bağlı durum ne EDID ne de aktif çözünürlük varsa bu portu atla
            let is_connected = status.eq_ignore_ascii_case("connected");
            if !is_connected && diag_opt.is_none() && w_px == 0 {
                continue;
            }

            let diag_in = diag_opt.unwrap_or(if is_sbc { 7.0 } else { 15.6 });
            let is_native_portrait = w_px > 0 && h_px > w_px;

            // < 12.0 inç ekranlar veya fiziksel/boot dikey ekranlar -> 9:16 Dikey, >= 12.0 inç -> 16:9 Yatay
            let auto_orientation = if diag_in < 12.0 || rotated_portrait || is_native_portrait {
                "9:16".to_string()
            } else {
                "16:9".to_string()
            };

            // Öncelik puanı: bağlı + fiziksel boyutu bilinen DSI/HDMI/eDP portları
            let mut score = 0;
            if is_connected {
                score += 100;
            }
            if diag_opt.is_some() {
                score += 50;
            }
            if connector_name.contains("DSI") || connector_name.contains("DPI") {
                score += 30;
            } else if connector_name.contains("HDMI") {
                score += 25;
            } else if connector_name.contains("eDP") || connector_name.contains("DP") {
                score += 20;
            }

            candidates.push((
                score,
                DisplayInfo {
                    width_cm: w_cm,
                    height_cm: h_cm,
                    width_px: w_px,
                    height_px: h_px,
                    diagonal_inches: diag_in,
                    auto_orientation,
                    detected: diag_opt.is_some() || w_px > 0,
                    connector: connector_name,
                    os_name: os_name.clone(),
                    device_model: device_model.clone(),
                    is_sbc,
                    rotated_portrait,
                },
            ));
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some((_, best)) = candidates.into_iter().next() {
        return best;
    }

    // DRM üzerinden bulunamadıysa (örn. eski Raspbian / DietPi saf framebuffer /sys/class/graphics/fb0)
    if let Some(fb_size) = read_trimmed("/sys/class/graphics/fb0/virtual_size") {
        if let Some((w_px, h_px)) = parse_resolution_str(&fb_size) {
            let diag_in = estimate_diagonal_from_resolution("fb0", w_px, h_px, is_sbc)
                .unwrap_or(if is_sbc { 7.0 } else { 15.6 });
            let is_native_portrait = w_px > 0 && h_px > w_px;
            let auto_orientation = if diag_in < 12.0 || rotated_portrait || is_native_portrait {
                "9:16".to_string()
            } else {
                "16:9".to_string()
            };
            return DisplayInfo {
                width_cm: (diag_in * 2.2).round() as u32,
                height_cm: (diag_in * 1.25).round() as u32,
                width_px: w_px,
                height_px: h_px,
                diagonal_inches: diag_in,
                auto_orientation,
                detected: true,
                connector: "fb0".to_string(),
                os_name,
                device_model,
                is_sbc,
                rotated_portrait,
            };
        }
    }

    DisplayInfo {
        os_name,
        device_model,
        is_sbc,
        rotated_portrait,
        ..DisplayInfo::default()
    }
}

pub fn display_info_value() -> Value {
    static CACHED: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            let info = detect_display_info();
            json!({
                "width_cm": info.width_cm,
                "height_cm": info.height_cm,
                "width_px": info.width_px,
                "height_px": info.height_px,
                "diagonal_inches": info.diagonal_inches,
                "auto_orientation": info.auto_orientation,
                "detected": info.detected,
                "connector": info.connector,
                "os_name": info.os_name,
                "device_model": info.device_model,
                "is_sbc": info.is_sbc,
                "rotated_portrait": info.rotated_portrait
            })
        })
        .clone()
}
