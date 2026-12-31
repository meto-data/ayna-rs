use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use crate::config::AppConfig;

#[derive(Debug, Clone)]
pub struct FilterSettings {
    pub hide_exempt_courses: bool,
    pub sakai_messages: bool,
    pub sakai_announcements: bool,
    pub sakai_resources: bool,
    pub sakai_cancellations: bool,
    pub assignments: bool,
    pub faculty_news: bool,
    pub deu_general_news: bool,
    pub muted_courses: Vec<String>,
}

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            hide_exempt_courses: true,
            sakai_messages: true,
            sakai_announcements: true,
            sakai_resources: true,
            sakai_cancellations: true,
            assignments: true,
            faculty_news: true,
            deu_general_news: true,
            muted_courses: Vec::new(),
        }
    }
}

pub fn default_notification_filters() -> Value {
    json!({
        "sakaiMessages": true,
        "sakaiAnnouncements": true,
        "sakaiResources": true,
        "sakaiCancellations": true,
        "assignments": true,
        "facultyNews": true,
        "deuGeneralNews": true
    })
}

pub fn parse_filter_settings(v: &Value) -> FilterSettings {
    let nf = v.get("notificationFilters");
    let flag = |k: &str| nf.and_then(|o| o.get(k)).and_then(Value::as_bool).unwrap_or(true);
    let muted = v
        .get("mutedCourses")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    FilterSettings {
        hide_exempt_courses: v
            .get("hideExemptCourses")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        sakai_messages: flag("sakaiMessages"),
        sakai_announcements: flag("sakaiAnnouncements"),
        sakai_resources: flag("sakaiResources"),
        sakai_cancellations: flag("sakaiCancellations"),
        assignments: flag("assignments"),
        faculty_news: flag("facultyNews"),
        deu_general_news: flag("deuGeneralNews"),
        muted_courses: muted,
    }
}

pub fn default_page_layouts() -> Value {
    json!({
        "dashboard": {
            "top": ["clock", "MMM-DEU-Commute", "MMM-DEU-Messages", "MMM-DEU-Sakai", "MMM-DEU-Cafeteria"],
            "bottom": ["MMM-DEU-IIBF", "MMM-DEU-Mail", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
        },
        "schedule": {
            "top": ["clock", "MMM-DEU-Commute", "MMM-DEU-Schedule"],
            "bottom": ["MMM-DEU-Sensor", "MMM-DEU-Gano"]
        },
        "grades": {
            "top": ["clock", "MMM-DEU-Commute", "MMM-DEU-Grades"],
            "bottom": ["MMM-DEU-Sensor", "MMM-DEU-Gano"]
        },
        "exams": {
            "top": ["clock", "MMM-DEU-Commute"],
            "bottom": ["MMM-DEU-Exams", "MMM-DEU-Sensor"]
        },
        "connect": {
            "top": ["clock", "MMM-DEU-SysRam"],
            "bottom": ["MMM-DEU-Sensor", "MMM-DEU-Net"]
        }
    })
}

pub fn default_panel_theme() -> Value {
    json!({
        "id": "default",
        "wallpaperMode": "shader",
        "motion": true,
        "custom": {
            "accent": "#95ff50",
            "secondary": "#7c5cff",
            "background": "#08070d"
        }
    })
}

pub fn default_settings() -> Value {
    json!({
        "activePage": 1,
        "activePageId": "dashboard",
        "sleeping": false,
        "privacyMode": false,
        "brightness": 100,
        "autoBrightness": true,
        "fontScale": 1.0,
        "theme": "deu_black",
        "panelTheme": default_panel_theme(),
        "orientation": "auto",
        "hideExemptCourses": true,
        "notificationFilters": default_notification_filters(),
        "mutedCourses": [],
        "pageLayouts": default_page_layouts(),
        "stickyNote": {
            "enabled": false,
            "text": ""
        },
        "modules": {
            "clock": true,
            "MMM-DEU-Commute": true,
            "MMM-DEU-Sakai": true,
            "MMM-DEU-Cafeteria": true,
            "MMM-DEU-IIBF": true,
            "MMM-DEU-Mail": true,
            "MMM-DEU-Sensor": true,
            "MMM-DEU-Gano": true,
            "MMM-DEU-Schedule": true,
            "MMM-DEU-Messages": true,
            "MMM-DEU-Grades": true,
            "MMM-DEU-Exams": true,
            "MMM-DEU-SysRam": true,
            "MMM-DEU-Net": true,
            "MMM-DEU-Health": true
        }
    })
}

fn merge_settings(mut base: Value, patch: &Value) -> Value {
    let Some(base_obj) = base.as_object_mut() else {
        return patch.clone();
    };
    let Some(patch_obj) = patch.as_object() else {
        return base;
    };

    for (key, value) in patch_obj {
        if key == "modules" {
            if let (Some(target), Some(src)) = (
                base_obj.get_mut("modules").and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                for (k, v) in src {
                    target.insert(k.clone(), v.clone());
                }
                continue;
            }
        }
        if key == "pageLayouts" {
            if let (Some(target), Some(src)) = (
                base_obj.get_mut("pageLayouts").and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                for (k, v) in src {
                    target.insert(k.clone(), v.clone());
                }
                continue;
            }
        }
        if key == "notificationFilters" {
            if let (Some(target), Some(src)) = (
                base_obj
                    .get_mut("notificationFilters")
                    .and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                for (k, v) in src {
                    if let Some(b) = v.as_bool() {
                        target.insert(k.clone(), Value::Bool(b));
                    }
                }
                continue;
            }
        }
        if key == "stickyNote" {
            if let (Some(target), Some(src)) = (
                base_obj
                    .get_mut("stickyNote")
                    .and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                for (k, v) in src {
                    target.insert(k.clone(), v.clone());
                }
                continue;
            }
        }
        if key == "panelTheme" {
            if let (Some(target), Some(src)) = (
                base_obj
                    .get_mut("panelTheme")
                    .and_then(Value::as_object_mut),
                value.as_object(),
            ) {
                merge_panel_theme(target, src);
                continue;
            }
        }
        base_obj.insert(key.clone(), value.clone());
    }
    base
}

fn is_hex_color(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

fn merge_panel_theme(target: &mut Map<String, Value>, src: &Map<String, Value>) {
    const VALID_IDS: &[&str] = &[
        "default", "surface", "aero", "blue", "teal", "forest", "mocha", "red", "pink", "dark",
        "amoled", "custom",
    ];
    const VALID_MODES: &[&str] = &["shader", "themed", "plain", "off"];
    if let Some(id) = src.get("id").and_then(Value::as_str) {
        if VALID_IDS.contains(&id) {
            target.insert("id".into(), json!(id));
        }
    }
    if let Some(mode) = src.get("wallpaperMode").and_then(Value::as_str) {
        if VALID_MODES.contains(&mode) {
            target.insert("wallpaperMode".into(), json!(mode));
        }
    }
    if let Some(motion) = src.get("motion").and_then(Value::as_bool) {
        target.insert("motion".into(), json!(motion));
    }
    if let Some(custom) = src.get("custom").and_then(Value::as_object) {
        let mut cur_custom = target
            .get("custom")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for ck in ["accent", "secondary", "background"] {
            if let Some(val) = custom.get(ck).and_then(Value::as_str) {
                if is_hex_color(val) {
                    cur_custom.insert(ck.into(), json!(val));
                }
            }
        }
        target.insert("custom".into(), Value::Object(cur_custom));
    }
}

fn sanitize_panel_theme(obj: &mut Map<String, Value>) {
    let mut base = default_panel_theme()
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(existing) = obj.get("panelTheme").and_then(Value::as_object) {
        merge_panel_theme(&mut base, existing);
    }
    obj.insert("panelTheme".into(), Value::Object(base));
}

pub fn load_settings(cfg: &AppConfig) -> Value {
    let path = cfg.data_path("mirror_settings.json");
    let defaults = default_settings();
    let mut merged = match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(data) => merge_settings(defaults, &data),
            Err(_) => default_settings(),
        },
        Err(_) => {
            let defaults = default_settings();
            let _ = save_settings(cfg, &defaults);
            defaults
        }
    };

    if let Some(obj) = merged.as_object_mut() {
        obj.insert("sleeping".into(), json!(false));
        obj.remove("token");
        let theme = obj
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if theme != "deu_black" && theme != "deu_green" && theme != "deu_light" && theme != "sync" {
            obj.insert("theme".into(), json!("deu_black"));
        }
        sanitize_panel_theme(obj);
        let orientation = obj
            .get("orientation")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if orientation != "auto" && orientation != "16:9" && orientation != "9:16" {
            obj.insert("orientation".into(), json!("auto"));
        }
        if !obj.contains_key("pageLayouts") {
            obj.insert("pageLayouts".into(), default_page_layouts());
        } else if let Some(connect_obj) = obj
            .get_mut("pageLayouts")
            .and_then(|pl| pl.get_mut("connect"))
            .and_then(Value::as_object_mut)
        {
            let needs_bottom_migration = connect_obj
                .get("bottom")
                .and_then(Value::as_array)
                .map(|arr| !arr.iter().any(|v| v.as_str() == Some("MMM-DEU-Sensor")))
                .unwrap_or(true);
            if needs_bottom_migration {
                connect_obj.insert("top".into(), json!(["clock", "MMM-DEU-SysRam"]));
                connect_obj.insert("bottom".into(), json!(["MMM-DEU-Sensor", "MMM-DEU-Net"]));
            }
        }
        sanitize_filter_fields(obj);
        obj.insert("display".into(), crate::clients::display::display_info_value());
        // Navigasyon modülü 1..5 aralığında çalışır; bozuk/kaydırmalı değerleri 1'e topla.
        match obj.get("activePage").and_then(Value::as_i64) {
            Some(page) if (1..=5).contains(&page) => {}
            _ => {
                obj.insert("activePage".into(), json!(1));
            }
        }
    }
    merged
}

pub fn save_settings(cfg: &AppConfig, settings: &Value) -> std::io::Result<()> {
    let path = cfg.data_path("mirror_settings.json");
    let mut to_save = settings.clone();
    if let Some(obj) = to_save.as_object_mut() {
        obj.remove("display");
        obj.remove("sleeping");
        obj.remove("token");
    }
    atomic_write_json(&path, &to_save)
}

/// Applies the same patch semantics as the original FastAPI endpoint:
/// nested `modules` / `stickyNote` / `pageLayouts` objects are merged key by key, everything else
/// replaces the current top-level value.
pub fn apply_settings_patch(cfg: &AppConfig, patch: &Value) -> Value {
    let current = load_settings(cfg);
    let merged = merge_patch(current, patch);
    let _ = save_settings(cfg, &merged);
    merged
}

pub fn merge_patch(current: Value, patch: &Value) -> Value {
    let mut patch_obj = patch.as_object().cloned().unwrap_or_default();
    let mut current_obj = current.as_object().cloned().unwrap_or_default();

    if let Some(modules) = patch_obj.remove("modules") {
        if let (Some(target), Some(src)) = (
            current_obj
                .get_mut("modules")
                .and_then(Value::as_object_mut),
            modules.as_object(),
        ) {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
    }
    if let Some(layouts) = patch_obj.remove("pageLayouts") {
        if let (Some(target), Some(src)) = (
            current_obj
                .get_mut("pageLayouts")
                .and_then(Value::as_object_mut),
            layouts.as_object(),
        ) {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
    }
    if let Some(filters) = patch_obj.remove("notificationFilters") {
        if let (Some(target), Some(src)) = (
            current_obj
                .get_mut("notificationFilters")
                .and_then(Value::as_object_mut),
            filters.as_object(),
        ) {
            for (k, v) in src {
                if let Some(b) = v.as_bool() {
                    target.insert(k.clone(), Value::Bool(b));
                }
            }
        }
    }
    if let Some(note) = patch_obj.remove("stickyNote") {
        if let (Some(target), Some(src)) = (
            current_obj
                .get_mut("stickyNote")
                .and_then(Value::as_object_mut),
            note.as_object(),
        ) {
            for (k, v) in src {
                target.insert(k.clone(), v.clone());
            }
        }
    }
    if let Some(pt) = patch_obj.remove("panelTheme") {
        if let (Some(target), Some(src)) = (
            current_obj
                .get_mut("panelTheme")
                .and_then(Value::as_object_mut),
            pt.as_object(),
        ) {
            merge_panel_theme(target, src);
        } else if let Some(src) = pt.as_object() {
            let mut base = default_panel_theme()
                .as_object()
                .cloned()
                .unwrap_or_default();
            merge_panel_theme(&mut base, src);
            current_obj.insert("panelTheme".into(), Value::Object(base));
        }
    }
    const ALLOWED_TOP_KEYS: &[&str] = &[
        "activePage",
        "activePageId",
        "sleeping",
        "privacyMode",
        "brightness",
        "autoBrightness",
        "fontScale",
        "theme",
        "panelTheme",
        "orientation",
        "hideExemptCourses",
        "notificationFilters",
        "mutedCourses",
        "pageLayouts",
        "stickyNote",
        "modules",
    ];
    for (k, v) in patch_obj {
        if ALLOWED_TOP_KEYS.contains(&k.as_str()) {
            current_obj.insert(k, v);
        }
    }
    // Parlaklık ve font ölçeği güvenli sınırlara kelepçelenir.
    if let Some(b) = current_obj.get("brightness").and_then(Value::as_i64) {
        current_obj.insert("brightness".into(), json!(b.clamp(15, 100)));
    }
    if let Some(fs_val) = current_obj.get("fontScale").and_then(Value::as_f64) {
        current_obj.insert("fontScale".into(), json!(fs_val.clamp(0.6, 1.6)));
    }
    // Ayarlar diske yazilmeden once load_settings ile ayni kurallara
    // kelepcelenir: boylece {activePage: 99} gibi degerler calisma aninda
    // restart sonrasindan farkli davranis uretmez.
    if let Some(obj) = current_obj.get_mut("activePage") {
        let page = obj.as_i64().unwrap_or(0);
        if !(1..=5).contains(&page) {
            *obj = json!(1);
        }
    } else {
        let top: &mut serde_json::Map<String, Value> = (&mut current_obj) as &mut _;
        top.insert("activePage".into(), json!(1));
    }
    let theme_ok = current_obj
        .get("theme")
        .and_then(Value::as_str)
        .map(|s| s == "deu_black" || s == "deu_green" || s == "deu_light" || s == "sync")
        .unwrap_or(false);
    if !theme_ok {
        let top: &mut serde_json::Map<String, Value> = (&mut current_obj) as &mut _;
        top.insert("theme".into(), json!("deu_black"));
    }
    sanitize_panel_theme(&mut current_obj);
    let orientation_ok = current_obj
        .get("orientation")
        .and_then(Value::as_str)
        .map(|s| s == "auto" || s == "16:9" || s == "9:16")
        .unwrap_or(false);
    if !orientation_ok {
        let top: &mut serde_json::Map<String, Value> = (&mut current_obj) as &mut _;
        top.insert("orientation".into(), json!("auto"));
    }
    sanitize_filter_fields(&mut current_obj);
    current_obj.insert("display".into(), crate::clients::display::display_info_value());
    Value::Object(current_obj)
}

pub fn reset_settings(cfg: &AppConfig) -> Value {
    let mut defaults = default_settings();
    let _ = save_settings(cfg, &defaults);
    if let Some(obj) = defaults.as_object_mut() {
        sanitize_filter_fields(obj);
        obj.insert("display".into(), crate::clients::display::display_info_value());
    }
    defaults
}

pub fn patch_keys(patch: &Value) -> Vec<String> {
    patch
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn atomic_write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4().simple()));
    let data = serde_json::to_vec_pretty(value)?;
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&data)?;
        f.sync_all()?;
    }
    fs::rename(tmp, path)
}

fn sanitize_filter_fields(obj: &mut Map<String, Value>) {
    let hide = obj
        .get("hideExemptCourses")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    obj.insert("hideExemptCourses".into(), json!(hide));

    let mut nf_map = default_notification_filters()
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(existing) = obj.get("notificationFilters").and_then(Value::as_object) {
        for (k, v) in existing {
            if let Some(b) = v.as_bool() {
                nf_map.insert(k.clone(), Value::Bool(b));
            }
        }
    }
    obj.insert("notificationFilters".into(), Value::Object(nf_map));

    let mut seen = HashSet::new();
    let mut clean_muted = Vec::new();
    if let Some(arr) = obj.get("mutedCourses").and_then(Value::as_array) {
        for v in arr {
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if !t.is_empty() && seen.insert(t.to_lowercase()) {
                    clean_muted.push(Value::String(t.to_string()));
                }
            }
        }
    }
    obj.insert("mutedCourses".into(), Value::Array(clean_muted));
}

/// Çıkış / öğrenci değişimi sonrası öğrenciye özel susturulan dersleri sıfırlar;
/// cihaz düzeyindeki görünüm ve kategori tercihlerini korur.
pub fn clear_student_settings(cfg: &AppConfig) -> Value {
    apply_settings_patch(cfg, &json!({ "mutedCourses": [] }))
}

pub fn deep_merge_missing(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (k, v) in source {
        match target.get_mut(k) {
            Some(Value::Object(t)) => {
                if let Some(s) = v.as_object() {
                    deep_merge_missing(t, s);
                }
            }
            Some(_) => {}
            None => {
                target.insert(k.clone(), v.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_settings_merge_and_student_reset_preserve_device_prefs() {
        let dir = std::env::temp_dir().join(format!("ayna-settings-{}", uuid::Uuid::new_v4()));
        let cfg = AppConfig {
            data_dir: dir.clone(),
            ..AppConfig::from_env()
        };
        let initial = load_settings(&cfg);
        let asleep = merge_patch(initial.clone(), &json!({"sleeping":true, "token":"temp"}));
        let updated = merge_patch(asleep, &json!({"brightness":50}));
        assert_eq!(updated["sleeping"], true);
        save_settings(&cfg, &updated).unwrap();
        let restored = load_settings(&cfg);
        assert_eq!(restored["sleeping"], false);
        assert!(restored.get("token").is_none());
        assert_eq!(restored["brightness"], 50);
        let parsed = parse_filter_settings(&initial);
        assert!(parsed.hide_exempt_courses);
        assert!(parsed.sakai_resources);
        assert!(parsed.muted_courses.is_empty());

        let patched = apply_settings_patch(
            &cfg,
            &json!({
                "hideExemptCourses": false,
                "notificationFilters": { "sakaiResources": false },
                "mutedCourses": ["YBS 3023", " ybs 3023 ", "IKT 1001"]
            }),
        );
        let parsed = parse_filter_settings(&patched);
        assert!(!parsed.hide_exempt_courses);
        assert!(!parsed.sakai_resources);
        assert!(parsed.sakai_messages);
        assert_eq!(parsed.muted_courses, vec!["YBS 3023", "IKT 1001"]);

        let cleared = clear_student_settings(&cfg);
        let parsed_after = parse_filter_settings(&cleared);
        assert!(parsed_after.muted_courses.is_empty());
        assert!(!parsed_after.hide_exempt_courses);
        assert!(!parsed_after.sakai_resources);

        let _ = fs::remove_dir_all(dir);
    }
}
