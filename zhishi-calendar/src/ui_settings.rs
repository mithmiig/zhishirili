//! 设置覆盖层：常规设置（布局 / 天气位置 / 外观 / 开机自启）与关于页。
//! 固定头部之下为可滚动内容区；左右布局（横版）下保持横向宽度、常规与关于均分两列展示。

use windows_canvas::{DrawingSession, Matrix3x2, Rect, Vector2};

use crate::gfx::{fw, Painter, Ts, W_BOLD, W_NORMAL, W_SEMI};
use crate::icons;
use crate::interact::Hot;
use crate::theme::*;
use crate::ui::Ui;
#[cfg(not(feature = "store"))]
use crate::update::UpdateUi;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StTab {
    General,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WxMode {
    Auto,
    City,
}

#[derive(Clone, Debug)]
pub struct SgItem {
    pub name: String,
    pub sub: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub tab: StTab,
    pub mode: WxMode,
    pub city_name: String,
    /// 定位失败（autoHint 显示回退提示）
    pub geo_failed: bool,
    pub query: String,
    /// None = 不显示建议框；Some(list) = 显示（list 为空时显示“没有找到…”）
    pub suggest: Option<Vec<SgItem>>,
    pub focus: bool,
    pub chips: Vec<&'static str>,
    /// 开机自动启动
    pub auto_start: bool,
    /// 内容区滚动偏移（像素）
    pub scroll: f32,
    /// 天气数据源：0=Open-Meteo 1=和风
    pub wx_provider: u8,
    /// 和风 API Host（编辑副本，回车或失焦时保存）
    pub qw_host: String,
    /// 和风 API Key（编辑副本，仅本机保存）
    pub qw_key: String,
    /// 当前聚焦的和风输入框：None=无 0=Host 1=Key
    pub qw_focus: Option<u8>,
    /// 显示托盘图标开关
    pub tray_icon: bool,
}

pub const QUICK_CITIES: [&str; 6] = ["北京", "上海", "广州", "深圳", "杭州", "成都"];

impl Settings {
    pub fn new(mode: WxMode, city_name: &str) -> Self {
        Self {
            tab: StTab::General,
            mode,
            city_name: city_name.to_string(),
            geo_failed: false,
            query: String::new(),
            suggest: None,
            focus: false,
            chips: QUICK_CITIES.to_vec(),
            auto_start: true,
            scroll: 0.0,
            wx_provider: 0,
            qw_host: String::new(),
            qw_key: String::new(),
            qw_focus: None,
            tray_icon: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 布局常量（内容坐标，y=0 为固定头部下沿）
// ---------------------------------------------------------------------------

/// 固定头部高度：返回 + 标题 + 标签页
const HDR_H: f32 = 80.0;
const PAD_X: f32 = 16.0;
const COL_GAP: f32 = 20.0;
const PAD_BOTTOM: f32 = 12.0;
const LABEL_H: f32 = 15.0;
/// 分组标题 y
const LABEL_TOP: f32 = 16.0;
/// 天气位置两个选项（同一行）
const OPTS_TOP: f32 = 38.0;
const OPT_H: f32 = 52.0;
const OPT_GAP: f32 = 8.0;
/// 指定城市：当前城市 / 搜索框 / 快捷城市
const CITY_CUR_Y: f32 = 102.0;
const CITY_SEARCH_Y: f32 = 126.0;
const CITY_CHIPS_Y: f32 = 168.0;
const CITY_END: f32 = 191.5;
/// 卡片（开机自启 / 外观）高度与间距（横版加高一些以填满与主面板一致的高度）
const CARD_H: f32 = 54.0;
const CARD_GAP: f32 = 8.0;
const CARD_H_LAND: f32 = 62.0;
const CARD_GAP_LAND: f32 = 12.0;

fn card_h(ui: &Ui) -> f32 {
    if ui.landscape { CARD_H_LAND } else { CARD_H }
}

fn card_gap(ui: &Ui) -> f32 {
    if ui.landscape { CARD_GAP_LAND } else { CARD_GAP }
}
/// 两列时右列第一张卡片 / 竖版单列「通用」区第一张卡片的 y
const GEN_CARDS_2COL: f32 = 38.0;

const HELP_TEXT: &str = "天气数据可在「天气数据源」选择 Open-Meteo（免注册）或和风天气（需在设置填写专属 API Host 与 Key，凭据仅保存在本机）。未选和风时仍会自动补取和风花粉过敏指数（若已配置）。自动定位通过 IP 归属地估算城市，仅用于获取天气，不会保存或上传。";
const HELP_W: f32 = 238.0;
const POP_LH: f32 = 18.4;

// ---------------------------------------------------------------------------
// 高度计算（与绘制共用同一套逻辑）
// ---------------------------------------------------------------------------

fn wrap_h(p: &Painter, text: &str, max_w: f32, ts: &Ts, line_h: f32) -> f32 {
    let l = p.fonts.layout_wrap(ts, text, max_w);
    let h = l.metrics().height;
    if h > 1.0 { h } else { line_h }
}

/// 「布局」说明文案（随当前选择与生效布局变化）
fn layout_desc(ui: &Ui, idx: u8) -> String {
    match idx {
        1 => "竖版：始终使用上下布局".to_string(),
        2 => "左右：左列天气、时间与黄历，右列月历；设置页保持横向宽度并自动分两列".to_string(),
        _ => format!(
            "自动：窗口高度不足时切换为左右布局（当前{}）",
            if ui.landscape { "左右" } else { "竖版" }
        ),
    }
}

fn layout_pad_top(ui: &Ui) -> f32 {
    if ui.landscape { 14.0 } else { 10.0 }
}

fn layout_card_h(p: &Painter, ui: &Ui, col_w: f32) -> f32 {
    let d = layout_desc(ui, ui.layout);
    let t = Ts::new(11.5, W_NORMAL, 16.1);
    let h = wrap_h(p, &d, col_w - 28.0, &t, 16.1);
    let pad = layout_pad_top(ui);
    pad + 26.0 + 8.0 + h + pad
}

fn gen_cards_h(p: &Painter, ui: &Ui, col_w: f32) -> f32 {
    card_h(ui) * 3.0 + card_gap(ui) * 3.0 + layout_card_h(p, ui, col_w)
}

/// 天气位置区（含城市搜索区）的高度
fn weather_end_y(st: &Settings) -> f32 {
    prov_end(st)
}

// ---- 天气数据源区（和风 / Open-Meteo 选择 + 凭据输入）----

/// 数据源区顶部 y（位于天气位置/城市区之下）
fn prov_top(st: &Settings) -> f32 {
    let base = if st.mode == WxMode::City { CITY_END } else { OPTS_TOP + OPT_H };
    base + 14.0
}
/// 数据源区底部 y（含输入框与提示）
fn prov_end(st: &Settings) -> f32 {
    let pt = prov_top(st);
    if st.wx_provider == 1 {
        pt + 22.0 + 52.0 + 10.0 + 32.0 + 8.0 + 32.0 + 6.0 + 30.0
    } else {
        pt + 22.0 + 52.0 + 4.0
    }
}

/// 竖版单列时「通用」区第一张卡片的 y
fn gen_cards_1col(st: &Settings) -> f32 {
    weather_end_y(st) + 14.0 + LABEL_H + 7.0
}

/// 横版设置页内容总高度（供窗口自适应高度使用）
pub fn panel_height(p: &Painter, st: &Settings, ui: &Ui) -> f32 {
    let pw = ui.panel_w();
    let col_w = (pw - PAD_X * 2.0 - COL_GAP) / 2.0;
    let content_h = match st.tab {
        StTab::General => general_content_h(p, st, ui, col_w),
        StTab::About => about_content_h(ui),
    };
    HDR_H + content_h + PAD_BOTTOM
}

fn general_content_h(p: &Painter, st: &Settings, ui: &Ui, col_w: f32) -> f32 {
    if ui.landscape {
        // 横版：左列天气位置，右列通用（两列顶部对齐）；指定城市为两列三行建议预留高度
        let mut left = weather_end_y(st);
        if st.mode == WxMode::City {
            left = left.max(CITY_SEARCH_Y + 32.0 + 5.0 + 8.0 + 3.0 * 28.25);
        }
        let right = GEN_CARDS_2COL + gen_cards_h(p, ui, col_w);
        left.max(right)
    } else {
        gen_cards_1col(st) + gen_cards_h(p, ui, col_w)
    }
}

fn about_content_h(ui: &Ui) -> f32 {
    if ui.landscape {
        // 两列：左列 hero，右列信息列表 + 项目主页
        14.0 + 178.0 + 8.0 + 154.0
    } else {
        422.0 + 154.0
    }
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

pub fn draw_settings(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui) {
    let tf0 = s.transform();
    let pw = ui.panel_w();
    let ph = crate::ui::panel_height(p, ui);
    ui.add_hot(Hot::SettingsBg, 0.0, 0.0, pw, ph);
    // 面板底色（覆盖整个主面板）
    p.fill_rrect_linear(
        s,
        0.0,
        0.0,
        pw,
        ph,
        0.0,
        180.0,
        &[(0.0, pal().panel_top), (1.0, pal().panel_bottom)],
    );

    let land = ui.landscape;
    let col_w = if land {
        (pw - PAD_X * 2.0 - COL_GAP) / 2.0
    } else {
        pw - PAD_X * 2.0
    };
    let col1_x = PAD_X;
    let col2_x = PAD_X + col_w + COL_GAP;

    let view_h = (ph - HDR_H).max(1.0);
    let content_h = match st.tab {
        StTab::General => general_content_h(p, st, ui, col_w),
        StTab::About => about_content_h(ui),
    };
    let max_scroll = (content_h + PAD_BOTTOM - view_h).max(0.0);
    ui.settings_max_scroll.set(max_scroll);
    let scroll = st.scroll.clamp(0.0, max_scroll);
    let y0 = HDR_H - scroll;

    // 内容区：裁剪在固定头部下方
    let clip = Rect::from_xywh(0.0, HDR_H, pw, view_h);
    s.with_clip(&clip, || {
        match st.tab {
            StTab::General => {
                with_col(s, &tf0, ui, col1_x, y0, || draw_weather(p, s, st, ui, col_w));
                if land {
                    with_col(s, &tf0, ui, col2_x, y0, || {
                        let gy = GEN_CARDS_2COL;
                        draw_general_label(p, s, LABEL_TOP);
                        draw_general_cards(p, s, st, ui, 0.0, gy, col_w);
                    });
                } else {
                    let gy = gen_cards_1col(st);
                    with_col(s, &tf0, ui, col1_x, y0, || {
                        draw_general_label(p, s, gy - LABEL_H - 7.0);
                        draw_general_cards(p, s, st, ui, 0.0, gy, col_w);
                    });
                }
                // 搜索建议与问号气泡最后画（位于卡片之上）
                with_col(s, &tf0, ui, col1_x, y0, || {
                    if st.mode == WxMode::City {
                        draw_city_suggest(p, s, st, ui, col_w);
                    }
                    draw_help_bubble(p, s, ui);
                });
            }
            StTab::About => {
                if land {
                    with_col(s, &tf0, ui, col1_x, y0, || draw_about_left(p, s, col_w, 246.0));
                    with_col(s, &tf0, ui, col2_x, y0, || draw_about_right(p, s, ui, col_w, 14.0, 200.0));
                } else {
                    with_col(s, &tf0, ui, col1_x, y0, || draw_about_left(p, s, col_w, 399.5));
                    with_col(s, &tf0, ui, col1_x, y0, || draw_about_right(p, s, ui, col_w, 207.5, 422.0));
                }
            }
        }
    });

    // 细滚动条（内容超出时）
    if max_scroll > 0.5 {
        let tx = pw - 8.0;
        let tt = HDR_H + 6.0;
        let th = view_h - 12.0;
        p.fill_rrect(s, tx, tt, 4.0, th, 2.0, pal().line(0.05));
        let visible = view_h / (content_h + PAD_BOTTOM).max(1.0);
        let thumb_h = (th * visible).clamp(28.0, th);
        let ty = tt + (th - thumb_h) * (scroll / max_scroll);
        p.fill_rrect(s, tx, ty, 4.0, thumb_h, 2.0, pal().line(0.22));
    }

    // 固定头部：返回 + 标题 + 标签页（后登记命中区，优先于滚动内容）
    draw_header(p, s, st, ui);
}

/// 在平移后的列坐标中绘制（内容坐标 → 屏幕），命中区同步偏移。
fn with_col(s: &DrawingSession, tf: &Matrix3x2, ui: &Ui, x: f32, y0: f32, f: impl FnOnce()) {
    s.set_transform(&(Matrix3x2::translation(x, y0) * *tf));
    ui.hot_off.set((x, y0));
    f();
    ui.hot_off.set((0.0, 0.0));
    s.set_transform(tf);
}

fn draw_header(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui) {
    // 顶栏：返回 + 标题
    ui.add_hot(Hot::StBack, 12.0, 12.0, 28.0, 28.0);
    let bh = ui.ham(Hot::StBack);
    if bh > 0.001 {
        p.fill_rrect(s, 12.0, 12.0, 28.0, 28.0, 8.0, mix(black(0.0), pal().hover(0.06), bh));
    }
    p.icon(s, &icons::CHEV_LEFT, 18.0, 18.0, 16.0, mix(pal().text2, pal().text, bh));
    let t_h2 = Ts::new(16.0, fw(650), 0.0).ls(0.2);
    p.text(s, 44.0, 16.65, "设置", &t_h2, pal().text);

    // 标签页
    let t_tab = Ts::new(12.5, W_SEMI, 0.0);
    let tabs = [("常规设置", StTab::General), ("关于", StTab::About)];
    let mut tx = 16.0f32;
    for (label, tab) in tabs {
        let tw = p.text_width(&t_tab, label);
        let bw = tw + 24.0;
        let active = st.tab == tab;
        ui.add_hot(Hot::StTab(tab), tx, 50.0, bw, 30.0);
        let hv = if active { 0.0 } else { ui.ham(Hot::StTab(tab)) };
        if active {
            p.fill_rrect(s, tx, 50.0, bw, 30.0, 8.0, pal().accent_soft);
        } else if hv > 0.001 {
            p.fill_rrect(s, tx, 50.0, bw, 30.0, 8.0, mix(black(0.0), pal().hover(0.05), hv));
        }
        let th = p.text_height(&t_tab);
        let col = if active { pal().accent_text } else { mix(pal().text2, pal().text, hv) };
        p.text(s, tx + 12.0, 50.0 + (30.0 - th) / 2.0 + 1.0, label, &t_tab, col);
        tx += bw + 4.0;
    }
}

fn draw_radio(p: &Painter, s: &DrawingSession, x: f32, y: f32, checked: bool) {
    // 15×15 单选圆（Chrome accent-color 风格）
    let cx = x + 7.5;
    let cy = y + 7.5;
    if checked {
        p.fill_ellipse(s, cx, cy, 7.25, 7.25, pal().surface);
        p.stroke_circle(s, cx, cy, 6.75, pal().accent, 1.5);
        p.fill_ellipse(s, cx, cy, 3.75, 3.75, pal().accent);
    } else {
        p.fill_ellipse(s, cx, cy, 6.9, 6.9, pal().surface);
        p.stroke_circle(s, cx, cy, 6.4, pal().radio_off, 1.25);
    }
}

// ---------------------------------------------------------------------------
// 常规设置：左列（天气位置 + 指定城市）
// ---------------------------------------------------------------------------

fn draw_weather(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, col_w: f32) {
    let t_label = Ts::new(11.5, W_NORMAL, 0.0).ls(0.4);
    let lw = p.text(s, 0.0, LABEL_TOP, "天气位置", &t_label, pal().text3);

    // 问号：悬停显示天气来源与定位说明
    let hx = lw + 4.0;
    let hy = LABEL_TOP + 0.5;
    ui.add_hot(Hot::Help, hx, hy, 14.0, 14.0);
    let hh = if matches!(ui.hover, Some(Hot::Help)) { 1.0 } else { ui.ham(Hot::Help) };
    p.fill_ellipse(
        s,
        hx + 7.0,
        hy + 7.0,
        7.0,
        7.0,
        mix(pal().hover(0.08), pal().accent, hh),
    );
    let t_q = Ts::new(10.0, W_BOLD, 0.0);
    let qw = p.text_width(&t_q, "?");
    let qh = p.text_height(&t_q);
    p.text(
        s,
        hx + 7.0 - qw / 2.0 - 0.2,
        hy + 7.0 - qh / 2.0,
        "?",
        &t_q,
        mix(pal().text2, WHITE, hh),
    );

    // 两个选项并排一行（等宽）
    let cw = (col_w - OPT_GAP) / 2.0;
    let t_opt_t = Ts::new(12.5, W_SEMI, 0.0);
    let t_opt_d = Ts::new(11.0, W_NORMAL, 0.0);
    let auto_desc = if st.geo_failed { "定位失败，已用北京" } else { "使用当前位置（默认）" };
    let opts = [
        (WxMode::Auto, "自动定位", auto_desc),
        (WxMode::City, "指定城市", "手动选择固定城市"),
    ];
    for (i, (mode, title, desc)) in opts.iter().enumerate() {
        let x = i as f32 * (cw + OPT_GAP);
        let y = OPTS_TOP;
        let checked = st.mode == *mode;
        ui.add_hot(Hot::Opt(*mode), x, y, cw, OPT_H);
        if checked {
            p.fill_rrect(s, x, y, cw, OPT_H, 10.0, pal().opt_sel_bg);
            p.inset_border(s, x, y, cw, OPT_H, 10.0, pal().accent_border_strong, 1.5);
        } else {
            p.fill_rrect(s, x, y, cw, OPT_H, 10.0, pal().surface);
            p.inset_border(s, x, y, cw, OPT_H, 10.0, pal().line(0.06), 1.0);
        }
        draw_radio(p, s, x + 10.0, y + 10.0, checked);
        p.text(s, x + 32.0, y + 9.0, title, &t_opt_t, pal().text);
        p.text_trim(s, x + 32.0, y + 28.0, cw - 38.0, desc, &t_opt_d, pal().text3);
    }

    if st.mode == WxMode::City {
        draw_city_area(p, s, st, ui, col_w);
    }
    draw_provider_area(p, s, st, ui, col_w);
}

/// 天气数据源区：Open-Meteo / 和风 单选 + 和风凭据输入（仅本机保存）
fn draw_provider_area(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, col_w: f32) {
    let pt = prov_top(st);
    let t_label = Ts::new(11.5, W_NORMAL, 0.0).ls(0.4);
    p.text(s, 0.0, pt, "天气数据源", &t_label, pal().text3);

    let cw = (col_w - OPT_GAP) / 2.0;
    let t_opt_t = Ts::new(12.5, W_SEMI, 0.0);
    let t_opt_d = Ts::new(11.0, W_NORMAL, 0.0);
    let opts = [
        (0u8, "Open-Meteo", "免注册（备用 wttr.in）"),
        (1u8, "和风天气", "需专属 Host 与 Key"),
    ];
    let oy = pt + 22.0;
    for (i, (idx, title, desc)) in opts.iter().enumerate() {
        let x = i as f32 * (cw + OPT_GAP);
        let checked = st.wx_provider == *idx;
        ui.add_hot(Hot::WxProvider(*idx), x, oy, cw, OPT_H);
        if checked {
            p.fill_rrect(s, x, oy, cw, OPT_H, 10.0, pal().opt_sel_bg);
            p.inset_border(s, x, oy, cw, OPT_H, 10.0, pal().accent_border_strong, 1.5);
        } else {
            p.fill_rrect(s, x, oy, cw, OPT_H, 10.0, pal().surface);
            p.inset_border(s, x, oy, cw, OPT_H, 10.0, pal().line(0.06), 1.0);
        }
        draw_radio(p, s, x + 10.0, oy + 10.0, checked);
        p.text(s, x + 32.0, oy + 9.0, title, &t_opt_t, pal().text);
        p.text_trim(s, x + 32.0, oy + 28.0, cw - 38.0, desc, &t_opt_d, pal().text3);
    }

    if st.wx_provider != 1 {
        return;
    }
    let iy = oy + OPT_H + 10.0;
    draw_qw_input(p, s, st, ui, 0.0, iy, col_w, "API Host，如 abcd1234.qweatherapi.com", &st.qw_host.clone(), st.qw_focus == Some(0), Hot::QwHostInput);
    draw_qw_input(p, s, st, ui, 0.0, iy + 40.0, col_w, "API Key（仅保存在本机）", &st.qw_key.clone(), st.qw_focus == Some(1), Hot::QwKeyInput);
    let t_hint = Ts::new(10.5, W_NORMAL, 14.0);
    p.text_wrap(s, 0.0, iy + 86.0, col_w, "在和风控制台「设置-开发者信息」获取专属 API Host；Key 在项目详情中查看。留空则自动回退 Open-Meteo。", &t_hint, pal().text3, 14.0);
}

/// 设置页文本输入行（复用城市搜索框样式）。
fn draw_qw_input(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, bx: f32, by: f32, bw: f32, placeholder: &str, value: &str, focused: bool, hot: Hot) {
    let bh = 32.0f32;
    ui.add_hot(hot, bx, by, bw, bh);
    let idx = if matches!(hot, Hot::QwHostInput) { 2 } else { 3 };
    // 编辑框覆盖层用的是面板窗口客户区坐标：必须加上列表头/滚动/列偏移（hot_off），
    // 否则编辑框会弹在面板左上角而不是输入框处，点输入框要点很多次才能点中它。
    let (off_x, off_y) = ui.hot_off.get();
    ui.edit_rects[idx].set(Some((bx + off_x, by + off_y, bw, bh)));
    p.fill_rrect(s, bx, by, bw, bh, 8.0, pal().surface);
    if focused {
        p.stroke_rrect(s, bx - 1.0, by - 1.0, bw + 2.0, bh + 2.0, 9.0, pal().accent_ring, 2.0);
        p.stroke_rrect(s, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 7.5, pal().accent, 1.0);
    } else {
        p.inset_border(s, bx, by, bw, bh, 8.0, pal().line(0.10), 1.0);
    }
    let t_input = Ts::new(12.0, W_NORMAL, 0.0);
    let ih = p.text_height(&t_input);
    let iy = by + (bh - ih) / 2.0;
    if value.is_empty() {
        p.text_trim(s, bx + 11.0, iy, bw - 22.0, placeholder, &t_input, pal().placeholder);
    } else {
        p.text_trim(s, bx + 11.0, iy, bw - 22.0, value, &t_input, pal().text);
    }
    let _ = st;
}

fn draw_city_area(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, col_w: f32) {
    // 当前城市
    let t_cur = Ts::new(12.0, W_NORMAL, 0.0);
    let t_cur_b = Ts::new(12.0, W_SEMI, 0.0);
    let lw = p.text(s, 2.0, CITY_CUR_Y, "当前城市：", &t_cur, pal().text2);
    p.text(s, 2.0 + lw, CITY_CUR_Y, &st.city_name, &t_cur_b, pal().text);

    // 搜索框
    let (bx, by, bw, bh) = (0.0f32, CITY_SEARCH_Y, col_w, 32.0f32);
    ui.add_hot(Hot::StInput, bx, by, bw, bh);
    let (off_x, off_y) = ui.hot_off.get();
    ui.edit_rects[1].set(Some((bx + off_x, by + off_y, bw, bh)));
    p.fill_rrect(s, bx, by, bw, bh, 8.0, pal().surface);
    if st.focus {
        p.stroke_rrect(s, bx - 1.0, by - 1.0, bw + 2.0, bh + 2.0, 9.0, pal().accent_ring, 2.0);
        p.stroke_rrect(s, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 7.5, pal().accent, 1.0);
    } else {
        p.inset_border(s, bx, by, bw, bh, 8.0, pal().line(0.10), 1.0);
    }
    let t_input = Ts::new(12.0, W_NORMAL, 0.0);
    let ih = p.text_height(&t_input);
    let iy = by + (bh - ih) / 2.0;
    if st.query.is_empty() {
        let t_ph = Ts::new(12.0, W_NORMAL, 0.0);
        p.text_trim(s, bx + 11.0, iy, bw - 22.0, "搜索城市，如 上海 / 杭州 / 成都", &t_ph, pal().placeholder);
    } else {
        p.text(s, bx + 11.0, iy, &st.query, &t_input, pal().text);
    }

    // 快捷城市
    let t_chip = Ts::new(11.5, W_NORMAL, 0.0);
    let t_chip_b = Ts::new(11.5, W_SEMI, 0.0);
    let mut cx = 0.0f32;
    for (i, name) in st.chips.iter().enumerate() {
        let active = *name == st.city_name;
        let ts = if active { &t_chip_b } else { &t_chip };
        let tw = p.text_width(ts, name);
        let cw = tw + 18.0;
        ui.add_hot(Hot::StChip(i), cx, CITY_CHIPS_Y, cw, 23.5);
        let hv = if active { 0.0 } else { ui.ham(Hot::StChip(i)) };
        if active {
            p.fill_rrect(s, cx, CITY_CHIPS_Y, cw, 23.5, 6.0, pal().accent_soft);
        } else {
            p.fill_rrect(s, cx, CITY_CHIPS_Y, cw, 23.5, 6.0, mix(pal().chip_soft, pal().chip_soft_hover, hv));
        }
        let th = p.text_height(ts);
        p.text(
            s,
            cx + 9.0,
            CITY_CHIPS_Y + (23.5 - th) / 2.0 + 1.0,
            name,
            ts,
            if active { pal().accent_text } else { mix(pal().text2, pal().accent_text, hv) },
        );
        cx += cw + 6.0;
    }
}

fn draw_city_suggest(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, col_w: f32) {
    let Some(list) = &st.suggest else { return };
    let sx = 0.0f32;
    let sy = CITY_SEARCH_Y + 32.0 + 5.0;
    let sw = col_w;
    let item_h = 28.25f32;
    // 横版下搜索建议排成两列（最多 6 条 / 3 行），避免面板过度增高或需要滚动
    let two_col = ui.landscape && !list.is_empty();
    let visible = if two_col { list.len().min(6) } else { list.len() };
    let rows = if two_col { visible.div_ceil(2) } else { 0 };
    let sh = if two_col {
        8.0 + rows as f32 * item_h
    } else {
        8.0 + if list.is_empty() { 32.0 } else { item_h * list.len() as f32 }
    };
    ui.add_hot(Hot::SgBox, sx, sy, sw, sh);
    p.shadow_rrect(s, sx, sy, sw, sh, 10.0, 14.0, 8.0, pal().pop_shadow());
    p.fill_rrect(s, sx, sy, sw, sh, 10.0, pal().surface);
    p.inset_border(s, sx, sy, sw, sh, 10.0, pal().line(0.07), 1.0);
    if list.is_empty() {
        let t_empty = Ts::new(12.0, W_NORMAL, 0.0);
        let eh = p.text_height(&t_empty);
        p.text_center(
            s,
            sx + sw / 2.0,
            sy + 4.0 + (32.0 - eh) / 2.0,
            &format!("没有找到“{}”", st.query),
            &t_empty,
            pal().text3,
        );
    } else if two_col {
        let t_name = Ts::new(12.5, W_SEMI, 0.0);
        let t_sub = Ts::new(11.0, W_NORMAL, 0.0);
        let gap = 4.0f32;
        let cw = (sw - 8.0 - gap) / 2.0;
        for i in 0..visible {
            let it = &list[i];
            let col = i / rows;
            let row = i % rows;
            let ix = sx + 4.0 + col as f32 * (cw + gap);
            let iy = sy + 4.0 + row as f32 * item_h;
            ui.add_hot(Hot::SgItem(i), ix, iy, cw, item_h);
            let hv = ui.ham(Hot::SgItem(i));
            if hv > 0.001 {
                p.fill_rrect(s, ix, iy, cw, item_h, 6.0, mix(pal().surface, pal().surface_hover, hv));
            }
            let ny = iy + 6.0;
            let nw = p.text(s, ix + 8.0, ny, &it.name, &t_name, pal().text);
            let sub_x = ix + 8.0 + nw + 6.0;
            let sub_w = (ix + cw - 6.0) - sub_x;
            if sub_w > 0.0 && !it.sub.is_empty() {
                p.text_trim(s, sub_x, ny + 1.0, sub_w, &it.sub, &t_sub, pal().text3);
            }
        }
    } else {
        let t_name = Ts::new(12.5, W_SEMI, 0.0);
        let t_sub = Ts::new(11.0, W_NORMAL, 0.0);
        for (i, it) in list.iter().enumerate() {
            let iy = sy + 4.0 + i as f32 * item_h;
            ui.add_hot(Hot::SgItem(i), sx + 4.0, iy, sw - 8.0, item_h);
            let hv = ui.ham(Hot::SgItem(i));
            if hv > 0.001 {
                p.fill_rrect(s, sx + 4.0, iy, sw - 8.0, item_h, 6.0, mix(pal().surface, pal().surface_hover, hv));
            }
            let ny = iy + 6.0;
            let nw = p.text(s, sx + 12.0, ny, &it.name, &t_name, pal().text);
            let sub_x = sx + 12.0 + nw + 8.0;
            let sub_w = (sx + sw - 12.0) - sub_x;
            if sub_w > 0.0 && !it.sub.is_empty() {
                let sub_y = ny + 1.0;
                p.text_trim(s, sub_x, sub_y, sub_w, &it.sub, &t_sub, pal().text3);
            }
        }
    }
}

fn draw_help_bubble(p: &Painter, s: &DrawingSession, ui: &Ui) {
    let hh = if matches!(ui.hover, Some(Hot::Help)) { 1.0 } else { ui.ham(Hot::Help) };
    if hh <= 0.001 {
        return;
    }
    let t_label = Ts::new(11.5, W_NORMAL, 0.0).ls(0.4);
    let lw = p.text_width(&t_label, "天气位置");
    let hx = lw + 4.0;
    let hy = LABEL_TOP + 0.5;
    let t_pop = Ts::new(11.5, W_NORMAL, POP_LH);
    let th = wrap_h(p, HELP_TEXT, HELP_W - 22.0, &t_pop, POP_LH);
    let (bx, by, bw, bh) = (hx - 6.0, hy + 14.0 + 5.0, HELP_W, th + 18.0);
    // 气泡覆盖住下方卡片，悬停气泡本身保持问号状态
    ui.add_hot(Hot::Help, bx, hy + 14.0, bw, bh + 5.0);
    p.shadow_rrect(s, bx, by, bw, bh, 9.0, 12.0, 6.0, pal().pop_shadow());
    p.fill_rrect(s, bx, by, bw, bh, 9.0, pal().surface);
    p.inset_border(s, bx, by, bw, bh, 9.0, pal().line(0.07), 1.0);
    p.text_wrap(s, bx + 11.0, by + 9.0, HELP_W - 22.0, HELP_TEXT, &t_pop, pal().text2, POP_LH);
}

// ---------------------------------------------------------------------------
// 常规设置：通用（开机自启 / 外观 / 布局）
// ---------------------------------------------------------------------------

fn draw_general_label(p: &Painter, s: &DrawingSession, y: f32) {
    let t_label = Ts::new(11.5, W_NORMAL, 0.0).ls(0.4);
    p.text(s, 0.0, y, "通用", &t_label, pal().text3);
}

fn draw_general_cards(p: &Painter, s: &DrawingSession, st: &Settings, ui: &Ui, x0: f32, y0: f32, col_w: f32) {
    let t_opt_t = Ts::new(13.0, W_SEMI, 0.0);
    let t_desc = Ts::new(11.5, W_NORMAL, 0.0);
    let ch = card_h(ui);
    let gap = card_gap(ui);
    // 横版卡片更高，文本块整体下移居中
    let off = (ch - CARD_H) / 2.0;

    // 开机自动启动
    {
        let sy = y0;
        ui.add_hot(Hot::AutoStart, x0, sy, col_w, ch);
        let hv = ui.ham(Hot::AutoStart);
        p.fill_rrect(s, x0, sy, col_w, ch, 10.0, pal().surface);
        let border = if hv > 0.001 { mix(pal().line(0.06), pal().accent_text, hv * 0.6) } else { pal().line(0.06) };
        p.inset_border(s, x0, sy, col_w, ch, 10.0, border, 1.0);
        p.text(s, x0 + 14.0, sy + 10.5 + off, "开机自动启动", &t_opt_t, pal().text);
        p.text(s, x0 + 14.0, sy + 30.2 + off, "登录 Windows 后自动在托盘运行", &t_desc, pal().text3);
        // 开关轨道与滑块
        let (tw, th) = (40.0f32, 22.0f32);
        let tx = x0 + col_w - 14.0 - tw;
        let ty = sy + (ch - th) / 2.0;
        let on = st.auto_start;
        let track = if on { pal().accent } else { pal().toggle_off };
        p.fill_rrect(s, tx, ty, tw, th, 11.0, track);
        let kx = if on { tx + tw - 11.0 } else { tx + 11.0 };
        p.fill_ellipse(s, kx, ty + th / 2.0, 8.0, 8.0, WHITE);
    }

    // 显示托盘图标（凡日历默认隐藏；关闭时可随时打开找回）
    {
        let ty0 = y0 + ch + gap;
        ui.add_hot(Hot::TrayToggle, x0, ty0, col_w, ch);
        let hv = ui.ham(Hot::TrayToggle);
        p.fill_rrect(s, x0, ty0, col_w, ch, 10.0, pal().surface);
        let border = if hv > 0.001 { mix(pal().line(0.06), pal().accent_text, hv * 0.6) } else { pal().line(0.06) };
        p.inset_border(s, x0, ty0, col_w, ch, 10.0, border, 1.0);
        p.text(s, x0 + 14.0, ty0 + 10.5 + off, "显示托盘图标", &t_opt_t, pal().text);
        p.text(s, x0 + 14.0, ty0 + 30.2 + off, "关闭后仍可右键任务栏时钟退出", &t_desc, pal().text3);
        let (tw, th) = (40.0f32, 22.0f32);
        let tx = x0 + col_w - 14.0 - tw;
        let ty = ty0 + (ch - th) / 2.0;
        let on = st.tray_icon;
        let track = if on { pal().accent } else { pal().toggle_off };
        p.fill_rrect(s, tx, ty, tw, th, 11.0, track);
        let kx = if on { tx + tw - 11.0 } else { tx + 11.0 };
        p.fill_ellipse(s, kx, ty + th / 2.0, 8.0, 8.0, WHITE);
    }

    // 外观：跟随系统 / 浅色 / 深色
    {
        let ay = y0 + (ch + gap) * 2.0;
        p.fill_rrect(s, x0, ay, col_w, ch, 10.0, pal().surface);
        p.inset_border(s, x0, ay, col_w, ch, 10.0, pal().line(0.06), 1.0);
        p.text(s, x0 + 14.0, ay + 10.5 + off, "外观", &t_opt_t, pal().text);
        let t_desc_str = match ui.theme {
            1 => "始终使用浅色外观",
            2 => "始终使用深色外观",
            _ => "自动跟随 Windows 深浅色",
        };
        p.text(s, x0 + 14.0, ay + 30.2 + off, t_desc_str, &t_desc, pal().text3);
        draw_seg(p, s, ui, x0 + col_w - 10.0 - seg_total(), ay + (ch - 26.0) / 2.0, ["自动", "浅色", "深色"], ui.theme, |i| Hot::Theme(i));
    }

    // 布局：自动 / 竖版 / 左右（第二行展示当前说明，自动换行）
    {
        let ly = y0 + (ch + gap) * 3.0;
        let lh = layout_card_h(p, ui, col_w);
        let lp = layout_pad_top(ui);
        p.fill_rrect(s, x0, ly, col_w, lh, 10.0, pal().surface);
        p.inset_border(s, x0, ly, col_w, lh, 10.0, pal().line(0.06), 1.0);
        p.text(s, x0 + 14.0, ly + lp + (26.0 - p.text_height(&t_opt_t)) / 2.0, "布局", &t_opt_t, pal().text);
        draw_seg(p, s, ui, x0 + col_w - 10.0 - seg_total(), ly + lp, ["自动", "竖版", "左右"], ui.layout, |i| Hot::Layout(i));
        let d = layout_desc(ui, ui.layout);
        let t_ld = Ts::new(11.5, W_NORMAL, 16.1);
        p.text_wrap(s, x0 + 14.0, ly + lp + 26.0 + 8.0, col_w - 28.0, &d, &t_ld, pal().text3, 16.1);
    }
}

fn seg_total() -> f32 {
    46.0 * 3.0 + 4.0 * 2.0
}

/// 三段式选择器（自动 / 浅色 / 深色 与 自动 / 竖版 / 左右 共用）。
fn draw_seg(
    p: &Painter,
    s: &DrawingSession,
    ui: &Ui,
    sx: f32,
    sy: f32,
    labels: [&str; 3],
    current: u8,
    hot: impl Fn(u8) -> Hot,
) {
    let (seg_w, seg_h, gp) = (46.0f32, 26.0f32, 4.0f32);
    for (i, label) in labels.iter().enumerate() {
        let idx = i as u8;
        let x = sx + i as f32 * (seg_w + gp);
        let h = hot(idx);
        ui.add_hot(h, x, sy, seg_w, seg_h);
        let active = current == idx;
        let hv = if active { 0.0 } else { ui.ham(h) };
        if active {
            p.fill_rrect(s, x, sy, seg_w, seg_h, 7.0, pal().accent);
        } else {
            p.fill_rrect(s, x, sy, seg_w, seg_h, 7.0, mix(pal().chip_soft, pal().chip_soft_hover, hv));
        }
        let ts = Ts::new(11.5, if active { W_SEMI } else { W_NORMAL }, 0.0);
        let tw = p.text_width(&ts, label);
        let th = p.text_height(&ts);
        let col = if active { WHITE } else { mix(pal().text2, pal().text, hv) };
        p.text(s, x + (seg_w - tw) / 2.0, sy + (seg_h - th) / 2.0, label, &ts, col);
    }
}

// ---------------------------------------------------------------------------
// 关于页
// ---------------------------------------------------------------------------

fn draw_about_left(p: &Painter, s: &DrawingSession, col_w: f32, foot_y: f32) {
    let cx = col_w / 2.0;
    // Hero：Logo + 名称 + 版本
    let lx = cx - 28.0;
    let ly = 22.0;
    p.shadow_rrect(s, lx, ly, 56.0, 56.0, 15.0, 10.0, 7.0, rgba(0, 103, 192, 0.5));
    p.fill_rrect_linear(s, lx, ly, 56.0, 56.0, 15.0, 135.0, &[(0.0, pal().about_logo_a), (1.0, pal().about_logo_b)]);
    let t_logo = Ts::new(27.0, W_BOLD, 0.0).fam("STKaiti");
    let lw = p.text_width(&t_logo, "凡");
    let lh = p.text_height(&t_logo);
    p.text(s, lx + (56.0 - lw) / 2.0 - 0.5, ly + (56.0 - lh) / 2.0 - 2.5, "凡", &t_logo, WHITE);

    let t_name = Ts::new(17.0, W_BOLD, 0.0).ls(1.5);
    p.text_center(s, cx, 88.5, "凡日历", &t_name, pal().text);
    let t_ver = Ts::new(11.5, W_NORMAL, 0.0);
    let ver_text = format!("版本 {}", env!("CARGO_PKG_VERSION"));
    p.text_center(s, cx, 114.3, &ver_text, &t_ver, pal().text3);

    // 简介（两行居中）
    let t_desc = Ts::new(12.0, W_NORMAL, 21.0);
    p.text_center(s, cx, 152.1, "一款轻量的 Windows 桌面日历小工具，", &t_desc, pal().text2);
    p.text_center(s, cx, 173.1, "集月历、农历节气、法定节假日、黄历与天气于一体。", &t_desc, pal().text2);

    // 底部版权说明
    let t_foot = Ts::new(11.0, W_NORMAL, 0.0);
    p.text_center(s, cx, foot_y, "界面与图标为本项目原创 · 以 MIT 协议开源", &t_foot, pal().text3);
}

fn draw_about_right(p: &Painter, s: &DrawingSession, ui: &Ui, col_w: f32, list_y: f32, repo_y: f32) {
    // 信息列表
    p.fill_rrect(s, 0.0, list_y, col_w, 178.0, 10.0, pal().surface);
    p.inset_border(s, 0.0, list_y, col_w, 178.0, 10.0, pal().line(0.06), 1.0);
    let ver_v = format!("v{}", env!("CARGO_PKG_VERSION"));
    let rows = [
        ("版本号", ver_v.as_str()),
        ("农历 / 节气 / 黄历", "tyme4rs 1.5"),
        ("天气与城市搜索", "Open-Meteo"),
        ("节假日数据", "国务院办公厅 2026 / 2027 年通知"),
    ];
    let t_row = Ts::new(12.0, W_NORMAL, 0.0);
    let t_row_b = Ts::new(12.0, W_SEMI, 0.0);
    let mut ry = list_y + 2.0;
    for (k, v) in rows.iter() {
        let h = 35.0;
        let ty = ry + 9.75;
        p.text(s, 12.0, ty, k, &t_row, pal().text2);
        p.text_right(s, col_w - 12.0, ty, v, &t_row_b, pal().text);
        p.fill_rect(s, 12.0, ry + h - 1.0, col_w - 24.0, 1.0, pal().line(0.05));
        ry += h;
    }
    // 末行：软件更新（检查状态 / 「立即更新」按钮 / 失败重试）
    draw_update_row(p, s, ui, ry, 36.0, col_w);

    // 项目主页卡片：点击用默认浏览器打开仓库（完整版 / 商店版统一入口）
    draw_repo_card(p, s, ui, repo_y, col_w);
}

/// 关于页信息列表的「软件更新」行：
/// 平时显示状态（已是最新版本 / 下载中 / 检查失败可重试），新版本就绪后显示「立即更新」按钮。
#[cfg(not(feature = "store"))]
fn draw_update_row(p: &Painter, s: &DrawingSession, ui: &Ui, y: f32, h: f32, w: f32) {
    let t_row = Ts::new(12.0, W_NORMAL, 0.0);
    let ty = y + 9.75;
    let right = w - 12.0;
    p.text(s, 12.0, ty, "软件更新", &t_row, pal().text2);
    match &ui.update {
        UpdateUi::Idle => {}
        UpdateUi::Checking => {
            let t = Ts::new(11.5, W_NORMAL, 0.0);
            p.text_right(s, right, ty + 0.3, "正在检查…", &t, pal().text3);
        }
        UpdateUi::UpToDate => {
            let t = Ts::new(11.5, W_NORMAL, 0.0);
            let label = "已是最新版本";
            let tw = p.text_width(&t, label);
            ui.add_hot(Hot::UpdateAction, right - tw - 8.0, y, tw + 12.0, h);
            let hv = ui.ham(Hot::UpdateAction);
            p.text_right(s, right, ty + 0.3, label, &t, mix(pal().text2, pal().accent_text, hv));
        }
        UpdateUi::Downloading { version } => {
            let t = Ts::new(11.5, W_NORMAL, 0.0);
            let label = format!("发现 v{version} · 下载中…");
            p.text_right(s, right, ty + 0.3, &label, &t, pal().text2);
        }
        UpdateUi::Ready { version, .. } => {
            let (pw, ph) = (72.0f32, 24.0f32);
            let px = right - pw;
            let py = y + (h - ph) / 2.0;
            ui.add_hot(Hot::UpdateAction, px, py, pw, ph);
            let hv = ui.ham(Hot::UpdateAction);
            p.fill_rrect(s, px, py, pw, ph, ph / 2.0, mix(pal().accent, pal().accent_hover, hv));
            let tp = Ts::new(11.5, W_SEMI, 0.0);
            let label = "立即更新";
            let tw = p.text_width(&tp, label);
            let th = p.text_height(&tp);
            p.text(s, px + (pw - tw) / 2.0, py + (ph - th) / 2.0, label, &tp, WHITE);
            let tv = Ts::new(11.0, W_NORMAL, 0.0);
            let vlabel = format!("发现 v{version}");
            let vw = p.text_width(&tv, &vlabel);
            let vx = px - 8.0 - vw;
            if vx > 82.0 {
                p.text(s, vx, ty + 0.5, &vlabel, &tv, pal().text2);
            }
        }
        UpdateUi::Failed { .. } => {
            let t = Ts::new(11.5, W_NORMAL, 0.0);
            let label = "检查失败，点击重试";
            let tw = p.text_width(&t, label);
            ui.add_hot(Hot::UpdateAction, right - tw - 8.0, y, tw + 12.0, h);
            let hv = ui.ham(Hot::UpdateAction);
            p.text_right(s, right, ty + 0.3, label, &t, mix(pal().text3, pal().accent_text, hv));
        }
    }
}

#[cfg(feature = "store")]
fn draw_update_row(p: &Painter, s: &DrawingSession, _ui: &Ui, y: f32, h: f32, w: f32) {
    let _ = h;
    let t = Ts::new(12.0, W_NORMAL, 0.0);
    p.text(s, 12.0, y + 9.75, "软件更新", &t, pal().text2);
    let t2 = Ts::new(11.5, W_NORMAL, 0.0);
    p.text_right(s, w - 12.0, y + 10.05, "由 Microsoft Store 自动更新", &t2, pal().text2);
}

/// 关于页底部的「项目主页」卡片；整卡可点击，跳转仓库，赞助二维码只展示在仓库 README 中。
fn draw_repo_card(p: &Painter, s: &DrawingSession, ui: &Ui, y: f32, w: f32) {
    let h = 154.0f32;
    ui.add_hot(Hot::RepoLink, 0.0, y, w, h);
    let hv = ui.ham(Hot::RepoLink);

    let bg = mix(pal().surface, pal().surface_hover, hv);
    let border = mix(pal().line(0.06), pal().accent_text, hv * 0.7);
    p.fill_rrect(s, 0.0, y, w, h, 10.0, bg);
    p.inset_border(s, 0.0, y, w, h, 10.0, border, 1.0);

    let t_title = Ts::new(13.0, W_SEMI, 0.0).ls(0.3);
    p.text(s, 12.0, y + 16.0, "项目主页", &t_title, pal().text);

    let t_sub = Ts::new(11.5, W_NORMAL, 18.0);
    p.text(s, 12.0, y + 47.0, "凡日历已开源在 GitHub", &t_sub, pal().text2);
    p.text(s, 12.0, y + 65.0, "欢迎 Star、反馈问题；仓库内有赞助二维码", &t_sub, pal().text2);

    let t_note = Ts::new(10.5, W_NORMAL, 0.0);
    p.text(s, 12.0, y + 110.0, "纯自愿 · 不影响任何功能 · 使用默认浏览器打开", &t_note, pal().text3);

    // 右上角胶囊按钮「打开 GitHub ↗」：hover 时由浅蓝底蓝字过渡为强调色底白字
    let (pw, ph) = (92.0f32, 28.0f32);
    let px = w - 12.0 - pw;
    let py = y + 10.0;
    let pill_bg = mix(pal().accent_soft, pal().accent, hv);
    let pill_fg = mix(pal().accent_text, WHITE, hv);
    p.fill_rrect(s, px, py, pw, ph, ph / 2.0, pill_bg);

    let t_pill = Ts::new(11.5, W_SEMI, 0.0);
    let label = "打开 GitHub";
    let tw = p.text_width(&t_pill, label);
    let arrow = 8.0f32;
    let gap = 4.0f32;
    let total = tw + gap + arrow;
    let tx = px + (pw - total) / 2.0;
    let th = p.text_height(&t_pill);
    p.text(s, tx, py + (ph - th) / 2.0, label, &t_pill, pill_fg);
    let ax = tx + tw + gap;
    let ay = py + (ph - arrow) / 2.0;
    p.polyline(s, &[Vector2::new(ax, ay + arrow), Vector2::new(ax + arrow, ay)], pill_fg, 1.3);
    p.polyline(
        s,
        &[
            Vector2::new(ax + 2.8, ay),
            Vector2::new(ax + arrow, ay),
            Vector2::new(ax + arrow, ay + 5.2),
        ],
        pill_fg,
        1.3,
    );
}
