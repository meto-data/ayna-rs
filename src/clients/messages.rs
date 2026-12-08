use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use scraper::{Html, Selector};
use tracing::{info, warn};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http::text_with_spaces;
use super::sakai::SakaiClient;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CourseMessage {
    pub course_title: String,
    pub site_id: String,
    pub tool_id: String,
    pub subject: String,
    pub date: String,
    pub sender: String,
    pub priority: String,
    pub detail_id: Option<String>,
    pub body: String,
}

pub struct SakaiMessageManager {
    sakai: Arc<SakaiClient>,
    tool_id_cache: Mutex<HashMap<String, String>>,
    tool_id_miss: Mutex<HashMap<String, Instant>>,
    body_cache: Mutex<HashMap<String, String>>,
}

impl SakaiMessageManager {
    pub fn new(sakai: Arc<SakaiClient>) -> Self {
        Self {
            sakai,
            tool_id_cache: Mutex::new(HashMap::new()),
            tool_id_miss: Mutex::new(HashMap::new()),
            body_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn clear(&self) {
        self.tool_id_cache.lock().unwrap().clear();
        self.tool_id_miss.lock().unwrap().clear();
        self.body_cache.lock().unwrap().clear();
    }

    pub async fn get_tool_id_for_site(&self, site_id: &str) -> Option<String> {
        if let Some(id) = self.tool_id_cache.lock().unwrap().get(site_id).cloned() {
            return Some(id);
        }
        // Kısa süre önce "bulunamadı" sonucu alınmışsa aynı başarısız istek
        // tekrar atılmasın: 1 saat negatif cache.
        if let Some(t) = self.tool_id_miss.lock().unwrap().get(site_id) {
            if t.elapsed() < Duration::from_secs(3600) {
                return None;
            }
        }
        let data = match self
            .sakai
            .get_json(&format!("/direct/site/{site_id}/pages.json"))
            .await
        {
            Some(d) => d,
            None => {
                warn!("[Sakai-Msg] {site_id}: pages.json alınamadı");
                return None;
            }
        };
        let pages = data.as_array()?;
        for page in pages {
            if let Some(tools) = page.get("tools").and_then(Value::as_array) {
                for tool in tools {
                    let reg_id = tool.get("toolId").and_then(Value::as_str).unwrap_or("");
                    if reg_id == "sakai.messages" || reg_id == "sakai.messageforums" {
                        if let Some(id) = tool.get("id").and_then(Value::as_str) {
                            self.tool_id_cache
                                .lock()
                                .unwrap()
                                .insert(site_id.to_string(), id.to_string());
                            return Some(id.to_string());
                        }
                    }
                }
            }
        }
        warn!("[Sakai-Msg] {site_id}: ileti aracı bulunamadı");
        self.tool_id_miss
            .lock()
            .unwrap()
            .insert(site_id.to_string(), Instant::now());
        None
    }

    pub async fn get_course_messages(
        &self,
        site_id: &str,
        course_title: &str,
    ) -> Vec<CourseMessage> {
        let Some(tool_id) = self.get_tool_id_for_site(site_id).await else {
            return Vec::new();
        };
        let reset_url = format!("/portal/tool-reset/{tool_id}");
        let Some(reset_html) = self.sakai.get_text(&reset_url).await else {
            warn!("[Sakai-Msg] {site_id}: tool-reset sayfası alınamadı");
            return Vec::new();
        };

        // Parse the reset form into owned values, then drop the DOM before awaiting.
        let parsed = {
            let doc = Html::parse_document(&reset_html);
            let form_sel = Selector::parse("form#msgForum").unwrap();
            let Some(form) = doc.select(&form_sel).next() else {
                warn!("[Sakai-Msg] {course_title}: msgForum formu yok (HTML boş/tanımsız)");
                return Vec::new();
            };
            let tr_sel = Selector::parse("tr").unwrap();
            let a_sel = Selector::parse("a").unwrap();
            let count_re = Regex::new(r"(\d+)\s*mesaj").unwrap();
            let mut gelen_link = None;
            for tr in form.select(&tr_sel) {
                let txt = text_with_spaces(tr);
                if txt.contains("Gelen") {
                    if let Some(c) = count_re.captures(&txt) {
                        if c[1].parse::<u32>().unwrap_or(0) > 0 {
                            gelen_link = tr.select(&a_sel).next();
                            break;
                        }
                    }
                }
            }
            let Some(gelen_link) = gelen_link else {
                info!("[Sakai-Msg] {course_title}: gelen kutusu eşleşmedi/0 mesaj");
                return Vec::new();
            };
            let action = form
                .value()
                .attr("action")
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("https://online.deu.edu.tr/portal/tool/{tool_id}"));
            let input_sel = Selector::parse("input").unwrap();
            let mut pairs: Vec<(String, String)> = form
                .select(&input_sel)
                .filter_map(|inp| {
                    inp.value().attr("name").map(|name| {
                        (
                            name.to_string(),
                            inp.value().attr("value").unwrap_or("").to_string(),
                        )
                    })
                })
                .collect();
            let onclick = gelen_link.value().attr("onclick").unwrap_or("");
            if let Ok(re) = Regex::new(r"'([^']+)':'([^']+)'") {
                for c in re.captures_iter(onclick) {
                    pairs.push((c[1].to_string(), c[2].to_string()));
                }
            }
            (action, pairs)
        };

        let Some(inbox_html) = self.sakai.post_form(&parsed.0, &parsed.1).await else {
            return Vec::new();
        };

        struct InboxRow {
            subject: String,
            date: String,
            sender: String,
            priority: String,
            detail_id: Option<String>,
            detail_key: Option<String>,
        }

        let (rows, post_url, form_pairs) = {
            let inbox = Html::parse_document(&inbox_html);
            let table_sel = Selector::parse("table[id]").unwrap();
            let Some(table) = inbox
                .select(&table_sel)
                .find(|t| t.value().attr("id").unwrap_or("").contains("pvtmsgs"))
            else {
                return Vec::new();
            };
            let form_inbox_sel = Selector::parse("form#prefs_pvt_form").unwrap();
            let form_inbox = inbox.select(&form_inbox_sel).next();
            let post_url = form_inbox
                .and_then(|f| f.value().attr("action"))
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("https://online.deu.edu.tr/portal/tool/{tool_id}"));
            let input_sel = Selector::parse("input").unwrap();
            let form_pairs: Vec<(String, String)> = form_inbox
                .map(|f| {
                    f.select(&input_sel)
                        .filter_map(|inp| {
                            inp.value().attr("name").map(|name| {
                                (
                                    name.to_string(),
                                    inp.value().attr("value").unwrap_or("").to_string(),
                                )
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            let td_sel = Selector::parse("td").unwrap();
            let span_sel = Selector::parse("span").unwrap();
            let row_sel = Selector::parse("tr").unwrap();
            let a_sel = Selector::parse("a").unwrap();

            let mut rows = Vec::new();
            for row in table.select(&row_sel) {
                let mut td_subj = None;
                let mut td_date = None;
                let mut td_created = None;
                let mut td_priority = None;
                for td in row.select(&td_sel) {
                    let class = td.value().attr("class").unwrap_or("");
                    if class.split_whitespace().any(|c| c == "specialLink") {
                        td_subj = Some(td);
                    } else if class.split_whitespace().any(|c| c == "date") {
                        td_date = Some(td);
                    } else if class.split_whitespace().any(|c| c == "created") {
                        td_created = Some(td);
                    } else if class.split_whitespace().any(|c| c == "priority") {
                        td_priority = Some(td);
                    }
                }
                let (Some(td_subj), Some(td_date)) = (td_subj, td_date) else {
                    continue;
                };
                let subj_a = td_subj.select(&a_sel).next();
                let subject = subj_a
                    .map(text_with_spaces)
                    .unwrap_or_else(|| text_with_spaces(td_subj));
                let date_str = td_date
                    .select(&span_sel)
                    .next()
                    .map(text_with_spaces)
                    .unwrap_or_else(|| text_with_spaces(td_date));
                let sender = td_created
                    .map(text_with_spaces)
                    .unwrap_or_else(|| "Öğretim Üyesi".into());
                let priority = td_priority
                    .map(text_with_spaces)
                    .unwrap_or_else(|| "Normal".into());

                let mut detail_id = None;
                let mut detail_key = None;
                if let Some(a) = subj_a {
                    if let Some(onclick) = a.value().attr("onclick") {
                        static RE_ONCLICK: std::sync::LazyLock<Regex> =
                            std::sync::LazyLock::new(|| Regex::new(r"'([^']+)':'([^']+)'").unwrap());
                        for c in RE_ONCLICK.captures_iter(onclick) {
                            if &c[1] == "current_msg_detail" {
                                detail_id = Some(c[2].to_string());
                            } else {
                                detail_key = Some(c[1].to_string());
                            }
                        }
                    }
                }
                rows.push(InboxRow {
                    subject,
                    date: date_str,
                    sender,
                    priority,
                    detail_id,
                    detail_key,
                });
            }
            (rows, post_url, form_pairs)
        };

        let mut messages = Vec::new();
        for row in rows {
            let cache_key = format!(
                "{}_{}_{}",
                site_id,
                row.detail_id.clone().unwrap_or_else(|| row.subject.clone()),
                row.date
            );
            let mut body = self
                .body_cache
                .lock()
                .unwrap()
                .get(&cache_key)
                .cloned()
                .unwrap_or_default();

            if body.is_empty() {
                if let (Some(detail_id), Some(detail_key)) =
                    (row.detail_id.clone(), row.detail_key.clone())
                {
                    let mut det_pairs = form_pairs.clone();
                    det_pairs.push((detail_key, detail_id.clone()));
                    det_pairs.push(("current_msg_detail".into(), detail_id));
                    if let Some(det_html) = self.sakai.post_form(&post_url, &det_pairs).await {
                        let det = Html::parse_document(&det_html);
                        let panel_sel = Selector::parse("div.textPanel").unwrap();
                        if let Some(panel) = det.select(&panel_sel).next() {
                            body = panel
                                .text()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join("\n");
                            let mut bc = self.body_cache.lock().unwrap();
                            // Bellek disiplini: gövde önbelleği sınırsız büyümez.
                            if bc.len() >= 2000 {
                                bc.clear();
                            }
                            bc.insert(cache_key.clone(), body.clone());
                        }
                    }
                }
            }

            messages.push(CourseMessage {
                course_title: course_title.to_string(),
                site_id: site_id.to_string(),
                tool_id: tool_id.clone(),
                subject: row.subject,
                date: row.date,
                sender: row.sender,
                priority: row.priority,
                detail_id: row.detail_id,
                body,
            });
        }
        info!("[Sakai-Msg] {course_title}: {} ileti", messages.len());
        messages
    }
}
