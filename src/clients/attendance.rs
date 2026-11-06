use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

pub struct AttendanceTracker {
    filepath: PathBuf,
    data: BTreeMap<String, Value>,
}

impl AttendanceTracker {
    pub fn new(filepath: PathBuf) -> Self {
        let mut s = Self {
            filepath,
            data: BTreeMap::new(),
        };
        s.load();
        s
    }

    pub fn load(&mut self) {
        if let Ok(text) = fs::read_to_string(&self.filepath) {
            if let Ok(v) = serde_json::from_str::<BTreeMap<String, Value>>(&text) {
                self.data = v;
            }
        }
    }

    pub fn save(&self) {
        if let Some(parent) = self.filepath.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.data) {
            let _ = fs::write(&self.filepath, bytes);
        }
    }

    pub fn get_course_record(&mut self, course_key: &str) -> Value {
        let key = course_key.trim().to_uppercase();
        if !self.data.contains_key(&key) {
            self.data.insert(
                key.clone(),
                serde_json::json!({
                    "attended": 1,
                    "total_held": 1,
                    "max_absence": 4,
                }),
            );
            self.save();
        }
        self.data.get(&key).cloned().unwrap_or(Value::Null)
    }

    pub fn get_badge(&mut self, course_key: &str) -> String {
        let rec = self.get_course_record(course_key);
        let att = rec.get("attended").and_then(Value::as_i64).unwrap_or(1);
        let held = rec
            .get("total_held")
            .and_then(Value::as_i64)
            .unwrap_or(1);
        if att >= held {
            format!("{att}/{held} ✓")
        } else if held - att <= 2 {
            format!("{att}/{held} !")
        } else {
            format!("{att}/{held} ✗")
        }
    }
}
