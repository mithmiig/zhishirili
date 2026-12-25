//! 交互：命中测试、hover 过渡、点击 / 键盘 / 文本输入的状态机与对外动作（Act）。

use windows_canvas::Rect;

use crate::anim::{ease, OneShot};
use crate::calendar::Date;
use crate::todo;
use crate::ui::{Picker, PickerKind, TodosModal, Ui, WxModal, WxView};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDoubleClickTime() -> u32;
}
use crate::ui_settings::{Settings, StTab, WxMode};
use crate::ui_wx::WxTab;

/// 可交互 / 可悬停区域标识。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hot {
    Titlebar,
    SettingsBtn,
    CloseBtn,
    WxTrigger,
    WxCard,
    WxwMask,
    WxwDialog,
    WxwLoc,
    WxwClose,
    WxwRefresh,
    WxwTab(WxTab),
    YearBtn,
    MonthBtn,
    PrevBtn,
    TodayBtn,
    NextBtn,
    Cell(usize),
    PickerBg,
    PickerNav(i32),
    PickerCell(usize),
    SettingsBg,
    StBack,
    StTab(StTab),
    Opt(WxMode),
    StChip(usize),
    StInput,
    SgBox,
    SgItem(usize),
    /// 常规设置里的「开机自动启动」开关
    AutoStart,
    /// 关于页的「项目主页」卡片（跳转仓库）
    RepoLink,
    /// 关于页「软件更新」行：立即更新 / 检查更新
    UpdateAction,
    /// 外观选择（0=跟随系统 1=浅色 2=深色）
    Theme(u8),
    /// 布局选择（0=自动 1=竖版 2=左右）
    Layout(u8),
    /// 「天气位置」旁问号：悬停显示说明气泡
    Help,
    /// 天气数据源选择（0=Open-Meteo 1=和风）
    WxProvider(u8),
    /// 和风 API Host 输入框
    QwHostInput,
    /// 和风 API Key 输入框
    QwKeyInput,
    /// 「显示托盘图标」开关
    TrayToggle,
    /// 标题栏「待办」总览入口
    TodosBtn,
    /// 待办弹窗遮罩 / 对话框
    TodosMask,
    TodosDialog,
    TodosClose,
    TodosTab(u8),
    TodosToggle(u64),
    TodosDel(u64),
    TodosInput,
    TodosAddBtn,
    /// 提醒时刻下拉：时/分按钮、选项、清除
    TodoHourBtn,
    TodoMinBtn,
    TodoPickH(u8),
    TodoPickM(u8),
    TodoTimeClear,
    /// 黄历区当天待办：勾选 / 删除 / 添加
    AlTodoToggle(u64),
    AlTodoDel(u64),
    AlTodoAdd,
    /// 到点提醒面板
    RemindMask,
    RemindDone(u64),
    RemindSnooze(u64),
}

/// 需要宿主（窗口 / 网络 / 持久化）处理的动作。
#[derive(Clone, Debug)]
pub enum Act {
    CloseWindow,
    /// 用当前城市重新获取天气
    Refresh,
    /// 重新定位（自动模式）
    Locate,
    /// 切换到“指定城市”模式（使用已保存城市或默认城市）
    SetModeCity,
    /// 选择快捷城市（索引见 ui_settings::QUICK_CITIES）
    PickChip(usize),
    /// 选择搜索结果城市
    PickSuggest { name: String, lat: f64, lon: f64 },
    /// 搜索城市关键字（已做 320ms 防抖）
    SearchCity(String),
    /// 切换开机自动启动
    SetAutoStart(bool),
    /// 用系统默认浏览器打开项目仓库
    OpenRepo,
    /// 软件更新：已就绪则立即更新，否则重新检查
    UpdateAction,
    /// 切换外观（0=跟随系统 1=浅色 2=深色）
    SetTheme(u8),
    /// 切换布局（0=自动 1=竖版 2=左右）
    SetLayout(u8),
    /// 切换天气数据源（0=Open-Meteo 1=和风）
    SetWxProvider(u8),
    /// 保存和风凭据（回车或失焦时提交；仅写本机配置）
    SaveQwCreds { host: String, key: String },
    /// 切换托盘图标显隐
    SetTrayIcon(bool),
    /// 待办数据变化（宿主负责落盘 todos.json）
    TodosChanged,
    /// 弹窗/输入框需要键盘焦点（宿主 SetForegroundWindow + SetFocus）
    GrabFocus,
}

impl Ui {
    // ------------------------------------------------------------------
    // 布局记录与命中测试
    // ------------------------------------------------------------------

    /// 绘制时登记一个可交互区域（后登记的层级更高）。
    pub fn add_hot(&self, h: Hot, x: f32, y: f32, w: f32, hgt: f32) {
        let (ox, oy) = self.hot_off.get();
        self.hots.borrow_mut().push((h, Rect::from_xywh(x + ox, y + oy, w, hgt)));
    }

    pub fn clear_hots(&self) {
        self.hots.borrow_mut().clear();
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hot> {
        let hs = self.hots.borrow();
        for (h, r) in hs.iter().rev() {
            if x >= r.left && y >= r.top && x < r.right && y < r.bottom {
                return Some(*h);
            }
        }
        None
    }

    /// 当前 hover 过渡量（0..1，已缓动）。
    pub fn ham(&self, h: Hot) -> f32 {
        for (k, v) in &self.hov {
            if *k == h {
                return ease(*v);
            }
        }
        0.0
    }

    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    // ------------------------------------------------------------------
    // 每帧推进
    // ------------------------------------------------------------------

    pub fn step(&mut self, now: f64) {
        let dt = if self.now <= 0.0 {
            0.016
        } else {
            ((now - self.now) as f32).clamp(0.0, 0.1)
        };
        self.now = now;

        // hover 过渡（.12s ease）
        let cur = self.hover;
        if let Some(h) = cur {
            if !self.hov.iter().any(|(k, _)| *k == h) {
                self.hov.push((h, 0.0));
            }
        }
        let dd = dt / 0.12;
        for (k, v) in self.hov.iter_mut() {
            let tgt = if Some(*k) == cur { 1.0 } else { 0.0 };
            if *v < tgt {
                *v = (*v + dd).min(tgt);
            } else if *v > tgt {
                *v = (*v - dd).max(tgt);
            }
        }
        self.hov.retain(|(k, v)| *v > 0.0 || Some(*k) == cur);

        // 悬停天气卡显隐（.14s ease）
        let card_ok = self.wxw.is_none()
            && self.settings.is_none()
            && matches!(cur, Some(Hot::WxTrigger) | Some(Hot::WxCard));
        self.wxc.target = if self.hover_wx || card_ok { 1.0 } else { 0.0 };
        self.wxc.step(dt, 0.14);

        // 搜索防抖
        if let Some(due) = self.search_due {
            if now >= due {
                self.search_due = None;
                let q = std::mem::take(&mut self.search_q);
                self.acts.push(Act::SearchCity(q));
            }
        }
    }

    /// 是否仍有动画在播放（决定下一帧的定时器间隔）。
    pub fn animating(&self, now: f64) -> bool {
        // 待办输入框聚焦时光标持续闪烁，需要保持逐帧刷新
        if matches!(&self.todos_modal, Some(tm) if tm.focus) {
            return true;
        }
        if self.wxc.active() || self.pop.running(now) || self.picker_anim.running(now) || self.settings_anim.running(now) || self.al_anim.running(now) {
            return true;
        }
        if let Some(m) = &self.wxw {
            if m.anim.running(now) || m.spin.map_or(false, |t| now - t < 0.7) {
                return true;
            }
        }
        for (k, v) in &self.hov {
            if Some(*k) != self.hover || (*v > 0.0 && *v < 1.0) {
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------------
    // 指针事件
    // ------------------------------------------------------------------

    pub fn pointer_move(&mut self, x: f32, y: f32) {
        self.pointer = (x, y);
        if !self.dragging {
            self.hover = self.hit(x, y);
        }
    }

    pub fn pointer_leave(&mut self) {
        self.pointer = (-1.0, -1.0);
        self.hover = None;
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) {
        self.pointer = (x, y);
        let h = self.hit(x, y);
        self.down = h;
        self.hover = h;
        if h == Some(Hot::Titlebar) {
            self.dragging = true;
        }
        // 双击判定放在按下事件：第一次点击可能改变面板高度导致抬起时命中偏移而丢失双击
        if let Some(Hot::Cell(i)) = h {
            let dbl_ms = unsafe { GetDoubleClickTime() }.max(200) as f64 / 1000.0;
            if self.last_cell.map_or(false, |(li, lt)| li == i && self.now - lt <= dbl_ms) {
                if let Some(c) = self.cells.get(i) {
                    let d = c.date;
                    self.last_cell = None;
                    self.down = None; // 吞掉本次抬起，避免重复分派
                    self.open_todos(Some(d));
                    return;
                }
            }
            self.last_cell = Some((i, self.now));
        }
    }

    pub fn mouse_up(&mut self, x: f32, y: f32) {
        self.pointer = (x, y);
        let was_drag = self.dragging;
        self.dragging = false;
        let up = self.hit(x, y);
        let down = self.down.take();
        self.hover = up;
        if let (Some(d), Some(u)) = (down, up) {
            if d == u && !was_drag {
                self.click(d);
            }
        }
    }

    // ------------------------------------------------------------------
    // 点击分派
    // ------------------------------------------------------------------

    fn click(&mut self, h: Hot) {
        // 1) 具体控件行为
        match h {
            Hot::Titlebar | Hot::WxCard | Hot::WxwDialog | Hot::PickerBg | Hot::SettingsBg | Hot::SgBox | Hot::Help => {}
            Hot::SettingsBtn => self.open_settings(),
            Hot::CloseBtn => self.acts.push(Act::CloseWindow),
            Hot::WxTrigger => {
                if matches!(self.wx, WxView::Ok(_)) {
                    self.open_modal();
                } else {
                    self.acts.push(Act::Refresh);
                }
            }
            Hot::WxwMask | Hot::WxwClose => self.close_modal(),
            Hot::WxwLoc => {
                self.close_modal();
                self.open_settings();
            }
            Hot::WxwRefresh => {
                if let Some(m) = &mut self.wxw {
                    m.spin = Some(self.now);
                }
                self.acts.push(Act::Refresh);
            }
            Hot::WxwTab(t) => {
                if let Some(m) = &mut self.wxw {
                    m.tab = t;
                }
            }
            Hot::YearBtn => self.toggle_picker(PickerKind::Year),
            Hot::MonthBtn => self.toggle_picker(PickerKind::Month),
            Hot::PrevBtn => {
                self.close_picker();
                self.shift_month(-1);
            }
            Hot::TodayBtn => self.go_today(),
            Hot::NextBtn => {
                self.close_picker();
                self.shift_month(1);
            }
            Hot::Cell(i) => {
                if let Some(c) = self.cells.get(i) {
                    let d = c.date;
                    self.select_date(d);
                }
            }
            Hot::PickerNav(d) => {
                if let Some(pk) = &mut self.picker {
                    pk.base += d;
                }
            }
            Hot::PickerCell(i) => {
                if let Some(pk) = self.picker {
                    match pk.kind {
                        PickerKind::Year => {
                            let y = pk.base + i as i32;
                            self.close_picker();
                            self.set_view(y, self.view_m, true);
                            self.al_anim.fire(self.now);
                        }
                        PickerKind::Month => {
                            let m = i as u32 + 1;
                            self.close_picker();
                            self.set_view(self.view_y, m, true);
                            self.al_anim.fire(self.now);
                        }
                    }
                }
            }
            Hot::StBack => self.close_settings(),
            Hot::StTab(t) => {
                if let Some(st) = &mut self.settings {
                    if st.tab != t {
                        st.tab = t;
                        st.scroll = 0.0;
                    }
                }
            }
            Hot::Opt(mode) => self.click_mode(mode),
            Hot::StChip(i) => self.click_chip(i),
            Hot::StInput => {
                self.focus_input();
                self.request_edit(1);
            }
            Hot::SgItem(i) => self.pick_suggest(i),
            Hot::AutoStart => {
                if let Some(st) = &mut self.settings {
                    let v = !st.auto_start;
                    st.auto_start = v;
                    self.auto_start = v;
                    self.acts.push(Act::SetAutoStart(v));
                }
            }
            Hot::RepoLink => self.acts.push(Act::OpenRepo),
            Hot::UpdateAction => self.acts.push(Act::UpdateAction),
            Hot::Theme(i) => {
                if self.theme != i {
                    self.theme = i;
                    self.acts.push(Act::SetTheme(i));
                }
            }
            Hot::Layout(i) => {
                if self.layout != i {
                    self.layout = i;
                    self.acts.push(Act::SetLayout(i));
                }
            }
            Hot::WxProvider(i) => {
                if let Some(st) = &mut self.settings {
                    if st.wx_provider != i {
                        st.wx_provider = i;
                        st.qw_focus = None;
                        self.wx_provider = i;
                        st.scroll = 0.0;
                        self.acts.push(Act::SetWxProvider(i));
                    }
                }
            }
            Hot::QwHostInput => {
                if let Some(st) = &mut self.settings {
                    st.qw_focus = Some(0);
                    st.focus = false;
                }
                self.request_edit(2);
            }
            Hot::QwKeyInput => {
                if let Some(st) = &mut self.settings {
                    st.qw_focus = Some(1);
                    st.focus = false;
                }
                self.request_edit(3);
            }
            Hot::TrayToggle => {
                if let Some(st) = &mut self.settings {
                    let v = !st.tray_icon;
                    st.tray_icon = v;
                    self.tray_icon = v;
                    self.acts.push(Act::SetTrayIcon(v));
                }
            }
            Hot::TodosBtn => self.open_todos(None),
            Hot::TodosMask => self.close_todos(),
            Hot::TodosDialog => {}
            Hot::TodosClose => self.close_todos(),
            Hot::TodosTab(i) => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.tab = i;
                }
            }
            Hot::TodosToggle(id) | Hot::AlTodoToggle(id) => {
                todo::toggle(&mut self.todos, id);
                self.acts.push(Act::TodosChanged);
                self.rebuild();
            }
            Hot::TodosDel(id) | Hot::AlTodoDel(id) => {
                todo::remove(&mut self.todos, id);
                self.acts.push(Act::TodosChanged);
                self.rebuild();
            }
            Hot::TodosInput => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.picker = None;
                    tm.focus = true;
                }
                self.request_edit(0);
            }
            Hot::TodoTimeClear => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.pending = None;
                    tm.picker = None;
                }
            }
            Hot::TodoHourBtn => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.picker = if tm.picker == Some(0) { None } else { Some(0) };
                    if let Some(t) = &mut self.todos_modal {
                        t.focus = false;
                    }
                }
            }
            Hot::TodoMinBtn => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.picker = if tm.picker == Some(1) { None } else { Some(1) };
                    if let Some(t) = &mut self.todos_modal {
                        t.focus = false;
                    }
                }
            }
            Hot::TodoPickH(h) => {
                if let Some(tm) = &mut self.todos_modal {
                    let m = tm.pending.map(|(_, m)| m).unwrap_or(0);
                    tm.pending = Some((h, m));
                    tm.picker = None;
                }
            }
            Hot::TodoPickM(m) => {
                if let Some(tm) = &mut self.todos_modal {
                    let h = tm.pending.map(|(h, _)| h).unwrap_or_else(|| crate::api::local_hm_parts().0);
                    tm.pending = Some((h, m));
                    tm.picker = None;
                }
            }
            Hot::TodosAddBtn => self.add_todo_from_input(),
            Hot::AlTodoAdd => {
                let d = self.selected;
                self.open_todos(Some(d));
            }
            Hot::RemindMask => {
                self.reminder = None;
                self.reminder_anim = None;
            }
            Hot::RemindDone(id) => {
                todo::toggle(&mut self.todos, id);
                self.reminder = None;
                self.reminder_anim = None;
                self.acts.push(Act::TodosChanged);
                self.rebuild();
            }
            Hot::RemindSnooze(id) => {
                let hm = crate::api::local_hm_parts();
                todo::snooze(&mut self.todos, id, self.today, hm);
                self.reminder = None;
                self.reminder_anim = None;
                self.acts.push(Act::TodosChanged);
                self.rebuild();
            }
        }

        // 2) 点击日历头部以外区域 → 收起年月选择器
        let in_cal_head = matches!(
            h,
            Hot::YearBtn
                | Hot::MonthBtn
                | Hot::PrevBtn
                | Hot::TodayBtn
                | Hot::NextBtn
                | Hot::PickerBg
                | Hot::PickerNav(_)
                | Hot::PickerCell(_)
        );
        if self.picker.is_some() && !in_cal_head {
            self.close_picker();
        }

        // 3) 点击搜索框区域以外 → 收起建议并失焦
        if let Some(st) = &mut self.settings {
            if !matches!(h, Hot::StInput | Hot::SgItem(_) | Hot::SgBox) {
                st.suggest = None;
                st.focus = false;
            }
            // 和风输入框失焦 → 提交凭据（仅写本机配置）
            if !matches!(h, Hot::QwHostInput | Hot::QwKeyInput) && st.qw_focus.is_some() {
                st.qw_focus = None;
                self.commit_qw_creds();
            }
        }
        // 待办下拉：点击其他区域收起
        if !matches!(h, Hot::TodoHourBtn | Hot::TodoMinBtn | Hot::TodoPickH(_) | Hot::TodoPickM(_) | Hot::TodoTimeClear) {
            if let Some(tm) = &mut self.todos_modal {
                tm.picker = None;
            }
        }
    }

    /// 提交和风凭据编辑副本。
    fn commit_qw_creds(&mut self) {
        if let Some(st) = &self.settings {
            self.acts.push(Act::SaveQwCreds { host: st.qw_host.trim().to_string(), key: st.qw_key.trim().to_string() });
        }
    }

    fn click_mode(&mut self, mode: WxMode) {
        let Some(st) = &mut self.settings else { return };
        if st.mode == mode {
            if mode == WxMode::Auto {
                self.acts.push(Act::Locate);
            }
            return;
        }
        st.mode = mode;
        st.suggest = None;
        st.focus = false;
        st.scroll = 0.0;
        self.wx_mode = mode;
        match mode {
            WxMode::Auto => self.acts.push(Act::Locate),
            WxMode::City => self.acts.push(Act::SetModeCity),
        }
    }

    fn click_chip(&mut self, i: usize) {
        let Some(st) = &mut self.settings else { return };
        let Some(name) = st.chips.get(i).copied() else { return };
        st.mode = WxMode::City;
        st.city_name = name.to_string();
        self.city_name = name.to_string();
        self.wx_mode = WxMode::City;
        st.suggest = None;
        st.focus = false;
        self.acts.push(Act::PickChip(i));
    }

    fn focus_input(&mut self) {
        if let Some(st) = &mut self.settings {
            st.focus = true;
        }
    }

    fn pick_suggest(&mut self, i: usize) {
        let Some(st) = &mut self.settings else { return };
        let Some(list) = &st.suggest else { return };
        let Some(it) = list.get(i).cloned() else { return };
        st.query = it.name.clone();
        st.city_name = it.name.clone();
        st.mode = WxMode::City;
        st.suggest = None;
        st.focus = false;
        self.city_name = it.name.clone();
        self.wx_mode = WxMode::City;
        self.acts.push(Act::PickSuggest {
            name: it.name,
            lat: it.lat,
            lon: it.lon,
        });
    }

    /// 请求宿主在指定输入框位置弹出系统编辑框（解决自绘窗口输入法候选窗错位问题）。
    fn request_edit(&mut self, kind: u8) {
        if let Some(r) = self.edit_rects[kind as usize].get() {
            let text = match kind {
                0 => self.todos_modal.as_ref().map(|tm| tm.input.clone()).unwrap_or_default(),
                1 => self.settings.as_ref().map(|st| st.query.clone()).unwrap_or_default(),
                2 => self.settings.as_ref().map(|st| st.qw_host.clone()).unwrap_or_default(),
                _ => self.settings.as_ref().map(|st| st.qw_key.clone()).unwrap_or_default(),
            };
            self.edit_req.set(Some((kind, r, text)));
            self.acts.push(Act::GrabFocus);
        }
    }

    /// 系统编辑框内容变化回传。
    pub fn on_edit_text(&mut self, kind: u8, text: String) {
        match kind {
            0 => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.input = text;
                }
            }
            1 => {
                if let Some(st) = &mut self.settings {
                    st.query = text;
                }
                self.on_query_changed();
            }
            2 => {
                if let Some(st) = &mut self.settings {
                    st.qw_host = text;
                }
            }
            _ => {
                if let Some(st) = &mut self.settings {
                    st.qw_key = text;
                }
            }
        }
    }

    /// 系统编辑框回车：执行提交动作，返回是否需要收起编辑框。
    pub fn edit_enter(&mut self, kind: u8) {
        match kind {
            0 => self.add_todo_from_input(),
            1 => {
                let has = self.settings.as_ref().map_or(false, |st| st.suggest.as_ref().map_or(false, |l| !l.is_empty()));
                if has {
                    self.pick_suggest(0);
                }
            }
            2 | 3 => self.commit_qw_creds(),
            _ => {}
        }
    }

    /// 编辑框被收起（Esc / 点击别处）：同步失焦状态并按需提交。
    pub fn edit_closed(&mut self, kind: u8) {
        match kind {
            0 => {
                if let Some(tm) = &mut self.todos_modal {
                    tm.focus = false;
                }
            }
            1 => {
                if let Some(st) = &mut self.settings {
                    st.focus = false;
                }
            }
            2 | 3 => {
                self.commit_qw_creds();
                if let Some(st) = &mut self.settings {
                    st.qw_focus = None;
                }
            }
            _ => {}
        }
    }

    /// 打开待办弹窗：date=Some 当天编辑；None 总览。
    fn open_todos(&mut self, date: Option<Date>) {
        self.close_picker();
        let mut a = OneShot::new(0.2);
        a.fire(self.now);
        let tab = self.todos_modal.as_ref().map(|m| m.tab).unwrap_or(0);
        self.todos_modal = Some(TodosModal {
            date,
            tab,
            input: String::new(),
            focus: date.is_some(),
            pending: None,
            picker: None,
            anim: a,
        });
        // 弹窗需要键盘输入：请求宿主把前台焦点拉回面板窗口
        if date.is_some() {
            self.acts.push(Act::GrabFocus);
        }
    }

    fn close_todos(&mut self) {
        self.todos_modal = None;
    }

    /// 提交输入框内容（回车 / 添加按钮）。时刻优先取输入前缀（如 9:30），否则用时间选择器。
    fn add_todo_from_input(&mut self) {
        let Some(tm) = &self.todos_modal else { return };
        let Some(date) = tm.date else { return };
        let raw = tm.input.clone();
        let pending = tm.pending;
        let (time, text) = todo::parse_time_prefix(&raw);
        let time = time.or(pending);
        if text.trim().is_empty() {
            return;
        }
        if todo::add(&mut self.todos, date, text, time).is_some() {
            if let Some(tm) = &mut self.todos_modal {
                tm.input.clear();
                tm.pending = None;
            }
            self.acts.push(Act::TodosChanged);
            self.rebuild();
        }
    }

    // ------------------------------------------------------------------
    // 面板状态切换
    // ------------------------------------------------------------------

    pub fn open_settings(&mut self) {
        self.close_picker();
        self.settings = Some(Settings::new(self.wx_mode, &self.city_name));
        if let Some(st) = &mut self.settings {
            st.geo_failed = self.geo_failed;
            st.auto_start = self.auto_start;
            st.wx_provider = self.wx_provider;
            st.qw_host = self.qw_host.clone();
            st.qw_key = self.qw_key.clone();
            st.tray_icon = self.tray_icon;
        }
        self.settings_anim.fire(self.now);
        self.search_due = None;
    }

    /// 设置页滚轮滚动（delta 为 WM_MOUSEWHEEL 的原始增量，120 = 一格）。
    /// 接管时同步刷新 hover（滚动后指针下的控件可能已变化）。
    pub fn settings_wheel(&mut self, delta: f32) -> bool {
        let max = self.settings_max_scroll.get();
        let Some(st) = &mut self.settings else { return false };
        if max <= 0.5 {
            return true;
        }
        let next = (st.scroll - delta * 0.35).clamp(0.0, max);
        if (next - st.scroll).abs() > 0.01 {
            st.scroll = next;
            self.hover = self.hit(self.pointer.0, self.pointer.1);
        }
        true
    }

    pub fn close_settings(&mut self) {
        self.settings = None;
        self.search_due = None;
    }

    fn open_modal(&mut self) {
        let mut a = OneShot::new(0.2);
        a.fire(self.now);
        self.wxw = Some(WxModal {
            tab: WxTab::Daily,
            anim: a,
            spin: None,
        });
        self.wxc.set_now(0.0);
    }

    fn close_modal(&mut self) {
        self.wxw = None;
    }

    fn toggle_picker(&mut self, kind: PickerKind) {
        let same = matches!(&self.picker, Some(pk) if pk.kind == kind);
        if same {
            self.close_picker();
            return;
        }
        let was_none = self.picker.is_none();
        self.picker = Some(Picker {
            kind,
            base: self.view_y.div_euclid(12) * 12,
        });
        if was_none {
            self.picker_anim.fire(self.now);
        }
    }

    fn close_picker(&mut self) {
        self.picker = None;
    }

    fn set_view(&mut self, y: i32, m: u32, keep_day: bool) {
        self.view_y = y;
        self.view_m = m;
        let max_d = crate::calendar::days_in_month(y, m);
        let day = if keep_day { self.selected.d.min(max_d) } else { self.selected.d.min(max_d) };
        self.selected = Date::new(y, m, day);
        self.rebuild();
    }

    pub fn shift_month(&mut self, delta: i32) {
        let total = self.view_y * 12 + (self.view_m as i32 - 1) + delta;
        let y = total.div_euclid(12);
        let m = total.rem_euclid(12) as u32 + 1;
        self.set_view(y, m, true);
        self.al_anim.fire(self.now);
    }

    pub fn go_today(&mut self) {
        self.selected = self.today;
        self.view_y = self.today.y;
        self.view_m = self.today.m;
        self.close_picker();
        self.rebuild();
        self.al_anim.fire(self.now);
    }

    pub fn move_selected(&mut self, days: i64) {
        let s = self.selected.add_days(days);
        self.selected = s;
        self.view_y = s.y;
        self.view_m = s.m;
        self.rebuild();
        self.al_anim.fire(self.now);
    }

    pub fn select_date(&mut self, d: Date) {
        self.selected = d;
        self.view_y = d.y;
        self.view_m = d.m;
        self.close_picker();
        self.rebuild();
        self.al_anim.fire(self.now);
    }

    // ------------------------------------------------------------------
    // 键盘 / 文本输入
    // ------------------------------------------------------------------

    const VK_BACK: u32 = 0x08;
    const VK_RETURN: u32 = 0x0D;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LEFT: u32 = 0x25;
    const VK_UP: u32 = 0x26;
    const VK_RIGHT: u32 = 0x27;
    const VK_DOWN: u32 = 0x28;
    const VK_T: u32 = 0x54;

    /// 键盘按下（WM_KEYDOWN）；返回是否已处理（拦截系统默认行为）。
    pub fn key_down(&mut self, vk: u32) -> bool {
        // 和风凭据输入框获得焦点时的编辑键
        if let Some(st) = &mut self.settings {
            if st.qw_focus.is_some() {
                match vk {
                    Self::VK_ESCAPE => {
                        st.qw_focus = None;
                        self.commit_qw_creds();
                        return true;
                    }
                    Self::VK_RETURN => {
                        st.qw_focus = None;
                        self.commit_qw_creds();
                        return true;
                    }
                    Self::VK_BACK => {
                        match st.qw_focus {
                            Some(0) => {
                                st.qw_host.pop();
                            }
                            Some(1) => {
                                st.qw_key.pop();
                            }
                            _ => {}
                        }
                        return true;
                    }
                    _ => return true, // 输入框聚焦时吞掉其余按键，避免误触日历快捷键
                }
            }
        }
        // 待办弹窗 / 到点提醒的编辑键
        if let Some(tm) = &mut self.todos_modal {
            if tm.focus {
                match vk {
                    Self::VK_ESCAPE => {
                        tm.focus = false;
                        return true;
                    }
                    Self::VK_RETURN => {
                        self.add_todo_from_input();
                        return true;
                    }
                    Self::VK_BACK => {
                        if let Some(tm) = &mut self.todos_modal {
                            tm.input.pop();
                        }
                        return true;
                    }
                    _ => return true,
                }
            }
        }
        // 搜索框获得焦点时的编辑键
        if self.in_search_input() {
            match vk {
                Self::VK_ESCAPE => {
                    if let Some(st) = &mut self.settings {
                        st.suggest = None;
                        st.focus = false;
                    }
                    self.search_due = None;
                    return true;
                }
                Self::VK_BACK => {
                    if let Some(st) = &mut self.settings {
                        if st.query.pop().is_some() {
                            self.on_query_changed();
                        }
                    }
                    return true;
                }
                Self::VK_RETURN => {
                    let first = self
                        .settings
                        .as_ref()
                        .and_then(|st| st.suggest.as_ref().and_then(|l| if l.is_empty() { None } else { Some(()) }));
                    if first.is_some() {
                        self.pick_suggest(0);
                    }
                    return true;
                }
                _ => return false,
            }
        }

        if vk == Self::VK_ESCAPE {
            if self.reminder.is_some() {
                self.reminder = None;
                self.reminder_anim = None;
                return true;
            }
            if self.todos_modal.is_some() {
                self.close_todos();
                return true;
            }
            if self.settings.as_ref().map_or(false, |st| st.suggest.is_some()) {
                if let Some(st) = &mut self.settings {
                    st.suggest = None;
                }
                return true;
            }
            if self.wxw.is_some() {
                self.close_modal();
                return true;
            }
            if self.settings.is_some() {
                self.close_settings();
                return true;
            }
            if self.picker.is_some() {
                self.close_picker();
                return true;
            }
            return false;
        }

        // 天气详情打开时，方向键等不作用于日历
        if self.wxw.is_some() {
            return false;
        }
        if self.settings.is_some() {
            return false;
        }
        match vk {
            Self::VK_LEFT => {
                self.close_picker();
                self.shift_month(-1);
                true
            }
            Self::VK_RIGHT => {
                self.close_picker();
                self.shift_month(1);
                true
            }
            Self::VK_UP => {
                self.move_selected(-7);
                true
            }
            Self::VK_DOWN => {
                self.move_selected(7);
                true
            }
            Self::VK_T => {
                self.go_today();
                true
            }
            _ => false,
        }
    }

    fn in_search_input(&self) -> bool {
        matches!(&self.settings, Some(st) if st.focus && st.tab == StTab::General && st.mode == WxMode::City)
    }

    /// 字符输入（WM_CHAR）。
    pub fn char_input(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        // 待办输入框
        if let Some(tm) = &mut self.todos_modal {
            if tm.focus {
                if tm.input.chars().count() < 80 {
                    tm.input.push(ch);
                }
                return;
            }
        }
        // 和风凭据输入框
        if let Some(st) = &mut self.settings {
            if let Some(k) = st.qw_focus {
                let (field, cap) = if k == 0 { (&mut st.qw_host, 100usize) } else { (&mut st.qw_key, 200usize) };
                if field.chars().count() < cap {
                    field.push(ch);
                }
                return;
            }
        }
        if !self.in_search_input() {
            return;
        }
        if let Some(st) = &mut self.settings {
            if st.query.chars().count() >= 40 {
                return;
            }
            st.query.push(ch);
        }
        self.on_query_changed();
    }

    fn on_query_changed(&mut self) {
        let q = self.settings.as_ref().map(|st| st.query.trim().to_string()).unwrap_or_default();
        if q.is_empty() {
            self.search_due = None;
            if let Some(st) = &mut self.settings {
                st.suggest = None;
            }
        } else {
            self.search_q = q;
            self.search_due = Some(self.now + 0.32);
        }
    }
}
