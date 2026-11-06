use std::sync::Arc;

use chrono::{Datelike, Duration, Local};
use serde_json::{json, Value};

use super::debis::DebisClient;

pub struct CafeteriaManager {
    debis: Arc<DebisClient>,
}

impl CafeteriaManager {
    pub fn new(debis: Arc<DebisClient>) -> Self {
        Self { debis }
    }

    pub async fn get_upcoming_menu(&self) -> Value {
        let now = Local::now();
        let weekday = now.weekday().num_days_from_monday() as i64; // 0 Monday .. 6 Sunday
        let today_str = now.format("%d.%m.%Y").to_string();
        let is_weekend = weekday == 5 || weekday == 6;
        let day_names = [
            "Pazartesi",
            "Salı",
            "Çarşamba",
            "Perşembe",
            "Cuma",
            "Cumartesi",
            "Pazar",
        ];
        let target_day_name = if is_weekend {
            "Pazartesi".to_string()
        } else {
            day_names[weekday as usize].to_string()
        };

        let (target_date_str, mut note_str) = if is_weekend {
            let mut days_ahead = (7 - weekday) % 7;
            if days_ahead == 0 {
                days_ahead = 7;
            }
            let target = now + Duration::days(days_ahead);
            (
                target.format("%d.%m.%Y").to_string(),
                "Hafta Sonu Kapalı • Pazartesi Menüsü".to_string(),
            )
        } else {
            (today_str, "Günün Menüsü".to_string())
        };

        let menu = self.debis.get_cafeteria_menu().await;
        let mut dishes = Vec::new();
        for o in &menu.ogeler {
            dishes.push(json!({
                "name": o.ad,
                "icon": o.icon,
            }));
        }
        let calories = if dishes.is_empty() {
            note_str = "Haftanın yemeği henüz belli değil...".into();
            ""
        } else {
            "850 kcal"
        };

        json!({
            "success": true,
            "title": "YEMEKHANE MENÜSÜ",
            "day_name": target_day_name,
            "date": target_date_str,
            "is_weekend": is_weekend,
            "note": note_str,
            "calories": calories,
            "dishes": dishes,
        })
    }
}
