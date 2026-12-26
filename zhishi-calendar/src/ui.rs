//! 界面状态与绘制：主面板（标题栏 / 天气+时间 / 月历 / 黄历）按 index.html 的 CSS 1:1 还原。

use std::cell::RefCell;

use windows_canvas::{ColorF, DrawingSession, Matrix3x2, Rect, Vector2};
use windows_text::FontWeight;

use crate::anim::{ease_out, Fade, OneShot};
use crate::calendar::{self, Almanac, Date, SubKind, WEEK};
use crate::gfx::{Painter, Ts};
use crate::icons;
use crate::interact::{Act, Hot};
use crate::theme::*;
use crate::ui_settings::{self, Settings, WxMode};
use crate::update::UpdateUi;
use crate::ui_wx::{self, WxTab};
use crate::wx::{self, WxData};

pub const PANEL_W: f32 = 372.0;
pub const PANEL_H: f32 = 668.0;
/// 左右布局面板宽度（屏幕高度不足时启用：左列时间+黄历，右列日历）
pub const PANEL_W_LAND: f32 = 744.0;
/// 左右布局：黄历卡片顶部 y
const ALMANAC_TOP_LAND: f32 = 140.0;
/// 左右布局：日历区域顶部 y（日历内部以 128.5 为头部 y，平移后落在该位置）
const CAL_TOP_LAND: f32 = 40.0;
/// 左右布局：天气详情弹窗打开时的最小高度（容纳 440 高的弹窗与 12 边距）
const PANEL_H_LAND: f32 = 452.0;
/// 左右布局：6 行月历底部的自然面板高度（不再为弹窗预留整块底部空白）
const PANEL_H_LAND_CAL: f32 = CAL_TOP_LAND - 128.5 + 186.5 + 6.0 * 42.0 + 5.0 * 2.0 + 12.0;

pub const WEIGHT_NORMAL: FontWeight = FontWeight::NORMAL;
pub const WEIGHT_MEDIUM: FontWeight = FontWeight(500);
pub const WEIGHT_SEMI: FontWeight = FontWeight(600);
pub const WEIGHT_BOLD: FontWeight = FontWeight::BOLD;

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum WxView {
    /// 正在获取 / 定位中（显示“正在获取天气…”与占位图标）
    Loading { city: String },
    /// 获取失败：图标占位 + 错误提示
    Error { city: String, msg: String },
    /// 已获取到天气数据
    Ok(WxData),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickerKind {
    Year,
    Month,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Picker {
    pub kind: PickerKind,
    /// 年份面板每页 12 年的起始年
    pub base: i32,
}

/// 天气详情弹窗的运行时状态（打开即存在）。
pub struct WxModal {
    pub tab: WxTab,
    pub anim: OneShot,
    pub spin: Option<f64>,
}

#[derive(Clone)]
pub struct Cell {
    pub date: Date,
    pub out: bool,
    pub today: bool,
    pub selected: bool,
    pub num: String,
    pub sub: String,
    pub kind: SubKind,
    /// 休/班角标：Some(true)=休，Some(false)=班
    pub tag: Option<bool>,
    /// 该日有未完成待办（左上角小圆点角标）
    pub todo: bool,
}

/// 待办弹窗状态（date=Some 为「当天待办」编辑器；None 为总览页）。
#[derive(Clone, Debug)]
pub struct TodosModal {
    pub date: Option<Date>,
    /// 总览标签页：0=今日 1=本周 2=全部 3=已完成
    pub tab: u8,
    pub input: String,
    pub focus: bool,
    /// 时间选择器暂存的提醒时刻（None=不定时）
    pub pending: Option<(u8, u8)>,
    /// 当前展开的下拉列表：None=无 0=时 1=分
    pub picker: Option<u8>,
    pub anim: crate::anim::OneShot,
}

/// 到点主动提醒弹窗（置顶面板）。
#[derive(Clone, Debug)]
pub struct Reminder {
    pub id: u64,
}

pub struct Ui {
    pub today: Date,
    pub view_y: i32,
    /// 1..=12
    pub view_m: u32,
    pub selected: Date,
    pub hms: (u32, u32, u32),
    pub wx: WxView,
    pub wx_tab: WxTab,
    /// 是否显示悬停天气卡（交互命中时开启；离屏截图也用它）
    pub hover_wx: bool,
    /// 年月选择器
    pub picker: Option<Picker>,
    /// 设置覆盖层
    pub settings: Option<Settings>,
    /// 天气详情弹窗
    pub wxw: Option<WxModal>,

    // 交互与动画状态
    pub now: f64,
    pub pointer: (f32, f32),
    pub hover: Option<Hot>,
    pub hov: Vec<(Hot, f32)>,
    pub hots: RefCell<Vec<(Hot, Rect)>>,
    pub pop: OneShot,
    pub picker_anim: OneShot,
    pub settings_anim: OneShot,
    pub al_anim: OneShot,
    pub wxc: Fade,
    pub down: Option<Hot>,
    pub dragging: bool,
    /// 视图侧天气配置（由宿主/控制器同步）
    pub wx_mode: WxMode,
    pub city_name: String,
    pub geo_failed: bool,
    /// 开机自动启动开关（与设置项同步）
    pub auto_start: bool,
    /// 自动更新状态（关于页「软件更新」行与标题栏提示点）
    pub update: UpdateUi,
    /// 外观偏好：0=跟随系统 1=浅色 2=深色
    pub theme: u8,
    /// 布局偏好：0=自动 1=竖版 2=左右
    pub layout: u8,
    /// 天气数据源：0=Open-Meteo 1=和风（与设置项/配置同步）
    pub wx_provider: u8,
    /// 和风凭据（仅本机；Ui 侧副本供设置页显示与编辑）
    pub qw_host: String,
    pub qw_key: String,
    /// 托盘图标是否显示（凡日历默认隐藏）
    pub tray_icon: bool,
    /// 待办数据（视图侧副本；变更后宿主落盘）
    pub todos: Vec<crate::todo::Todo>,
    /// 待办弹窗 / 总览
    pub todos_modal: Option<TodosModal>,
    /// 到点提醒（待办 id）
    pub reminder: Option<Reminder>,
    pub reminder_anim: Option<crate::anim::OneShot>,
    /// 双击判定：上次点击的日期格索引与时间戳
    pub last_cell: Option<(usize, f64)>,
    /// 输入光标位置（面板逻辑坐标；宿主换算后设置 GDI 光标，供输入法候选窗定位）
    pub caret: std::cell::Cell<Option<(f32, f32)>>,
    /// 各输入框在面板中的矩形（绘制时记录，x/y/w/h 逻辑坐标）：0=待办输入 1=城市搜索 2=和风Host 3=和风Key
    pub edit_rects: [std::cell::Cell<Option<(f32, f32, f32, f32)>>; 4],
    /// 点击输入框后向宿主请求弹出系统编辑框覆盖层：(kind, 面板逻辑矩形, 初始文本)
    pub edit_req: std::cell::Cell<Option<(u8, (f32, f32, f32, f32), String)>>,
    /// 高度不足时的左右布局
    pub landscape: bool,
    /// 设置页内容可滚动的最大距离（绘制时更新，供滚轮事件限制范围）
    pub settings_max_scroll: std::cell::Cell<f32>,
    /// 分区域绘制时的命中区偏移（与图形平移保持一致）
    pub hot_off: std::cell::Cell<(f32, f32)>,
    pub(crate) search_due: Option<f64>,
    pub(crate) search_q: String,
    pub(crate) acts: Vec<Act>,

    // 派生显示数据（rebuild 时刷新）
    pub clock_date: String,
    pub clock_sub: String,
    pub year_label: String,
    pub month_label: String,
    pub cells: Vec<Cell>,
    pub al_title: String,
    pub al: Almanac,
}

impl Ui {
    pub fn new(today: Date, hms: (u32, u32, u32)) -> Self {
        let mut ui = Self {
            today,
            view_y: today.y,
            view_m: today.m,
            selected: today,
            hms,
            wx: WxView::Loading { city: "北京".into() },
            wx_tab: WxTab::Daily,
            hover_wx: false,
            picker: None,
            settings: None,
            wxw: None,
            now: 0.0,
            pointer: (-1.0, -1.0),
            hover: None,
            hov: Vec::new(),
            hots: RefCell::new(Vec::new()),
            pop: OneShot::new(0.22),
            picker_anim: OneShot::new(0.16),
            settings_anim: OneShot::new(0.18),
            al_anim: OneShot::new(0.2),
            wxc: Fade::new(),
            down: None,
            dragging: false,
            wx_mode: WxMode::Auto,
            city_name: "北京".into(),
            geo_failed: false,
            auto_start: true,
            update: UpdateUi::Idle,
            theme: 0,
            layout: 0,
            wx_provider: 0,
            qw_host: String::new(),
            qw_key: String::new(),
            tray_icon: false,
            todos: Vec::new(),
            todos_modal: None,
            reminder: None,
            reminder_anim: None,
            last_cell: None,
            caret: std::cell::Cell::new(None),
            edit_rects: [std::cell::Cell::new(None), std::cell::Cell::new(None), std::cell::Cell::new(None), std::cell::Cell::new(None)],
            edit_req: std::cell::Cell::new(None),
            landscape: false,
            settings_max_scroll: std::cell::Cell::new(0.0),
            hot_off: std::cell::Cell::new((0.0, 0.0)),
            search_due: None,
            search_q: String::new(),
            acts: Vec::new(),
            clock_date: String::new(),
            clock_sub: String::new(),
            year_label: String::new(),
            month_label: String::new(),
            cells: Vec::new(),
            al_title: String::new(),
            al: calendar::almanac(today),
        };
        ui.rebuild();
        ui
    }

    /// 当前布局下的面板宽度。
    pub fn panel_w(&self) -> f32 {
        if self.landscape {
            PANEL_W_LAND
        } else {
            PANEL_W
        }
    }

    /// 重新计算与日期/视图/选中相关的所有显示文本（耗时约几十毫秒，仅在状态变化时调用）。
    pub fn rebuild(&mut self) {
        // 顶部时钟的日期与农历倒计时
        self.clock_date = format!(
            "{}年{}月{}日 {}",
            self.today.y, self.today.m, self.today.d, WEEK[self.today.weekday_sun0() as usize]
        );
        let info = calendar::day_info(self.today);
        let mut sub = format!("农历{}{}", info.lunar_month_cn(), info.lunar_day_name());
        if let Some((name, days)) = calendar::next_major_festival(self.today) {
            let cd = if days == 0 {
                format!("今天是 {name}")
            } else {
                format!("距 {name} {days} 天")
            };
            sub.push_str(" · ");
            sub.push_str(&cd);
        }
        self.clock_sub = sub;

        // 年月标题
        self.year_label = format!("{}年", self.view_y);
        self.month_label = format!("{}月", self.view_m);

        // 42 格月历（周一为首列）
        self.cells.clear();
        let first = Date::new(self.view_y, self.view_m, 1);
        let first_dow = first.weekday_mon0() as i64;
        for i in 0..42i64 {
            let d = first.add_days(i - first_dow);
            let out = d.m != self.view_m;
            let info = calendar::day_info(d);
            let (sub, kind) = calendar::sub_label(&info, out);
            // 跨月日期同样显示法定休/班（如 1 月初的元旦假期）
            let tag = if info.is_rest {
                Some(true)
            } else if info.is_work {
                Some(false)
            } else {
                None
            };
            self.cells.push(Cell {
                date: d,
                out,
                today: d == self.today,
                selected: d == self.selected,
                num: d.d.to_string(),
                sub,
                kind,
                tag,
                todo: self.todos.iter().any(|t| t.date == d && !t.done),
            });
        }

        // 黄历
        let s = self.selected;
        let sinfo = calendar::day_info(s);
        self.al_title = format!(
            "{}月{}日 {} · {}{}",
            s.m, s.d, WEEK[s.weekday_sun0() as usize], sinfo.lunar_month_cn(), sinfo.lunar_day_name()
        );
        self.al = calendar::almanac(s);
    }
}

// ---------------------------------------------------------------------------
// 绘制
// ---------------------------------------------------------------------------

pub fn draw(p: &Painter, s: &DrawingSession, ui: &Ui) {
    ui.clear_hots();
    let base = s.transform();
    let pw = ui.panel_w();
    let ph = panel_height(p, ui);

    // 主面板入场 pop（.22s ease-out：opacity 0→1、translateY(8px)→0、scale .985→1）
    let pop_p = ui.pop.eased(ui.now);
    if pop_p < 0.9999 {
        let k = 0.985 + 0.015 * pop_p;
        let ty = 8.0 * (1.0 - pop_p);
        let m = Matrix3x2::translation(0.0, ty)
            * Matrix3x2::translation(-pw / 2.0, -ph / 2.0)
            * Matrix3x2::scale(k, k)
            * Matrix3x2::translation(pw / 2.0, ph / 2.0);
        s.set_transform(&(m * base));
        p.set_alpha(pop_p);
    }
    let cur = s.transform();

    draw_panel_bg(p, s, pw, ph);
    draw_titlebar(p, s, ui, pw);
    draw_hero(p, s, ui);
    if ui.landscape {
        // 左右布局：右列日历，左列天气/时间 + 黄历
        draw_section(ui, s, &cur, PANEL_W, CAL_TOP_LAND - 128.5, || draw_calendar(p, s, ui));
        draw_section(ui, s, &cur, 0.0, ALMANAC_TOP_LAND - ALMANAC_TOP, || draw_almanac(p, s, ui));
    } else {
        draw_calendar(p, s, ui);
        draw_almanac(p, s, ui);
    }

    s.set_transform(&base);
    p.set_alpha(1.0);

    // 年月选择器（覆盖在日历上方，z-index 30）
    if let Some(pk) = &ui.picker {
        let pe = ui.picker_anim.eased(ui.now);
        let h = picker_h(pk.kind);
        let cx = 14.0 + 344.0 / 2.0;
        let cy = 166.5 + h / 2.0;
        let k = if ui.picker_anim.start.is_some() { 0.985 + 0.015 * pe } else { 1.0 };
        let ty = if ui.picker_anim.start.is_some() { 8.0 * (1.0 - pe) } else { 0.0 };
        let m = Matrix3x2::translation(-cx, -cy) * Matrix3x2::scale(k, k) * Matrix3x2::translation(cx, cy + ty);
        p.set_alpha(pe);
        let (dx, dy) = if ui.landscape { (PANEL_W, CAL_TOP_LAND - 128.5) } else { (0.0, 0.0) };
        s.set_transform(&(m * Matrix3x2::translation(dx, dy) * base));
        ui.hot_off.set((dx, dy));
        draw_picker(p, s, ui, pk);
        ui.hot_off.set((0.0, 0.0));
        s.set_transform(&base);
        p.set_alpha(1.0);
    }

    // 悬停天气卡（z-index 60）：高度约 269.34；左右布局下面板可能只有 ~391 高，
    // 所以 y 按当前面板高度自适应：够高（竖版 668）时保持 125.5，不够时整体上移以免被底边裁掉。
    // 悬停不改变面板高度（否则窗口上移会让指针相对内容下移、悬停丢失、面板缩回，来回抖动）。
    const WX_CARD_H: f32 = 269.34;
    let card_y = (ph - 8.0 - WX_CARD_H).min(125.5);
    let card_vis = ui.hover_wx || ui.wxc.v > 0.001;
    let card_ok = ui.settings.is_none() && ui.wxw.is_none();
    if card_vis && card_ok {
        let ce = if ui.hover_wx { 1.0 } else { ui.wxc.eased() };
        let card_alpha = if ui.hover_wx { 1.0 } else { ui.wxc.v };
        let m = if ui.hover_wx {
            Matrix3x2::identity()
        } else {
            let k = 0.985 + 0.015 * ce;
            let ty = -5.0 * (1.0 - ce);
            Matrix3x2::translation(-18.0, -card_y) * Matrix3x2::scale(k, k) * Matrix3x2::translation(18.0, card_y + ty)
        };
        p.set_alpha(card_alpha);
        s.set_transform(&(m * base));
        let ch = match &ui.wx {
            WxView::Ok(w) => ui_wx::draw_wx_card(p, s, 18.0, card_y, w, true),
            WxView::Loading { city } => ui_wx::draw_wx_card_msg(p, s, 18.0, card_y, city, None, true, true),
            WxView::Error { city, msg } => {
                let mm = if msg.is_empty() { None } else { Some(msg.as_str()) };
                ui_wx::draw_wx_card_msg(p, s, 18.0, card_y, city, mm, false, true)
            }
        };
        // 卡片与上方 12px 桥接区（CSS .wxc::before）保持 hover
        if matches!(ui.hover, Some(Hot::WxTrigger) | Some(Hot::WxCard)) || ui.hover_wx {
            ui.add_hot(Hot::WxCard, 18.0, card_y - 12.0, ui_wx::CARD_W, ch + 12.0);
        }
        s.set_transform(&base);
        p.set_alpha(1.0);
    }

    // 设置覆盖层（z-index 50）
    if let Some(st) = &ui.settings {
        let se = ui.settings_anim.eased(ui.now);
        let tx = if ui.settings_anim.start.is_some() { 14.0 * (1.0 - se) } else { 0.0 };
        let m = Matrix3x2::translation(tx, 0.0);
        p.set_alpha(se);
        s.set_transform(&(m * base));
        ui_settings::draw_settings(p, s, st, ui);
        s.set_transform(&base);
        p.set_alpha(1.0);
    }

    // 天气详情弹窗（遮罩 + 居中弹窗，独立浮层）
    if let Some(md) = &ui.wxw {
        if let WxView::Ok(w) = &ui.wx {
            let width = (pw - 36.0).min(ui_wx::WXW_W);
            let h = ui_wx::wxw_height(p, w, md.tab, width);
            let x = (pw - width) / 2.0;
            let y = (ph - h) / 2.0;
            let (pm, pd) = match md.anim.start {
                None => (1.0, 1.0),
                Some(t0) => {
                    let t = (ui.now - t0) as f32;
                    (ease_out((t / 0.16).clamp(0.0, 1.0)), ease_out((t / 0.2).clamp(0.0, 1.0)))
                }
            };
            // 遮罩 fadeIn .16s
            p.set_alpha(pm);
            p.fill_rect(s, 0.0, 0.0, pw, ph, rgba(10, 18, 30, 0.42));
            p.set_alpha(1.0);
            ui.add_hot(Hot::WxwMask, 0.0, 0.0, pw, ph);

            // 弹窗 pop .2s
            let k = 0.985 + 0.015 * pd;
            let ty = 8.0 * (1.0 - pd);
            let m = Matrix3x2::translation(-(x + width / 2.0), -(y + h / 2.0))
                * Matrix3x2::scale(k, k)
                * Matrix3x2::translation(x + width / 2.0, y + h / 2.0 + ty);
            p.set_alpha(pd);
            s.set_transform(&(m * base));
            ui_wx::draw_wx_window(p, s, ui, x, y, width, w, md.tab, true);
            s.set_transform(&base);
            p.set_alpha(1.0);
        }
    }

    // 待办弹窗 / 总览（z-index 最高，位于天气弹窗之上）
    if let Some(tm) = &ui.todos_modal {
        let anim_done = tm.anim.start.is_none();
        let pe = if anim_done { 1.0 } else { tm.anim.eased(ui.now) };
        p.set_alpha(pe);
        p.fill_rect(s, 0.0, 0.0, pw, ph, rgba(10, 18, 30, 0.42));
        p.set_alpha(1.0);
        ui.add_hot(Hot::TodosMask, 0.0, 0.0, pw, ph);
        draw_todos_modal(p, s, ui, pw, ph, tm);
    }

    // 到点提醒（置顶面板）
    if let Some(rm) = &ui.reminder {
        if let Some(t) = ui.todos.iter().find(|t| t.id == rm.id) {
            let anim_done = ui.reminder_anim.as_ref().map_or(true, |a| a.start.is_none());
            let pe = if anim_done { 1.0 } else { ui.reminder_anim.as_ref().unwrap().eased(ui.now) };
            p.set_alpha(pe);
            p.fill_rect(s, 0.0, 0.0, pw, ph, rgba(10, 18, 30, 0.42));
            p.set_alpha(1.0);
            ui.add_hot(Hot::RemindMask, 0.0, 0.0, pw, ph);
            draw_reminder(p, s, ui, pw, ph, t);
        }
    }
}

/// 待办弹窗：当天编辑器（date=Some）或总览（date=None）。
fn draw_todos_modal(p: &Painter, s: &DrawingSession, ui: &Ui, pw: f32, ph: f32, tm: &TodosModal) {
    let width = 320.0f32;
    // 列表项：当天模式显示该日；总览按标签页过滤
    let list: Vec<&crate::todo::Todo> = match tm.date {
        Some(d) => ui.todos.iter().filter(|t| t.date == d).collect(),
        None => {
            let wk_end = ui.today.add_days(7);
            ui.todos.iter().filter(|t| match tm.tab {
                0 => t.date == ui.today && !t.done,
                1 => t.date >= ui.today && t.date < wk_end && !t.done,
                2 => !t.done,
                _ => t.done,
            }).collect()
        }
    };
    let is_day = tm.date.is_some();
    let rows = list.len().min(8);
    let tabs_h = if is_day { 0.0 } else { 34.0 };
    let input_h = if is_day { 46.0 + 34.0 } else { 0.0 }; // 输入行 + 提醒时刻行
    // 下拉展开时把弹窗加高，网格画在弹窗内部（不再溢出面板）
    let picker_h = match tm.picker {
        Some(0) => 4.0 * 30.0 + 8.0 + 10.0,
        Some(_) => 6.0 * 24.0 + 8.0 + 10.0,
        None => 0.0,
    };
    let h = 48.0 + tabs_h + if list.is_empty() { 40.0 } else { rows as f32 * 30.0 + 6.0 } + input_h + picker_h + 14.0;
    let x = (pw - width) / 2.0;
    let y = ((ph - h) / 2.0).max(10.0);

    p.shadow_rrect(s, x, y, width, h, 12.0, 22.0, 10.0, pal().pop_shadow());
    p.fill_rrect(s, x, y, width, h, 12.0, pal().surface);
    p.inset_border(s, x, y, width, h, 12.0, pal().line(0.07), 1.0);
    ui.add_hot(Hot::TodosDialog, x, y, width, h);

    // 头部
    let t_title = Ts::new(13.5, WEIGHT_SEMI, 0.0);
    let title = match tm.date {
        Some(d) => format!("{}月{}日 待办", d.m, d.d),
        None => "待办总览".to_string(),
    };
    p.text(s, x + 16.0, y + 15.0, &title, &t_title, pal().text);
    ui.add_hot(Hot::TodosClose, x + width - 34.0, y + 10.0, 24.0, 24.0);
    let ch = ui.ham(Hot::TodosClose);
    let t_close = Ts::new(12.0, WEIGHT_NORMAL, 0.0);
    p.text(s, x + width - 30.0, y + 14.0, "✕", &t_close, mix(pal().text3, pal().text, ch));

    let mut cy = y + 48.0;
    // 总览标签页
    if !is_day {
        let t_tab = Ts::new(11.5, WEIGHT_SEMI, 0.0);
        let names = ["今日", "本周", "全部", "已完成"];
        let mut tx = x + 14.0;
        for (i, name) in names.iter().enumerate() {
            let tw = p.text_width(&t_tab, name) + 16.0;
            ui.add_hot(Hot::TodosTab(i as u8), tx, cy, tw, 26.0);
            let active = tm.tab == i as u8;
            if active {
                p.fill_rrect(s, tx, cy, tw, 26.0, 7.0, pal().accent_soft);
            }
            let th = p.text_height(&t_tab);
            p.text(s, tx + 8.0, cy + (26.0 - th) / 2.0, name, &t_tab, if active { pal().accent_text } else { pal().text3 });
            tx += tw + 6.0;
        }
        cy += tabs_h;
    }

    // 列表
    let t_item = Ts::new(11.5, WEIGHT_NORMAL, 14.0);
    let t_time = Ts::new(10.0, WEIGHT_NORMAL, 12.0).tab();
    if list.is_empty() {
        let t_empty = Ts::new(11.5, WEIGHT_NORMAL, 0.0);
        p.text(s, x + 16.0, cy + 10.0, "暂无待办", &t_empty, pal().text3);
        cy += 40.0;
    } else {
        for (i, t) in list.iter().enumerate().take(rows) {
            let ry = cy + i as f32 * 30.0;
            // 勾选框
            ui.add_hot(Hot::TodosToggle(t.id), x + 14.0, ry + 5.0, 18.0, 18.0);
            if t.done {
                p.fill_rrect(s, x + 16.0, ry + 8.0, 12.0, 12.0, 3.0, pal().accent);
                let t_chk = Ts::new(9.0, WEIGHT_BOLD, 0.0);
                p.text(s, x + 17.6, ry + 8.4, "✓", &t_chk, WHITE);
            } else {
                p.stroke_rrect(s, x + 16.5, ry + 8.5, 11.0, 11.0, 3.0, pal().radio_off, 1.2);
            }
            // 日期（总览）/ 时刻 / 文本
            let mut tx = x + 40.0;
            if !is_day {
                let t_date = Ts::new(10.0, WEIGHT_NORMAL, 12.0);
                let ds = format!("{}月{}日", t.date.m, t.date.d);
                p.text(s, tx, ry + 7.5, &ds, &t_date, pal().text3);
                tx += p.text_width(&t_date, &ds) + 8.0;
            }
            if let Some((hh, mm)) = t.time {
                p.text(s, tx, ry + 7.5, &format!("{hh:02}:{mm:02}"), &t_time, pal().accent_text);
                tx += 38.0;
            }
            let color = if t.done { pal().text3 } else { pal().text };
            p.text_trim(s, tx, ry + 6.5, x + width - 46.0 - tx, &t.text, &t_item, color);
            // 删除
            ui.add_hot(Hot::TodosDel(t.id), x + width - 32.0, ry + 5.0, 20.0, 18.0);
            let dh = ui.ham(Hot::TodosDel(t.id));
            p.text(s, x + width - 28.0, ry + 7.0, "✕", &t_time, mix(pal().text3, pal().rest, dh));
        }
        cy += rows as f32 * 30.0 + 6.0;
        if list.len() > rows {
            let t_more = Ts::new(10.5, WEIGHT_NORMAL, 0.0);
            p.text(s, x + 16.0, cy - 4.0, &format!("… 共 {} 条", list.len()), &t_more, pal().text3);
        }
    }

    // 输入行（仅当天模式）
    if is_day {
        let (bx, by, bw, bh) = (x + 14.0, cy + 4.0, width - 28.0 - 64.0, 32.0f32);
        ui.add_hot(Hot::TodosInput, bx, by, bw, bh);
        let (off_x, off_y) = ui.hot_off.get();
        ui.edit_rects[0].set(Some((bx + off_x, by + off_y, bw, bh)));
        p.fill_rrect(s, bx, by, bw, bh, 8.0, pal().panel_top);
        if tm.focus {
            p.stroke_rrect(s, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 7.5, pal().accent, 1.0);
        } else {
            p.inset_border(s, bx, by, bw, bh, 8.0, pal().line(0.10), 1.0);
        }
        let t_input = Ts::new(11.5, WEIGHT_NORMAL, 0.0);
        let ih = p.text_height(&t_input);
        let iy = by + (bh - ih) / 2.0;
        let mut text_w = 0.0f32;
        if tm.input.is_empty() {
            let ph = "输入待办内容…";
            p.text_trim(s, bx + 10.0, iy, bw - 20.0, ph, &t_input, pal().placeholder);
            text_w = p.text_width(&t_input, ph).min(bw - 24.0);
        } else {
            p.text_trim(s, bx + 10.0, iy, bw - 20.0, &tm.input, &t_input, pal().text);
            text_w = p.text_width(&t_input, &tm.input).min(bw - 24.0);
        }
        // 闪烁光标：聚焦时显示在文字末尾，提示可输入
        ui.caret.set(None);
        if tm.focus && ((ui.now * 2.0) as i64) % 2 == 0 {
            p.fill_rect(s, bx + 10.0 + text_w + 2.0, by + 7.0, 1.5, bh - 14.0, pal().accent);
        }
        if tm.focus {
            ui.caret.set(Some((bx + 10.0 + text_w + 2.0, by + 7.0)));
        }
        // 添加按钮
        let (ax, aw) = (bx + bw + 8.0, 56.0f32);
        ui.add_hot(Hot::TodosAddBtn, ax, by, aw, bh);
        let ah = ui.ham(Hot::TodosAddBtn);
        p.fill_rrect(s, ax, by, aw, bh, 8.0, mix(pal().accent, pal().accent_hover, ah));
        let t_add = Ts::new(11.5, WEIGHT_SEMI, 0.0);
        let aw2 = p.text_width(&t_add, "添加");
        p.text(s, ax + (aw - aw2) / 2.0, by + (bh - ih) / 2.0, "添加", &t_add, WHITE);

        // 提醒时刻：时 / 分 两个下拉框
        let ry = by + bh + 6.0;
        let t_lab = Ts::new(10.5, WEIGHT_NORMAL, 0.0);
        p.text(s, x + 14.0, ry + 8.5, "提醒", &t_lab, pal().text3);
        let t_time = Ts::new(11.5, WEIGHT_SEMI, 0.0).tab();
        let ch0 = p.text_height(&t_time);
        let draw_combo = |label: &str, val: Option<u8>, suffix: &str, hot: Hot, bx0: f32| {
            ui.add_hot(hot, bx0, ry, 70.0, 26.0);
            let hv = ui.ham(hot);
            let open = matches!(tm.picker, Some(_));
            p.fill_rrect(s, bx0, ry, 70.0, 26.0, 7.0, mix(pal().accent_soft, pal().chip_soft, if val.is_some() { 0.0 } else { 1.0 }));
            if hv > 0.001 {
                p.inset_border(s, bx0, ry, 70.0, 26.0, 7.0, pal().accent_border_strong, hv);
            }
            let txt = match val {
                Some(v) => format!("{v:02}{suffix}"),
                None => format!("{label} ▾"),
            };
            let tw = p.text_width(&t_time, &txt);
            p.text(s, bx0 + (70.0 - tw) / 2.0, ry + (26.0 - ch0) / 2.0, &txt, &t_time, if val.is_some() { pal().accent_text } else { pal().text3 });
            let _ = open;
        };
        draw_combo("时", tm.pending.map(|p| p.0), "时", Hot::TodoHourBtn, x + 44.0);
        draw_combo("分", tm.pending.map(|p| p.1), "分", Hot::TodoMinBtn, x + 44.0 + 78.0);
        if tm.pending.is_some() {
            ui.add_hot(Hot::TodoTimeClear, x + 44.0 + 164.0, ry, 56.0, 26.0);
            let hv = ui.ham(Hot::TodoTimeClear);
            p.fill_rrect(s, x + 44.0 + 164.0, ry, 56.0, 26.0, 7.0, mix(pal().chip_soft, pal().chip_soft_hover, hv));
            let t_cl = Ts::new(10.5, WEIGHT_NORMAL, 0.0);
            let cl = "清除";
            let cw2 = p.text_width(&t_cl, cl);
            p.text(s, x + 44.0 + 164.0 + (56.0 - cw2) / 2.0, ry + (26.0 - p.text_height(&t_cl)) / 2.0, cl, &t_cl, pal().text2);
        }
        // 下拉面板：0-23 时 / 0-59 分 数字网格，画在加高后的弹窗内部
        if let Some(kind) = tm.picker {
            let count = if kind == 0 { 24 } else { 60 };
            let cols = if kind == 0 { 6u32 } else { 10u32 };
            let cell = if kind == 0 { 30.0f32 } else { 24.0f32 };
            let px = x + 44.0;
            let pw2 = cols as f32 * cell + 8.0;
            let ph2 = (count as f32 / cols as f32).ceil() * cell + 8.0;
            let py = ry + 30.0;
            p.shadow_rrect(s, px, py, pw2, ph2, 8.0, 12.0, 6.0, pal().pop_shadow());
            p.fill_rrect(s, px, py, pw2, ph2, 8.0, pal().surface);
            p.inset_border(s, px, py, pw2, ph2, 8.0, pal().line(0.10), 1.0);
            let t_num = Ts::new(11.0, WEIGHT_NORMAL, 0.0).tab();
            let cur = tm.pending.map(|p| if kind == 0 { p.0 } else { p.1 });
            for i in 0..count as u32 {
                let gx = px + 4.0 + (i % cols) as f32 * cell;
                let gy = py + 4.0 + (i / cols) as f32 * cell;
                let hot = if kind == 0 { Hot::TodoPickH(i as u8) } else { Hot::TodoPickM(i as u8) };
                ui.add_hot(hot, gx, gy, cell, cell);
                let sel = cur == Some(i as u8);
                if sel {
                    p.fill_rrect(s, gx + 2.0, gy + 2.0, cell - 4.0, cell - 4.0, 6.0, pal().accent_soft);
                }
                let nh = ui.ham(hot);
                if nh > 0.001 && !sel {
                    p.fill_rrect(s, gx + 2.0, gy + 2.0, cell - 4.0, cell - 4.0, 6.0, pal().hover(0.06 * nh));
                }
                let ntxt = format!("{i:02}");
                let nw2 = p.text_width(&t_num, &ntxt);
                let nh2 = p.text_height(&t_num);
                p.text(s, gx + (cell - nw2) / 2.0, gy + (cell - nh2) / 2.0, &ntxt, &t_num, if sel { pal().accent_text } else { pal().text2 });
            }
        }
    }
}

/// 到点提醒面板：待办内容 + 完成 / 稍后10分钟。
fn draw_reminder(p: &Painter, s: &DrawingSession, ui: &Ui, pw: f32, ph: f32, t: &crate::todo::Todo) {
    let width = 300.0f32;
    let h = 150.0f32;
    let x = (pw - width) / 2.0;
    let y = ((ph - h) / 2.0).max(10.0);
    p.shadow_rrect(s, x, y, width, h, 12.0, 22.0, 10.0, pal().pop_shadow());
    p.fill_rrect(s, x, y, width, h, 12.0, pal().surface);
    p.inset_border(s, x, y, width, h, 12.0, pal().accent_border_strong, 1.5);

    let t_cap = Ts::new(11.0, WEIGHT_SEMI, 0.0);
    p.text(s, x + 16.0, y + 14.0, "⏰ 待办提醒", &t_cap, pal().accent_text);
    let t_body = Ts::new(13.0, WEIGHT_SEMI, 18.0);
    p.text_trim(s, x + 16.0, y + 40.0, width - 32.0, &t.text, &t_body, pal().text);
    let t_sub = Ts::new(10.5, WEIGHT_NORMAL, 0.0);
    let sub = match t.time {
        Some((hh, mm)) => format!("{}月{}日 {:02}:{:02}", t.date.m, t.date.d, hh, mm),
        None => format!("{}月{}日", t.date.m, t.date.d),
    };
    p.text(s, x + 16.0, y + 64.0, &sub, &t_sub, pal().text3);

    let (bw2, bh2) = (126.0f32, 32.0f32);
    let by2 = y + h - bh2 - 14.0;
    // 完成
    ui.add_hot(Hot::RemindDone(t.id), x + 16.0, by2, bw2, bh2);
    let d_h = ui.ham(Hot::RemindDone(t.id));
    p.fill_rrect(s, x + 16.0, by2, bw2, bh2, 8.0, mix(pal().accent, pal().accent_hover, d_h));
    let t_btn = Ts::new(11.5, WEIGHT_SEMI, 0.0);
    let tw = p.text_width(&t_btn, "完成");
    p.text(s, x + 16.0 + (bw2 - tw) / 2.0, by2 + 8.0, "完成", &t_btn, WHITE);
    // 稍后
    let sx2 = x + width - 16.0 - bw2;
    ui.add_hot(Hot::RemindSnooze(t.id), sx2, by2, bw2, bh2);
    let s_h = ui.ham(Hot::RemindSnooze(t.id));
    p.fill_rrect(s, sx2, by2, bw2, bh2, 8.0, mix(pal().chip_soft, pal().chip_soft_hover, s_h));
    let tw2 = p.text_width(&t_btn, "稍后 10 分钟");
    p.text(s, sx2 + (bw2 - tw2) / 2.0, by2 + 8.0, "稍后 10 分钟", &t_btn, pal().text2);
}

pub fn picker_h(kind: PickerKind) -> f32 {
    match kind {
        PickerKind::Year => 176.0,
        PickerKind::Month => 165.5,
    }
}

/// 在平移后的局部坐标系中绘制一个区域（图形与命中区同步平移）。
fn draw_section(ui: &Ui, s: &DrawingSession, base: &Matrix3x2, dx: f32, dy: f32, f: impl FnOnce()) {
    s.set_transform(&(Matrix3x2::translation(dx, dy) * *base));
    ui.hot_off.set((dx, dy));
    f();
    ui.hot_off.set((0.0, 0.0));
    s.set_transform(base);
}

fn draw_panel_bg(p: &Painter, s: &DrawingSession, w: f32, h: f32) {
    p.fill_rrect_linear(
        s,
        0.0,
        0.0,
        w,
        h,
        0.0,
        180.0,
        &[(0.0, pal().panel_top), (1.0, pal().panel_bottom)],
    );
}

fn draw_titlebar(p: &Painter, s: &DrawingSession, ui: &Ui, pw: f32) {
    // 空白标题栏可拖动（先登记，按钮后登记以覆盖）
    ui.add_hot(Hot::Titlebar, 14.0, 12.0, pw - 84.0, 30.0);
    let gx = pw - 70.0;
    let cx = pw - 38.0;

    let name = Ts::new(13.0, WEIGHT_BOLD, 0.0).ls(0.6);
    let nw = p.text(s, 18.0, 17.25, "凡日历", &name, pal().text);
    let ver = Ts::new(10.5, WEIGHT_NORMAL, 0.0).ls(0.2);
    p.text(s, 18.0 + nw + 6.0, 19.25, concat!("v", env!("CARGO_PKG_VERSION")), &ver, pal().text3);

    // 待办总览入口（齿轮左侧文字按钮）
    {
        let t_tb = Ts::new(11.5, WEIGHT_SEMI, 0.0);
        let label = "待办";
        let tw = p.text_width(&t_tb, label);
        let bw = tw + 14.0;
        let bx = gx - 8.0 - bw;
        let undone = ui.todos.iter().filter(|t| !t.done && t.date <= ui.today).count();
        ui.add_hot(Hot::TodosBtn, bx, 13.0, bw, 24.0);
        let th = ui.ham(Hot::TodosBtn);
        if th > 0.001 {
            p.fill_rrect(s, bx, 13.0, bw, 24.0, 7.0, pal().hover(0.05 * th));
        }
        let thh = p.text_height(&t_tb);
        p.text(s, bx + 7.0, 13.0 + (24.0 - thh) / 2.0, label, &t_tb, mix(pal().text2, pal().accent_text, th));
        // 逾期未完成数量红点提示
        if undone > 0 {
            let dot = Ts::new(9.0, WEIGHT_BOLD, 0.0);
            p.text(s, bx + bw - 4.0, 12.0, &format!("{}", undone.min(99)), &dot, pal().rest);
        }
    }

    // 设置（齿轮 16×16）
    ui.add_hot(Hot::SettingsBtn, gx, 11.0, 32.0, 28.0);
    let sh = ui.ham(Hot::SettingsBtn);
    if sh > 0.001 {
        p.fill_rrect(s, gx, 11.0, 32.0, 28.0, 7.0, pal().hover(0.06 * sh));
    }
    p.icon(s, &icons::GEAR, gx + 8.0, 11.0 + 6.0, 16.0, mix(pal().text2, pal().text, sh));
    // 更新已就绪：齿轮右上角一个强调色小圆点
    if matches!(ui.update, UpdateUi::Ready { .. }) {
        p.fill_ellipse(s, gx + 21.0, 11.0 + 6.0, 3.4, 3.4, pal().surface);
        p.fill_ellipse(s, gx + 21.0, 11.0 + 6.0, 2.6, 2.6, pal().accent);
    }

    // 关闭（14×14）
    ui.add_hot(Hot::CloseBtn, cx, 11.0, 32.0, 28.0);
    let ch = ui.ham(Hot::CloseBtn);
    if ch > 0.001 {
        p.fill_rrect(s, cx, 11.0, 32.0, 28.0, 7.0, mix(black(0.0), ColorF::from_rgb8(0xe8, 0x11, 0x23), ch));
    }
    p.icon(s, &icons::CLOSE, cx + 9.0, 11.0 + 7.0, 14.0, mix(pal().text2, WHITE, ch));
}

fn draw_hero(p: &Painter, s: &DrawingSession, ui: &Ui) {
    // 白色卡片
    let (cx, cy, cw, ch) = (14.0f32, 44.0f32, 344.0f32, 84.5f32);
    // 0 1px 2px rgba(0,0,0,.03) 外阴影
    p.fill_rrect(s, cx, cy + 1.0, cw, ch, 11.0, pal().shadow(0.02));
    p.fill_rrect(s, cx, cy, cw, ch, 11.0, pal().surface);
    p.inset_border(s, cx, cy, cw, ch, 11.0, pal().line(0.06), 1.0);

    // 左侧天气（仅当天）：hover 背景 + 命中区
    ui.add_hot(Hot::WxTrigger, 26.0, 54.0, 120.0, 64.5);
    let hw = ui.ham(Hot::WxTrigger);
    if hw > 0.001 {
        p.fill_rrect(s, 26.0, 54.0, 120.0, 64.5, 8.0, pal().hover(0.035 * hw));
    }
    let (icon, temp, desc, sub): (&icons::Icon, String, String, String) = match &ui.wx {
        WxView::Loading { city } => (
            &icons::WX_NONE,
            "--°".to_string(),
            "正在获取天气…".to_string(),
            city.clone(),
        ),
        WxView::Error { city, msg: _ } => (
            &icons::WX_NONE,
            "--°".to_string(),
            "天气获取失败 · 点击重试".to_string(),
            city.clone(),
        ),
        WxView::Ok(w) => {
            let c = w.cur();
            (
                c.kind.icon(),
                format!("{}°", wx::js_round(w.current.temp)),
                w.city_desc(),
                w.today_range(),
            )
        }
    };
    p.icon(s, icon, 24.0, 56.0, 30.0, pal().text);
    let t_temp = Ts::new(24.0, WEIGHT_NORMAL, 24.0).ls(-0.8).tab();
    p.text(s, 58.0, 59.0, &temp, &t_temp, pal().text);

    let t_desc = Ts::new(11.0, WEIGHT_NORMAL, 14.85);
    p.text_trim(s, 26.0, 86.5, 116.0, &desc, &t_desc, pal().text2);

    let t_sub = Ts::new(10.5, WEIGHT_NORMAL, 13.65).tab();
    p.text(s, 26.0, 103.34, &sub, &t_sub, pal().text3);

    // 竖分隔线
    p.fill_rect(s, 156.0, 58.0, 1.0, 56.49, pal().line(0.07));

    // 右侧时钟（右对齐到 346）
    let t_clock = Ts::new(27.0, WEIGHT_MEDIUM, 27.0).ls(0.4).tab();
    let time = format!("{:02}:{:02}:{:02}", ui.hms.0, ui.hms.1, ui.hms.2);
    p.text_right(s, 346.0, 55.47, &time, &t_clock, pal().text);

    let t_date = Ts::new(12.5, WEIGHT_SEMI, 16.25);
    p.text_right(s, 346.0, 84.47, &ui.clock_date, &t_date, pal().text);

    let t_csub = Ts::new(11.0, WEIGHT_NORMAL, 14.3);
    p.text_right(s, 346.0, 102.22, &ui.clock_sub, &t_csub, pal().text3);
}

fn draw_calendar(p: &Painter, s: &DrawingSession, ui: &Ui) {
    // 日历头部：年月按钮 + 导航
    let head_y = 128.5f32;
    let btn_top = head_y + 2.0; // 130.5
    let t_ym = Ts::new(17.0, FontWeight(650), 0.0).ls(0.2);
    let yw = p.text_width(&t_ym, &ui.year_label);
    let mw = p.text_width(&t_ym, &ui.month_label);
    // 年月按钮内容高度（行盒）
    let ym_h = p.text_height(&t_ym);
    let ym_ty = btn_top + (32.0 - ym_h) / 2.0;

    let year_open = matches!(ui.picker, Some(Picker { kind: PickerKind::Year, .. }));
    let month_open = matches!(ui.picker, Some(Picker { kind: PickerKind::Month, .. }));

    // 年（x=16 起：cal-head 左边 14 + 内边距 2）
    let ybtn_x = 16.0;
    let ybtn_right = 22.0 + yw + 2.0 + 11.0 + 6.0;
    ui.add_hot(Hot::YearBtn, ybtn_x, btn_top, ybtn_right - ybtn_x, 32.0);
    let yh = if year_open { 0.0 } else { ui.ham(Hot::YearBtn) };
    if year_open {
        p.fill_rrect(s, ybtn_x, btn_top, ybtn_right - ybtn_x, 32.0, 8.0, pal().accent_soft);
    } else if yh > 0.001 {
        p.fill_rrect(s, ybtn_x, btn_top, ybtn_right - ybtn_x, 32.0, 8.0, pal().hover(0.05 * yh));
    }
    p.text(s, 22.0, ym_ty + 1.0, &ui.year_label, &t_ym, if year_open { pal().accent_text } else { pal().text });
    let ychev_x = 22.0 + yw + 2.0;
    if year_open {
        p.icon_rotated(s, &icons::CHEV_DOWN, ychev_x + 5.5, btn_top + 16.0, 11.0, 180.0, pal().accent_text);
    } else {
        p.icon(s, &icons::CHEV_DOWN, ychev_x, btn_top + 10.5, 11.0, pal().text3);
    }
    // 月
    let mbtn_x = ybtn_right + 1.0;
    let mbtn_right = mbtn_x + 6.0 + mw + 2.0 + 11.0 + 6.0;
    ui.add_hot(Hot::MonthBtn, mbtn_x, btn_top, mbtn_right - mbtn_x, 32.0);
    let mh = if month_open { 0.0 } else { ui.ham(Hot::MonthBtn) };
    if month_open {
        p.fill_rrect(s, mbtn_x, btn_top, mbtn_right - mbtn_x, 32.0, 8.0, pal().accent_soft);
    } else if mh > 0.001 {
        p.fill_rrect(s, mbtn_x, btn_top, mbtn_right - mbtn_x, 32.0, 8.0, pal().hover(0.05 * mh));
    }
    p.text(s, mbtn_x + 6.0, ym_ty + 1.0, &ui.month_label, &t_ym, if month_open { pal().accent_text } else { pal().text });
    let mchev_x = mbtn_x + 6.0 + mw + 2.0;
    if month_open {
        p.icon_rotated(s, &icons::CHEV_DOWN, mchev_x + 5.5, btn_top + 16.0, 11.0, 180.0, pal().accent_text);
    } else {
        p.icon(s, &icons::CHEV_DOWN, mchev_x, btn_top + 10.5, 11.0, pal().text3);
    }

    // 导航按钮：上一月 / 今天 / 下一月（按钮高 28，垂直居中于 32 高的行 → 上沿 +2）
    let nt = btn_top;
    let nb_y = nt + 2.0;
    let prev_x = 247.0;
    ui.add_hot(Hot::PrevBtn, prev_x, nb_y, 28.0, 28.0);
    let phv = ui.ham(Hot::PrevBtn);
    if phv > 0.001 {
        p.fill_rrect(s, prev_x, nb_y, 28.0, 28.0, 8.0, pal().hover(0.06 * phv));
    }
    p.icon(s, &icons::CHEV_LEFT, prev_x + 6.0, nt + 8.0, 16.0, mix(pal().text2, pal().text, phv));

    let t_today = Ts::new(12.5, WEIGHT_SEMI, 0.0);
    let th = p.text_height(&t_today);
    ui.add_hot(Hot::TodayBtn, 277.0, nb_y, 49.0, 28.0);
    let thv = ui.ham(Hot::TodayBtn);
    if thv > 0.001 {
        p.fill_rrect(s, 277.0, nb_y, 49.0, 28.0, 8.0, mix(black(0.0), pal().accent_soft, thv));
    }
    p.text_center(s, 279.0 + 22.5, nt + (28.0 - th) / 2.0 + 2.5, "今天", &t_today, pal().accent_text);

    ui.add_hot(Hot::NextBtn, 328.0, nb_y, 28.0, 28.0);
    let nhv = ui.ham(Hot::NextBtn);
    if nhv > 0.001 {
        p.fill_rrect(s, 328.0, nb_y, 28.0, 28.0, 8.0, pal().hover(0.06 * nhv));
    }
    p.icon(s, &icons::CHEV_RIGHT, 328.0 + 6.0, nt + 8.0, 16.0, mix(pal().text2, pal().text, nhv));

    // 星期表头
    let col_w = 344.0 / 7.0;
    let wd_y = head_y + 39.0; // 167.5
    let t_wd = Ts::new(11.0, WEIGHT_NORMAL, 0.0).ls(0.5);
    for (i, ch) in ["一", "二", "三", "四", "五", "六", "日"].iter().enumerate() {
        let cx = 14.0 + col_w * (i as f32 + 0.5);
        p.text_center(s, cx, wd_y + 1.0, ch, &t_wd, pal().text3);
    }

    // 月历网格
    let grid_y = wd_y + 19.0; // 186.5
    let row_h = 42.0f32;
    let row_gap = 2.0f32;

    let t_num = Ts::new(14.5, WEIGHT_MEDIUM, 14.5).ls(0.2).tab();
    let t_num_bold = Ts::new(14.5, WEIGHT_SEMI, 14.5).ls(0.2).tab();
    let t_sub = Ts::new(10.5, WEIGHT_NORMAL, 10.5).ls(-0.2);
    let t_sub_bold = Ts::new(10.5, WEIGHT_SEMI, 10.5).ls(-0.2);
    let t_tag = Ts::new(9.0, WEIGHT_BOLD, 9.0);

    for (i, cell) in ui.cells.iter().enumerate() {
        let col = (i % 7) as f32;
        let row = (i / 7) as f32;
        let x = 14.0 + col * col_w;
        let y = grid_y + row * (row_h + row_gap);
        let cw = col_w;

        ui.add_hot(Hot::Cell(i), x, y, cw, row_h);
        let hv = ui.ham(Hot::Cell(i));
        if cell.today {
            p.fill_rrect(s, x, y, cw, row_h, 8.0, mix(pal().accent, pal().accent_hover, hv));
        } else if cell.selected {
            p.fill_rrect(s, x, y, cw, row_h, 8.0, mix(pal().accent_soft, pal().accent_soft_hover, hv));
            p.inset_border(s, x, y, cw, row_h, 8.0, pal().accent_border, 1.5);
        } else if hv > 0.001 {
            let a = if cell.out { 0.03 } else { 0.045 };
            p.fill_rrect(s, x, y, cw, row_h, 8.0, pal().hover(a * hv));
        }

        // 数字
        let num_color = if cell.today {
            WHITE
        } else if cell.selected {
            pal().accent_text
        } else if cell.out {
            pal().out_num
        } else {
            pal().text
        };
        let num_ts = if cell.today || cell.selected { &t_num_bold } else { &t_num };
        p.text_center(s, x + cw / 2.0, y + 7.5, &cell.num, num_ts, num_color);

        // 副标签
        let sub_color: ColorF = if cell.today {
            white(0.85)
        } else if cell.out {
            pal().out_sub
        } else {
            match cell.kind {
                SubKind::Term => pal().term,
                SubKind::Fest => pal().rest,
                SubKind::Month => pal().text2,
                SubKind::Normal => pal().text3,
            }
        };
        let sub_ts = if !cell.out && cell.kind == SubKind::Month { &t_sub_bold } else { &t_sub };
        p.text_center(s, x + cw / 2.0, y + 24.5, &cell.sub, sub_ts, sub_color);

        // 休 / 班 角标
        if let Some(rest) = cell.tag {
            let mut color = if cell.today {
                WHITE
            } else if rest {
                pal().rest
            } else {
                pal().work
            };
            // 跨月日期的角标降低不透明度，保持与本月日期的视觉层次
            if cell.out {
                color = ColorF::new(color.r, color.g, color.b, color.a * 0.55);
            }
            p.text_right(s, x + cw - 3.0, y + 4.0, if rest { "休" } else { "班" }, &t_tag, color);
        }

        // 待办角标：左上小圆点（右上留给休/班）
        if cell.todo {
            let mut c = if cell.today { WHITE } else { pal().accent };
            if cell.out {
                c = ColorF::new(c.r, c.g, c.b, c.a * 0.55);
            }
            p.fill_ellipse(s, x + 6.5, y + 8.0, 2.6, 2.6, c);
        }
    }
}

fn draw_almanac(p: &Painter, s: &DrawingSession, ui: &Ui) {
    // alIn 动画：opacity .35→1，translateY(3px)→0
    let ae = ui.al_anim.eased(ui.now);
    let cur_tf = s.transform();
    let pa = p.alpha();
    let al_ty = 3.0 * (1.0 - ae);
    s.set_transform(&(Matrix3x2::translation(0.0, al_ty) * cur_tf));
    p.set_alpha(pa * (0.35 + 0.65 * ae));
    draw_almanac_inner(p, s, ui);
    s.set_transform(&cur_tf);
    p.set_alpha(pa);
}

const ALMANAC_TOP: f32 = 456.5;

struct AlmanacMetrics {
    left: f32,
    right: f32,
    head_y: f32,
    head_h: f32,
    gz_y: f32,
    line1_y: f32,
    line2_y: f32,
    metas_y: f32,
    card_h: f32,
    v_x: f32,
    key_w: f32,
    key_h: f32,
    chip_h: f32,
    gap: f32,
    yi_rows: Vec<Vec<(String, f32, bool)>>,
    ji_rows: Vec<Vec<(String, f32, bool)>>,
}

fn almanac_metrics(p: &Painter, ui: &Ui, top: f32) -> AlmanacMetrics {
    let cx = 14.0f32;
    let cw = 344.0f32;
    let pad_x = 12.0f32;
    let left = cx + pad_x; // 26
    let right = cx + cw - pad_x; // 346
    let head_h = 18.84f32;
    let head_y = top + 10.0;
    let gz_y = head_y + head_h + 6.0;
    let gz_h = 15.5f32;
    let line1_y = gz_y + gz_h + 6.0;
    let key_w = 21.0f32;
    let key_h = 18.3f32;
    let t_chip = Ts::new(11.5, WEIGHT_NORMAL, 15.525);
    let t_more = Ts::new(11.5, WEIGHT_NORMAL, 15.525);
    let chip_h = 17.525f32;
    let v_x = left + key_w + 7.0; // 54
    let v_w = right - v_x; // 292
    let gap = 4.0f32;

    let flow = |items: &[String], limit: usize| -> Vec<Vec<(String, f32, bool)>> {
        // 返回每行的 (文本, 宽度, 是否省略号)
        let mut rows: Vec<Vec<(String, f32, bool)>> = vec![Vec::new()];
        let mut x = 0.0f32;
        for it in items.iter().take(limit) {
            let w = p.text_width(&t_chip, it) + 10.0;
            if x > 0.0 && x + w > v_w {
                rows.push(Vec::new());
                x = 0.0;
            }
            rows.last_mut().unwrap().push((it.clone(), w, false));
            x += w + gap;
        }
        if items.len() > limit {
            let w = p.text_width(&t_more, "…");
            if x > 0.0 && x + w > v_w {
                rows.push(Vec::new());
                x = 0.0;
            }
            rows.last_mut().unwrap().push(("…".to_string(), w, true));
            let _ = x;
        }
        rows
    };

    let yi_rows = flow(&ui.al.yi, 10);
    let ji_rows = flow(&ui.al.ji, 8);
    let vh = |rows: &Vec<Vec<(String, f32, bool)>>| -> f32 {
        rows.len() as f32 * chip_h + (rows.len() as f32 - 1.0).max(0.0) * gap
    };
    let yi_h = vh(&yi_rows);
    let ji_h = vh(&ji_rows).max(19.0);

    let line1_h = (1.0 + key_h).max(yi_h);
    let line2_y = line1_y + line1_h + 6.0;
    let line2_h = (1.0 + key_h).max(ji_h);
    let metas_y = line2_y + line2_h + 8.0;
    // 元信息行数：天气就绪时多一行常驻「湿度 · 过敏」
    let meta_rows = 3.0f32 + if matches!(ui.wx, WxView::Ok(_)) { 1.0 } else { 0.0 };
    let metas_h = 1.0 + 7.0 + meta_rows * 15.95 + (meta_rows - 1.0) * 3.0;
    // 选中日期的待办入口（单行，避免撑高面板造成空白）
    let sel_cnt = ui.todos.iter().filter(|t| t.date == ui.selected).count();
    let todos_h = if sel_cnt == 0 { 0.0 } else { 1.0 + 7.0 + 24.0 + 6.0 };
    let card_h = (metas_y + metas_h + 10.0 + todos_h) - top;

    AlmanacMetrics {
        left,
        right,
        head_y,
        head_h,
        gz_y,
        line1_y,
        line2_y,
        metas_y,
        card_h,
        v_x,
        key_w,
        key_h,
        chip_h,
        gap,
        yi_rows,
        ji_rows,
    }
}

/// 当前选中日期的面板总高度（内容超出 668 时向下扩展）。
/// 左右布局下按主内容自适应，避免底部大片留白；仅天气弹窗 / 悬停卡 / 设置页按需增高。
pub fn panel_height(p: &Painter, ui: &Ui) -> f32 {
    if ui.landscape {
        if let Some(st) = &ui.settings {
            return ui_settings::panel_height(p, st, ui);
        }
        let m = almanac_metrics(p, ui, ALMANAC_TOP);
        let mut h = (ALMANAC_TOP_LAND + m.card_h + 12.0).max(PANEL_H_LAND_CAL);
        if ui.wxw.is_some() {
            h = h.max(PANEL_H_LAND);
        }
        // 注意：悬停天气卡不再改变面板高度。以前悬停时会把面板从 ~391 撑高到 440，
        // 窗口底边固定、顶边上移 49px → 指针相对内容下移 49px → 悬停落到别的区域 → 卡片消失、
        // 面板缩回 → 指针又回到天气区 → 再次撑高……来回循环就是「抖动多次」。
        // 现在面板高度恒定，卡片位置在 draw() 里按当前高度自适应上移（见 WX_CARD_H / card_y）。
        h
    } else {
        let m = almanac_metrics(p, ui, ALMANAC_TOP);
        (ALMANAC_TOP + m.card_h + 12.0).max(PANEL_H)
    }
}

fn draw_almanac_inner(p: &Painter, s: &DrawingSession, ui: &Ui) {
    let top = ALMANAC_TOP;
    let cx = 14.0f32;
    let cw = 344.0f32;
    let m = almanac_metrics(p, ui, ALMANAC_TOP);
    let left = m.left;
    let right = m.right;
    let head_y = m.head_y;
    let head_h = m.head_h;
    let gz_y = m.gz_y;
    let line1_y = m.line1_y;
    let line2_y = m.line2_y;
    let metas_y = m.metas_y;
    let card_h = m.card_h;
    let v_x = m.v_x;
    let key_w = m.key_w;
    let key_h = m.key_h;
    let chip_h = m.chip_h;
    let gap = m.gap;

    let t_badge = Ts::new(10.5, WEIGHT_BOLD, 14.175).ls(1.5);
    let badge_w = p.text_width(&t_badge, "黄历") + 6.5 + 5.0;
    let badge_h = 2.0 + 14.175 + 2.0;

    let t_title = Ts::new(12.0, WEIGHT_NORMAL, 0.0);
    let t_zx = Ts::new(11.0, WEIGHT_SEMI, 14.85);
    let zx_text = format!("{}", ui.al.zhi_xing);
    let zx_w = p.text_width(&t_zx, &zx_text) + 14.0;
    let zx_h = 2.0 + 14.85 + 2.0;
    let t_gz = Ts::new(11.5, WEIGHT_NORMAL, 0.0).ls(0.1);
    let t_key = Ts::new(11.0, WEIGHT_BOLD, 14.3);
    let t_chip = Ts::new(11.5, WEIGHT_NORMAL, 15.525);
    let t_more = Ts::new(11.5, WEIGHT_NORMAL, 15.525);
    let t_meta = Ts::new(11.0, WEIGHT_NORMAL, 15.95);

    // 卡片背景
    p.fill_rect(s, cx, top + 1.0, cw, card_h, pal().shadow(0.02));
    p.fill_rrect(s, cx, top, cw, card_h, 11.0, pal().surface);
    p.inset_border(s, cx, top, cw, card_h, 11.0, pal().line(0.06), 1.0);

    // 黄历徽标
    let badge_y = head_y + (head_h - badge_h) / 2.0;
    p.fill_rrect_linear(
        s,
        left,
        badge_y,
        badge_w,
        badge_h,
        5.0,
        135.0,
        &[(0.0, AL_BADGE_A), (1.0, AL_BADGE_B)],
    );
    p.text(s, left + 6.5, badge_y + 2.25, "黄历", &t_badge, WHITE);

    // 标题
    let title_x = left + badge_w + 7.0;
    let title_maxw = right - zx_w - 7.0 - title_x;
    let title_h = p.text_height(&t_title);
    p.text_trim(s, title_x, head_y + (head_h - title_h) / 2.0, title_maxw, &ui.al_title, &t_title, pal().text2);

    // 执日标签
    let zx_x = right - zx_w;
    p.fill_rrect(s, zx_x, head_y, zx_w, zx_h, 5.0, pal().al_zhixing_bg);
    p.text(s, zx_x + 7.0, head_y + 2.0, &zx_text, &t_zx, pal().al_zhixing_fg);

    // 干支
    p.text(s, left, gz_y + 0.9, &ui.al.gz, &t_gz, pal().text2);

    // 宜 / 忌 行
    let draw_line = |rows: &Vec<Vec<(String, f32, bool)>>, y: f32, key: &str, key_bg: ColorF, chip_bg: ColorF, chip_fg: ColorF| {
        p.fill_rrect(s, left, y + 1.0, key_w, key_h, 5.0, key_bg);
        let kh = p.text_height(&t_key);
        p.text_center(s, left + key_w / 2.0, y + 1.0 + (key_h - kh) / 2.0 + 0.5, key, &t_key, WHITE);
        for (ri, row) in rows.iter().enumerate() {
            let mut x = v_x;
            let ry = y + ri as f32 * (chip_h + gap);
            for (text, w, more) in row {
                if *more {
                    p.text(s, x, ry + 1.0, text, &t_more, pal().text3);
                } else {
                    p.fill_rrect(s, x, ry, *w, chip_h, 4.0, chip_bg);
                    p.text(s, x + 5.0, ry + 2.25, text, &t_chip, chip_fg);
                }
                x += w + gap;
            }
        }
    };
    draw_line(&m.yi_rows, line1_y, "宜", pal().al_yi_key, pal().al_yi_bg, pal().al_yi_fg);
    draw_line(&m.ji_rows, line2_y, "忌", pal().al_ji_key, pal().al_ji_bg, pal().al_ji_fg);

    // 虚线分隔
    let mut dx = left;
    while dx < right {
        let w = 3.0f32.min(right - dx);
        p.fill_rect(s, dx, metas_y, w, 1.0, pal().line(0.10));
        dx += 5.0;
    }
    // 三行元信息（天气就绪时首行为常驻「湿度 · 过敏」指标）
    let metas_text_y = metas_y + 8.0;
    let mut metas: Vec<(&str, bool)> = Vec::new();
    let wx_meta;
    if let WxView::Ok(w) = &ui.wx {
        wx_meta = w.wx_metas();
        metas.push((wx_meta.as_str(), true));
    }
    metas.push((ui.al.meta1.as_str(), false));
    metas.push((ui.al.meta2.as_str(), false));
    metas.push((ui.al.meta3.as_str(), false));
    for (i, (meta, is_wx)) in metas.iter().enumerate() {
        let y = metas_text_y + i as f32 * (15.95 + 3.0);
        let color = if *is_wx { pal().text2 } else { pal().text3 };
        p.text_trim(s, left, y, right - left, meta, &t_meta, color);
    }

    // 选中日期的待办入口：单行「N 条待办 · 点击查看」，点击打开当天弹窗
    let sel_cnt = ui.todos.iter().filter(|t| t.date == ui.selected).count();
    if sel_cnt > 0 {
        let sep_y = metas_text_y + metas.len() as f32 * (15.95 + 3.0) - 3.0 + 7.0;
        let mut dx = left;
        while dx < right {
            let w = 3.0f32.min(right - dx);
            p.fill_rect(s, dx, sep_y, w, 1.0, pal().line(0.10));
            dx += 5.0;
        }
        let undone = ui.todos.iter().filter(|t| t.date == ui.selected && !t.done).count();
        let label = format!("📋 该日 {} 条待办（{} 条未完成）· 点击查看", sel_cnt, undone);
        let t_todo = Ts::new(11.0, WEIGHT_SEMI, 14.0);
        let ry = sep_y + 7.0;
        ui.add_hot(Hot::AlTodoAdd, left, ry, right - left, 20.0);
        let ah = ui.ham(Hot::AlTodoAdd);
        p.text_trim(s, left, ry + 2.0, right - left, &label, &t_todo, mix(pal().accent_text, pal().accent, ah));
    }
    let _ = Vector2::new(0.0, 0.0);
}

fn draw_picker(p: &Painter, s: &DrawingSession, ui: &Ui, pk: &Picker) {
    let x0 = 14.0f32;
    let y0 = 166.5f32;
    let w = 344.0f32;
    let h = picker_h(pk.kind);
    ui.add_hot(Hot::PickerBg, x0, y0, w, h);
    // 阴影 + 白底 + 1px 描边
    p.shadow_rrect(s, x0, y0, w, h, 12.0, 22.0, 10.0, pal().pop_shadow());
    p.fill_rrect(s, x0, y0, w, h, 12.0, pal().surface);
    p.inset_border(s, x0, y0, w, h, 12.0, pal().line(0.07), 1.0);

    let grid_x = x0 + 10.0;
    let cell_w = (324.0 - 15.0) / 4.0; // 77.25
    let cell_h = 36.0f32;
    let gap = 5.0f32;

    match pk.kind {
        PickerKind::Year => {
            // 头部：上一页 / 范围 / 下一页
            ui.add_hot(Hot::PickerNav(-12), x0 + 12.0, y0 + 10.0, 28.0, 28.0);
            let pl = ui.ham(Hot::PickerNav(-12));
            if pl > 0.001 {
                p.fill_rrect(s, x0 + 12.0, y0 + 10.0, 28.0, 28.0, 8.0, pal().hover(0.06 * pl));
            }
            p.icon(s, &icons::CHEV_LEFT, x0 + 19.0, y0 + 17.0, 14.0, mix(pal().text2, pal().text, pl));
            ui.add_hot(Hot::PickerNav(12), x0 + 304.0, y0 + 10.0, 28.0, 28.0);
            let pr = ui.ham(Hot::PickerNav(12));
            if pr > 0.001 {
                p.fill_rrect(s, x0 + 304.0, y0 + 10.0, 28.0, 28.0, 8.0, pal().hover(0.06 * pr));
            }
            p.icon(s, &icons::CHEV_RIGHT, x0 + 311.0, y0 + 17.0, 14.0, mix(pal().text2, pal().text, pr));
            let t_range = Ts::new(13.0, FontWeight(650), 0.0).ls(0.2);
            let label = format!("{} – {}", pk.base, pk.base + 11);
            let th = p.text_height(&t_range);
            p.text_center(s, x0 + 10.0 + 162.0, y0 + 10.0 + (28.0 - th) / 2.0 - 0.5, &label, &t_range, pal().text);

            let t_cell = Ts::new(12.5, WEIGHT_NORMAL, 0.0).tab();
            let t_cell_b = Ts::new(12.5, WEIGHT_SEMI, 0.0).tab();
            for i in 0..12 {
                let col = (i % 4) as f32;
                let row = (i / 4) as f32;
                let cx = grid_x + col * (cell_w + gap);
                let cy = y0 + 46.0 + row * (cell_h + gap);
                let y = pk.base + i;
                let cur = y == ui.view_y;
                ui.add_hot(Hot::PickerCell(i as usize), cx, cy, cell_w, cell_h);
                let hv = ui.ham(Hot::PickerCell(i as usize));
                if cur {
                    p.fill_rrect(s, cx, cy, cell_w, cell_h, 8.0, mix(pal().accent, pal().accent_hover, hv));
                } else {
                    p.fill_rrect(s, cx, cy, cell_w, cell_h, 8.0, mix(pal().pk_cell_bg, pal().pk_cell_hover, hv));
                }
                let ts = if cur { &t_cell_b } else { &t_cell };
                let th = p.text_height(ts);
                p.text_center(s, cx + cell_w / 2.0, cy + (cell_h - th) / 2.0, &y.to_string(), ts, if cur { WHITE } else { mix(pal().text, pal().accent_text, hv) });
            }
        }
        PickerKind::Month => {
            let t_range = Ts::new(13.0, FontWeight(650), 0.0).ls(0.2);
            p.text(s, x0 + 12.0, y0 + 11.0, &format!("{}年 · 选择月份", ui.view_y), &t_range, pal().text);

            let t_cell = Ts::new(12.5, WEIGHT_NORMAL, 0.0).tab();
            let t_cell_b = Ts::new(12.5, WEIGHT_SEMI, 0.0).tab();
            for i in 0..12u32 {
                let col = (i % 4) as f32;
                let row = (i / 4) as f32;
                let cx = grid_x + col * (cell_w + gap);
                let cy = y0 + 35.5 + row * (cell_h + gap);
                let cur = i + 1 == ui.view_m;
                ui.add_hot(Hot::PickerCell(i as usize), cx, cy, cell_w, cell_h);
                let hv = ui.ham(Hot::PickerCell(i as usize));
                if cur {
                    p.fill_rrect(s, cx, cy, cell_w, cell_h, 8.0, mix(pal().accent, pal().accent_hover, hv));
                } else {
                    p.fill_rrect(s, cx, cy, cell_w, cell_h, 8.0, mix(pal().pk_cell_bg, pal().pk_cell_hover, hv));
                }
                let ts = if cur { &t_cell_b } else { &t_cell };
                let th = p.text_height(ts);
                p.text_center(s, cx + cell_w / 2.0, cy + (cell_h - th) / 2.0, &format!("{}月", i + 1), ts, if cur { WHITE } else { mix(pal().text, pal().accent_text, hv) });
            }
        }
    }
}
