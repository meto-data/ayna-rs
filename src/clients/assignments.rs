use std::sync::Arc;

use scraper::Html;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sakai::SakaiClient;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawAssignment {
    pub id: String,
    pub title: String,
    pub site_id: String,
    pub due_date: String,
    pub due_epoch: i64,
    pub status: String,
    pub instructions: String,
    pub raw_instructions: String,
    pub is_submitted: bool,
    pub submitted_time: Option<Value>,
    pub grade: String,
    pub can_submit: bool,
}

pub struct AssignmentManager {
    sakai: Arc<SakaiClient>,
}

impl AssignmentManager {
    pub fn new(sakai: Arc<SakaiClient>) -> Self {
        Self { sakai }
    }

    pub async fn get_all_active_assignments(&self) -> Option<Vec<RawAssignment>> {
        if !self.sakai.is_logged_in() {
            return None;
        }
        let data = self.sakai.get_json("/direct/assignment/my.json").await?;
        let raw = data
            .get("assignment_collection")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if raw.is_empty() && !self.sakai.is_valid().await {
            return None;
        }

        let mut out = Vec::new();
        for asn in raw {
            let title = asn
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("İsimsiz Ödev")
                .to_string();
            let site_id = asn
                .get("context")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let due_iso = asn
                .get("dueTimeString")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let due_epoch = asn
                .get("dueTime")
                .and_then(|v| v.get("epochSecond"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let status = asn
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("Aktif")
                .to_string();
            let raw_instructions = asn
                .get("instructions")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let instructions = clean_html(&raw_instructions);

            let date_display = if due_iso.is_empty() {
                due_iso.clone()
            } else {
                chrono::DateTime::parse_from_rfc3339(&due_iso.replace('Z', "+00:00"))
                    .map(|dt| dt.format("%d %b %Y %H:%M").to_string())
                    .unwrap_or(due_iso.clone())
            };

            let mut is_submitted = false;
            let mut submitted_time = None;
            let mut grade = String::new();
            let can_submit = asn
                .get("canSubmit")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(subs) = asn.get("submissions").and_then(Value::as_array) {
                for sub in subs {
                    if sub
                        .get("userSubmission")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        if sub
                            .get("submitted")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                            || sub.get("timeSubmitted").is_some()
                        {
                            is_submitted = true;
                            submitted_time = sub.get("timeSubmitted").cloned();
                        }
                        grade = sub
                            .get("grade")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                    }
                }
            }

            out.push(RawAssignment {
                id: asn
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                title,
                site_id,
                due_date: date_display,
                due_epoch,
                status,
                instructions,
                raw_instructions,
                is_submitted,
                submitted_time,
                grade,
                can_submit,
            });
        }
        out.sort_by_key(|a| {
            if a.due_epoch > 0 {
                a.due_epoch
            } else {
                i64::MAX
            }
        });
        Some(out)
    }
}

pub fn clean_html(html: &str) -> String {
    if html.is_empty() {
        return String::new();
    }
    let doc = Html::parse_fragment(html);
    doc.root_element()
        .text()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
