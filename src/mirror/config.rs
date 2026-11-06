use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::settings::deep_merge_missing;

pub const MM_VERSION: &str = "2.38.0";

pub fn load_mm_config(mm_dir: &Path) -> Value {
    let path = mm_dir.join("config/config.js");
    let source = fs::read_to_string(&path).unwrap_or_default();
    let mut parsed = extract_config_object(&source)
        .and_then(|literal| {
            let replaced = replace_env(&literal);
            json5::from_str::<Value>(&replaced).ok()
        })
        .unwrap_or_else(|| json!({}));

    let mut defaults = json!({
        "address": "0.0.0.0",
        "port": 8080,
        "basePath": "/",
        "ipWhitelist": [],
        "useHttps": false,
        "language": "en",
        "locale": "en-US",
        "logLevel": ["INFO", "LOG", "WARN", "ERROR"],
        "timeFormat": 24,
        "units": "metric",
        "customCss": "config/custom.css",
        "foreignModulesDir": "modules",
        "defaultModulesDir": "defaultmodules",
        "reloadAfterServerRestart": false,
        "checkServerInterval": 10000,
        "modules": [],
    });
    if let (Some(target), Some(src)) = (defaults.as_object_mut(), parsed.as_object()) {
        for (k, v) in src {
            target.insert(k.clone(), v.clone());
        }
    }
    // Nested defaults should not erase user module list; only fill missing keys.
    if let Some(obj) = parsed.as_object_mut() {
        let mut base = defaults.as_object().cloned().unwrap_or_default();
        deep_merge_missing(&mut base, obj);
        parsed = Value::Object(base);
    }
    parsed
}

fn extract_config_object(source: &str) -> Option<String> {
    let markers = ["let config", "const config", "var config", "config ="];
    let mut start_pos = None;
    for marker in markers {
        if let Some(pos) = source.find(marker) {
            start_pos = Some(pos + marker.len());
            break;
        }
    }
    let start_pos = start_pos?;
    let bytes = source.as_bytes();
    let open = source[start_pos..].find('{')? + start_pos;
    let mut depth = 0i32;
    let mut in_str: Option<u8> = None;
    let mut escaped = false;
    for i in open..bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_str = None;
            }
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            in_str = Some(b);
            continue;
        }
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(source[open..=i].to_string());
            }
        }
    }
    None
}

fn replace_env(input: &str) -> String {
    let Ok(re) = Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}") else {
        return input.to_string();
    };
    re.replace_all(input, |caps: &regex::Captures| {
        std::env::var(&caps[1]).unwrap_or_else(|_| caps[0].to_string())
    })
    .to_string()
}

pub fn positions_from_index(index_html: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r#""region ([^"]*)"#) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for line in index_html.lines() {
        if let Some(c) = re.captures(line) {
            let name = c[1].replacen(' ', "_", 1);
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    if out.is_empty() {
        out = [
            "fullscreen_below",
            "top_bar",
            "top_left",
            "top_center",
            "top_right",
            "upper_third",
            "middle_center",
            "lower_third",
            "bottom_bar",
            "bottom_left",
            "bottom_center",
            "bottom_right",
            "fullscreen_above",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
    }
    out
}

pub fn positions_js(positions: &[String]) -> String {
    let json = serde_json::to_string(positions).unwrap_or_else(|_| "[]".into());
    format!("const modulePositions={json};\nglobalThis.modulePositions = modulePositions;")
}

pub fn basepath_js(base_path: &str) -> String {
    format!("globalThis.config = {{ basePath: \"{base_path}\"}};")
}

pub fn env_json(config: &Value) -> Value {
    let modules_dir = config
        .get("foreignModulesDir")
        .and_then(Value::as_str)
        .unwrap_or("modules");
    let default_modules_dir = config
        .get("defaultModulesDir")
        .and_then(Value::as_str)
        .unwrap_or("defaultmodules");
    let custom_css = config
        .get("customCss")
        .and_then(Value::as_str)
        .unwrap_or("config/custom.css");
    json!({
        "modulesDir": modules_dir,
        "defaultModulesDir": default_modules_dir,
        "customCss": custom_css,
    })
}

pub fn apply_placeholders(index: &str) -> String {
    index
        .replace("#VERSION#", MM_VERSION)
        .replace("#TESTMODE#", "false")
}

pub fn config_public_keys(config: &Value) -> Value {
    if !config.is_object() {
        return Value::Object(Map::new());
    }
    config.clone()
}
