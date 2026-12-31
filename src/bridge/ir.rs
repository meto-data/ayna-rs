use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tracing::{debug, info, warn};

use crate::state::AppState;

const TARGET_DEVICE: &str = "gpio_ir_recv";
const EV_KEY: u16 = 1;
#[cfg(target_os = "linux")]
const EVIOCGRAB: libc_ioctl_req = 0x4004_4590;

#[cfg(target_os = "linux")]
#[allow(non_camel_case_types)]
type libc_ioctl_req = std::os::raw::c_ulong;

#[cfg(target_os = "linux")]
extern "C" {
    fn ioctl(fd: std::os::raw::c_int, request: libc_ioctl_req, ...) -> std::os::raw::c_int;
}

#[cfg(target_os = "linux")]
fn grab_device(file: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    unsafe { ioctl(file.as_raw_fd(), EVIOCGRAB, 1 as std::os::raw::c_int) == 0 }
}

#[cfg(not(target_os = "linux"))]
fn grab_device(_file: &File) -> bool {
    false
}

const KEY_ESC: u16 = 1;
const KEY_1: u16 = 2;
const KEY_2: u16 = 3;
const KEY_3: u16 = 4;
const KEY_4: u16 = 5;
const KEY_5: u16 = 6;
const KEY_ENTER: u16 = 28;
const KEY_M: u16 = 50;
const KEY_UP: u16 = 103;
const KEY_PAGEUP: u16 = 104;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;
const KEY_PAGEDOWN: u16 = 109;
const KEY_DELETE: u16 = 111;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_BACK: u16 = 158;

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

#[derive(Clone, Copy)]
struct KeyMapping {
    action: &'static str,
    value: &'static str,
    allow_repeat: bool,
}

fn map_keycode(code: u16) -> Option<KeyMapping> {
    match code {
        KEY_UP => Some(KeyMapping { action: "IR_UP", value: "", allow_repeat: false }),
        KEY_DOWN => Some(KeyMapping { action: "IR_DOWN", value: "", allow_repeat: false }),
        KEY_LEFT => Some(KeyMapping { action: "IR_LEFT", value: "", allow_repeat: false }),
        KEY_RIGHT => Some(KeyMapping { action: "IR_RIGHT", value: "", allow_repeat: false }),
        KEY_ENTER => Some(KeyMapping { action: "IR_OK", value: "", allow_repeat: false }),
        KEY_BACK => Some(KeyMapping { action: "IR_BACK", value: "", allow_repeat: false }),
        KEY_ESC => Some(KeyMapping { action: "IR_EXIT", value: "", allow_repeat: false }),
        KEY_M => Some(KeyMapping { action: "IR_MENU", value: "", allow_repeat: false }),
        KEY_1 => Some(KeyMapping { action: "IR_PICK", value: "A", allow_repeat: false }),
        KEY_2 => Some(KeyMapping { action: "IR_PICK", value: "B", allow_repeat: false }),
        KEY_3 => Some(KeyMapping { action: "IR_PICK", value: "C", allow_repeat: false }),
        KEY_4 => Some(KeyMapping { action: "IR_PICK", value: "D", allow_repeat: false }),
        KEY_5 => Some(KeyMapping { action: "IR_PICK", value: "E", allow_repeat: false }),
        KEY_PAGEUP => Some(KeyMapping { action: "IR_CH_UP", value: "", allow_repeat: true }),
        KEY_PAGEDOWN => Some(KeyMapping { action: "IR_CH_DOWN", value: "", allow_repeat: true }),
        KEY_VOLUMEUP => Some(KeyMapping { action: "IR_VOL_UP", value: "", allow_repeat: true }),
        KEY_VOLUMEDOWN => Some(KeyMapping { action: "IR_VOL_DOWN", value: "", allow_repeat: true }),
        KEY_DELETE => Some(KeyMapping { action: "IR_RESET", value: "", allow_repeat: false }),
        _ => None,
    }
}

fn find_ir_device() -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/input").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(fname) = name.to_str() else { continue };
        if !fname.starts_with("event") {
            continue;
        }
        let dev_name_path = entry.path().join("device/name");
        if let Ok(dev_name) = fs::read_to_string(dev_name_path) {
            if dev_name.trim() == TARGET_DEVICE {
                let dev_path = PathBuf::from("/dev/input").join(fname);
                if dev_path.exists() {
                    return Some(dev_path);
                }
            }
        }
    }
    None
}

fn dispatch_ir_key(state: &Arc<AppState>, mapping: KeyMapping) {
    state.record_input_activity();
    let was_sleeping = {
        let _guard = state.settings_write_lock();
        let mut settings = state.settings();
        if settings.get("sleeping").and_then(|v| v.as_bool()).unwrap_or(false) {
            settings["sleeping"] = json!(false);
            state.set_settings(settings);
            state.broadcast(state.settings_sync_payload());
            true
        } else {
            false
        }
    };

    {
        let mut activity = state.study_activity.lock().unwrap();
        if activity.is_some() {
            *activity = Some(Instant::now());
        }
    }

    if was_sleeping {
        info!("[IR] Uyku modundan uyandırıldı ({})", mapping.action);
        return;
    }

    debug!("[IR] {} {}", mapping.action, mapping.value);
    state.broadcast(json!({
        "event": "REMOTE_ACTION",
        "type": "REMOTE_ACTION",
        "payload": {
            "action": mapping.action,
            "value": mapping.value,
            "source": "ir"
        }
    }));
}

pub fn spawn(state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("ayna-ir".into())
        .spawn(move || {
            let mut logged_missing = false;
            loop {
                let Some(dev_path) = find_ir_device() else {
                    if !logged_missing {
                        debug!("[IR] '{TARGET_DEVICE}' bulunamadı; pasif bekleniyor");
                        logged_missing = true;
                    }
                    std::thread::sleep(Duration::from_secs(10));
                    continue;
                };
                logged_missing = false;
                let mut file = match File::open(&dev_path) {
                    Ok(f) => {
                        let grabbed = grab_device(&f);
                        info!(
                            "[IR] Dinleniyor: {} ({TARGET_DEVICE}, exclusive={grabbed})",
                            dev_path.display()
                        );
                        f
                    }
                    Err(err) => {
                        warn!("[IR] {} açılamadı: {err}", dev_path.display());
                        std::thread::sleep(Duration::from_secs(10));
                        continue;
                    }
                };

                let mut buf = [0u8; std::mem::size_of::<InputEvent>()];
                let mut last_seen: HashMap<u16, Instant> = HashMap::new();
                let debounce = Duration::from_millis(180);

                loop {
                    if let Err(err) = file.read_exact(&mut buf) {
                        warn!("[IR] Okuma hatası ({err}); yeniden bağlanılacak");
                        std::thread::sleep(Duration::from_secs(3));
                        break;
                    }
                    let ev: InputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const InputEvent) };
                    if ev.type_ != EV_KEY {
                        continue;
                    }
                    let Some(mapping) = map_keycode(ev.code) else {
                        continue;
                    };
                    let accepted = match ev.value {
                        1 => true,
                        2 => mapping.allow_repeat,
                        _ => false,
                    };
                    if !accepted {
                        continue;
                    }
                    let now = Instant::now();
                    if let Some(prev) = last_seen.get(&ev.code) {
                        if now.duration_since(*prev) < debounce {
                            continue;
                        }
                    }
                    last_seen.insert(ev.code, now);
                    dispatch_ir_key(&state, mapping);
                }
            }
        })
        .ok();
}
