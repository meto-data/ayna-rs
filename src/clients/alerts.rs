use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const CANCELLATION_KEYWORDS: &[&str] = &[
    "iptal",
    "yapılamayacaktır",
    "yapilamayacaktir",
    "yapılmayacaktır",
    "yapilmayacaktir",
    "gerçekleştirilemeyecektir",
    "gerceklestirilemeyecektir",
    "ertelenmiştir",
    "ertelenmistir",
    "ertelendi",
    "sağlık problemi",
    "saglik problemi",
    "telafi",
    "ders yapılmayacak",
    "ders yapilmayacak",
    "ders olmayacak",
];

#[derive(Serialize, Deserialize, Default)]
struct AlertStateFile {
    #[serde(default)]
    acknowledged_messages: Vec<String>,
    #[serde(default)]
    acknowledged_notifications: Vec<String>,
    #[serde(default)]
    acknowledged_announcements: Vec<String>,
    #[serde(default)]
    last_check_timestamp: f64,
}

pub struct AlertManager {
    state_file: PathBuf,
    acknowledged_messages: BTreeSet<String>,
    acknowledged_notifications: BTreeSet<String>,
    acknowledged_announcements: BTreeSet<String>,
}

impl AlertManager {
    pub fn new(state_file: PathBuf) -> Self {
        let mut s = Self {
            state_file,
            acknowledged_messages: BTreeSet::new(),
            acknowledged_notifications: BTreeSet::new(),
            acknowledged_announcements: BTreeSet::new(),
        };
        s.load();
        s
    }

    fn load(&mut self) {
        let Ok(text) = fs::read_to_string(&self.state_file) else {
            return;
        };
        let Ok(data) = serde_json::from_str::<AlertStateFile>(&text) else {
            return;
        };
        self.acknowledged_messages = data.acknowledged_messages.into_iter().collect();
        self.acknowledged_notifications =
            data.acknowledged_notifications.into_iter().collect();
        self.acknowledged_announcements =
            data.acknowledged_announcements.into_iter().collect();
    }

    pub fn save(&self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let data = AlertStateFile {
            acknowledged_messages: self.acknowledged_messages.iter().cloned().collect(),
            acknowledged_notifications: self
                .acknowledged_notifications
                .iter()
                .cloned()
                .collect(),
            acknowledged_announcements: self
                .acknowledged_announcements
                .iter()
                .cloned()
                .collect(),
            last_check_timestamp: now,
        };
        if let Some(parent) = self.state_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&data) {
            let tmp = self.state_file.with_extension("tmp");
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(tmp, &self.state_file);
            }
        }
    }

    pub fn hash_message(site_id: &str, sender: &str, date: &str, subject: &str) -> String {
        let raw = format!(
            "{}|{}|{}|{}",
            site_id,
            sender.trim(),
            date.trim(),
            subject.trim()
        )
        .to_lowercase();
        format!("{:x}", md5::compute(raw))
    }

    pub fn hash_announcement(title: &str, date: &str) -> String {
        let raw = format!("iibf|{}|{}", title.trim(), date.trim()).to_lowercase();
        format!("{:x}", md5::compute(raw))
    }

    pub fn is_cancellation(text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let lower = text.to_lowercase();
        CANCELLATION_KEYWORDS.iter().any(|k| lower.contains(k))
    }

    pub fn is_message_read(&self, hash: &str) -> bool {
        self.acknowledged_messages.contains(hash)
    }

    pub fn is_notification_read(&self, id: &str) -> bool {
        self.acknowledged_notifications.contains(id)
    }

    pub fn mark_message_read(&mut self, hash: &str) {
        self.acknowledged_messages.insert(hash.to_string());
        self.save();
    }

    pub fn compute_summary(
        &self,
        messages: &mut [Value],
        notifications: &mut [Value],
        announcements: &mut [Value],
    ) -> Value {
        let mut unread_msgs = Vec::new();
        let mut cancellations = Vec::new();
        for m in messages.iter_mut() {
            let h = Self::hash_message(
                m.get("site_id").and_then(Value::as_str).unwrap_or(""),
                m.get("sender").and_then(Value::as_str).unwrap_or(""),
                m.get("date").and_then(Value::as_str).unwrap_or(""),
                m.get("subject").and_then(Value::as_str).unwrap_or(""),
            );
            let read = self.is_message_read(&h);
            let full = format!(
                "{} {}",
                m.get("subject").and_then(Value::as_str).unwrap_or(""),
                m.get("body").and_then(Value::as_str).unwrap_or("")
            );
            let cancel = Self::is_cancellation(&full);
            if let Some(obj) = m.as_object_mut() {
                obj.insert("hash_id".into(), Value::String(h));
                obj.insert("is_read".into(), Value::Bool(read));
                obj.insert("is_cancellation".into(), Value::Bool(cancel));
            }
            if !read {
                unread_msgs.push(m.clone());
                if cancel {
                    cancellations.push(m.clone());
                }
            }
        }

        let mut unread_notifs = Vec::new();
        for n in notifications.iter_mut() {
            let id = n
                .get("id")
                .map(|v| v.to_string().trim_matches('"').to_string())
                .unwrap_or_default();
            let read = self.is_notification_read(&id);
            if let Some(obj) = n.as_object_mut() {
                obj.insert("is_read".into(), Value::Bool(read));
            }
            if !read {
                unread_notifs.push(n.clone());
            }
        }

        let mut unread_anns = Vec::new();
        for a in announcements.iter_mut() {
            let h = Self::hash_announcement(
                a.get("title").and_then(Value::as_str).unwrap_or(""),
                a.get("date").and_then(Value::as_str).unwrap_or(""),
            );
            let read = self.acknowledged_announcements.contains(&h);
            if let Some(obj) = a.as_object_mut() {
                obj.insert("hash_id".into(), Value::String(h));
                obj.insert("is_read".into(), Value::Bool(read));
            }
            if !read {
                unread_anns.push(a.clone());
            }
        }

        let total = unread_msgs.len() + unread_notifs.len() + unread_anns.len();
        let has_cancel = !cancellations.is_empty();
        let badge_text = if has_cancel {
            "DERS İPTALİ!".to_string()
        } else if total > 0 {
            format!("{total} YENİ UYARI")
        } else {
            "Bildirim Yok".to_string()
        };

        serde_json::json!({
            "total_unread": total,
            "unread_messages": unread_msgs,
            "unread_notifications": unread_notifs,
            "unread_announcements": unread_anns,
            "has_cancellation": has_cancel,
            "cancellation_alerts": cancellations,
            "badge_text": badge_text,
        })
    }
}
