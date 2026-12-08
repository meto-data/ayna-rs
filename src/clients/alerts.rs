use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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
        self.acknowledged_notifications = data.acknowledged_notifications.into_iter().collect();
        self.acknowledged_announcements = data.acknowledged_announcements.into_iter().collect();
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
}
