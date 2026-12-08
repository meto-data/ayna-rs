use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, NaiveDate};
use html_escape::decode_html_entities;
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};

use super::http::{add_deu_tls_roots, text_with_spaces};

const FLASH_NEWS_URL: &str = "https://iibf.deu.edu.tr/category/flas-haber-duyuru/";
const STUDENT_AFFAIRS_URL: &str = "https://iibf.deu.edu.tr/category/ogrenci-isleri/";
const DEU_GENERAL_FEED_URL: &str = "https://www.deu.edu.tr/duyurular/feed/";
const DEU_GENERAL_HTML_URL: &str = "https://www.deu.edu.tr/tum-duyurular/";

const MONTHS_TR_SHORT: [&str; 12] = [
    "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
];

pub struct NewsResult {
    pub items: Vec<Value>,
    pub scope: &'static str,
    pub title: &'static str,
}

pub fn is_iibf_faculty(fakulte: &str, bolum: &str) -> Option<bool> {
    let f = tr_lower_news(fakulte);
    if !f.is_empty() {
        return Some(f.contains("iktisadi") || f.contains("iibf"));
    }
    let b = tr_lower_news(bolum);
    if !b.is_empty() {
        let is_iibf_dept = [
            "yönetim bilişim",
            "yonetim bilisim",
            "iktisat",
            "işletme",
            "isletme",
            "maliye",
            "ekonometri",
            "kamu yönetimi",
            "kamu yonetimi",
            "uluslararası ilişkiler",
            "uluslararasi iliskiler",
            "çalışma ekonomisi",
            "calisma ekonomisi",
        ]
        .iter()
        .any(|kw| b.contains(kw));
        if is_iibf_dept {
            return Some(true);
        }
    }
    None
}

pub struct IibfNewsClient {
    cache: Mutex<HashMap<String, (Instant, Vec<Value>)>>,
    http: reqwest::Client,
}

impl IibfNewsClient {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
            http: add_deu_tls_roots(reqwest::Client::builder())
                .timeout(Duration::from_secs(10))
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
                .build()
                .expect("IIBF client"),
        }
    }

    async fn fetch_category(
        &self,
        url: &str,
        category: &str,
        icon: &str,
        limit: usize,
    ) -> Vec<Value> {
        let Ok(res) = self.http.get(url).send().await else {
            return Vec::new();
        };
        if !res.status().is_success() {
            return Vec::new();
        }
        let html = res.text().await.unwrap_or_default();
        let doc = Html::parse_document(&html);

        let div_sel = Selector::parse("div").unwrap();
        let id_sel = Selector::parse("[id]").unwrap();
        let mut posts: Vec<ElementRef> = doc
            .select(&div_sel)
            .filter(|d| {
                let class = d.value().attr("class").unwrap_or("");
                class.split_whitespace().any(|c| c == "post")
                    && class.split_whitespace().any(|c| c == "type-post")
            })
            .collect();
        if posts.is_empty() {
            posts = doc
                .select(&id_sel)
                .filter(|d| d.value().attr("id").unwrap_or("").starts_with("post-"))
                .collect();
        }

        let day_sel = Selector::parse("[class]").unwrap();
        let h2_sel = Selector::parse("h2").unwrap();
        let a_sel = Selector::parse("a").unwrap();
        let p_sel = Selector::parse("p").unwrap();
        let mut items = Vec::new();

        for post in posts.into_iter().take(limit) {
            let day = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-day"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let month = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-month"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let year = post
                .select(&day_sel)
                .find(|e| e.value().attr("class").unwrap_or("").contains("post-year"))
                .map(text_with_spaces)
                .unwrap_or_default();
            let date_str = format!("{day} {month} {year}").trim().to_string();

            let (title, link) = if let Some(h2) = post.select(&h2_sel).next() {
                if let Some(a) = h2.select(&a_sel).next() {
                    (
                        text_with_spaces(a),
                        a.value().attr("href").unwrap_or("").to_string(),
                    )
                } else {
                    (text_with_spaces(h2), String::new())
                }
            } else if let Some(a) = post.select(&a_sel).next() {
                (
                    text_with_spaces(a),
                    a.value().attr("href").unwrap_or("").to_string(),
                )
            } else {
                (String::new(), String::new())
            };
            if title.chars().count() < 3 {
                continue;
            }

            let desc = post
                .select(&p_sel)
                .find(|p| {
                    let class = p.value().attr("class").unwrap_or("");
                    !class.contains("post-")
                })
                .map(text_with_spaces)
                .unwrap_or_else(|| title.clone());

            let resolved_date = if date_str.is_empty() {
                format_tr_date(Local::now().date_naive())
            } else {
                date_str
            };
            let recent = check_is_recent(&resolved_date, 7);
            items.push(json!({
                "tarih": resolved_date,
                "kategori": category,
                "baslik": title,
                "link": link,
                "ozet": desc,
                "icon": icon,
                "is_recent": recent,
            }));
        }
        items
    }

    async fn get_category(
        &self,
        key: &str,
        url: &str,
        category: &str,
        icon: &str,
        limit: usize,
        force_refresh: bool,
    ) -> Vec<Value> {
        if !force_refresh {
            if let Some((at, items)) = self.cache.lock().unwrap().get(key) {
                if at.elapsed() < Duration::from_secs(900) && !items.is_empty() {
                    return items.iter().take(limit).cloned().collect();
                }
            }
        }
        let items = self.fetch_category(url, category, icon, limit).await;
        if !items.is_empty() {
            self.cache
                .lock()
                .unwrap()
                .insert(key.to_string(), (Instant::now(), items.clone()));
        }
        items.into_iter().take(limit).collect()
    }

    async fn fetch_deu_general(&self, limit: usize) -> Vec<Value> {
        if let Ok(res) = self.http.get(DEU_GENERAL_FEED_URL).send().await {
            if res.status().is_success() {
                let xml = res.text().await.unwrap_or_default();
                let items = parse_deu_rss(&xml, limit);
                if !items.is_empty() {
                    return items;
                }
            }
        }
        if let Ok(res) = self.http.get(DEU_GENERAL_HTML_URL).send().await {
            if res.status().is_success() {
                let html = res.text().await.unwrap_or_default();
                return parse_deu_tum_duyurular(&html, limit);
            }
        }
        Vec::new()
    }

    async fn get_deu_general(&self, limit: usize, force_refresh: bool) -> Vec<Value> {
        if !force_refresh {
            if let Some((at, items)) = self.cache.lock().unwrap().get("deu_general") {
                if at.elapsed() < Duration::from_secs(900) && !items.is_empty() {
                    return items.iter().take(limit).cloned().collect();
                }
            }
        }
        let items = self.fetch_deu_general(limit.max(10)).await;
        if !items.is_empty() {
            self.cache
                .lock()
                .unwrap()
                .insert("deu_general".to_string(), (Instant::now(), items.clone()));
        }
        items.into_iter().take(limit).collect()
    }

    pub async fn get_news_for_student(
        &self,
        limit: usize,
        force_refresh: bool,
        is_iibf: bool,
        allow_faculty: bool,
        allow_deu_general: bool,
    ) -> NewsResult {
        if !allow_faculty && !allow_deu_general {
            return NewsResult {
                items: Vec::new(),
                scope: "disabled_by_filter",
                title: "DUYURULAR KAPALI",
            };
        }
        if !is_iibf || !allow_faculty {
            if !allow_deu_general {
                return NewsResult {
                    items: Vec::new(),
                    scope: "disabled_by_filter",
                    title: "DUYURULAR KAPALI",
                };
            }
            let deu = self.get_deu_general(limit.max(5), force_refresh).await;
            return NewsResult {
                items: deu.into_iter().take(limit).collect(),
                scope: "deu_general",
                title: "DEÜ GENEL DUYURULARI",
            };
        }

        let (flash, student, deu) = if allow_deu_general {
            tokio::join!(
                self.get_category(
                    "flash",
                    FLASH_NEWS_URL,
                    "Flaş Haber",
                    "fa-solid fa-bolt",
                    limit * 2,
                    force_refresh,
                ),
                self.get_category(
                    "student",
                    STUDENT_AFFAIRS_URL,
                    "Öğrenci İşleri",
                    "fa-solid fa-graduation-cap",
                    limit * 2,
                    force_refresh,
                ),
                self.get_deu_general(limit * 2, force_refresh),
            )
        } else {
            let (f, s) = tokio::join!(
                self.get_category(
                    "flash",
                    FLASH_NEWS_URL,
                    "Flaş Haber",
                    "fa-solid fa-bolt",
                    limit * 2,
                    force_refresh,
                ),
                self.get_category(
                    "student",
                    STUDENT_AFFAIRS_URL,
                    "Öğrenci İşleri",
                    "fa-solid fa-graduation-cap",
                    limit * 2,
                    force_refresh,
                ),
            );
            (f, s, Vec::new())
        };

        let mut seen = std::collections::HashSet::new();
        let mut iibf_merged = Vec::new();
        for it in flash.iter().chain(student.iter()) {
            let key = dedup_news_key(it);
            if seen.insert(key) {
                iibf_merged.push(it.clone());
            }
        }
        iibf_merged.sort_by(|a, b| {
            let da = parse_tr_date(a.get("tarih").and_then(Value::as_str).unwrap_or(""));
            let db = parse_tr_date(b.get("tarih").and_then(Value::as_str).unwrap_or(""));
            db.cmp(&da)
        });

        // İİBF duyurularını önceliklendir, en fazla 2 yeni/güncel DEÜ Genel duyurusu ekle
        // (İİBF boş dönerse tüm liste DEÜ Genel'den dolar).
        let deu_cap = if !allow_deu_general {
            0
        } else if iibf_merged.is_empty() {
            limit
        } else {
            2.min(limit)
        };
        let mut deu_selected = Vec::new();
        for it in deu {
            if deu_selected.len() >= deu_cap {
                break;
            }
            let key = dedup_news_key(&it);
            if seen.insert(key) {
                deu_selected.push(it);
            }
        }

        let iibf_take = limit.saturating_sub(deu_selected.len());
        let mut merged: Vec<Value> = iibf_merged.into_iter().take(iibf_take).collect();
        merged.extend(deu_selected);
        merged.sort_by(|a, b| {
            let da = parse_tr_date(a.get("tarih").and_then(Value::as_str).unwrap_or(""));
            let db = parse_tr_date(b.get("tarih").and_then(Value::as_str).unwrap_or(""));
            db.cmp(&da)
        });
        merged.truncate(limit);

        let has_iibf = merged.iter().any(|it| {
            it.get("kategori").and_then(Value::as_str) != Some("DEÜ Genel")
        });
        let has_deu = merged.iter().any(|it| {
            it.get("kategori").and_then(Value::as_str) == Some("DEÜ Genel")
        });
        let (scope, title) = match (has_iibf, has_deu) {
            (true, true) => ("iibf_and_deu", "İİBF & DEÜ DUYURULARI"),
            (true, false) => ("iibf_only", "İİBF & ÖĞRENCİ İŞLERİ DUYURULARI"),
            (false, true) => ("deu_general", "DEÜ GENEL DUYURULARI"),
            (false, false) => ("empty", "İİBF & DEÜ DUYURULARI"),
        };

        NewsResult {
            items: merged,
            scope,
            title,
        }
    }

    pub async fn get_all_news(&self, limit: usize, force_refresh: bool) -> Vec<Value> {
        self.get_news_for_student(limit, force_refresh, true, true, true)
            .await
            .items
    }
}

fn tr_lower_news(s: &str) -> String {
    s.trim()
        .replace('İ', "i")
        .replace('I', "ı")
        .to_lowercase()
}

fn dedup_news_key(it: &Value) -> String {
    it.get("baslik")
        .and_then(Value::as_str)
        .map(tr_lower_news)
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_cdata_and_tags(raw: &str) -> String {
    let trimmed = raw.trim();
    let un_cdata = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(trimmed);
    let decoded = decode_html_entities(un_cdata);
    let mut out = String::with_capacity(decoded.len());
    let mut in_tag = false;
    for ch in decoded.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_xml_tag(block: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let Some(start) = block.find(&open) else {
        return String::new();
    };
    let after_open = &block[start + open.len()..];
    let Some(gt) = after_open.find('>') else {
        return String::new();
    };
    let body = &after_open[gt + 1..];
    let Some(end) = body.find(&close) else {
        return String::new();
    };
    strip_cdata_and_tags(&body[..end])
}

fn format_tr_date(d: NaiveDate) -> String {
    let m = MONTHS_TR_SHORT
        .get(d.month0() as usize)
        .copied()
        .unwrap_or("Oca");
    format!("{:02} {} {}", d.day(), m, d.year())
}

fn parse_deu_rss(xml: &str, limit: usize) -> Vec<Value> {
    let mut items = Vec::new();
    for chunk in xml.split("<item>").skip(1) {
        let block = chunk.split("</item>").next().unwrap_or(chunk);
        let title = extract_xml_tag(block, "title");
        if title.chars().count() < 3 {
            continue;
        }
        let link = extract_xml_tag(block, "link");
        let pub_date = extract_xml_tag(block, "pubDate");
        let desc = extract_xml_tag(block, "description");
        let date_str = DateTime::parse_from_rfc2822(&pub_date)
            .map(|dt| format_tr_date(dt.with_timezone(&Local).date_naive()))
            .unwrap_or_else(|_| format_tr_date(Local::now().date_naive()));
        let recent = check_is_recent(&date_str, 7);
        items.push(json!({
            "tarih": date_str,
            "kategori": "DEÜ Genel",
            "baslik": title,
            "link": link,
            "ozet": if desc.is_empty() { title.clone() } else { desc },
            "icon": "fa-solid fa-university",
            "is_recent": recent,
        }));
        if items.len() >= limit {
            break;
        }
    }
    items
}

fn parse_deu_tum_duyurular(html: &str, limit: usize) -> Vec<Value> {
    let doc = Html::parse_document(html);
    let card_sel = Selector::parse("div.news.type-news").unwrap();
    let link_sel = Selector::parse("h3.news-title a").unwrap();
    let desc_sel = Selector::parse("p.news-short-content").unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    let fallback_date = format_tr_date(Local::now().date_naive());

    for card in doc.select(&card_sel) {
        let Some(a) = card.select(&link_sel).next() else {
            continue;
        };
        let title = text_with_spaces(a);
        if title.chars().count() < 3 {
            continue;
        }
        let norm = tr_lower_news(&title);
        if !seen.insert(norm) {
            continue;
        }
        let link = a.value().attr("href").unwrap_or("").to_string();
        let desc = card
            .select(&desc_sel)
            .next()
            .map(text_with_spaces)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| title.clone());
        items.push(json!({
            "tarih": fallback_date,
            "kategori": "DEÜ Genel",
            "baslik": title,
            "link": link,
            "ozet": desc,
            "icon": "fa-solid fa-university",
            "is_recent": check_is_recent(&fallback_date, 7),
        }));
        if items.len() >= limit {
            break;
        }
    }
    items
}

fn month_number(month: &str) -> Option<u32> {
    match month.to_lowercase().as_str() {
        "oca" | "ocak" => Some(1),
        "şub" | "şubat" => Some(2),
        "mar" | "mart" => Some(3),
        "nis" | "nisan" => Some(4),
        "may" | "mayıs" => Some(5),
        "haz" | "haziran" => Some(6),
        "tem" | "temmuz" => Some(7),
        "ağu" | "ağustos" => Some(8),
        "eyl" | "eylül" => Some(9),
        "eki" | "ekim" => Some(10),
        "kas" | "kasım" => Some(11),
        "ara" | "aralık" => Some(12),
        _ => None,
    }
}

fn parse_tr_date(date: &str) -> NaiveDate {
    let trimmed = date.trim();
    for fmt in ["%d.%m.%Y", "%d/%m/%Y", "%Y-%m-%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(trimmed, fmt) {
            return d;
        }
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() >= 3 {
        if let (Ok(day), Some(month), Ok(year)) = (
            parts[0].parse::<u32>(),
            month_number(parts[1]),
            parts[2].parse::<i32>(),
        ) {
            if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
                return d;
            }
        }
    }
    NaiveDate::from_ymd_opt(2000, 1, 1).unwrap()
}

fn check_is_recent(date: &str, max_days: i64) -> bool {
    let d = parse_tr_date(date);
    let today = Local::now().date_naive();
    let diff = (today - d).num_days();
    diff >= 0 && diff <= max_days
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_and_tum_duyurular_parse_cleanly() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0"><channel>
            <item>
                <title>Ulusal Staj Programı 2027</title>
                <link>https://www.deu.edu.tr/duyurular/14204/</link>
                <pubDate>Fri, 06 Nov 2026 11:06:08 +0000</pubDate>
                <description><![CDATA[Değerli &amp; öğrencimiz &nbsp; başvurular başladı.]]></description>
            </item>
        </channel></rss>"#;
        let items = parse_deu_rss(xml, 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["baslik"], "Ulusal Staj Programı 2027");
        assert_eq!(items[0]["kategori"], "DEÜ Genel");
        assert_eq!(items[0]["tarih"], "06 Kas 2026");
        assert_eq!(
            items[0]["ozet"],
            "Değerli & öğrencimiz başvurular başladı."
        );

        let html = r#"
        <div class="su-tabs-pane">
            <div class="news type-news">
                <h3 class="news-title"><a href="https://www.deu.edu.tr/duyurular/1/">Örnek Duyuru</a></h3>
                <p class="news-short-content">Kısa özet</p>
            </div>
        </div>"#;
        let html_items = parse_deu_tum_duyurular(html, 5);
        assert_eq!(html_items.len(), 1);
        assert_eq!(html_items[0]["baslik"], "Örnek Duyuru");
        assert_eq!(html_items[0]["ozet"], "Kısa özet");
    }

    #[test]
    fn faculty_classification_detects_iibf_and_others() {
        assert_eq!(
            is_iibf_faculty("İktisadi ve İdari Bilimler Fakültesi", ""),
            Some(true)
        );
        assert_eq!(is_iibf_faculty("Mühendislik Fakültesi", ""), Some(false));
        assert_eq!(is_iibf_faculty("", "Yönetim Bilişim Sistemleri"), Some(true));
        assert_eq!(is_iibf_faculty("", ""), None);
    }
}
