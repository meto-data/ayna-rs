use reqwest::header::{HeaderValue, COOKIE, SET_COOKIE};
use reqwest::Url;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// A small persistent cookie store keyed by host. The original Python bridge
/// serialises `requests` cookies as a flat name/value map; we keep the same file
/// shape while still sending the right cookies to the right DEÜ subdomain.
#[derive(Default)]
pub struct PersistentJar {
    domains: Mutex<HashMap<String, BTreeMap<String, String>>>,
}

impl PersistentJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed_flat(&self, cookies: &BTreeMap<String, String>) {
        let mut domains = self.domains.lock().unwrap();
        let entry = domains.entry("deu.edu.tr".to_string()).or_default();
        for (k, v) in cookies {
            entry.insert(k.clone(), v.clone());
        }
    }

    pub fn flat(&self) -> BTreeMap<String, String> {
        let domains = self.domains.lock().unwrap();
        let mut out = BTreeMap::new();
        for host in domains.keys() {
            if host != "deu.edu.tr" {
                if let Some(values) = domains.get(host) {
                    for (k, v) in values {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        if let Some(values) = domains.get("deu.edu.tr") {
            for (k, v) in values {
                out.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        out
    }

    pub fn clear(&self) {
        self.domains.lock().unwrap().clear();
    }

    fn cookie_header_for(&self, url: &Url) -> Option<HeaderValue> {
        let host = url.host_str()?;
        let mut labels: Vec<String> = Vec::new();
        let parts: Vec<&str> = host.split('.').collect();
        for i in 0..parts.len() {
            labels.push(parts[i..].join("."));
        }

        let domains = self.domains.lock().ok()?;
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        // Generic first, more specific later so specific values win.
        for label in labels.iter().rev() {
            if let Some(values) = domains.get(label) {
                for (k, v) in values {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        if merged.is_empty() {
            return None;
        }
        let header = merged
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        HeaderValue::from_str(&header).ok()
    }

    fn store_set_cookie(&self, raw: &str, url: &Url) {
        let Some(host) = url.host_str() else {
            return;
        };
        let first = raw.split(';').next().unwrap_or("");
        let Some((name, value)) = first.split_once('=') else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let value = value.trim();
        let mut domains = self.domains.lock().unwrap();
        let host_key = {
            let lower = raw.to_ascii_lowercase();
            if let Some(domain_attr) = lower
                .split(';')
                .find_map(|p| p.trim().strip_prefix("domain="))
            {
                domain_attr.trim_start_matches('.').to_string()
            } else {
                host.to_string()
            }
        };
        let entry = domains.entry(host_key).or_default();
        if value.is_empty()
            || raw.to_ascii_lowercase().contains("max-age=0")
            || raw.to_ascii_lowercase().contains("expires=thu, 01 jan 1970")
        {
            entry.remove(name);
        } else {
            entry.insert(name.to_string(), value.to_string());
        }
    }
}

impl reqwest::cookie::CookieStore for PersistentJar {
    fn set_cookies(
        &self,
        cookie_headers: &mut dyn Iterator<Item = &HeaderValue>,
        url: &Url,
    ) {
        for header in cookie_headers {
            if let Ok(raw) = header.to_str() {
                // Multiple Set-Cookie values can be folded with a comma in some
                // servers; each header here is normally one cookie.
                self.store_set_cookie(raw, url);
            }
        }
        let _ = (COOKIE, SET_COOKIE);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        self.cookie_header_for(url)
    }
}

pub fn default_headers() -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::USER_AGENT,
        HeaderValue::from_static(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        ),
    );
    headers.insert(
        reqwest::header::ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.9,*/*;q=0.8",
        ),
    );
    headers.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        HeaderValue::from_static("tr-TR,tr;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers
}

pub fn form_body(pairs: &[(String, String)]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        ser.append_pair(k, v);
    }
    ser.finish()
}

pub fn text_with_spaces(el: scraper::ElementRef<'_>) -> String {
    el.text()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn stripped_strings(el: scraper::ElementRef<'_>) -> Vec<String> {
    el.text()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn tr_lower(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' => 'ş',
            'Ğ' => 'ğ',
            'Ü' => 'ü',
            'Ö' => 'ö',
            'Ç' => 'ç',
            other => other.to_lowercase().next().unwrap_or(other),
        })
        .collect()
}

pub fn normalize_turkish(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' | 'i' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            other => other.to_lowercase().next().unwrap_or(other),
        })
        .collect()
}
