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
    next_scan_at: Mutex<Option<Instant>>,
    /// İndirme merkezi listesi önbelleği (2 dk): ders dosyaları tekrar
    /// tekrar kazınmaz, panel ve ayna aynı listeden beslenir.
    listing_cache: Mutex<Option<(Instant, Vec<Value>)>>,
    listing_inflight: tokio::sync::Mutex<()>,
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
            next_scan_at: Mutex::new(None),
            listing_cache: Mutex::new(None),
            listing_inflight: tokio::sync::Mutex::new(()),
        }
    }

    pub fn invalidate_listing(&self) { self.listing_cache.lock().unwrap().take(); }

    pub fn clear(&self) {
        self.state.lock().unwrap().clear();
        *self.next_scan_at.lock().unwrap() = None;
        self.listing_cache.lock().unwrap().take();
        let _ = std::fs::remove_file(&self.state_file);
        let _ = std::fs::remove_file(&self.alerts_file);
    }

    fn load_alerts(&self) -> AlertMap {
        std::fs::read_to_string(&self.alerts_file)
            .ok()
            .and_then(|t| serde_json::from_str::<AlertMap>(&t).ok())
            .unwrap_or_default()
    }

    fn push_alert(&self, site_id: &str, course: &str, count: usize, date: &str) {
        let today = chrono::Local::now().date_naive();
        let mut map = self.load_alerts();
        map.retain(|_, card| current_resource_alert(card, today));
        let key = format!("{site_id}|{date}");
        let previous = map.get(&key).and_then(|v| v["count"].as_u64()).unwrap_or(0);
        map.insert(key, json_card(site_id, course, count + previous as usize, date));
        let _ = super::http::write_secret_atomic(&self.alerts_file, &serde_json::to_vec_pretty(&map).unwrap_or_default());
    }

    pub fn active_alerts(&self) -> Vec<Value> {
        let today = chrono::Local::now().date_naive();
        self.load_alerts().into_values().filter_map(|mut card| {
            if !current_resource_alert(&card, today) {
                return None;
            }
            card["is_recent"] = json!(card["date"].as_str() == Some(today.to_string().as_str()));
            card["is_within_7d"] = json!(true);
            Some(card)
        }).collect()
    }

    pub async fn scan(&self, courses: &[(String, String)]) -> Vec<(String, usize)> {
        {
            let mut next = self.next_scan_at.lock().unwrap();
            let now = Instant::now();
            if let Some(t) = *next {
                if now < t {
                    return Vec::new();
                }
            }
            *next = Some(now + Duration::from_secs(180));
        }

        let today = chrono::Local::now().date_naive();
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
                    let mut seen: HashSet<String> = prev.into_iter().collect();
                    let mut by_date: BTreeMap<String, usize> = BTreeMap::new();
                    for (key, created) in current {
                        if seen.insert(key) {
                            if let Some(date) = created.filter(|date| recent_resource_date(date, today)) {
                                *by_date.entry(date).or_insert(0) += 1;
                            }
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
                            self.push_alert(site_id, title, *count, date);
                        }
                        out.push((title.clone(), new_count));
                    }
                    st.insert(site_id.clone(), seen.into_iter().collect());
                }
            }
        }

        // Tum dersler 0 anahtar dondurduyse bu buyuk ihtimalle ag hatasidir:
        // kelepceyi 90 dakikaya... 90 saniyeye cekip hemen tekrar denemek daha
        // makul; "basarisiz tarayi taza sayma" tuzağına düşmeyelim.
        if out.is_empty() && !courses.is_empty() {
            let herhangi_dolu = self.state.lock().unwrap().values().any(|v| !v.is_empty());
            if !herhangi_dolu {
                *self.next_scan_at.lock().unwrap() = Some(Instant::now() + Duration::from_secs(90));
                tracing::warn!("[Kaynak-İzleyici] tarama bos dondu; 90 sn icinde tekrar denenecek");
            }
        }

        let snapshot = self.state.lock().unwrap().clone();
        if let Ok(data) = serde_json::to_vec_pretty(&snapshot) {
            let _ = super::http::write_secret_atomic(&self.state_file, &data);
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
        let mut out = out;
        // 2) Ders İçerikleri (Lesson Builder): hoca dosyaları "Kaynaklar"
        // yerine buraya da koyabilir; canlı ders kayıtları çoğunlukla burada.
        let mut seen: HashSet<String> = out
            .iter()
            .filter_map(|f| f.get("url").and_then(Value::as_str).map(str::to_string))
            .collect();
        for f in self.lesson_files(site_id).await {
            let url = f
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if url.is_empty() || seen.contains(&url) {
                continue;
            }
            seen.insert(url);
            out.push(f);
        }
        // Önce "Kaynaklar" (tarihli), sonra LB ögeleri; grup içinde tarih.
        out.sort_by(|a, b| {
            let key = |v: &Value| {
                let lb = if v.get("source") == Some(&json!("LB")) { 1 } else { 0 };
                let m = v.get("modified").and_then(Value::as_str).unwrap_or("");
                (lb, m.to_string())
            };
            key(b).cmp(&key(a))
        });
        out
    }

    /// Tüm derslerin indirilebilir öge listesi (2 dk önbellek + tek-uçuş).
    pub async fn courses_listing(&self, courses: Vec<(String, String)>, force: bool) -> Vec<Value> {
        if !force {
            if let Some((at, v)) = self.listing_cache.lock().unwrap().clone() {
                if at.elapsed() < Duration::from_secs(120) {
                    return v;
                }
            }
        }
        let _guard = self.listing_inflight.lock().await;
        if !force {
            if let Some((at, v)) = self.listing_cache.lock().unwrap().clone() {
                if at.elapsed() < Duration::from_secs(120) {
                    return v;
                }
            }
        }
        use futures_util::stream::{self, StreamExt};
        let futs = courses
            .into_iter()
            .map(|(id, title)| {
                let this = self;
                async move {
                    let files = this.course_files(&id).await;
                    let parts: Vec<&str> = title.split_whitespace().take(2).collect();
                    let code = parts.join(" ");
                    json!({
                        "id": id,
                        "title": title,
                        "code": code,
                        "count": files.len(),
                        "total_size": files.iter().filter_map(|f| f.get("size").and_then(Value::as_i64)).sum::<i64>(),
                        "items": files,
                    })
                }
            })
            .collect::<Vec<_>>();
        let list: Vec<Value> = stream::iter(futs)
            .buffer_unordered(4)
            .collect()
            .await;
        if list.iter().any(|c| c["count"].as_u64().unwrap_or(0) > 0) {
            *self.listing_cache.lock().unwrap() = Some((Instant::now(), list.clone()));
        }
        list
    }

    /// İndirme merkezi önbelleğinden url → dosya/öge başlığı haritası.
    /// ZIP içindeki adlar URL kalıntısı değil, gerçek başlık olur.
    pub fn url_title_map(&self) -> std::collections::HashMap<String, String> {
        let mut out = std::collections::HashMap::new();
        if let Some((_, list)) = self.listing_cache.lock().unwrap().clone() {
            for c in list.iter() {
                if let Some(items) = c.get("items").and_then(Value::as_array) {
                    for f in items {
                        if let (Some(u), Some(t)) = (
                            f.get("url").and_then(Value::as_str),
                            f.get("title").and_then(Value::as_str),
                        ) {
                            out.entry(u.to_string()).or_insert_with(|| t.to_string());
                        }
                    }
                }
            }
        }
        out
    }

    /// Lesson Builder (Ders İçerikleri) sayfalarındaki indirilebilir ögeler.
    /// Portal sayfası tool iframe'ini JS ile kurduğu için klasik
    /// `tool/...` href yakalaması çalışmıyor; sayfanın 302 yönlendirmesi
    /// tool yerleşimini verir — `/portal/tool/{id}/` PagePicker'ı taranır.
    async fn lesson_files(&self, site_id: &str) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        let Some(site) = self
            .get_json(&format!("{BASE}/direct/site/{site_id}.json"))
            .await
        else {
            return out;
        };
        let pages: Vec<String> = site
            .get("sitePages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let t = p.get("title").and_then(Value::as_str).unwrap_or("");
                        let tl = t.to_lowercase();
                        let is_lb = tl.contains("çerik")
                            || tl.contains("icerik")
                            || tl.contains("lesson")
                            || tl.contains("izlence");
                        if !is_lb {
                            return None;
                        }
                        p.get("id").and_then(Value::as_str).map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if pages.is_empty() {
            return out;
        }
        // Oturum cerezini tasiyan yonlendirmesiz istemci: 302 Location'dan
        // tool yerlesimini okuruz; cerezsiz istemci login yonlendirmesi
        // alir ve zincir bozulur.
        let no_redir = match reqwest::Client::builder()
            .cookie_provider(self.sakai.jar.clone())
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .user_agent("Mozilla/5.0 (X11; Linux x86_64) Chrome/124")
            .build()
        {
            Ok(c) => c,
            Err(_) => return out,
        };
        let anchor_re = Regex::new(
            r#"<a[^>]*href="([^"]+access/lessonbuilder/item/\d+[^"]*)"[^>]*>(.*?)</a>"#,
        )
        .unwrap();
        let html_stripper = Regex::new(r"<[^>]+>").unwrap();
        for page_id in pages {
            let page_url = format!("{BASE}/portal/site/{site_id}/page/{page_id}");
            let Ok(res) = no_redir.get(&page_url).send().await else {
                continue;
            };
            let loc = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let Some(tool) = loc.split("/tool/").nth(1) else {
                continue;
            };
            let tool = tool.trim_matches('/');
            let tool_url = format!("{BASE}/portal/tool/{tool}/");
            // c) LB ana sayfa ögeleri
            if let Some(html) = self.get_text(&tool_url).await {
                collect_lb_items(&html, &anchor_re, &html_stripper, &mut out);
            }
            // d) PagePicker alt sayfaları (hiyerarşik ders sayfaları)
            if let Some(picker) = self
                .get_text(&format!("{tool_url}PagePicker?source=summary"))
                .await
            {
                let sub_re = Regex::new(r#"href="([^"]*ShowPage\?[^"]*itemId=(\d+)[^"]*)""#).unwrap();
                let subs: Vec<String> = sub_re
                    .captures_iter(&picker)
                    .map(|c| c[1].replace("&amp;", "&"))
                    .collect();
                for sub in subs {
                    let full = if sub.starts_with("http") {
                        sub
                    } else {
                        format!("{BASE}{sub}")
                    };
                    if let Some(html) = self.get_text(&full).await {
                        collect_lb_items(&html, &anchor_re, &html_stripper, &mut out);
                    }
                }
            }
        }
        let mut seen: HashSet<String> = HashSet::new();
        out.retain(|f| {
            let u = f
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            !u.is_empty() && seen.insert(u)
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
    async fn course_keys(&self, site_id: &str) -> std::collections::HashMap<String, Option<String>> {
        let mut keys: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();

        if let Some(j) = self
            .get_json(&format!("{BASE}/direct/content/site/{site_id}.json"))
            .await
        {
            if let Some(coll) = j.get("content_collection").and_then(Value::as_array) {
                for item in coll {
                    if item.get("type").and_then(Value::as_str) == Some("collection") {
                        continue;
                    }
                    let created = item
                        .get("createdDate")
                        .and_then(Value::as_str)
                        .and_then(compact_to_date);
                    if let Some(u) = item.get("url").and_then(Value::as_str) {
                        keys.insert(format!("res:{u}"), created);
                    }
                }
            }
        }

        // 2) Ders İçerikleri (Lesson Builder): hoca dosyaları "Kaynaklar"
        // yerine buraya da yüklerse KAYNAK kartı yine üretilir (canlı ders
        // kayıtları vb.). Eski araç-yerleşimi kazıması portalın JS
        // çerçevesine geçmesiyle kör kaldı; iz artık lesson_files'ın
        // page -> 302 tool -> PagePicker zinciridir.
        for f in self.lesson_files(site_id).await {
            if let Some(u) = f.get("url").and_then(Value::as_str) {
                keys.insert(format!("lb:{u}"), None);
            }
        }
        keys
    }
}

fn recent_resource_date(date: &str, today: chrono::NaiveDate) -> bool {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .is_ok_and(|date| (0..=7).contains(&(today - date).num_days()))
}

pub(crate) fn current_resource_alert(card: &Value, today: chrono::NaiveDate) -> bool {
    card["source_created_date"] == true
        && card["date"].as_str().is_some_and(|date| recent_resource_date(date, today))
}

fn json_card(site_id: &str, course: &str, count: usize, date: &str) -> Value {
    let clean = {
        let re = regex::Regex::new(r"\s*\d+\.Sube.*$").unwrap();
        re.replace_all(course, "").trim().to_string()
    };
    let course_code = crate::clients::courses::CourseManager::extract_code_from_title(course);
    let hafta_once = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();
    let within_7d = date >= hafta_once.as_str();
    serde_json::json!({
        "id": format!("kaynak-{}", city_hash(&clean, date)),
        "type": "KAYNAK",
        "site_id": site_id,
        "course_code": course_code,
        "subject": "Yeni ders kaynakları eklendi!",
        "body": format!("{count} yeni materyal"),
        "count": count,
        "source_created_date": true,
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

/// Lesson Builder HTML'indeki öge bağlantılarını listeye çevirir.
fn collect_lb_items(
    html: &str,
    anchor_re: &Regex,
    html_stripper: &Regex,
    out: &mut Vec<Value>,
) {
    for c in anchor_re.captures_iter(html) {
        let href = c[1].replace("&amp;", "&");
        let full = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("{BASE}{href}")
        };
        let title_html = c.get(2).map(|m| m.as_str()).unwrap_or("");
        let title = html_stripper
            .replace_all(title_html, "")
            .trim()
            .to_string();
        let title = if title.is_empty() {
            "Ders içeriği".to_string()
        } else {
            title
        };
        // LB baglantisinda uzanti yoktur; tur etiketi basliktan turetilir.
        let ext = extension_of(&full);
        let ext = if ext.is_empty() {
            let t = title.rsplit_once('.');
            t.map(|(_, e)| format!(".{}", e.to_lowercase()))
                .unwrap_or_default()
        } else {
            ext
        };
        out.push(json!({
            "title": title,
            "type": "lesson-item",
            "kind": content_kind(&ext),
            "size": 0,
            "modified": Value::Null,
            "source": "LB",
            "url": full,
        }));
    }
}

/// URL'den sanal uzantı çıkarır (tür etiketi için; LB'de boyut bilinmez).
fn extension_of(url: &str) -> String {
    let last = url.rsplit('/').next().unwrap_or("");
    let stem = last.split('?').next().unwrap_or("");
    match stem.rsplit_once('.') {
        Some((_, ext)) => format!(".{}", ext.to_lowercase()),
        None => String::new(),
    }
}

/// Sakai'i compact "YYYYMMDDHHMMSSmmm" tarihini "YYYY-MM-DD"ye cevirir.
fn compact_to_date(raw: &str) -> Option<String> {
    if !raw.as_bytes().get(..8).is_some_and(|bytes| bytes.iter().all(u8::is_ascii_digit)) {
        return raw.get(..10).and_then(|date| chrono::NaiveDate::parse_from_str(date,"%Y-%m-%d").ok()).map(|date| date.to_string());
    }
    if raw.len() < 8 {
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

#[cfg(test)]
mod resource_alert_tests {
    use super::*;

    #[test]
    fn only_recent_verified_uploads_show_as_new() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert!(current_resource_alert(&json!({"date":"2026-12-17","source_created_date":true}), today));
        for card in [
            json!({"date":"2026-12-17","is_recent":true}),
            json!({"date":"2026-12-01","source_created_date":true,"is_recent":true}),
            json!({"date":"2026-12-25","source_created_date":true}),
        ] {
            assert!(!current_resource_alert(&card, today));
        }
    }
}
