//! 待办 / 提醒数据层：%APPDATA%\ZhishiCalendar\todos.json。
//! 沿用 store::dir()（ZHISHI_DATA 测试隔离同样生效）；到点判定、去重、跨日与稍后提醒均在此收敛。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::calendar::Date;
use crate::store;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Todo {
    pub id: u64,
    pub date: Date,
    pub text: String,
    /// 提醒时刻（时, 分）；None = 纯待办，不到点主动提醒
    #[serde(default)]
    pub time: Option<(u8, u8)>,
    #[serde(default)]
    pub done: bool,
    /// 已触发过到点提醒（落盘去重，避免重复弹）
    #[serde(default)]
    pub notified: bool,
}

fn file() -> PathBuf {
    store::dir().join("todos.json")
}

pub fn load() -> Vec<Todo> {
    std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Todo>>(&b).ok())
        .unwrap_or_default()
}

pub fn save(list: &[Todo]) {
    let f = file();
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(b) = serde_json::to_vec_pretty(list) {
        let _ = std::fs::write(f, b);
    }
}

/// 解析「9:30 买菜」「09:30买菜」这类前缀时刻；返回 (时刻, 正文)。
pub fn parse_time_prefix(s: &str) -> (Option<(u8, u8)>, String) {
    let t = s.trim_start();
    let ci = match find_colon(t) {
        Some(c) => c,
        None => return (None, t.to_string()),
    };
    let h = &t[..ci];
    let rest = t[ci..].trim_start_matches([':', '：']);
    let m: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !h.is_empty() && h.len() <= 2 && h.chars().all(|c| c.is_ascii_digit()) && m.len() == 2 {
        let hh: u8 = h.parse().unwrap_or(99);
        let mm: u8 = m.parse().unwrap_or(99);
        if hh < 24 && mm < 60 {
            return (Some((hh, mm)), rest[m.len()..].trim().to_string());
        }
    }
    (None, t.to_string())
}

/// 第一个冒号（半角或全角）的位置。
fn find_colon(s: &str) -> Option<usize> {
    s.char_indices().find(|(_, c)| *c == ':' || *c == '：').map(|(i, _)| i)
}

pub fn add(list: &mut Vec<Todo>, date: Date, text: String, time: Option<(u8, u8)>) -> Option<Todo> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let id = list.iter().map(|t| t.id).max().unwrap_or(0) + 1;
    let t = Todo { id, date, text, time, done: false, notified: false };
    list.push(t.clone());
    Some(t)
}

pub fn toggle(list: &mut [Todo], id: u64) {
    if let Some(t) = list.iter_mut().find(|t| t.id == id) {
        t.done = !t.done;
        if !t.done {
            t.notified = false; // 取消完成后允许再次提醒
        }
    }
}

pub fn remove(list: &mut Vec<Todo>, id: u64) {
    list.retain(|t| t.id != id);
}

pub fn by_date<'a>(list: &'a [Todo], date: Date) -> Vec<&'a Todo> {
    list.iter().filter(|t| t.date == date).collect()
}

/// 到点未提醒的今日待办（time <= 当前时刻）。
pub fn due_now(list: &[Todo], today: Date, hm: (u8, u8)) -> Vec<u64> {
    list.iter()
        .filter(|t| !t.done && !t.notified && t.date == today)
        .filter(|t| t.time.map_or(false, |(h, m)| (h, m) <= hm))
        .map(|t| t.id)
        .collect()
}

pub fn mark_notified(list: &mut [Todo], id: u64) {
    if let Some(t) = list.iter_mut().find(|t| t.id == id) {
        t.notified = true;
    }
}

/// 稍后提醒：从当前时刻推 10 分钟并重置 notified；跨到次日则顺延日期。
pub fn snooze(list: &mut [Todo], id: u64, today: Date, hm: (u8, u8)) {
    if let Some(t) = list.iter_mut().find(|t| t.id == id) {
        let mins = (hm.0 as u32) * 60 + (hm.1 as u32) + 10;
        let (day_shift, h, m) = if mins >= 1440 {
            (1, (mins - 1440) / 60, (mins - 1440) % 60)
        } else {
            (0, mins / 60, mins % 60)
        };
        t.date = today.add_days(day_shift);
        t.time = Some((h as u8, m as u8));
        t.notified = false;
    }
}

/// 跨日重置：昨天及更早、未完成未提醒的带时刻项不再自动弹（保留记录）；
/// 今天的未触发项保持可触发（休眠唤醒后 due_now 会补触发）。
pub fn day_rollover(list: &mut [Todo], today: Date) {
    for t in list.iter_mut() {
        if !t.done && !t.notified && t.date < today {
            t.notified = true; // 过期不再打扰，手动查看仍在
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_prefix_parse() {
        assert_eq!(parse_time_prefix("9:30 买菜"), (Some((9, 30)), "买菜".into()));
        assert_eq!(parse_time_prefix("09:30买菜"), (Some((9, 30)), "买菜".into()));
        assert_eq!(parse_time_prefix("23:59开会"), (Some((23, 59)), "开会".into()));
        assert_eq!(parse_time_prefix("买菜"), (None, "买菜".into()));
        assert_eq!(parse_time_prefix("24:00 买菜"), (None, "24:00 买菜".into()));
        assert_eq!(parse_time_prefix("9:5 买菜"), (None, "9:5 买菜".into()));
        assert_eq!(parse_time_prefix("12:05"), (Some((12, 5)), String::new()));
    }

    #[test]
    fn due_and_dedupe() {
        let mut list = Vec::new();
        let today = Date::new(2026, 12, 25);
        let t1 = add(&mut list, today, "取快递".into(), Some((9, 0))).unwrap();
        let t2 = add(&mut list, today, "喝水".into(), None).unwrap();
        let t3 = add(&mut list, today, "写周报".into(), Some((18, 0))).unwrap();
        // 9:30 时：t1 到点；无时刻的 t2 与未到点的 t3 不触发
        assert_eq!(due_now(&list, today, (9, 30)), vec![t1.id]);
        // 标记后去重不再触发
        mark_notified(&mut list, t1.id);
        assert!(due_now(&list, today, (9, 30)).is_empty());
        // 取消完成 → 重置 notified，允许再次提醒
        toggle(&mut list, t1.id);
        toggle(&mut list, t1.id);
        assert!(!list.iter().find(|t| t.id == t1.id).unwrap().notified);
        assert_eq!(due_now(&list, today, (9, 30)), vec![t1.id]);
        assert_eq!(t2.time, None);
        assert_eq!(t3.date, today);
    }

    #[test]
    fn snooze_rolls_to_next_day() {
        let mut list = Vec::new();
        let today = Date::new(2026, 12, 25);
        let t = add(&mut list, today, "吃药".into(), Some((23, 55))).unwrap();
        snooze(&mut list, t.id, today, (23, 55));
        let t = list.iter().find(|x| x.id == t.id).unwrap();
        assert_eq!(t.date, Date::new(2026, 12, 26));
        assert_eq!(t.time, Some((0, 5)));
        assert!(!t.notified);
    }

    #[test]
    fn rollover_expires_yesterday() {
        let mut list = Vec::new();
        let yesterday = Date::new(2026, 12, 24);
        let t = add(&mut list, yesterday, "旧事".into(), Some((10, 0))).unwrap();
        day_rollover(&mut list, Date::new(2026, 12, 25));
        assert!(list.iter().find(|x| x.id == t.id).unwrap().notified);
    }
}
