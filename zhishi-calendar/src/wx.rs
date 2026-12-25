//! 天气数据模型与展示逻辑（对应 index.html 第 10 节：WMO 映射、风级、提示语、事实项）。

use crate::calendar::Date;
use crate::icons::{self, Icon};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Sunny,
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
    Night,
    None,
}

impl Kind {
    pub fn is_night_base(self) -> bool {
        matches!(self, Kind::Sunny | Kind::Partly)
    }
    pub fn icon(self) -> &'static Icon {
        match self {
            Kind::Sunny => &icons::WX_SUNNY,
            Kind::Partly => &icons::WX_PARTLY,
            Kind::Cloudy => &icons::WX_CLOUDY,
            Kind::Fog => &icons::WX_FOG,
            Kind::Rain => &icons::WX_RAIN,
            Kind::Snow => &icons::WX_SNOW,
            Kind::Thunder => &icons::WX_THUNDER,
            Kind::Night => &icons::WX_NIGHT,
            Kind::None => &icons::WX_NONE,
        }
    }
}

/// WMO 天气代码 → (中文描述, 图标类型)
pub fn wmo(code: i32) -> (&'static str, Kind) {
    match code {
        0 => ("晴", Kind::Sunny),
        1 => ("大部晴朗", Kind::Partly),
        2 => ("多云", Kind::Partly),
        3 => ("阴", Kind::Cloudy),
        45 => ("雾", Kind::Fog),
        48 => ("雾凇", Kind::Fog),
        51 => ("小毛毛雨", Kind::Rain),
        53 => ("毛毛雨", Kind::Rain),
        55 => ("浓毛毛雨", Kind::Rain),
        56 | 57 => ("冻毛毛雨", Kind::Rain),
        61 => ("小雨", Kind::Rain),
        63 => ("中雨", Kind::Rain),
        65 => ("大雨", Kind::Rain),
        66 | 67 => ("冻雨", Kind::Rain),
        71 => ("小雪", Kind::Snow),
        73 => ("中雪", Kind::Snow),
        75 => ("大雪", Kind::Snow),
        77 => ("雪粒", Kind::Snow),
        80 | 81 => ("阵雨", Kind::Rain),
        82 => ("强阵雨", Kind::Rain),
        85 | 86 => ("阵雪", Kind::Snow),
        95 => ("雷阵雨", Kind::Thunder),
        96 | 99 => ("雷暴伴冰雹", Kind::Thunder),
        _ => ("未知", Kind::Cloudy),
    }
}

/// 夜间把晴/多云换成月亮图标（只影响图标类型，描述不变）。
pub fn kind_at(code: i32, is_day: bool) -> Kind {
    let (_, mut k) = wmo(code);
    if !is_day && k.is_night_base() {
        k = Kind::Night;
    }
    k
}

/// JS Math.round（.5 向正无穷取整）。
pub fn js_round(v: f32) -> i32 {
    (v + 0.5).floor() as i32
}

pub fn wind_dir(deg: f32) -> &'static str {
    const DIRS: [&str; 8] = ["北", "东北", "东", "东南", "南", "西南", "西", "西北"];
    let d = ((deg % 360.0) + 360.0) % 360.0;
    let idx = ((d / 45.0 + 0.5).floor() as i32).rem_euclid(8);
    DIRS[idx as usize]
}

pub fn wind_level(kmh: f32) -> i32 {
    const TH: [f32; 12] = [1.0, 6.0, 12.0, 20.0, 29.0, 39.0, 50.0, 62.0, 75.0, 89.0, 103.0, 118.0];
    let mut n = 0;
    while n < TH.len() && kmh >= TH[n] {
        n += 1;
    }
    n as i32
}

pub fn fmt_pct(v: Option<f32>) -> String {
    match v {
        Some(v) => format!("{}%", js_round(v)),
        None => "—".to_string(),
    }
}

pub fn fmt_uv(v: Option<f32>) -> String {
    match v {
        Some(v) => js_round(v).to_string(),
        None => "—".to_string(),
    }
}

pub const WEEK_S: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Current {
    pub temp: f32,
    pub apparent: f32,
    pub humidity: f32,
    pub code: i32,
    pub wind_speed: f32,
    pub wind_dir_deg: f32,
    pub is_day: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Day {
    pub date: Date,
    pub code: i32,
    pub tmax: f32,
    pub tmin: f32,
    /// "HH:MM"
    pub sunrise: String,
    pub sunset: String,
    pub uv: Option<f32>,
    pub pop: Option<f32>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Hour {
    pub hour: u32,
    pub temp: f32,
    pub code: i32,
    pub pop: Option<f32>,
}

/// 花粉过敏指数（和风 /v7/indices/1d?type=7）。
/// 注意：和风返回的 level 是字符串 "1".."5"，不能按数字反序列化。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Allergy {
    pub level: String,
    /// 中文等级文案（极不易发 / 不易发 / 较易发 / 易发 / 极易发）
    pub category: String,
    #[serde(default)]
    pub text: String,
}

impl Allergy {
    /// 展示文案：优先 category，缺失时按 level 兜底。
    pub fn label(&self) -> String {
        if !self.category.is_empty() {
            return self.category.clone();
        }
        match self.level.as_str() {
            "1" => "极不易发".to_string(),
            "2" => "不易发".to_string(),
            "3" => "较易发".to_string(),
            "4" => "易发".to_string(),
            "5" => "极易发".to_string(),
            _ => "—".to_string(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WxData {
    pub city: String,
    pub current: Current,
    pub daily: Vec<Day>,
    /// 未来逐小时（从当前小时起截取后的起点由 `hourly_start` 指定）
    pub hourly: Vec<Hour>,
    pub hourly_start: usize,
    /// 更新时间 "HH:MM"
    pub updated: String,
    /// 网络异常但沿用旧数据时的附加说明（默认空）
    pub stale: bool,
    /// 花粉过敏指数（和风 type=7；无数据时 None，界面显示「—」）
    #[serde(default)]
    pub allergy: Option<Allergy>,
}

/// 当前天气展示聚合（对应 JS `curInfo`）。
pub struct Cur<'a> {
    pub data: &'a WxData,
    pub desc: &'static str,
    pub kind: Kind,
    pub hi: i32,
    pub lo: i32,
}

impl WxData {
    pub fn cur(&self) -> Cur<'_> {
        let (desc, _) = wmo(self.current.code);
        let kind = kind_at(self.current.code, self.current.is_day);
        let hi = self.daily.first().map(|d| js_round(d.tmax)).unwrap_or(0);
        let lo = self.daily.first().map(|d| js_round(d.tmin)).unwrap_or(0);
        Cur { data: self, desc, kind, hi, lo }
    }

    /// 顶部 hero 的副标题「今日 4° / -5°」。
    pub fn today_range(&self) -> String {
        let c = self.cur();
        format!("今日 {}° / {}°", c.hi, c.lo)
    }

    pub fn city_desc(&self) -> String {
        format!("{} · {}", self.city, self.cur().desc)
    }

    /// 更新时间后缀：「更新于 16:46」（无更新时间则为空）。
    pub fn pub_text(&self) -> String {
        if self.updated.is_empty() {
            String::new()
        } else {
            format!("更新于 {}", self.updated)
        }
    }

    /// 主面板黄历区的常驻指标行：「湿度 34% · 过敏 极不易发」。
    /// 湿度必有；过敏指数无数据时显示「—」不崩溃。
    pub fn wx_metas(&self) -> String {
        let al = self.allergy.as_ref().map(|a| a.label()).unwrap_or_else(|| "—".to_string());
        format!("湿度 {}% · 过敏 {}", js_round(self.current.humidity), al)
    }

    /// 温馨提示（对应 JS `wxTip`）。
    pub fn tip(&self) -> String {
        let c = &self.current;
        let d0 = self.daily.first();
        let p = d0.and_then(|d| d.pop).unwrap_or(0.0);
        let uv = d0.and_then(|d| d.uv).unwrap_or(0.0);
        let t = c.temp;
        let mut tips: Vec<&str> = Vec::new();
        if c.code >= 95 {
            tips.push("有雷雨天气，尽量减少户外活动");
        }
        if p >= 50.0 {
            tips.push("降水概率较高，出门记得带伞");
        }
        if t <= 0.0 {
            tips.push("气温偏低，注意防寒保暖");
        } else if t >= 32.0 {
            tips.push("天气炎热，注意防暑补水");
        }
        if uv >= 6.0 {
            tips.push("紫外线较强，外出注意防晒");
        }
        if tips.is_empty() {
            tips.push("天气平稳，适宜出行与户外活动");
        }
        format!("温馨提示：{}。", tips.join("；"))
    }

    /// 悬浮卡两列事实：(左列3项, 右列3项)，每项 = (标签, 是否带标签, 值)。
    pub fn card_facts(&self) -> Vec<(String, String)> {
        let c = &self.current;
        let cur = self.cur();
        let d0 = self.daily.first();
        let pop = d0.and_then(|d| d.pop);
        let uv = d0.and_then(|d| d.uv);
        vec![
            ("体感 ".to_string(), format!("{}°", js_round(c.apparent))),
            ("今日 ".to_string(), format!("{}° / {}°", cur.hi, cur.lo)),
            ("湿度 ".to_string(), format!("{}%", js_round(c.humidity))),
            (
                String::new(),
                format!("{}风 {} 级", wind_dir(c.wind_dir_deg), wind_level(c.wind_speed)),
            ),
            ("降水 ".to_string(), fmt_pct(pop)),
            ("紫外线 ".to_string(), fmt_uv(uv)),
        ]
    }

    /// 详情弹窗事实项：(图标, 文本)。
    pub fn detail_facts(&self) -> Vec<(&'static Icon, String)> {
        let c = &self.current;
        let cur = self.cur();
        let d0 = self.daily.first();
        let pop = d0.and_then(|d| d.pop);
        let sr = d0.map(|d| d.sunrise.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "—".into());
        let ss = d0.map(|d| d.sunset.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "—".into());
        let mut out = vec![
            (&icons::FACT_TEMP, format!("{}° ~ {}°", cur.lo, cur.hi)),
            (
                &icons::FACT_WIND,
                format!("{}风 {} 级", wind_dir(c.wind_dir_deg), wind_level(c.wind_speed)),
            ),
            (&icons::FACT_HUMI, format!("湿度 {}%", js_round(c.humidity))),
            (&icons::FACT_RAIN, format!("降水 {}", fmt_pct(pop))),
            (&icons::FACT_FEEL, format!("体感 {}°", js_round(c.apparent))),
            (&icons::FACT_SUN, format!("日出 {} · 日落 {}", sr, ss)),
        ];
        if let Some(a) = &self.allergy {
            out.push((&icons::FACT_HUMI, format!("过敏 {}", a.label())));
        }
        out
    }
}

/// 悬浮卡「三天预报」每一项。
pub struct CardDay {
    pub name: String,
    pub kind: Kind,
    pub range: String,
}

pub fn card_days(w: &WxData) -> Vec<CardDay> {
    let names = ["今天", "明天", "后天"];
    let mut out = Vec::new();
    for i in 0..3 {
        let Some(d) = w.daily.get(i) else { break };
        let is_day = if i == 0 { w.current.is_day } else { true };
        out.push(CardDay {
            name: names[i].to_string(),
            kind: kind_at(d.code, is_day),
            range: format!("{}° ~ {}°", js_round(d.tmin), js_round(d.tmax)),
        });
    }
    out
}

/// 分时实况一列。
pub struct HourCell {
    pub label: String,
    pub kind: Kind,
    pub temp: String,
    pub pop: String,
}

pub fn hour_cells(w: &WxData) -> Vec<HourCell> {
    let mut out = Vec::new();
    if w.hourly.is_empty() {
        return out;
    }
    for j in 0..8usize {
        let idx = (w.hourly_start + j * 3).min(w.hourly.len() - 1);
        let h = &w.hourly[idx];
        let is_day = if j == 0 { w.current.is_day } else { true };
        let kind = kind_at(h.code, is_day);
        let pop = match h.pop {
            Some(p) if p >= 10.0 => format!("{}%", js_round(p)),
            _ => String::new(),
        };
        out.push(HourCell {
            label: if j == 0 { "现在".to_string() } else { format!("{:02}时", h.hour) },
            kind,
            temp: format!("{}°", js_round(h.temp)),
            pop,
        });
    }
    out
}

/// 与 `.tmp/measure2.js` 中 mockWeather() 一致的演示数据（离屏比对 & 预览用）。
pub fn mock() -> WxData {
    let codes = [2, 1, 3, 71, 0, 0, 2];
    let tmax = [4.0f64, 5.0, 2.0, -1.0, 3.0, 5.0, 4.0];
    let tmin = [-5.0f64, -4.0, -6.0, -9.0, -7.0, -5.0, -4.0];
    let sunrise = ["07:33", "07:34", "07:34", "07:35", "07:35", "07:36", "07:36"];
    let sunset = ["16:53", "16:54", "16:54", "16:55", "16:56", "16:56", "16:57"];
    let uv = [2.0f32, 2.0, 1.0, 1.0, 2.0, 2.0, 2.0];
    let pops = [5.0f32, 10.0, 20.0, 65.0, 0.0, 0.0, 10.0];

    let mut daily = Vec::new();
    for i in 0..7 {
        daily.push(Day {
            date: Date::new(2026, 12, 23 + i as u32),
            code: codes[i],
            tmax: tmax[i] as f32,
            tmin: tmin[i] as f32,
            sunrise: sunrise[i].to_string(),
            sunset: sunset[i].to_string(),
            uv: Some(uv[i]),
            pop: Some(pops[i]),
        });
    }

    let mut hourly = Vec::new();
    for d in 0..7usize {
        let lo = tmin[d];
        let hi = tmax[d];
        for h in 0..24u32 {
            let phase = (((h as f64 - 14.0) / 24.0) * std::f64::consts::PI * 2.0).cos();
            let t = (hi + lo) / 2.0 + phase * ((hi - lo) / 2.0);
            let temp = ((t * 10.0).round() / 10.0) as f32;
            let code = if (6..=17).contains(&h) {
                codes[d]
            } else if codes[d] == 1 {
                0
            } else {
                codes[d]
            };
            let pop = if (14..=18).contains(&h) {
                (10 + d as i32 * 12 + h as i32).min(90) as f32
            } else {
                0.0
            };
            hourly.push(Hour { hour: h, temp, code, pop: Some(pop) });
        }
    }

    WxData {
        city: "北京".into(),
        current: Current {
            temp: 3.4,
            apparent: 0.8,
            humidity: 34.0,
            code: 2,
            wind_speed: 9.4,
            wind_dir_deg: 315.0,
            is_day: true,
        },
        daily,
        hourly,
        hourly_start: 16,
        updated: "16:46".into(),
        stale: false,
        allergy: Some(Allergy { level: "1".into(), category: "极不易发".into(), text: "花粉浓度低，不易引发过敏".into() }),
    }
}
