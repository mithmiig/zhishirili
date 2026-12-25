//! 天气 / 城市搜索 / 定位 API（Open-Meteo + 和风天气 + IP 定位）。

use serde_json::Value;

use crate::calendar::Date;
use crate::net;
use crate::ui_settings::SgItem;
use crate::wx::{Allergy, Current, Day, Hour, WxData};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub geo: bool,
}


pub fn default_city() -> City {
    City { name: "北京".into(), lat: 39.9042, lon: 116.4074, geo: false }
}

/// 快捷城市（与 ui_settings::QUICK_CITIES 一一对应）。
pub const QUICK: [(&str, f64, f64); 6] = [
    ("北京", 39.9042, 116.4074),
    ("上海", 31.2304, 121.4737),
    ("广州", 23.1291, 113.2644),
    ("深圳", 22.5431, 114.0579),
    ("杭州", 30.2741, 120.1551),
    ("成都", 30.5728, 104.0668),
];

pub fn quick_city(i: usize) -> Option<City> {
    QUICK.get(i).map(|(n, lat, lon)| City { name: (*n).into(), lat: *lat, lon: *lon, geo: false })
}

// ---------------------------------------------------------------------------
// 本地时间 HH:MM
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SystemTime {
    year: u16,
    month: u16,
    dow: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(st: *mut SystemTime);
}

pub fn local_hm() -> String {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    format!("{:02}:{:02}", st.hour, st.minute)
}

/// 当前本地时刻 (时, 分)，到点提醒判定用。
pub fn local_hm_parts() -> (u8, u8) {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    (st.hour as u8, st.minute as u8)
}

// ---------------------------------------------------------------------------
// JSON 小工具
// ---------------------------------------------------------------------------

fn f32_at(v: &Value, i: usize) -> Option<f32> {
    v.get(i).and_then(|x| x.as_f64()).map(|x| x as f32)
}

fn f32_of(v: &Value, k: &str) -> Option<f32> {
    v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32)
}

fn i32_of(v: &Value, k: &str) -> Option<i32> {
    v.get(k).and_then(|x| x.as_f64()).map(|x| x as i32)
}

fn str_at(v: &Value, i: usize) -> Option<&str> {
    v.get(i).and_then(|x| x.as_str())
}

fn parse_iso_date(s: &str) -> Option<Date> {
    let mut it = s.split('-');
    let y = it.next()?.parse::<i32>().ok()?;
    let m = it.next()?.parse::<u32>().ok()?;
    let d = it.next()?.parse::<u32>().ok()?;
    Some(Date::new(y, m, d))
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 天气预报
// ---------------------------------------------------------------------------

pub fn parse_weather(raw: &[u8], city_name: &str) -> Result<WxData, String> {
    let root: Value = serde_json::from_slice(raw).map_err(|_| "数据解析失败".to_string())?;
    let cur = root.get("current").ok_or_else(|| "数据解析失败".to_string())?;
    let time = cur.get("time").and_then(|v| v.as_str()).unwrap_or("");
    let current = Current {
        temp: f32_of(cur, "temperature_2m").ok_or_else(|| "数据解析失败".to_string())?,
        apparent: f32_of(cur, "apparent_temperature").unwrap_or(0.0),
        humidity: f32_of(cur, "relative_humidity_2m").unwrap_or(0.0),
        code: i32_of(cur, "weather_code").unwrap_or(0),
        wind_speed: f32_of(cur, "wind_speed_10m").unwrap_or(0.0),
        wind_dir_deg: f32_of(cur, "wind_direction_10m").unwrap_or(0.0),
        is_day: i32_of(cur, "is_day").unwrap_or(1) != 0,
    };

    // 日预报（7 天）
    let d = root.get("daily").ok_or_else(|| "数据解析失败".to_string())?;
    let d_time = d.get("time").and_then(|v| v.as_array()).ok_or_else(|| "数据解析失败".to_string())?;
    let d_code = d.get("weather_code").unwrap_or(&Value::Null);
    let d_max = d.get("temperature_2m_max").unwrap_or(&Value::Null);
    let d_min = d.get("temperature_2m_min").unwrap_or(&Value::Null);
    let d_rise = d.get("sunrise").unwrap_or(&Value::Null);
    let d_set = d.get("sunset").unwrap_or(&Value::Null);
    let d_uv = d.get("uv_index_max").unwrap_or(&Value::Null);
    let d_pop = d.get("precipitation_probability_max").unwrap_or(&Value::Null);
    let mut daily = Vec::new();
    for i in 0..d_time.len() {
        let Some(ds) = str_at(d.get("time").unwrap(), i) else { continue };
        let Some(date) = parse_iso_date(ds) else { continue };
        let hm = |v: &Value| -> String {
            str_at(v, i).and_then(|s| s.get(11..16)).unwrap_or("—").to_string()
        };
        daily.push(Day {
            date,
            code: f32_at(d_code, i).unwrap_or(0.0) as i32,
            tmax: f32_at(d_max, i).unwrap_or(0.0),
            tmin: f32_at(d_min, i).unwrap_or(0.0),
            sunrise: hm(d_rise),
            sunset: hm(d_set),
            uv: f32_at(d_uv, i),
            pop: f32_at(d_pop, i),
        });
    }
    if daily.is_empty() {
        return Err("数据解析失败".into());
    }

    // 逐小时
    let mut hourly = Vec::new();
    let mut hourly_start = 0usize;
    if let Some(h) = root.get("hourly") {
        let h_time = h.get("time").and_then(|v| v.as_array());
        let h_temp = h.get("temperature_2m").unwrap_or(&Value::Null);
        let h_code = h.get("weather_code").unwrap_or(&Value::Null);
        let h_pop = h.get("precipitation_probability").unwrap_or(&Value::Null);
        if let Some(times) = h_time {
            let base = if time.len() >= 13 { &time[..13] } else { time };
            for i in 0..times.len() {
                let Some(ts) = times[i].as_str() else { continue };
                let hour = ts.get(11..13).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                if hourly_start == 0 && !base.is_empty() && ts.len() >= 13 && &ts[..13] == base {
                    hourly_start = i;
                }
                hourly.push(Hour {
                    hour,
                    temp: f32_at(h_temp, i).unwrap_or(0.0),
                    code: f32_at(h_code, i).unwrap_or(0.0) as i32,
                    pop: f32_at(h_pop, i),
                });
            }
        }
    }

    Ok(WxData {
        city: city_name.to_string(),
        current,
        daily,
        hourly,
        hourly_start,
        updated: local_hm(),
        stale: false,
        allergy: None,
    })
}

/// 天气源分派：
/// - provider="qweather" 且 Host/Key 齐备 → 和风为主源，失败回退 Open-Meteo → wttr → 缓存；
/// - 否则维持原链路 Open-Meteo → wttr → 缓存。
/// 过敏指数独立于主源：只要配了和风凭据就补取 type=7（选 Open-Meteo 也能看过敏指数）。
pub fn fetch_weather(city: &City, provider: &str, qw_host: &str, qw_key: &str) -> Result<WxData, String> {
    let qw_ready = provider == "qweather" && !qw_host.is_empty() && !qw_key.is_empty();
    if qw_ready {
        match fetch_qweather(city, qw_host, qw_key) {
            Ok(mut w) => {
                // 和风主源已含过敏指数（fetch_qweather 内部取过则不再重复请求）
                if w.allergy.is_none() {
                    w.allergy = fetch_qw_allergy(city, qw_host, qw_key);
                }
                save_cache(city, &w);
                return Ok(w);
            }
            Err(_) => {
                // 和风失败 → 回退 Open-Meteo，并尽力补过敏指数
                if let Ok(mut w) = fetch_open_meteo(city) {
                    w.allergy = fetch_qw_allergy(city, qw_host, qw_key);
                    save_cache(city, &w);
                    return Ok(w);
                }
            }
        }
    }
    // 1) Open-Meteo（主源）
    let primary = fetch_open_meteo(city);
    if let Ok(mut w) = primary {
        // 未选和风但配了凭据：过敏指数独立补取
        if w.allergy.is_none() && !qw_host.is_empty() && !qw_key.is_empty() {
            w.allergy = fetch_qw_allergy(city, qw_host, qw_key);
        }
        save_cache(city, &w);
        return Ok(w);
    }
    // 2) wttr.in（备用源，仅 3 天预报，逐小时由 3 小时间隔展开）
    if let Ok(w) = fetch_wttr(city) {
        save_cache(city, &w);
        return Ok(w);
    }
    // 3) 本地缓存（离线兜底，标记为过期）
    if let Some(mut w) = cached_weather(city) {
        w.stale = true;
        return Ok(w);
    }
    Err("获取天气失败".to_string())
}

fn fetch_open_meteo(city: &City) -> Result<WxData, String> {
    let path = format!(
        "/v1/forecast?latitude={:.4}&longitude={:.4}\
&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,wind_direction_10m,is_day\
&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max\
&hourly=temperature_2m,weather_code,precipitation_probability&timezone=auto&forecast_days=7",
        city.lat, city.lon
    );
    let raw = net::get_https("api.open-meteo.com", &path, 8000)?;
    parse_weather(&raw, &city.name)
}

// ---------------------------------------------------------------------------
// 天气缓存（%LOCALAPPDATA%\ZhishiCalendar\wx\城市_经纬度.json）
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize)]
struct WxCache {
    saved_at: u64,
    data: WxData,
}

fn cache_file(city: &City) -> std::path::PathBuf {
    let safe: String = city
        .name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    crate::store::cache_dir()
        .join("wx")
        .join(format!("{safe}_{:.2}_{:.2}.json", city.lat, city.lon))
}

fn save_cache(city: &City, data: &WxData) {
    let f = cache_file(city);
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let saved_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(b) = serde_json::to_vec(&WxCache { saved_at, data: data.clone() }) {
        let _ = std::fs::write(f, b);
    }
}

/// 读取上次成功获取的天气（不联网）；用于启动时秒开与离线兜底。
pub fn cached_weather(city: &City) -> Option<WxData> {
    let raw = std::fs::read(cache_file(city)).ok()?;
    let mut c: WxCache = serde_json::from_slice(&raw).ok()?;
    if c.saved_at == 0 {
        return None;
    }
    c.data.stale = false;
    Some(c.data)
}

// ---------------------------------------------------------------------------
// 备用源：wttr.in（WWO 天气码 → WMO 码近似映射）
// ---------------------------------------------------------------------------

fn wwo_to_wmo(code: i32) -> i32 {
    match code {
        113 => 0,
        116 => 2,
        119 | 122 => 3,
        143 | 248 | 260 => 45,
        200 | 386 | 389 | 392 | 395 => 95,
        179 | 227 | 230 | 317 | 320 | 323 | 326 | 329 | 332 | 335 | 338 | 362 | 365 | 368 | 371 | 374 | 377 => 73,
        299 | 302 | 305 | 308 | 356 | 359 => 65,
        176 | 185 | 263 | 266 | 281 | 284 | 293 | 296 | 311 | 314 | 353 => 61,
        _ => 3,
    }
}

fn wnum(v: &Value, k: &str) -> Option<f32> {
    match v.get(k) {
        Some(Value::String(s)) => s.trim().parse::<f32>().ok(),
        Some(Value::Number(n)) => n.as_f64().map(|x| x as f32),
        _ => None,
    }
}

/// "07:12 AM" → 分钟数（0..1440）
fn parse_ampm(s: &str) -> Option<u32> {
    let mut it = s.trim().split_whitespace();
    let hm = it.next()?;
    let ap = it.next()?.to_ascii_uppercase();
    let mut parts = hm.split(':');
    let h: u32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let h = match ap.as_str() {
        "AM" => {
            if h == 12 {
                0
            } else {
                h
            }
        }
        "PM" => {
            if h == 12 {
                12
            } else {
                h + 12
            }
        }
        _ => h,
    };
    Some((h * 60 + m) % 1440)
}

fn fmt_hm(mins: u32) -> String {
    format!("{:02}:{:02}", (mins / 60) % 24, mins % 60)
}

fn fetch_wttr(city: &City) -> Result<WxData, String> {
    let path = format!("/{:.4},{:.4}?format=j1", city.lat, city.lon);
    let raw = net::get_https("wttr.in", &path, 8000)?;
    parse_wttr(&raw, &city.name)
}

fn parse_wttr(raw: &[u8], city_name: &str) -> Result<WxData, String> {
    let root: Value = serde_json::from_slice(raw).map_err(|_| "数据解析失败".to_string())?;
    let cur = root
        .get("current_condition")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| "数据解析失败".to_string())?;
    let days = root.get("weather").and_then(|v| v.as_array()).ok_or_else(|| "数据解析失败".to_string())?;
    if days.is_empty() {
        return Err("数据解析失败".into());
    }

    let d0 = &days[0];
    let astro = d0.get("astronomy").and_then(|v| v.as_array()).and_then(|a| a.first());
    let rise_s = astro.and_then(|a| a.get("sunrise")).and_then(|v| v.as_str()).unwrap_or("");
    let set_s = astro.and_then(|a| a.get("sunset")).and_then(|v| v.as_str()).unwrap_or("");
    let rise_m = parse_ampm(rise_s);
    let set_m = parse_ampm(set_s);
    let now_m = {
        let hm = local_hm();
        let mut p = hm.split(':');
        let h: u32 = p.next().and_then(|s| s.parse().ok()).unwrap_or(12);
        let m: u32 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        h * 60 + m
    };
    let is_day = match (rise_m, set_m) {
        (Some(r), Some(s)) => {
            if r <= s {
                now_m >= r && now_m < s
            } else {
                now_m >= r || now_m < s
            }
        }
        _ => true,
    };

    let cur_code = wnum(cur, "weatherCode").unwrap_or(113.0) as i32;
    let current = Current {
        temp: wnum(cur, "temp_C").ok_or_else(|| "数据解析失败".to_string())?,
        apparent: wnum(cur, "FeelsLikeC").unwrap_or(0.0),
        humidity: wnum(cur, "humidity").unwrap_or(0.0),
        code: wwo_to_wmo(cur_code),
        wind_speed: wnum(cur, "windspeedKmph").unwrap_or(0.0),
        wind_dir_deg: wnum(cur, "winddirDegree").unwrap_or(0.0),
        is_day,
    };

    let mut daily = Vec::new();
    let mut hourly: Vec<Hour> = Vec::new();
    for (di, d) in days.iter().enumerate() {
        let Some(date) = d.get("date").and_then(|v| v.as_str()).and_then(parse_iso_date) else { continue };
        let ast = d.get("astronomy").and_then(|v| v.as_array()).and_then(|a| a.first());
        let hm = |k: &str| -> String {
            ast.and_then(|a| a.get(k)).and_then(|v| v.as_str()).and_then(parse_ampm).map(fmt_hm).unwrap_or_else(|| "—".into())
        };
        let hrs = d.get("hourly").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        // 取正午（1200）时段的天气码 / 降水概率 / 紫外线
        let noon = hrs.get(4).or_else(|| hrs.last());
        let noon_code = noon.and_then(|h| wnum(h, "weatherCode")).unwrap_or(cur_code as f32) as i32;
        let pop = noon.and_then(|h| wnum(h, "chanceofrain"));
        let uv = noon.and_then(|h| wnum(h, "uvIndex"));
        daily.push(Day {
            date,
            code: wwo_to_wmo(noon_code),
            tmax: wnum(d, "maxtempC").unwrap_or(0.0),
            tmin: wnum(d, "mintempC").unwrap_or(0.0),
            sunrise: hm("sunrise"),
            sunset: hm("sunset"),
            uv,
            pop,
        });
        // 逐小时：wttr 每 3 小时一条，展开成每小时一条，保持界面按 3 小时步进的假设
        if di < 2 {
            for h in &hrs {
                let hour = wnum(h, "time").unwrap_or(0.0) as u32 / 100;
                let code = wwo_to_wmo(wnum(h, "weatherCode").unwrap_or(113.0) as i32);
                let temp = wnum(h, "tempC").unwrap_or(0.0);
                let hpop = wnum(h, "chanceofrain");
                for k in 0..3u32 {
                    hourly.push(Hour { hour: (hour + k).min(23), temp, code, pop: hpop });
                }
            }
        }
    }
    if daily.is_empty() {
        return Err("数据解析失败".into());
    }
    let now_hour = (now_m / 60).min(23) as usize;
    let hourly_start = now_hour.min(hourly.len().saturating_sub(1));

    Ok(WxData {
        city: city_name.to_string(),
        current,
        daily,
        hourly,
        hourly_start,
        updated: local_hm(),
        stale: false,
        allergy: None,
    })
}

// ---------------------------------------------------------------------------
// 和风天气（QWeather）
// ---------------------------------------------------------------------------

/// 和风天气现象码 → WMO 码（复用现有 wmo() 的中文描述与图标 Kind）。
pub fn qw_icon_to_wmo(icon: i32) -> i32 {
    match icon {
        100 | 150 => 0,                    // 晴 / 夜晴
        102 | 152 => 1,                    // 少云 / 夜少云
        101 | 151 => 2,                    // 多云 / 夜多云
        103 | 153 => 3,                    // 阴 / 夜阴
        201 | 502 | 503 => 45,             // 霾 / 烟雾
        202 | 500 | 501 => 45,             // 雾 / 轻雾 / 霾
        104 => 80,                         // 阵雨
        300 => 80,                         // 强阵雨
        301 => 82,                         // 强阵雨
        302 => 95,                         // 雷阵雨
        303 | 304 => 66,                   // 冻雨
        305 => 61,                         // 小雨
        306 => 63,                         // 中雨
        307 | 308 | 309 | 310 | 311 | 312 | 313 => 65, // 大雨~暴雨
        400 => 71,                         // 小雪
        401 => 73,                         // 中雪
        402 | 403 => 75,                   // 大雪 / 暴雪
        404 | 405 => 73,                   // 雨夹雪
        406 | 407 => 85,                   // 阵雪 / 小阵雪
        504 | 507 | 508 => 45,             // 浮尘 / 扬沙 / 沙尘暴
        _ => 3,                            // 未知兜底为阴
    }
}

/// 和风数值多为字符串："2" / "34" / "12.5" 均可解析。
fn qs(v: &Value, k: &str) -> Option<f32> {
    match v.get(k) {
        Some(Value::String(s)) => s.trim().parse::<f32>().ok(),
        Some(Value::Number(n)) => n.as_f64().map(|x| x as f32),
        _ => None,
    }
}

fn qw_headers<'a>(key: &'a str) -> [(&'a str, &'a str); 1] {
    [("X-QW-Api-Key", key)]
}

/// 和风实况 + 7 天 + 24 小时 → WxData。location 参数为 "经度,纬度"。
pub fn parse_qweather(now: &Value, daily: &Value, hourly: &Value, city_name: &str) -> Result<WxData, String> {
    let n = now.get("now").ok_or_else(|| "数据解析失败".to_string())?;
    let icon = qs(n, "icon").unwrap_or(100.0) as i32;
    let current = Current {
        temp: qs(n, "temp").ok_or_else(|| "数据解析失败".to_string())?,
        apparent: qs(n, "feelsLike").unwrap_or(0.0),
        humidity: qs(n, "humidity").unwrap_or(0.0),
        code: qw_icon_to_wmo(icon),
        wind_speed: qs(n, "windSpeed").unwrap_or(0.0),
        wind_dir_deg: qs(n, "wind360").unwrap_or(0.0),
        // 150-199 为夜间专属现象码（夜晴/夜多云等），其余按白天处理
        is_day: !(150..=199).contains(&icon),
    };

    let mut out_daily = Vec::new();
    if let Some(arr) = daily.get("daily").and_then(|v| v.as_array()) {
        for d in arr {
            let Some(ds) = d.get("fxDate").and_then(|v| v.as_str()).and_then(parse_iso_date) else { continue };
            let d_icon = qs(d, "iconDay").unwrap_or(100.0) as i32;
            out_daily.push(Day {
                date: ds,
                code: qw_icon_to_wmo(d_icon),
                tmax: qs(d, "tempMax").unwrap_or(0.0),
                tmin: qs(d, "tempMin").unwrap_or(0.0),
                sunrise: d.get("sunrise").and_then(|v| v.as_str()).and_then(|s| s.get(0..5)).unwrap_or("—").to_string(),
                sunset: d.get("sunset").and_then(|v| v.as_str()).and_then(|s| s.get(0..5)).unwrap_or("—").to_string(),
                uv: qs(d, "uvIndex"),
                // 和风 7d 提供降水量（mm）而非降水概率，界面按 None 显示「—」
                pop: None,
            });
        }
    }
    if out_daily.is_empty() {
        return Err("数据解析失败".into());
    }

    let mut out_hourly = Vec::new();
    if let Some(arr) = hourly.get("hourly").and_then(|v| v.as_array()) {
        for h in arr {
            let Some(ts) = h.get("time").and_then(|v| v.as_str()) else { continue };
            let hour = ts.get(11..13).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            out_hourly.push(Hour {
                hour,
                temp: qs(h, "temp").unwrap_or(0.0),
                code: qw_icon_to_wmo(qs(h, "icon").unwrap_or(100.0) as i32),
                pop: None,
            });
        }
    }

    Ok(WxData {
        city: city_name.to_string(),
        current,
        daily: out_daily,
        hourly: out_hourly,
        hourly_start: 0,
        updated: local_hm(),
        stale: false,
        allergy: None,
    })
}

fn qw_get(host: &str, key: &str, path: &str) -> Result<Value, String> {
    let url = format!("https://{host}{path}");
    let raw = net::get_url_with(&url, 8000, 1024 * 1024, &qw_headers(key))?;
    serde_json::from_slice(&raw).map_err(|_| "数据解析失败".to_string())
}

fn qw_location(city: &City) -> String {
    format!("{:.2},{:.2}", city.lon, city.lat)
}

pub fn fetch_qweather(city: &City, host: &str, key: &str) -> Result<WxData, String> {
    let loc = qw_location(city);
    let now = qw_get(host, key, &format!("/v7/weather/now?location={loc}&lang=zh"))?;
    if now.get("code").and_then(|v| v.as_str()) != Some("200") {
        return Err("和风返回异常".into());
    }
    let daily = qw_get(host, key, &format!("/v7/weather/7d?location={loc}&lang=zh"))?;
    let hourly = qw_get(host, key, &format!("/v7/weather/24h?location={loc}&lang=zh"))?;
    let mut w = parse_qweather(&now, &daily, &hourly, &city.name)?;
    // 花粉过敏指数（和风生活指数 type=7，已实测该 Key 有权限）
    w.allergy = parse_qw_allergy(&qw_get(host, key, &format!("/v7/indices/1d?type=7&location={loc}&lang=zh")).unwrap_or(Value::Null));
    Ok(w)
}

/// 生活指数响应 → 过敏指数；code 非 200 或无数据时返回 None（优雅降级）。
pub fn parse_qw_allergy(v: &Value) -> Option<Allergy> {
    if v.get("code").and_then(|x| x.as_str()) != Some("200") {
        return None;
    }
    let d = v.get("daily")?.as_array()?;
    let it = d.first()?;
    Some(Allergy {
        level: it.get("level").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        category: it.get("category").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        text: it.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

fn fetch_qw_allergy(city: &City, host: &str, key: &str) -> Option<Allergy> {
    let loc = qw_location(city);
    parse_qw_allergy(&qw_get(host, key, &format!("/v7/indices/1d?type=7&location={loc}&lang=zh")).ok()?)
}

// ---------------------------------------------------------------------------
// 城市搜索（Open-Meteo Geocoding）
// ---------------------------------------------------------------------------

pub fn search_cities(q: &str) -> Result<Vec<SgItem>, String> {
    let path = format!("/v1/search?name={}&count=6&language=zh&format=json", url_encode(q));
    let raw = net::get_https("geocoding-api.open-meteo.com", &path, 8000).map_err(|_| "搜索失败，请检查网络".to_string())?;
    let root: Value = serde_json::from_slice(&raw).map_err(|_| "搜索失败，请检查网络".to_string())?;
    let mut list: Vec<(bool, SgItem)> = Vec::new();
    if let Some(arr) = root.get("results").and_then(|v| v.as_array()) {
        for r in arr {
            let Some(name) = r.get("name").and_then(|v| v.as_str()) else { continue };
            let (Some(lat), Some(lon)) = (
                r.get("latitude").and_then(|v| v.as_f64()),
                r.get("longitude").and_then(|v| v.as_f64()),
            ) else {
                continue;
            };
            let cn = r.get("country_code").and_then(|v| v.as_str()) == Some("CN");
            let mut parts: Vec<&str> = Vec::new();
            for key in ["admin1", "admin2"] {
                if let Some(v) = r.get(key).and_then(|v| v.as_str()) {
                    if !v.is_empty() && v != name && !parts.contains(&v) {
                        parts.push(v);
                    }
                }
            }
            let sub = if parts.is_empty() {
                r.get("country").and_then(|v| v.as_str()).unwrap_or("").to_string()
            } else {
                parts.join(" · ")
            };
            list.push((
                cn,
                SgItem {
                    name: name.to_string(),
                    sub,
                    lat,
                    lon,
                },
            ));
        }
    }
    list.sort_by_key(|(cn, _)| if *cn { 0 } else { 1 });
    Ok(list.into_iter().take(6).map(|(_, it)| it).collect())
}

// ---------------------------------------------------------------------------
// IP 定位（ipwho.is，失败再用 ipip.net 文本 + 地名编码）
// ---------------------------------------------------------------------------

fn clean_city(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_suffix('市').unwrap_or(s);
    s.to_string()
}

pub fn geolocate() -> Result<City, String> {
    if let Ok(raw) = net::get_https("ipwho.is", "/?lang=zh-CN", 5000) {
        if let Ok(v) = serde_json::from_slice::<Value>(&raw) {
            if v.get("success").and_then(|x| x.as_bool()) == Some(true) {
                let lat = v.get("latitude").and_then(|x| x.as_f64());
                let lon = v.get("longitude").and_then(|x| x.as_f64());
                let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
                let region = v.get("region").and_then(|x| x.as_str()).unwrap_or("");
                let name = if !city.is_empty() {
                    clean_city(city)
                } else if !region.is_empty() {
                    clean_city(region)
                } else {
                    String::new()
                };
                if let (Some(lat), Some(lon)) = (lat, lon) {
                    if !name.is_empty() {
                        return Ok(City { name, lat, lon, geo: true });
                    }
                }
            }
        }
    }
    // 备用：ipip.net 文本 → 城市名 → geocoding
    let raw = net::get_https("myip.ipip.net", "/", 5000).map_err(|_| "定位失败".to_string())?;
    let s = String::from_utf8_lossy(&raw);
    let loc = s.split("来自于：").nth(1).unwrap_or("").trim();
    let parts: Vec<&str> = loc.split_whitespace().collect();
    if parts.len() >= 3 {
        let name = clean_city(parts[2]);
        if let Ok(list) = search_cities(&name) {
            if let Some(it) = list.first() {
                let n = if it.name.is_empty() { name.clone() } else { it.name.clone() };
                return Ok(City { name: n, lat: it.lat, lon: it.lon, geo: true });
            }
        }
    }
    Err("定位失败".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ampm_times() {
        assert_eq!(parse_ampm("12:00 AM"), Some(0));
        assert_eq!(parse_ampm("12:30 PM"), Some(12 * 60 + 30));
        assert_eq!(parse_ampm("7:05 PM"), Some(19 * 60 + 5));
        assert_eq!(parse_ampm("07:12 AM"), Some(7 * 60 + 12));
        assert_eq!(parse_ampm("bad"), None);
        assert_eq!(fmt_hm(0), "00:00");
        assert_eq!(fmt_hm(19 * 60 + 5), "19:05");
        assert_eq!(fmt_hm(24 * 60), "00:00");
    }

    #[test]
    fn wwo_codes_map_to_wmo_groups() {
        assert_eq!(wwo_to_wmo(113), 0); // 晴
        assert_eq!(wwo_to_wmo(119), 3); // 阴
        assert_eq!(wwo_to_wmo(143), 45); // 雾
        assert_eq!(wwo_to_wmo(200), 95); // 雷
        assert_eq!(wwo_to_wmo(302), 65); // 大雨
        assert_eq!(wwo_to_wmo(296), 61); // 小雨
        assert_eq!(wwo_to_wmo(326), 73); // 雪
        assert_eq!(wwo_to_wmo(999), 3); // 未知兜底
    }

    fn sample_wttr() -> Vec<u8> {
        let mut hourly = String::new();
        for (i, t) in ["0", "300", "600", "900", "1200", "1500", "1800", "2100"].iter().enumerate() {
            if i > 0 {
                hourly.push(',');
            }
            hourly.push_str(&format!(
                r#"{{"time":"{t}","tempC":"{}","weatherCode":"296","chanceofrain":"{}","uvIndex":"3"}}"#,
                10 + i as i32,
                i * 10
            ));
        }
        let day = |d: &str, hi: i32, lo: i32| {
            format!(
                r#"{{"date":"{d}","maxtempC":"{hi}","mintempC":"{lo}","astronomy":[{{"sunrise":"07:12 AM","sunset":"05:30 PM"}}],"hourly":[{hourly}]}}"#
            )
        };
        let s = format!(
            r#"{{"current_condition":[{{"temp_C":"8","FeelsLikeC":"6","humidity":"45","weatherCode":"116","windspeedKmph":"12","winddirDegree":"180"}}],"weather":[{},{}]}}"#,
            day("2026-12-25", 10, 0),
            day("2026-12-26", 12, -2)
        );
        s.into_bytes()
    }

    #[test]
    fn wttr_parses_days_and_hours() {
        let w = parse_wttr(&sample_wttr(), "北京").expect("wttr 解析");
        assert_eq!(w.city, "北京");
        assert_eq!(w.current.temp, 8.0);
        assert_eq!(w.current.apparent, 6.0);
        assert_eq!(w.current.code, 2); // 116 → 多云
        assert_eq!(w.current.humidity, 45.0);
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[0].date, Date::new(2026, 12, 25));
        assert_eq!(w.daily[0].tmax, 10.0);
        assert_eq!(w.daily[0].tmin, 0.0);
        assert_eq!(w.daily[0].sunrise, "07:12");
        assert_eq!(w.daily[0].sunset, "17:30");
        assert_eq!(w.daily[0].code, 61); // 正午时段 296 → 小雨
        assert_eq!(w.daily[0].pop, Some(40.0));
        // 2 天 × 8 条 × 3 小时展开
        assert_eq!(w.hourly.len(), 48);
        assert_eq!(w.hourly[0].hour, 0);
        assert_eq!(w.hourly[2].hour, 2);
        assert_eq!(w.hourly[3].hour, 3);
        assert_eq!(w.hourly[1].temp, 10.0);
        assert!(w.hourly_start < w.hourly.len());
        assert!(!w.stale);
        assert!(parse_wttr(b"{}", "x").is_err());
    }

    #[test]
    fn qw_icon_maps_to_wmo_groups() {
        assert_eq!(qw_icon_to_wmo(100), 0); // 晴
        assert_eq!(qw_icon_to_wmo(150), 0); // 夜晴
        assert_eq!(qw_icon_to_wmo(101), 2); // 多云
        assert_eq!(qw_icon_to_wmo(104), 80); // 阵雨
        assert_eq!(qw_icon_to_wmo(305), 61); // 小雨
        assert_eq!(qw_icon_to_wmo(308), 65); // 大雨
        assert_eq!(qw_icon_to_wmo(302), 95); // 雷阵雨
        assert_eq!(qw_icon_to_wmo(400), 71); // 小雪
        assert_eq!(qw_icon_to_wmo(501), 45); // 霾
        assert_eq!(qw_icon_to_wmo(9999), 3); // 未知兜底
    }

    #[test]
    fn qweather_parses_now_daily_hourly() {
        let now: Value = serde_json::from_str(
            r#"{"code":"200","now":{"temp":"3","feelsLike":"-1","humidity":"34","icon":"101","wind360":"315","windSpeed":"9","obsTime":"2026-12-25T16:05+08:00"}}"#,
        )
        .unwrap();
        let daily: Value = serde_json::from_str(
            r#"{"code":"200","daily":[{"fxDate":"2026-12-25","sunrise":"07:33","sunset":"16:58","tempMax":"4","tempMin":"-5","iconDay":"101","uvIndex":"2"},{"fxDate":"2026-12-26","sunrise":"07:34","sunset":"16:59","tempMax":"5","tempMin":"-4","iconDay":"100","uvIndex":"3"}]}"#,
        )
        .unwrap();
        let hourly: Value = serde_json::from_str(
            r#"{"code":"200","hourly":[{"time":"2026-12-25T16:00","temp":"3","icon":"101"},{"time":"2026-12-25T17:00","temp":"2","icon":"150"}]}"#,
        )
        .unwrap();
        let w = parse_qweather(&now, &daily, &hourly, "北京").expect("和风解析");
        assert_eq!(w.current.temp, 3.0);
        assert_eq!(w.current.humidity, 34.0);
        assert_eq!(w.current.code, 2); // 101 多云
        assert!(w.current.is_day);
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[0].sunrise, "07:33");
        assert_eq!(w.daily[0].tmax, 4.0);
        assert_eq!(w.hourly.len(), 2);
        assert_eq!(w.hourly[1].code, 0); // 150 夜晴
        assert!(w.allergy.is_none());
        assert!(parse_qweather(&serde_json::json!({"code":"200"}), &daily, &hourly, "x").is_err());
    }

    #[test]
    fn qw_allergy_parses_string_level() {
        // level 是字符串型 "1".."5"，不能按数字反序列化
        let v: Value = serde_json::from_str(
            r#"{"code":"200","daily":[{"date":"2026-12-25","type":"7","name":"花粉过敏指数","level":"1","category":"极不易发","text":"极不易引发过敏"}]}"#,
        )
        .unwrap();
        let a = parse_qw_allergy(&v).expect("过敏指数解析");
        assert_eq!(a.level, "1");
        assert_eq!(a.category, "极不易发");
        assert_eq!(a.label(), "极不易发");
        // code 非 200 → None（优雅降级）
        let bad: Value = serde_json::from_str(r#"{"code":"403"}"#).unwrap();
        assert!(parse_qw_allergy(&bad).is_none());
        // category 缺失时按 level 兜底
        let no_cat: Value = serde_json::from_str(r#"{"code":"200","daily":[{"level":"4"}]}"#).unwrap();
        assert_eq!(parse_qw_allergy(&no_cat).unwrap().label(), "易发");
    }

    #[test]
    fn open_meteo_parse_marks_fresh() {
        let raw = br#"{
            "current":{"time":"2026-12-25T09:00","temperature_2m":1.5,"apparent_temperature":-1.0,
                "relative_humidity_2m":40,"weather_code":3,"wind_speed_10m":5.0,"wind_direction_10m":90,"is_day":1},
            "daily":{"time":["2026-12-25","2026-12-26"],"weather_code":[3,0],
                "temperature_2m_max":[3.0,5.0],"temperature_2m_min":[-5.0,-4.0],
                "sunrise":["2026-12-25T07:33","2026-12-26T07:33"],"sunset":["2026-12-25T16:58","2026-12-26T16:58"],
                "uv_index_max":[1.0,2.0],"precipitation_probability_max":[10,0]},
            "hourly":{"time":["2026-12-25T00:00","2026-12-25T09:00","2026-12-25T10:00"],
                "temperature_2m":[0.0,1.5,2.0],"weather_code":[0,3,3],"precipitation_probability":[0,5,5]}
        }"#;
        let w = parse_weather(raw, "北京").expect("open-meteo 解析");
        assert_eq!(w.current.temp, 1.5);
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[0].sunrise, "07:33");
        assert_eq!(w.hourly.len(), 3);
        assert_eq!(w.hourly_start, 1); // 从 09:00 起
        assert!(!w.stale);
        assert!(parse_weather(b"{}", "x").is_err());
    }
}
