//! Weekly weather forecast using wttr.in (current conditions + coarse
//! location) and Open-Meteo (7-day forecast, feels-like, rain chance).

use crate::config::{cache_dir, WeatherCfg};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WeatherData {
    pub fetched_epoch: u64,
    pub city: String,
    pub temp_c: f32,
    pub feels_c: f32,
    pub humidity: u8,
    pub wind_kmh: f32,
    pub code: u16,
    pub description: String,
    pub days: Vec<WeatherDay>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WeatherDay {
    pub date: String,
    pub weekday: String,
    pub max_c: f32,
    pub min_c: f32,
    pub feels_max_c: f32,
    pub feels_min_c: f32,
    pub code: u16,
    pub description: String,
    pub rain_chance: u8,
}

pub struct WeatherHandle {
    pub state: Arc<Mutex<WeatherData>>,
    tx: Sender<WeatherCfg>,
}

impl WeatherHandle {
    pub fn update(&self, cfg: &WeatherCfg) {
        let _ = self.tx.send(cfg.clone());
    }
    pub fn snapshot(&self) -> WeatherData {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

pub fn spawn_weather(initial: WeatherCfg) -> WeatherHandle {
    let state = Arc::new(Mutex::new(WeatherData::default()));
    let (tx, rx) = mpsc::channel::<WeatherCfg>();
    let shared = state.clone();
    thread::Builder::new()
        .name("weather".into())
        .spawn(move || weather_loop(shared, rx, initial))
        .ok();
    WeatherHandle { state, tx }
}

fn cache_path(city: &str) -> std::path::PathBuf {
    let mut h: u64 = 1469598103934665603;
    for b in city.trim().to_lowercase().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    cache_dir().join(format!("weather-{h:016x}.json"))
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn weather_loop(
    shared: Arc<Mutex<WeatherData>>,
    rx: mpsc::Receiver<WeatherCfg>,
    mut cfg: WeatherCfg,
) {
    let mut last_attempt: u64 = 0;
    let mut retry_at: u64 = 0;
    let mut current_city = cfg.city.clone();
    let load_cache = |city: &str, shared: &Arc<Mutex<WeatherData>>| -> Option<WeatherData> {
        let text = fs::read_to_string(cache_path(city)).ok()?;
        let data: WeatherData = serde_json::from_str(&text).ok()?;
        if let Ok(mut g) = shared.lock() {
            *g = data.clone();
        }
        Some(data)
    };
    // Load cached data and wait until it becomes stale, unless there is none.
    if let Some(data) = load_cache(&current_city, &shared) {
        let age = now_epoch().saturating_sub(data.fetched_epoch);
        let interval = (cfg.refresh_minutes.max(1) as u64) * 60;
        if age < interval && !data.days.is_empty() {
            last_attempt = now_epoch().saturating_sub(age);
        }
    }
    loop {
        let now = now_epoch();
        let interval = (cfg.refresh_minutes.max(1) as u64) * 60;
        let due = if retry_at > now { retry_at } else if last_attempt == 0 { now } else { last_attempt + interval };
        if now >= due {
            last_attempt = now;
            match fetch_weather(&cfg) {
                Ok(data) => {
                    if let Some(p) = cache_path(&cfg.city).parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    if let Ok(txt) = serde_json::to_string(&data) {
                        let _ = fs::write(cache_path(&cfg.city), txt);
                    }
                    if let Ok(mut g) = shared.lock() {
                        *g = data;
                    }
                    retry_at = 0;
                }
                Err(e) => {
                    let mut g = shared.lock().unwrap_or_else(|x| x.into_inner());
                    if g.city.is_empty() && g.days.is_empty() {
                        g.city = cfg.city.clone();
                    }
                    g.error = Some(e);
                    retry_at = now_epoch() + 60;
                }
            }
        }
        let now = now_epoch();
        let interval = (cfg.refresh_minutes.max(1) as u64) * 60;
        let next = if retry_at > now {
            retry_at
        } else if last_attempt == 0 {
            now
        } else {
            (last_attempt + interval).max(now + 1)
        };
        let wait = next.saturating_sub(now).clamp(1, 30);
        match rx.recv_timeout(Duration::from_secs(wait)) {
            Ok(new_cfg) => {
                if new_cfg.city.trim() != current_city.trim() {
                    current_city = new_cfg.city.clone();
                    cfg = new_cfg;
                    last_attempt = 0;
                    retry_at = 0;
                    if let Some(data) = load_cache(&current_city, &shared) {
                        let age = now_epoch().saturating_sub(data.fetched_epoch);
                        let interval = (cfg.refresh_minutes.max(1) as u64) * 60;
                        if age < interval && !data.days.is_empty() {
                            last_attempt = now_epoch().saturating_sub(age);
                        } else if let Ok(mut g) = shared.lock() {
                            *g = data;
                        }
                    } else if let Ok(mut g) = shared.lock() {
                        *g = WeatherData { city: current_city.clone(), ..Default::default() };
                    }
                } else {
                    cfg = new_cfg;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn curl_get(url: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-fsS", "--max-time", "10", "-A", "InfiniteShell/1.0", url])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("curl falhou ({})", out.status.code().unwrap_or(-1)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn fetch_weather(cfg: &WeatherCfg) -> Result<WeatherData, String> {
    let city = cfg.city.trim();
    let mut data = WeatherData { city: city.to_string(), ..Default::default() };
    let (lat, lon) = if city.is_empty() {
        // wttr.in gives current conditions and approximate coordinates.
        let txt = curl_get("https://wttr.in/?format=j1&lang=pt")?;
        let v: Value = serde_json::from_str(&txt).map_err(|e| format!("wttr json: {e}"))?;
        let cur = v.get("current_condition").and_then(|x| x.get(0)).cloned().unwrap_or(Value::Null);
        data.temp_c = jf(&cur, "temp_C");
        data.feels_c = jf(&cur, "FeelsLikeC");
        data.humidity = jf(&cur, "humidity") as u8;
        data.wind_kmh = jf(&cur, "windspeedKmph");
        data.description = desc_from_wttr(&cur);
        let nearest = v.get("nearest_area").and_then(|x| x.get(0)).cloned().unwrap_or(Value::Null);
        let lat = jf(&nearest, "latitude") as f64;
        let lon = jf(&nearest, "longitude") as f64;
        let area = nearest
            .get("areaName")
            .and_then(|x| x.get(0))
            .and_then(|x| x.get("value"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        data.city = area;
        // Fallback 3-day forecast from wttr in case Open-Meteo fails.
        if let Some(arr) = v.get("weather").and_then(|x| x.as_array()) {
            for w in arr {
                let date = w.get("date").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let code = w
                    .get("hourly")
                    .and_then(|h| h.as_array())
                    .and_then(|h| h.iter().find(|x| x.get("time").and_then(|t| t.as_str()) == Some("1200")))
                    .map(|h| parse_wttr_code(h))
                    .unwrap_or(100);
                let desc = w
                    .get("hourly")
                    .and_then(|h| h.as_array())
                    .and_then(|h| h.iter().find(|x| x.get("time").and_then(|t| t.as_str()) == Some("1200")))
                    .map(desc_from_wttr)
                    .unwrap_or_else(|| code_desc(code).to_string());
                data.days.push(WeatherDay {
                    weekday: weekday_pt(&date),
                    date,
                    max_c: jf(w, "maxtempC"),
                    min_c: jf(w, "mintempC"),
                    feels_max_c: jf(w, "maxtempC"),
                    feels_min_c: jf(w, "mintempC"),
                    code,
                    description: desc,
                    rain_chance: 0,
                });
            }
        }
        if lat == 0.0 && lon == 0.0 {
            data.fetched_epoch = now_epoch();
            return Ok(data);
        }
        (lat, lon)
    } else {
        let q = url_encode(city);
        let geo = curl_get(&format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={q}&count=1&language=pt&format=json"
        ))?;
        let gv: Value = serde_json::from_str(&geo).map_err(|e| format!("geocoding: {e}"))?;
        let first = gv
            .get("results")
            .and_then(|r| r.get(0))
            .ok_or_else(|| "cidade não encontrada".to_string())?;
        let lat = first.get("latitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
        let lon = first.get("longitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
        (lat, lon)
    };
    // Open-Meteo current + daily (metric: temperature in °C, wind in km/h).
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min,apparent_temperature_max,apparent_temperature_min,precipitation_probability_max&timezone=auto&forecast_days=7&wind_speed_unit=kmh"
    );
    let om = curl_get(&url)?;
    let ov: Value = serde_json::from_str(&om).map_err(|e| format!("open-meteo: {e}"))?;
    if let Some(cur) = ov.get("current") {
        data.temp_c = jf(cur, "temperature_2m");
        data.feels_c = jf(cur, "apparent_temperature");
        data.humidity = jf(cur, "relative_humidity_2m") as u8;
        data.wind_kmh = jf(cur, "wind_speed_10m");
        data.code = cur.get("weather_code").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
        data.description = code_desc(data.code).to_string();
    }
    if let Some(daily) = ov.get("daily") {
        let times: Vec<String> = arr_strings(daily, "time");
        let codes: Vec<u16> = arr_f64(daily, "weather_code").into_iter().map(|v| v as u16).collect();
        let tmax = arr_f64(daily, "temperature_2m_max");
        let tmin = arr_f64(daily, "temperature_2m_min");
        let fmax = arr_f64(daily, "apparent_temperature_max");
        let fmin = arr_f64(daily, "apparent_temperature_min");
        let rain: Vec<f32> = arr_f64(daily, "precipitation_probability_max");
        data.days.clear();
        for i in 0..times.len() {
            let code = codes.get(i).copied().unwrap_or(0);
            data.days.push(WeatherDay {
                weekday: weekday_pt(&times[i]),
                date: times[i].clone(),
                max_c: tmax.get(i).copied().unwrap_or(0.0),
                min_c: tmin.get(i).copied().unwrap_or(0.0),
                feels_max_c: fmax.get(i).copied().unwrap_or(tmax.get(i).copied().unwrap_or(0.0)),
                feels_min_c: fmin.get(i).copied().unwrap_or(tmin.get(i).copied().unwrap_or(0.0)),
                code,
                description: code_desc(code).to_string(),
                rain_chance: rain.get(i).copied().unwrap_or(0.0) as u8,
            });
        }
    }
    if data.days.is_empty() {
        return Err("previsão semanal vazia".into());
    }
    data.fetched_epoch = now_epoch();
    data.error = None;
    Ok(data)
}

fn jf(v: &Value, key: &str) -> f32 {
    v.get(key)
        .and_then(|x| {
            if let Some(f) = x.as_f64() {
                Some(f as f32)
            } else {
                x.as_str().and_then(|s| s.trim().parse::<f32>().ok())
            }
        })
        .unwrap_or(0.0)
}

fn arr_strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn arr_f64(v: &Value, key: &str) -> Vec<f32> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
        .unwrap_or_default()
}

fn desc_from_wttr(v: &Value) -> String {
    let raw = v
        .get("lang_pt")
        .and_then(|x| x.get(0))
        .and_then(|x| x.get("value"))
        .and_then(|x| x.as_str())
        .or_else(|| {
            v.get("weatherDesc")
                .and_then(|x| x.get(0))
                .and_then(|x| x.get("value"))
                .and_then(|x| x.as_str())
        })
        .unwrap_or("");
    translate_desc(raw)
}

fn translate_desc(s: &str) -> String {
    let low = s.to_lowercase();
    let pt = match low.as_str() {
        "sunny" => "Ensolarado",
        "clear" => "Céu limpo",
        "partly cloudy" => "Parcialmente nublado",
        "cloudy" => "Nublado",
        "overcast" => "Encoberto",
        "mist" => "Névoa",
        "fog" => "Neblina",
        "freezing fog" => "Neblina congelante",
        "patchy rain possible" | "patchy rain nearby" => "Chuva isolada",
        "patchy snow possible" | "patchy snow nearby" => "Neve isolada",
        "patchy sleet possible" | "patchy sleet nearby" => "Granizo isolado",
        "light drizzle" | "drizzle" => "Garoa leve",
        "light rain" | "light rain shower" => "Chuva fraca",
        "moderate rain" | "moderate rain at times" => "Chuva moderada",
        "heavy rain" | "heavy rain at times" => "Chuva forte",
        "light snow" | "light snow showers" => "Neve fraca",
        "moderate snow" => "Neve moderada",
        "heavy snow" => "Neve forte",
        "thundery outbreaks possible" | "thunderstorm" => "Tempestade",
        "blizzard" => "Nevasca",
        "" => "Tempo",
        other => {
            if other.contains("rain") { "Chuva" }
            else if other.contains("snow") || other.contains("sleet") || other.contains("ice") { "Neve" }
            else if other.contains("cloud") { "Nublado" }
            else if other.contains("sun") || other.contains("clear") { "Ensolarado" }
            else { "Tempo" }
        }
    };
    if pt == "Tempo" && !s.is_empty() {
        s.to_string()
    } else {
        pt.to_string()
    }
}

fn parse_wttr_code(hour: &Value) -> u16 {
    let code: u16 = hour
        .get("weatherCode")
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // Map wttr WWO codes roughly onto WMO codes used by our icon helper.
    match code {
        113 => 0,
        116 => 2,
        119 | 122 => 3,
        143 | 248 | 260 => 45,
        176 | 263 | 266 | 293 | 296 | 353 => 61,
        299 | 302 | 356 => 63,
        305 | 308 | 359 => 65,
        179 | 362 | 365 | 374 | 377 => 71,
        185 | 281 | 311 | 314 | 317 => 56,
        182 | 184 | 284 | 350 => 66,
        200 | 386 | 389 | 392 | 395 => 95,
        227 | 230 | 323 | 326 | 329 | 332 | 335 | 338 | 371 => 73,
        320 | 368 => 71,
        _ => 2,
    }
}

pub fn code_desc(code: u16) -> &'static str {
    match code {
        0 => "Céu limpo",
        1 => "Predominantemente limpo",
        2 => "Parcialmente nublado",
        3 => "Nublado",
        45 | 48 => "Neblina",
        51 | 53 | 55 => "Garoa",
        56 | 57 | 66 | 67 => "Garoa congelante",
        61 => "Chuva fraca",
        63 => "Chuva moderada",
        65 => "Chuva forte",
        71 | 73 | 75 | 77 => "Neve",
        80 | 81 | 82 => "Pancadas de chuva",
        85 | 86 => "Pancadas de neve",
        95 | 96 | 99 => "Tempestade",
        _ => "Tempo",
    }
}

/// Sakamoto's algorithm: 0 = Sunday.
fn weekday_index(date: &str) -> Option<usize> {
    let mut it = date.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: usize = it.next()?.parse().ok()?;
    let d: usize = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    Some(((y + y / 4 - y / 100 + y / 400 + t[m - 1] + d as i32) % 7) as usize)
}

pub fn weekday_pt(date: &str) -> String {
    let names = ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"];
    weekday_index(date).map(|i| names[i].to_string()).unwrap_or_default()
}

pub fn updated_ago(epoch: u64) -> String {
    let now = now_epoch();
    let secs = now.saturating_sub(epoch);
    if secs < 60 {
        "agora".into()
    } else if secs < 3600 {
        format!("há {} min", secs / 60)
    } else {
        format!("há {} h", secs / 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_known_dates() {
        assert_eq!(weekday_pt("2026-12-29"), "Ter");
        assert_eq!(weekday_pt("2026-12-27"), "Dom");
        assert_eq!(weekday_index("2026-12-29"), Some(2));
    }

    #[test]
    fn weather_descriptions() {
        assert_eq!(code_desc(61), "Chuva fraca");
        assert_eq!(translate_desc("Sunny"), "Ensolarado");
    }
}
