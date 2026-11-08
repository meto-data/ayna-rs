//! Sakai Kaynak İzleyici — "Kaynaklar" ve "Ders İçerikleri" bölümlerini pasif tarar;
//! hiç görülmemiş materyal belirdiğinde ayna havuzuna tek "Yeni kaynaklar eklendi!"
//! kartı basar. İlk tarama (baseline) sessizdir; dosya ADI/İÇERİĞİ gösterilmez.
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Value};

use super::sakai::SakaiClient;

const BASE: &str = "https://online.deu.edu.tr";

pub struct ResourceWatcher {
    sakai: Arc<SakaiClient>,
    state_file: PathBuf,
    alerts_file: PathBuf,
    state: Mutex<BTreeMap<String, Vec<String>>>,
    last_scan: Mutex<Option<Instant>>,
}

/// Kalıcı "yeni kaynak" uyarısı: ders|tarih -> adet.
type AlertMap = BTreeMap<String, serde_json::Value>;

impl ResourceWatcher {
    pub fn new(sakai: Arc<SakaiClient>, state_file: PathBuf) -> Self {
        let state = std::fs::read_to_string(&state_file)
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, Vec<String>>>(&t).ok())
            .unwrap_or_default();
        let alerts_file = state_file
            .parent()
            .map(|d| d.join(".sakai_kaynak_alerts.json"))
            .unwrap_or_else(|| PathBuf::from("/tmp/.sakai_kaynak_alerts.json"));
        Self {
            sakai,
            state_file,
            alerts_file,
            state: Mutex::new(state),
            last_scan: Mutex::new(None),
        }
    }

    fn load_alerts(&self) -> AlertMap {
        std::fs::read_to_string(&self.alerts_file)
            .ok()
            .and_then(|t| serde_json::from_str::<AlertMap>(&t).ok())
            .unwrap_or_default()
    }

    /// Uyarıları diske yazar; 7 günden eski olanları budar.
    ///
    /// `date` kaynağın GERÇEK Sakai tarihidir (modifiedDate); yalnızca
    /// tarihi bilinemeyen (Lesson Builder) kaynaklarda tarama gününe
    /// düşer. Kart böylece "kaç gün önce eklendiğini" doğru söyler ve
    /// 7 günlük ömür gerçek yükleme tarihinden sayılır.
    fn push_alert(&self, course: &str, count: usize, date: &str) {
        let mut map = self.load_alerts();
        let key = format!("{course}|{date}");
        let merged = match map.get(&key) {
            Some(v) => {
                let c = v.get("count").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                json_card(course, count + c, date)
            }
            None => json_card(course, count, date),
        };
        map.insert(key, merged);
        // 7 gunden eskiler budanir.
        let hafta_once = (chrono::Local::now() - chrono::Duration::days(7))
            .format("%Y-%m-%d")
            .to_string();
        map.retain(|_, v| {
            v.get("date")
                .and_then(|d| d.as_str())
                .map(|d| d >= hafta_once.as_str())
                .unwrap_or(true)
        });
        if let Ok(data) = serde_json::to_vec_pretty(&map) {
            let _ = std::fs::write(&self.alerts_file, data);
        }
    }

    /// Havuza eklenecek, halen gecerli (7 gun) KAYNAK kartlari.
    pub fn active_alerts(&self) -> Vec<Value> {
        self.load_alerts().into_values().collect()
    }

    /// Ders başına (ders adı, yeni materyal sayısı) döner.
    /// Aynı dakika içinde tekrar taramaz (10 dk kelepçe).
    pub async fn scan(&self, courses: &[(String, String)]) -> Vec<(String, usize)> {
        {
            let mut last = self.last_scan.lock().unwrap();
            if let Some(t) = *last {
                if t.elapsed() < Duration::from_secs(600) {
                    return Vec::new();
                }
            }
            *last = Some(Instant::now());
        }

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let mut out = Vec::new();
        for (site_id, title) in courses {
            let current = self.course_keys(site_id).await;
            if current.is_empty() {
                continue;
            }
            let mut st = self.state.lock().unwrap();
            match st.get(site_id).cloned() {
                // Baseline: ders ilk kez taranıyor — sinyal yok.
                None => {
                    st.insert(
                        site_id.clone(),
                        current.keys().cloned().collect::<Vec<_>>(),
                    );
                }
                Some(prev) => {
                    let prev_set: HashSet<String> = prev.into_iter().collect();
                    // Yeni materyalleri GERCEK tarihlerine göre grupla:
                    // her tarih kendi kartını alır ("2 Kas: 1 yeni materyal").
                    let mut by_date: BTreeMap<String, usize> = BTreeMap::new();
                    for (k, modified) in current.iter() {
                        if !prev_set.contains(k) {
                            let date = modified.clone().unwrap_or_else(|| today.clone());
                            *by_date.entry(date).or_insert(0) += 1;
                        }
                    }
                    let new_count: usize = by_date.values().sum();
                    if new_count > 0 {
                        tracing::info!(
                            "[Kaynak-İzleyici] {title}: {new_count} yeni materyal (tarihler: {tarihler})",
                            tarihler = by_date
                                .iter()
                                .map(|(d, c)| format!("{d} x{c}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        for (date, count) in &by_date {
                            self.push_alert(title, *count, date);
                        }
                        out.push((title.clone(), new_count));
                    }
                    st.insert(
                        site_id.clone(),
                        current.keys().cloned().collect::<Vec<_>>(),
                    );
                }
            }
        }

        // Tum dersler 0 anahtar dondurduyse bu buyuk ihtimalle ag hatasidir:
        // kelepceyi 90 dakikaya... 90 saniyeye cekip hemen tekrar denemek daha
        // makul; "basarisiz tarayi taza sayma" tuzağına düşmeyelim.
        if out.is_empty() && !courses.is_empty() {
            let herhangi_dolu = self.state.lock().unwrap().values().any(|v| !v.is_empty());
            if !herhangi_dolu {
                *self.last_scan.lock().unwrap() =
                    Some(Instant::now() - Duration::from_secs(600) + Duration::from_secs(90));
                tracing::warn!("[Kaynak-İzleyici] tarama bos dondu; 90 sn icinde tekrar denenecek");
            }
        }

        let snapshot = self.state.lock().unwrap().clone();
        if let Ok(data) = serde_json::to_vec_pretty(&snapshot) {
            let _ = std::fs::write(&self.state_file, data);
        }
        out
    }

    /// Ders başına indirilebilir dosya listesi (Content API "Kaynaklar").
    /// Mobil panelin indirme merkezini besler; dosya adı, tür, boyut ve
    /// gerçek değişim tarihini taşır.
    pub async fn course_files(&self, site_id: &str) -> Vec<Value> {
        let mut out = Vec::new();
        let Some(j) = self
            .get_json(&format!("{BASE}/direct/content/site/{site_id}.json"))
            .await
        else {
            return out;
        };
        let Some(coll) = j.get("content_collection").and_then(Value::as_array) else {
            return out;
        };
        for item in coll {
            let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
            // Klasörler (collection) indirme listesine girmez.
            if ty.is_empty() || ty == "collection" {
                continue;
            }
            let Some(u) = item.get("url").and_then(Value::as_str) else {
                continue;
            };
            let title = item.get("title").and_then(Value::as_str).unwrap_or("dosya");
            out.push(json!({
                "title": title,
                "type": ty,
                "kind": content_kind(ty),
                "size": item.get("size").and_then(Value::as_i64).unwrap_or(0),
                "modified": item
                    .get("modifiedDate")
                    .and_then(Value::as_str)
                    .and_then(compact_to_date),
                "url": u,
            }));
        }
        out.sort_by(|a, b| {
            b.get("modified")
                .and_then(Value::as_str)
                .unwrap_or("")
                .cmp(a.get("modified").and_then(Value::as_str).unwrap_or(""))
        });
        out
    }

    async fn get_text(&self, url: &str) -> Option<String> {
        let res = self
            .sakai
            .http
            .get(url)
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.text().await.ok()
    }

    async fn get_json(&self, url: &str) -> Option<Value> {
        let text = self.get_text(url).await?;
        serde_json::from_str(&text).ok()
    }

    /// Bir dersin iki kaynağından (Kaynaklar + Ders İçerikleri) imza kümeleri.
    /// Değer: kaynağın Sakai'deki gerçek değişim tarihi ("YYYY-MM-DD");
    /// Lesson Builder kaynaklarında tarih yoktur (None).
    async fn course_keys(&self, site_id: &str) -> std::collections::HashMap<String, Option<String>> {
        let mut keys: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();

        // 1) Kaynaklar (Content API): modifiedDate gerçek yükleme tarihidir.
        if let Some(j) = self
            .get_json(&format!("{BASE}/direct/content/site/{site_id}.json"))
            .await
        {
            if let Some(coll) = j.get("content_collection").and_then(Value::as_array) {
                for item in coll {
                    if item.get("type").and_then(Value::as_str) == Some("collection") {
                        continue;
                    }
                    let modified = item
                        .get("modifiedDate")
                        .and_then(Value::as_str)
                        .and_then(compact_to_date);
                    if let Some(u) = item.get("url").and_then(Value::as_str) {
                        keys.insert(format!("res:{u}"), modified);
                    }
                }
            }
        }

        // 2) Ders İçerikleri (Lesson Builder)
        if let Some(site) = self
            .get_json(&format!("{BASE}/direct/site/{site_id}.json"))
            .await
        {
            if let Some(pages) = site.get("sitePages").and_then(Value::as_array) {
                for p in pages {
                    let t = p
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    if !(t.contains("i̇çerik")
                        || t.contains("icerik")
                        || t.contains("lesson")
                        || t.contains("izlence"))
                    {
                        continue;
                    }
                    let Some(p_url) = p.get("url").and_then(Value::as_str) else {
                        continue;
                    };
                    let p_url = if p_url.starts_with("http") {
                        p_url.to_string()
                    } else {
                        format!("{BASE}{p_url}")
                    };
                    let Some(html) = self.get_text(&p_url).await else {
                        continue;
                    };
                    // tool yerleşimi
                    let tool_re =
                        Regex::new(r#"href="(/portal/site/[^/]+/tool/[a-z0-9-]{36})"#).unwrap();
                    let tool_url = match tool_re.captures(&html) {
                        Some(c) => format!("{BASE}{}", &c[1]),
                        None => continue,
                    };
                    seeds_from_picker(self, &tool_url, &mut keys).await;
                }
            }
        }
        keys
    }
}

/// PagePicker alt sayfalarını ve her alt sayfadaki dosya anahtarlarını toplar.
/// Lesson Builder kaynaklarının net bir değişim tarihi olmadığından değer None.
async fn seeds_from_picker(
    w: &ResourceWatcher,
    tool_url: &str,
    keys: &mut std::collections::HashMap<String, Option<String>>,
) {
    let Some(picker) = w
        .get_text(&format!("{tool_url}/PagePicker?source=summary"))
        .await
    else {
        return;
    };
    keys.insert(format!("lb:tool:{tool_url}"), None);

    let sub_re = Regex::new(r#"href="([^"]*ShowPage\?[^"]*itemId=(\d+)[^"]*)""#).unwrap();
    let subs: Vec<(String, String)> = sub_re
        .captures_iter(&picker)
        .filter_map(|c| {
            let href = c[1].replace("&amp;", "&");
            let full = if href.starts_with("http") {
                href
            } else {
                format!("{BASE}{href}")
            };
            Some((full, c[2].to_string()))
        })
        .collect();

    for (sub_url, item_id) in subs {
        keys.insert(format!("lb:page:{item_id}"), None);
        if let Some(html) = w.get_text(&sub_url).await {
            let lb_re = Regex::new(r#"href="([^"]*access/lessonbuilder/item/[^"]+)""#).unwrap();
            for c in lb_re.captures_iter(&html) {
                let href = c[1].replace("&amp;", "&");
                keys.insert(format!("lb:{href}"), None);
            }
        }
    }
}

/// KAYNAK havuz karti uretir. `date` kaynagin gercek Sakai tarihidir;
/// tazelik bayraklari bu tarihten hesaplanir (tarama gününden değil).
fn json_card(course: &str, count: usize, date: &str) -> Value {
    let clean = {
        let re = regex::Regex::new(r"\s*\d+\.Sube.*$").unwrap();
        re.replace_all(course, "").trim().to_string()
    };
    let hafta_once = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();
    let within_7d = date >= hafta_once.as_str();
    serde_json::json!({
        "id": format!("kaynak-{}", city_hash(&clean, date)),
        "type": "KAYNAK",
        "subject": "Yeni ders kaynakları eklendi!",
        "body": format!("{count} yeni materyal"),
        "sender": "Ders Kaynakları",
        "course": clean,
        "date": date,
        "is_recent": within_7d,
        "is_within_7d": within_7d,
        "is_cancellation": false,
    })
}

/// MIME türünden kısa dosya sınıfı etiketi (panel ikonu/seçimi için).
fn content_kind(ty: &str) -> &'static str {
    if ty.contains("pdf") {
        "PDF"
    } else if ty.contains("presentation") || ty.contains("powerpoint") || ty.contains("officedocument.presentationml") {
        "SUNUM"
    } else if ty.contains("word") || ty.contains("officedocument.wordprocessingml") || ty.contains("text/plain") {
        "DÖKÜMAN"
    } else if ty.contains("sheet") || ty.contains("excel") || ty.contains("officedocument.spreadsheetml") {
        "TABLO"
    } else if ty.starts_with("image/") || ty.contains("jpeg") || ty.contains("png") {
        "GÖRSEL"
    } else if ty.contains("zip") || ty.contains("rar") || ty.contains("compressed") {
        "ARŞİV"
    } else if ty.starts_with("video/") || ty.contains("audio") {
        "MEDYA"
    } else {
        "DOSYA"
    }
}

/// Sakai'i compact "YYYYMMDDHHMMSSmmm" tarihini "YYYY-MM-DD"ye cevirir.
fn compact_to_date(raw: &str) -> Option<String> {
    if raw.len() < 8 || !raw[..8].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (y, rest) = raw.split_at(4);
    let month = &rest[0..2];
    let day = &rest[2..4];
    let (mi, di) = (month.parse::<u32>().ok()?, day.parse::<u32>().ok()?);
    if !(1..=12).contains(&mi) || !(1..=31).contains(&di) {
        return None;
    }
    Some(format!("{y}-{mi:0>2}-{di:0>2}"))
}

fn city_hash(course: &str, date: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in course.bytes().chain(date.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let mut s = String::new();
    for ch in format!("{h:X}").chars().take(8) {
        s.push(ch);
    }
    s
}
