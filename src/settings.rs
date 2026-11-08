use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::Path;

use crate::config::AppConfig;

pub fn default_settings() -> Value {
    json!({
        "activePage": 1,
        "sleeping": false,
        "privacyMode": false,
        "brightness": 100,
        "fontScale": 1.0,
        "theme": "deu_black",
        "orientation": "16:9",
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
            "MMM-DEU-Exams": true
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
        base_obj.insert(key.clone(), value.clone());
    }
    base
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
        let theme = obj
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if theme != "deu_black" && theme != "deu_green" {
            obj.insert("theme".into(), json!("deu_black"));
        }
        let orientation = obj
            .get("orientation")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if orientation != "16:9" && orientation != "9:16" {
            obj.insert("orientation".into(), json!("16:9"));
        }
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
    atomic_write_json(&path, settings)
}

/// Applies the same patch semantics as the original FastAPI endpoint:
/// nested `modules` / `stickyNote` objects are merged key by key, everything else
/// replaces the current top-level value.
pub fn apply_settings_patch(cfg: &AppConfig, patch: &Value) -> Value {
    let current = load_settings(cfg);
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
    for (k, v) in patch_obj {
        current_obj.insert(k, v);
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
        .map(|s| s == "deu_black" || s == "deu_green")
        .unwrap_or(false);
    if !theme_ok {
        let top: &mut serde_json::Map<String, Value> = (&mut current_obj) as &mut _;
        top.insert("theme".into(), json!("deu_black"));
    }
    let orientation_ok = current_obj
        .get("orientation")
        .and_then(Value::as_str)
        .map(|s| s == "16:9" || s == "9:16")
        .unwrap_or(false);
    if !orientation_ok {
        let top: &mut serde_json::Map<String, Value> = (&mut current_obj) as &mut _;
        top.insert("orientation".into(), json!("16:9"));
    }
    let merged = Value::Object(current_obj);
    let _ = save_settings(cfg, &merged);
    merged
}

pub fn reset_settings(cfg: &AppConfig) -> Value {
    let defaults = default_settings();
    let _ = save_settings(cfg, &defaults);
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
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let data = serde_json::to_vec_pretty(value)?;
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&data)?;
        f.sync_all()?;
    }
    fs::rename(tmp, path)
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
