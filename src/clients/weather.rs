use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Local;
use serde_json::{json, Value};

const DEFAULT_LAT: f64 = 38.4192;
const DEFAULT_LON: f64 = 27.1287;

fn wmo(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("Açık", "fa-sun-o"),
        1 | 2 | 3 => ("Parçalı Bulutlu", "fa-cloud"),
        45 | 48 => ("Sisli", "fa-align-justify"),
        51 | 53 | 55 => ("Çisenti", "fa-tint"),
        61 | 63 | 65 | 80 | 81 | 82 => ("Yağmurlu", "fa-umbrella"),
        95 | 96 | 99 => ("Gök Gürültülü Fırtına", "fa-bolt"),
        _ => ("Açık", "fa-sun-o"),
    }
}

pub struct CommuteWeatherManager {
    cache: Mutex<Option<(Instant, Value)>>,
    analyzed_cache: Mutex<Option<(Instant, Value)>>,
    inflight: tokio::sync::Mutex<()>,
    http: reqwest::Client,
}

impl CommuteWeatherManager {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(None),
            analyzed_cache: Mutex::new(None),
            inflight: tokio::sync::Mutex::new(()),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .user_agent("DEU-Mirror-Weather/2.0")
                .build()
                .expect("weather client"),
        }
    }

    async fn fetch(&self) -> Result<Value, String> {
        if let Some((at, data)) = self.cache.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(600) {
                return Ok(data.clone());
            }
        }
        let _guard = self.inflight.lock().await;
        if let Some((at, data)) = self.cache.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(600) {
                return Ok(data.clone());
            }
        }
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={DEFAULT_LAT}&longitude={DEFAULT_LON}&hourly=precipitation_probability,precipitation,temperature_2m,weathercode&current_weather=true&timezone=Europe%2FIstanbul"
        );
        let res = self.http.get(url).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        let data = res.json::<Value>().await.map_err(|e| e.to_string())?;
        *self.cache.lock().unwrap() = Some((Instant::now(), data.clone()));
        Ok(data)
    }

    pub async fn analyze_status(&self) -> Value {
        let forecast = match self.fetch().await {
            Ok(v) => Some(v),
            Err(_) => None,
        };
        // Veri yoksa "yağış yok (%0)" yalanı söyleme: son bilinen analiz
        // kopyasını is_stale etiketiyle döndür (ham Open-Meteo JSON'ı değil!).
        if forecast.is_none() {
            let stale = self.analyzed_cache.lock().unwrap().clone();
            if let Some((at, mut data)) = stale {
                data["is_stale"] = json!(true);
                data["cache_age_secs"] = json!(at.elapsed().as_secs());
                data["summary"] = json!("Hava verisi güncellenemedi (son bilinen)");
                return data;
            }
            return json!({
                "success": false,
                "authenticated": true,
                "data_available": false,
                "summary": "Hava verisi alınamadı",
                "has_rain": false,
                "icon": "fa-cloud-question",
                "temperature": Value::Null,
                "weather_desc": "veri yok",
                "city": "İzmir",
            });
        }
        let now = Local::now();
        let today = now.format("%Y-%m-%d").to_string();

        let mut current_temp = 15i64;
        let mut current_code = 0i64;
        if let Some(cw) = forecast.as_ref().and_then(|f| f.get("current_weather")) {
            current_temp = cw
                .get("temperature")
                .and_then(Value::as_f64)
                .unwrap_or(15.0)
                .round() as i64;
            current_code = cw.get("weathercode").and_then(Value::as_i64).unwrap_or(0);
        }
        let (current_desc, current_icon) = wmo(current_code);

        let hourly = forecast
            .as_ref()
            .and_then(|f| f.get("hourly"))
            .cloned()
            .unwrap_or(Value::Null);
        let times = hourly
            .get("time")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let probs = hourly
            .get("precipitation_probability")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let precs = hourly
            .get("precipitation")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut rainy_hours: Vec<(i64, i64)> = Vec::new();
        let mut today_max_prob = 0i64;
        for i in 0..times.len().min(probs.len()).min(precs.len()) {
            let Some(t) = times[i].as_str() else {
                continue;
            };
            if !t.starts_with(&today) {
                continue;
            }
            let p = probs[i].as_i64().unwrap_or(0);
            today_max_prob = today_max_prob.max(p);
            let hour = t
                .split('T')
                .nth(1)
                .and_then(|s| s.split(':').next())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let prec = precs[i].as_f64().unwrap_or(0.0);
            if p >= 35 || prec >= 0.1 {
                rainy_hours.push((hour, p));
            }
        }

        let has_rain = !rainy_hours.is_empty();
        let (rain_time_range, max_probability, summary, icon) = if has_rain {
            let start = rainy_hours.first().map(|x| x.0).unwrap_or(0);
            let end = rainy_hours.last().map(|x| x.0 + 1).unwrap_or(0);
            let maxp = rainy_hours.iter().map(|x| x.1).max().unwrap_or(0);
            let range = format!("{start:02}:00 - {end:02}:00");
            (
                range.clone(),
                maxp,
                format!("{range} arası yağış bekleniyor (~%{maxp})"),
                "fa-umbrella",
            )
        } else {
            (
                String::new(),
                today_max_prob,
                format!("Bugün yağış beklenmiyor (%{today_max_prob})"),
                current_icon,
            )
        };

        let result = json!({
            "success": true,
            "authenticated": true,
            "is_stale": false,
            "has_rain": has_rain,
            "rain_time_range": rain_time_range,
            "max_probability": max_probability,
            "summary": summary,
            "temperature": current_temp,
            "weather_desc": current_desc,
            "icon": icon,
            "city": "İzmir",
        });
        *self.analyzed_cache.lock().unwrap() = Some((Instant::now(), result.clone()));
        result
    }
}
