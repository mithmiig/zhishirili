//! 法定节假日在线数据（凡日历双源策略）：
//! 启动时优先读取本地缓存（`%LOCALAPPDATA%\ZhishiCalendar\holidays.json`），
//! 有数据且覆盖下一年时不再重复请求；缺失或过期时在线拉取一次并写回本地。
//! 在线拉取顺序：自己的仓库 `mithmiig/fanrili` 的 `data/holidays.json`（多镜像）
//!   → 原作者仓库（备份兜底）→ `NateScarlet/holiday-cn` 兜底。
//! 每年国务院发布下一年放假通知后，只需改仓库里的 `data/holidays.json` 并提交即可。
//! 拉取失败（离线 / 网络异常）时直接回退内置数据与已有缓存。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::calendar;
use crate::net;
use crate::store;

/// 一段法定假期（含首尾）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HolidaySpan {
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub name: String,
}

/// `data/holidays.json`（随仓库发布）与本地缓存共用格式。
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct HolidayData {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub plan: Vec<HolidaySpan>,
    #[serde(default)]
    pub work: Vec<String>,
    /// 本地缓存写入时间（Unix 秒）；在线文件不带该字段
    #[serde(default)]
    pub fetched_at: u64,
}

/// 主源：自己的仓库 `mithmiig/fanrili` 的 data/holidays.json（每年放假通知发布后改这个文件）。
/// 依次尝试多个镜像：jsDelivr 国内节点 → GitHub 加速镜像（gh-proxy / ghfast / ghproxy）→ 直连 raw。
const OWN_URLS: [&str; 8] = [
    "https://gcore.jsdelivr.net/gh/mithmiig/fanrili@main/data/holidays.json",
    "https://testingcf.jsdelivr.net/gh/mithmiig/fanrili@main/data/holidays.json",
    "https://fastly.jsdelivr.net/gh/mithmiig/fanrili@main/data/holidays.json",
    "https://cdn.jsdelivr.net/gh/mithmiig/fanrili@main/data/holidays.json",
    "https://gh-proxy.com/https://raw.githubusercontent.com/mithmiig/fanrili/main/data/holidays.json",
    "https://ghfast.top/https://raw.githubusercontent.com/mithmiig/fanrili/main/data/holidays.json",
    "https://ghproxy.net/https://raw.githubusercontent.com/mithmiig/fanrili/main/data/holidays.json",
    "https://raw.githubusercontent.com/mithmiig/fanrili/main/data/holidays.json",
];

/// 备用源：原作者仓库（自己的源都不可用时兜底）：jsDelivr 国内节点 + gh-proxy 镜像。
const URLS: [&str; 3] = [
    "https://gcore.jsdelivr.net/gh/Mad-hu/zhishi-calendar@main/data/holidays.json",
    "https://testingcf.jsdelivr.net/gh/Mad-hu/zhishi-calendar@main/data/holidays.json",
    "https://gh-proxy.com/https://raw.githubusercontent.com/Mad-hu/zhishi-calendar/main/data/holidays.json",
];

// ---------------------------------------------------------------------------
// 兜底源：NateScarlet/holiday-cn（MIT，CI 每日抓取国务院公告，逐日格式）
// ---------------------------------------------------------------------------

/// holiday-cn 单日条目：`{"name":"元旦","date":"2026-01-01","isOffDay":true}`。
#[derive(Deserialize)]
struct HcDay {
    name: String,
    date: String,
    #[serde(rename = "isOffDay", default)]
    is_off_day: bool,
}

#[derive(Deserialize)]
struct HcFile {
    #[serde(default)]
    days: Vec<HcDay>,
}

fn hcn_urls(year: i32) -> [String; 3] {
    [
        format!("https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json"),
        format!("https://gcore.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json"),
        format!("https://gh-proxy.com/https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/{year}.json"),
    ]
}

fn fetch_hcn_year(year: i32) -> Option<HcFile> {
    for u in hcn_urls(year) {
        if let Ok(raw) = net::get_url(&u, 8000, 256 * 1024) {
            if let Ok(f) = serde_json::from_slice::<HcFile>(&raw) {
                if !f.days.is_empty() {
                    return Some(f);
                }
            }
        }
    }
    None
}

fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut it = s.split('-');
    let y = it.next()?.parse::<i32>().ok()?;
    let m = it.next()?.parse::<u32>().ok()?;
    let d = it.next()?.parse::<u32>().ok()?;
    (1..=12).contains(&m).then_some((y, m, d))
}

/// 逐日 → 区间格式转换：连续同名的 `isOffDay=true` 合并为 `plan` 区间，
/// `isOffDay=false` 归入 `work`（调休上班日）。
/// 注意 holiday-cn 的年份按文件标题而非日期归属，12 月日期可能出现在次年文件中，
/// 因此须同时传入当年与次年两份文件；同一日期以后传入（次年）文件为准。
fn hcn_to_data(files: Vec<HcFile>) -> HolidayData {
    let mut map: std::collections::BTreeMap<i64, (String, String, bool)> = std::collections::BTreeMap::new();
    for f in files {
        for d in f.days {
            let Some((y, m, dd)) = parse_ymd(&d.date) else { continue };
            map.insert(calendar::days_from_civil(y, m, dd), (d.date, d.name, d.is_off_day));
        }
    }
    let mut plan: Vec<HolidaySpan> = Vec::new();
    let mut work: Vec<String> = Vec::new();
    // (start, end, name, 末日的序号)
    let mut cur: Option<(String, String, String, i64)> = None;
    for (day, (ds, name, off)) in map {
        if !off {
            work.push(ds);
            continue;
        }
        match &mut cur {
            Some(c) if c.2 == name && c.3 + 1 == day => {
                c.1 = ds.clone();
                c.3 = day;
            }
            _ => {
                if let Some(c) = cur.take() {
                    plan.push(HolidaySpan { start: c.0, end: c.1, name: c.2 });
                }
                cur = Some((ds.clone(), ds, name, day));
            }
        }
    }
    if let Some(c) = cur {
        plan.push(HolidaySpan { start: c.0, end: c.1, name: c.2 });
    }
    HolidayData { version: 1, updated: String::new(), source: "NateScarlet/holiday-cn".into(), plan, work, fetched_at: 0 }
}

fn cache_file() -> PathBuf {
    store::cache_dir().join("holidays.json")
}

impl HolidayData {
    /// 解析成日历内核使用的键值：((起, 止) 列表, 调休上班日列表)。
    pub fn to_keys(&self) -> Option<(Vec<(i32, i32)>, Vec<i32>)> {
        let mut rest = Vec::with_capacity(self.plan.len());
        for sp in &self.plan {
            let a = calendar::parse_day_key(&sp.start)?;
            let b = calendar::parse_day_key(&sp.end)?;
            if a > b {
                return None;
            }
            rest.push((a, b));
        }
        let mut work = Vec::with_capacity(self.work.len());
        for w in &self.work {
            work.push(calendar::parse_day_key(w)?);
        }
        Some((rest, work))
    }

    /// 数据有效：至少有一段合法假期，且全部日期字段可解析、起止顺序正确。
    pub fn valid(&self) -> bool {
        match self.to_keys() {
            Some((rest, _)) => !rest.is_empty() || !self.work.is_empty(),
            None => false,
        }
    }

    /// 已覆盖的最大年份（含调休日）。
    pub fn max_year(&self) -> i32 {
        let ys = self
            .plan
            .iter()
            .flat_map(|sp| [&sp.start, &sp.end])
            .chain(self.work.iter())
            .filter_map(|s| s.get(..4).and_then(|y| y.parse::<i32>().ok()));
        ys.max().unwrap_or(0)
    }
}

pub fn load_cache() -> Option<HolidayData> {
    let raw = std::fs::read(cache_file()).ok()?;
    let d: HolidayData = serde_json::from_slice(&raw).ok()?;
    if d.valid() {
        Some(d)
    } else {
        None
    }
}

/// 本地缓存的节假日是否还缺「下一年」的数据（每年 10~12 月自动重试拉取用）。
pub fn needs_next_year(today_year: i32) -> bool {
    match load_cache() {
        Some(d) => d.max_year() < today_year + 1,
        None => true,
    }
}

pub fn save_cache(d: &HolidayData) {
    let f = cache_file();
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(b) = serde_json::to_vec_pretty(d) {
        let _ = std::fs::write(f, b);
    }
}

/// 应用数据到日历内核（立即生效，下次 rebuild 生效于界面）。
pub fn apply(d: &HolidayData) {
    if let Some((rest, work)) = d.to_keys() {
        calendar::set_online_holidays(&rest, &work);
    }
}

/// 启动时调用：读取本地缓存并应用；返回是否还需要在线拉取。
/// 已有数据且覆盖到 `today_year + 1` 时不再请求（有数据不再重复拉）。
pub fn init(today_year: i32) -> bool {
    match load_cache() {
        Some(d) => {
            apply(&d);
            d.max_year() < today_year + 1
        }
        None => true,
    }
}

/// 在线拉取一次（后台线程，栈 128KB）。成功时结果里带原始数据（未写缓存）。
/// 双源策略：原作者源有效且覆盖 `today_year + 1` → 采用；
/// 否则（缺失 / 解析失败 / 未覆盖次年）回退 holiday-cn（当年 + 次年两份）。
pub fn spawn_fetch(today_year: i32, send: impl FnOnce(Result<HolidayData, String>) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut last = String::from("获取失败");
            // 1) 自己的仓库（多个镜像依次尝试）
            for u in OWN_URLS {
                match net::get_url(u, 8000, 256 * 1024) {
                    Ok(raw) => match serde_json::from_slice::<HolidayData>(&raw) {
                        Ok(d) if d.valid() && d.max_year() >= today_year + 1 => {
                            send(Ok(d));
                            return;
                        }
                        Ok(_) => last = "自己的源未覆盖次年".into(),
                        Err(_) => last = "节假日数据解析失败".into(),
                    },
                    Err(e) => last = e,
                }
            }
            // 2) 原作者仓库（备份兜底）
            for u in URLS {
                match net::get_url(u, 8000, 256 * 1024) {
                    Ok(raw) => match serde_json::from_slice::<HolidayData>(&raw) {
                        Ok(d) if d.valid() && d.max_year() >= today_year + 1 => {
                            send(Ok(d));
                            return;
                        }
                        Ok(_) => last = "原作者源无效或未覆盖次年".into(),
                        Err(_) => last = "节假日数据解析失败".into(),
                    },
                    Err(e) => last = e,
                }
            }
            // 兜底：holiday-cn（跨年文件陷阱 → 同时拉当年与次年）
            let mut files = Vec::new();
            if let Some(f) = fetch_hcn_year(today_year) {
                files.push(f);
            }
            if let Some(f) = fetch_hcn_year(today_year + 1) {
                files.push(f);
            }
            if !files.is_empty() {
                let d = hcn_to_data(files);
                if d.valid() {
                    send(Ok(d));
                    return;
                }
                last = "holiday-cn 数据无效".into();
            }
            send(Err(last));
        });
}

/// 写入缓存并生效。
pub fn store_online(d: &HolidayData) {
    let mut d2 = d.clone();
    d2.fetched_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|x| x.as_secs())
        .unwrap_or(0);
    save_cache(&d2);
    apply(&d2);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{Date, is_rest, is_work_adjust};

    #[test]
    fn parse_data_and_apply() {
        let raw = r#"{
            "version": 1,
            "updated": "2028-11-01",
            "source": "test",
            "plan": [
                {"start": "2028-01-01", "end": "2028-01-03", "name": "元旦"},
                {"start": "2028-10-01", "end": "2028-10-07", "name": "国庆节"}
            ],
            "work": ["2028-09-30", "2028-01-08"]
        }"#;
        let d: HolidayData = serde_json::from_str(raw).expect("parse");
        assert!(d.valid());
        assert_eq!(d.max_year(), 2028);
        apply(&d);
        assert!(is_rest(Date::new(2028, 1, 2)));
        assert!(is_rest(Date::new(2028, 10, 7)));
        assert!(!is_rest(Date::new(2028, 1, 4)));
        assert!(is_work_adjust(Date::new(2028, 9, 30)));
        assert!(is_work_adjust(Date::new(2028, 1, 8)));
        assert!(!is_work_adjust(Date::new(2028, 9, 29)));
        // 内置数据仍然有效
        assert!(is_rest(Date::new(2026, 2, 17)));
        // 清理全局状态，避免影响其它测试
        calendar::set_online_holidays(&[], &[]);
    }

    #[test]
    fn rejects_invalid_data() {
        let empty: HolidayData = serde_json::from_str::<HolidayData>(r#"{"plan": []}"#).unwrap();
        assert!(!empty.valid());
        let bad: HolidayData =
            serde_json::from_str(r#"{"plan": [{"start": "2028-10-07", "end": "2028-10-01"}], "work": []}"#).unwrap();
        assert!(!bad.valid());
        let bad2: HolidayData =
            serde_json::from_str(r#"{"plan": [{"start": "2028-13-40", "end": "2028-13-41"}], "work": []}"#).unwrap();
        assert!(!bad2.valid());
        assert!(!bad2.valid() && bad.to_keys().is_none());
    }

    /// holiday-cn 逐日 → 区间转换：连续同名合并、调休归 work、跨年文件后者覆盖。
    #[test]
    fn hcn_conversion() {
        let f2026: HcFile = serde_json::from_str(
            r#"{"year":2026,"days":[
                {"name":"元旦","date":"2026-01-01","isOffDay":true},
                {"name":"元旦","date":"2026-01-02","isOffDay":true},
                {"name":"元旦","date":"2026-01-03","isOffDay":true},
                {"name":"元旦","date":"2026-01-04","isOffDay":false},
                {"name":"春节","date":"2026-02-16","isOffDay":true},
                {"name":"春节","date":"2026-02-17","isOffDay":true},
                {"name":"春节","date":"2026-02-18","isOffDay":true}
            ]}"#,
        )
        .unwrap();
        // 次年文件把 12-31 标为放假（跨年陷阱：12 月日期受次年文件影响）
        let f2027: HcFile = serde_json::from_str(
            r#"{"year":2027,"days":[
                {"name":"元旦","date":"2026-12-31","isOffDay":true},
                {"name":"元旦","date":"2027-01-01","isOffDay":true},
                {"name":"春节","date":"2026-12-31","isOffDay":false}
            ]}"#,
        )
        .unwrap();
        let d = hcn_to_data(vec![f2026, f2027]);
        assert!(d.valid());
        // 元旦 1/1-1/3 合并为一段；1/4 调休上班
        assert!(d.plan.iter().any(|s| s.start == "2026-01-01" && s.end == "2026-01-03" && s.name == "元旦"));
        assert!(d.work.iter().any(|w| w == "2026-01-04"));
        // 春节 2/16-2/18 合并
        assert!(d.plan.iter().any(|s| s.start == "2026-02-16" && s.end == "2026-02-18"));
        // 2026-12-31 同时出现在两份文件：以后传入的 2027 文件为准（isOffDay=false → work）
        assert!(d.work.iter().any(|w| w == "2026-12-31"));
        assert!(!d.plan.iter().any(|s| s.start == "2026-12-31" || s.end == "2026-12-31"));
        // 2027-01-01 独立成段（与 12-31 不连续同名区间）
        assert!(d.plan.iter().any(|s| s.start == "2027-01-01" && s.end == "2027-01-01"));
        assert_eq!(d.max_year(), 2027);
    }
}
