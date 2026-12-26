#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

use windows_canvas::{GpuDevice, Matrix3x2};
use windows_window::{Window, run_with};

use zhishi_calendar::api;
use zhishi_calendar::calendar::Date;
use zhishi_calendar::gfx::Painter;
use zhishi_calendar::holiday::{self, HolidayData};
use zhishi_calendar::interact::{Act, Hot};
use zhishi_calendar::store;
use zhishi_calendar::theme;
use zhishi_calendar::ui::{Ui, WxView};
use zhishi_calendar::ui_settings::{SgItem, WxMode};
use zhishi_calendar::ui_wx::WxTab;
use zhishi_calendar::update::{self, UpdateEvent, UpdateUi};
use zhishi_calendar::wx::WxData;

const W: i32 = 372;
const H: i32 = 668;
const WM_APP_TICK: u32 = 0x8001;
const WM_APP_NET: u32 = 0x8002;

/// 后台网络任务完成后唤醒界面线程。
static APP_HWND: AtomicIsize = AtomicIsize::new(0);
/// 单实例唤醒消息（避免在消息回调里借用 App 状态）。
static SHOW_MSG: AtomicU32 = AtomicU32::new(0);
/// 任务栏时钟点击后通知主窗口切换面板显隐（由时钟 DLL 发送）。
const TOGGLE_MSG: u32 = 0x8006;
/// 任务栏时钟右键后通知主窗口弹出菜单（由时钟 DLL 发送）。
const CLOCK_MENU_MSG: u32 = 0x8008;
/// 外部请求正常退出（安装包 / 更新助手通过 `zhishi-calendar.exe --exit` 触发）。
const WM_APP_EXIT: u32 = 0x8009;

/// 任务栏时钟屏幕热区 (left, top, right, bottom)，每 3 秒刷新；用于低级鼠标钩子拦截时钟点击。
static CLOCK_RECT: [AtomicI32; 4] = [
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
];
/// 当前任务栏时钟窗口句柄（仅记录，热区已经缓存到 CLOCK_RECT）。
static CLOCK_HWND: AtomicIsize = AtomicIsize::new(0);
/// 低级鼠标钩子：记录左/右键按下是否发生在时钟热区内。
static LL_LEFT: AtomicU32 = AtomicU32::new(0);
static LL_RIGHT: AtomicU32 = AtomicU32::new(0);
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);
/// 右键菜单正打开（TrackPopupMenu 嵌套消息循环期间）：低级鼠标钩子一律放行，避免吞掉菜单内点击
static MENU_OPEN: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
struct MsllHookStruct {
    pt: Point,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

type ClockInstallFn = unsafe extern "system" fn() -> isize;
type ClockUninstallFn = unsafe extern "system" fn(isize);
type ClockDetachFn = unsafe extern "system" fn();

fn wake_ui() {
    let h = APP_HWND.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as *mut c_void, WM_APP_NET, 0, 0) };
    }
}

enum NetMsg {
    Wx {
        seq: u64,
        city: api::City,
        res: Result<WxData, String>,
    },
    Search {
        seq: u64,
        q: String,
        res: Result<Vec<SgItem>, String>,
    },
    Located {
        seq: u64,
        res: Result<api::City, String>,
    },
    Update(UpdateEvent),
    /// 在线节假日拉取结果（成功时写缓存并刷新界面）
    Holiday(Result<HolidayData, String>),
}
const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

const WM_SETCURSOR: u32 = 0x0020;
const WM_TIMER: u32 = 0x0113;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSELEAVE: u32 = 0x02A3;

const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;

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

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct TrackMouseEventArg {
    cb_size: u32,
    flags: u32,
    hwnd_track: *mut c_void,
    hover_time: u32,
}

const TME_LEAVE: u32 = 0x0000_0002;

#[link(name = "user32")]
unsafe extern "system" {
    fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn GetLocalTime(st: *mut SystemTime);
    fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
    fn GetDpiForSystem() -> u32;
    fn SetWindowPos(
        hwnd: *mut c_void,
        insert_after: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn GetCursorPos(pt: *mut Point) -> i32;
    fn WindowFromPoint(pt: Point) -> *mut c_void;
    fn GetCurrentProcessId() -> u32;
    fn GetWindowRect(hwnd: *mut c_void, rect: *mut WinRect) -> i32;
    fn SetCapture(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseCapture() -> i32;
    fn TrackMouseEvent(tme: *mut TrackMouseEventArg) -> i32;
    fn SetCursor(cur: *mut c_void) -> *mut c_void;
    fn LoadCursorW(hinstance: *mut c_void, name: *const u16) -> *mut c_void;
    fn SetTimer(hwnd: *mut c_void, id: usize, elapse: u32, func: *mut c_void) -> usize;
    fn KillTimer(hwnd: *mut c_void, id: usize) -> i32;
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    fn SetFocus(hwnd: *mut c_void) -> *mut c_void;
    fn CreateCaret(hwnd: *mut c_void, bmp: *mut c_void, w: u32, h: u32) -> i32;
    fn SetCaretPos(x: i32, y: i32) -> i32;
    fn ShowCaret(hwnd: *mut c_void) -> i32;
    fn HideCaret(hwnd: *mut c_void) -> i32;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, winini: u32) -> i32;
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(menu: *mut c_void, flags: u32, x: i32, y: i32, reserved: i32, hwnd: *mut c_void, rect: *const c_void) -> i32;
    fn DestroyMenu(menu: *mut c_void) -> i32;
    fn LoadImageW(hinst: *mut c_void, name: *const u16, ty: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
    fn LoadIconW(hinst: *mut c_void, name: *const u16) -> *mut c_void;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn FindWindowExW(parent: *mut c_void, after: *mut c_void, class: *const u16, title: *const u16) -> *mut c_void;
    fn GetPropW(hwnd: *mut c_void, name: *const u16) -> *mut c_void;
    fn RemovePropW(hwnd: *mut c_void, name: *const u16) -> *mut c_void;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, attach: i32) -> i32;
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn EnumChildWindows(hwnd: *mut c_void, cb: usize, lparam: isize) -> i32;
    fn GetClassNameW(hwnd: *mut c_void, buf: *mut u16, n: i32) -> i32;
    fn SetWindowsHookExW(idhook: i32, proc: usize, hmod: *mut c_void, tid: u32) -> isize;
    fn UnhookWindowsHookEx(hhk: isize) -> i32;
    fn CallNextHookEx(hhk: isize, ncode: i32, wparam: usize, lparam: isize) -> isize;
    fn CreateWindowExW(ex: u32, cls: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: *mut c_void, menu: usize, hinst: *mut c_void, param: *mut c_void) -> *mut c_void;
    fn GetWindowTextW(hwnd: *mut c_void, buf: *mut u16, max: i32) -> i32;
    fn SetWindowTextW(hwnd: *mut c_void, text: *const u16) -> i32;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetParent(hwnd: *mut c_void) -> *mut c_void;
    fn CallWindowProcW(orig: *mut c_void, hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: *mut c_void, idx: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: *mut c_void, idx: i32, val: isize) -> isize;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, out: u32, clip: u32, quality: u32, family: u32, face: *const u16) -> *mut c_void;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetBkColor(hdc: *mut c_void, color: u32) -> u32;
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn DeleteObject(obj: *mut c_void) -> i32;
}

// ---------------------------------------------------------------------------
// 系统编辑框覆盖层：自绘输入框无法让输入法候选窗跟随（TSF 只认真实编辑控件），
// 因此在点击输入框时于其位置弹出一个透明的标准 EDIT 控件承载输入，
// 内容变化实时回传到自绘状态。参考优效日历的 edit + TSF 方案。
// ---------------------------------------------------------------------------

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const ES_AUTOHSCROLL: u32 = 0x0080;
const SW_HIDE_CONST: i32 = 0;
const WM_COMMAND: u32 = 0x0111;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_SETFONT: u32 = 0x0030;
const EN_CHANGE: u32 = 0x0300;
const BN_CLICKED: u32 = 0;
const WM_APP_EDIT_CLOSE: u32 = 0x8010;

static EDIT_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static EDIT_SHOWN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static EDIT_ORIG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static EDIT_KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static EDIT_FONT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn edit_subclass(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize {
    // Esc：通知父窗口收起并同步失焦状态
    if msg == 0x0100 /*WM_KEYDOWN*/ && wp == 0x1B {
        let parent = GetParent(hwnd);
        SendMessageW(parent, WM_APP_EDIT_CLOSE, 0, 0);
        return 0;
    }
    CallWindowProcW(EDIT_ORIG.load(Ordering::Relaxed) as *mut c_void, hwnd, msg, wp, lp)
}

/// 在面板逻辑矩形处显示系统编辑框。
unsafe fn show_overlay_edit(parent: *mut c_void, kind: u8, rect: (f32, f32, f32, f32), text: &str, scale: f32) {
    let (x, y, w, h) = (
        (rect.0 * scale).round() as i32,
        (rect.1 * scale).round() as i32,
        (rect.2 * scale).round() as i32,
        (rect.3 * scale).round() as i32,
    );
    let cls = wide16("EDIT");
    let mut e = EDIT_HWND.load(Ordering::Relaxed);
    if e == 0 {
        let hinst = GetModuleHandleW(std::ptr::null());
        let font_h = (13.0 * scale).round() as i32;
        let face = wide16("Microsoft YaHei UI");
        let font = CreateFontW(-font_h, 0, 0, 0, 400, 0, 0, 0, 134 /*GB2312_CHARSET*/, 0, 0, 5, 0x20 /*FF_DONTCARE*/, face.as_ptr());
        EDIT_FONT.store(font as isize, Ordering::Relaxed);
        e = CreateWindowExW(
            0x200 /*WS_EX_CLIENTEDGE 关闭用 0*/ & 0,
            cls.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL,
            x, y, w, h,
            parent, 0, hinst, std::ptr::null_mut(),
        ) as isize;
        if e == 0 {
            return;
        }
        let orig = SetWindowLongPtrW(e as *mut c_void, -4 /*GWLP_WNDPROC*/, edit_subclass as usize as isize);
        EDIT_ORIG.store(orig, Ordering::Relaxed);
        EDIT_HWND.store(e, Ordering::Relaxed);
        if font != std::ptr::null_mut() {
            SendMessageW(e as *mut c_void, WM_SETFONT, font as usize, 1);
        }
    }
    let eh = e as *mut c_void;
    EDIT_KIND.store(kind, Ordering::Relaxed);
    EDIT_SHOWN.store(1, Ordering::Relaxed);
    let t = wide16(text);
    SetWindowTextW(eh, t.as_ptr());
    SetWindowPos(eh, std::ptr::null_mut(), x, y, w, h, 0x0040 /*SWP_SHOWWINDOW*/);
    SetFocus(eh);
}

fn hide_overlay_edit() {
    let e = EDIT_HWND.load(Ordering::Relaxed);
    if e != 0 {
        EDIT_SHOWN.store(0, Ordering::Relaxed);
        unsafe { ShowWindow(e as *mut c_void, SW_HIDE_CONST) };
    }
}

/// ColorF(0..1) → COLORREF。
fn colorref(c: windows_canvas::ColorF) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    q(c.r) | (q(c.g) << 8) | (q(c.b) << 16)
}

#[repr(C)]
struct ImeCandidateForm {
    dw_index: u32,
    pt_x: i32,
    pt_y: i32,
    dw_style: u32,
    rc: [i32; 4],
}

#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmGetContext(hwnd: *mut c_void) -> *mut c_void;
    fn ImmReleaseContext(hwnd: *mut c_void, ctx: *mut c_void) -> i32;
    fn ImmSetCandidateWindow(ctx: *mut c_void, form: *const ImeCandidateForm) -> i32;
}

/// 把输入法候选窗强制放到当前输入光标处（自绘窗口没有真实文本流，必须显式设置）。
unsafe fn set_ime_caret_pos(hwnd: *mut c_void, x: i32, y: i32) {
    let ctx = ImmGetContext(hwnd);
    if ctx.is_null() {
        return;
    }
    const CFS_FORCE_POSITION: u32 = 0x20;
    let form = ImeCandidateForm {
        dw_index: 0,
        pt_x: x,
        pt_y: y,
        dw_style: CFS_FORCE_POSITION,
        rc: [0; 4],
    };
    ImmSetCandidateWindow(ctx, &form);
    ImmReleaseContext(hwnd, ctx);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(msg: u32, data: *mut NotifyIconData) -> i32;
    fn ShellExecuteW(
        hwnd: *mut c_void,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: *mut c_void, attr: u32, pv: *const c_void, cb: u32) -> i32;
}

const IDC_ARROW: *const u16 = 32512 as *const u16;
const IDC_IBEAM: *const u16 = 32513 as *const u16;
const IDC_SIZEALL: *const u16 = 32646 as *const u16;
const IDC_HAND: *const u16 = 32649 as *const u16;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn SetProcessWorkingSetSize(h: *mut c_void, min: usize, max: usize) -> i32;
    fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> *mut c_void;
    fn GetLastError() -> u32;
    fn SetLastError(err: u32);
    fn GetCurrentThreadId() -> u32;
    fn LoadLibraryW(path: *const u16) -> *mut c_void;
    fn GetProcAddress(hmod: *mut c_void, name: *const u8) -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

#[repr(C)]
struct NotifyIconData {
    cb_size: u32,
    hwnd: *mut c_void,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: *mut c_void,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: [u8; 16],
    h_balloon_icon: *mut c_void,
}

const WM_APP_TRAY: u32 = 0x8003;
const WM_ACTIVATE: u32 = 0x0006;
const WM_CLOSE: u32 = 0x0010;
const WM_NULL: u32 = 0x0000;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIS_HIDDEN: u32 = 0x01;
const NIS_SHAREDICON: u32 = 0x02;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const HWND_TOPMOST: *mut c_void = -1isize as *mut c_void;

fn wide16(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_tip(dst: &mut [u16; 128], s: &str) {
    for (i, c) in s.encode_utf16().take(dst.len() - 1).enumerate() {
        dst[i] = c;
    }
}

/// 把内嵌 ico 落到本地文件并加载为托盘图标。
fn load_tray_icon() -> *mut c_void {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ZhishiCalendar");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.ico");
    let _ = std::fs::write(&path, include_bytes!("../assets/icon.ico"));
    let pw = wide16(&path.to_string_lossy());
    unsafe {
        let sm = GetSystemMetrics(49); // SM_CXSMICON
        let h = LoadImageW(std::ptr::null_mut(), pw.as_ptr(), 1 /*IMAGE_ICON*/, sm.max(16), sm.max(16), 0x10 /*LR_LOADFROMFILE*/);
        if !h.is_null() {
            return h;
        }
        LoadIconW(std::ptr::null_mut(), 32512 as *const u16)
    }
}

fn add_tray_icon(hwnd: *mut c_void, visible: bool) {
    let hicon = load_tray_icon();
    let mut nid: NotifyIconData = unsafe { std::mem::zeroed() };
    nid.cb_size = std::mem::size_of::<NotifyIconData>() as u32;
    nid.hwnd = hwnd;
    nid.u_id = 1;
    nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_STATE;
    nid.u_callback_message = WM_APP_TRAY;
    nid.h_icon = hicon;
    set_tip(&mut nid.sz_tip, concat!("凡日历 v", env!("CARGO_PKG_VERSION")));
    // 凡日历默认隐藏托盘图标（NIS_HIDDEN）：交互走任务栏时钟的左键/右键；
    // 设置页「显示托盘图标」开关可随时找回。
    nid.dw_state = if visible { NIS_SHAREDICON } else { NIS_HIDDEN | NIS_SHAREDICON };
    nid.dw_state_mask = NIS_HIDDEN | NIS_SHAREDICON;
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &mut nid);
    }
}

/// 运行时切换托盘图标显隐（设置页开关触发）。
fn set_tray_visible(hwnd: *mut c_void, visible: bool) {
    let mut nid: NotifyIconData = unsafe { std::mem::zeroed() };
    nid.cb_size = std::mem::size_of::<NotifyIconData>() as u32;
    nid.hwnd = hwnd;
    nid.u_id = 1;
    nid.u_flags = NIF_STATE;
    nid.dw_state = if visible { NIS_SHAREDICON } else { NIS_HIDDEN | NIS_SHAREDICON };
    nid.dw_state_mask = NIS_HIDDEN | NIS_SHAREDICON;
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &mut nid);
    }
}

fn remove_tray_icon(hwnd: *mut c_void) {
    let mut nid: NotifyIconData = unsafe { std::mem::zeroed() };
    nid.cb_size = std::mem::size_of::<NotifyIconData>() as u32;
    nid.hwnd = hwnd;
    nid.u_id = 1;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &mut nid);
    }
}

/// 主屏工作区（去掉任务栏）的逻辑高度（DIP）。
fn work_area_h_logical(scale: f32) -> f32 {
    let mut rc = WinRect::default();
    unsafe { SystemParametersInfoW(0x0030 /*SPI_GETWORKAREA*/, 0, &mut rc as *mut WinRect as *mut c_void, 0) };
    let h = (rc.bottom - rc.top) as f32 / scale.max(0.1);
    if h > 100.0 {
        h
    } else {
        1080.0
    }
}

/// 让系统把本进程不常用的物理页换出（工作集裁剪）。
fn trim_working_set() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// 当前本地日期时间；ZHISHI_NOW="YYYY-MM-DD HH:MM:SS" 可固定用于离屏截图比对。
fn now_parts() -> (Date, (u32, u32, u32)) {
    if let Ok(s) = std::env::var("ZHISHI_NOW") {
        let b: Vec<&str> = s.split(|c| c == '-' || c == ' ' || c == ':').collect();
        if b.len() >= 6 {
            let n = |i: usize| b[i].trim().parse::<i32>().unwrap_or(0);
            let (y, m, d, hh, mm, ss) = (n(0), n(1) as u32, n(2) as u32, n(3) as u32, n(4) as u32, n(5) as u32);
            return (Date::new(y, m, d), (hh, mm, ss));
        }
    }
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    (
        Date::new(st.year as i32, st.month as u32, st.day as u32),
        (st.hour as u32, st.minute as u32, st.second as u32),
    )
}

/// DPI 倍数（96 DPI = 100% 缩放），限制在合理范围避免异常值。
fn dpi_scale(dpi: u32) -> f32 {
    if dpi == 0 {
        1.0
    } else {
        (dpi as f32 / 96.0).clamp(0.5, 4.0)
    }
}

/// 把逻辑 DIP 尺寸换算为物理像素。
fn dpi_pixels(dip: i32, scale: f32) -> i32 {
    (dip as f32 * scale).round() as i32
}

fn write_bmp(path: &std::path::Path, w: u32, h: u32, bgra: &[u8]) -> std::io::Result<()> {
    let row = w as usize * 4;
    let data_size = row * h as usize;
    let mut out = Vec::with_capacity(54 + data_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + data_size) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..h as usize).rev() {
        let line = &bgra[y * row..(y + 1) * row];
        for px in line.chunks_exact(4) {
            out.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    std::fs::write(path, out)
}

// ---------------------------------------------------------------------------
// 离屏截图（用于与参考图逐像素比对）
// ---------------------------------------------------------------------------

fn capture(path: &str) -> windows_canvas::Result<()> {
    let scale: f32 = std::env::var("ZHISHI_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| v.clamp(1.0, 4.0))
        .unwrap_or(1.0);
    let state = std::env::var("ZHISHI_STATE").unwrap_or_default();
    if let Ok(t) = std::env::var("ZHISHI_THEME") {
        theme::apply_pref(&t);
    }
    let device = GpuDevice::new_warp()?;
    let painter = Painter::new(&device);
    let (today, hms) = now_parts();
    let mut ui = Ui::new(today, hms);
    ui.hms = hms;
    if let Ok(t) = std::env::var("ZHISHI_THEME") {
        ui.theme = theme::theme_index(&t);
    }
    if let Ok(v) = std::env::var("ZHISHI_LAYOUT") {
        match v.as_str() {
            "landscape" => {
                ui.landscape = true;
                ui.layout = 2;
            }
            "portrait" => {
                ui.landscape = false;
                ui.layout = 1;
            }
            _ => {}
        }
    }
    // 静态截图：跳过所有入场动画
    ui.pop = zhishi_calendar::anim::OneShot::done();
    ui.al_anim = zhishi_calendar::anim::OneShot::done();
    ui.picker_anim = zhishi_calendar::anim::OneShot::done();
    ui.settings_anim = zhishi_calendar::anim::OneShot::done();
    ui.now = 0.0;

    // 截图/验收：ZHISHI_UPDATE=checking|uptodate|downloading|ready|failed 指定更新状态；
    // about 页默认展示「已是最新版本」
    match std::env::var("ZHISHI_UPDATE").ok().as_deref() {
        Some("checking") => ui.update = UpdateUi::Checking,
        Some("downloading") => ui.update = UpdateUi::Downloading { version: "1.2.0".into() },
        Some("ready") => {
            ui.update = UpdateUi::Ready {
                version: "1.2.0".into(),
                notes_url: zhishi_calendar::REPO_URL.into(),
            }
        }
        Some("failed") => ui.update = UpdateUi::Failed { msg: "网络异常".into() },
        Some("uptodate") => ui.update = UpdateUi::UpToDate,
        _ => {
            if state == "about" {
                ui.update = UpdateUi::UpToDate;
            }
        }
    }

    let with_wx = matches!(
        state.as_str(),
        "ok" | "hover" | "wxc" | "wxw" | "wxw_h" | "wxw_small" | "wxw_h_small" | "pick_y" | "pick_m"
    );
    if with_wx {
        ui.wx = zhishi_calendar::ui::WxView::Ok(zhishi_calendar::wx::mock());
    } else if std::env::var("ZHISHI_WX").as_deref() != Ok("loading") {
        ui.wx = zhishi_calendar::ui::WxView::Error {
            city: "北京".into(),
            msg: String::new(),
        };
        ui.geo_failed = true;
    }

    if state == "hover" {
        ui.hover_wx = true;
    }

    match state.as_str() {
        "todos" | "todos_ov" | "remind" => {
            // 截图验收：注入演示待办（仅离屏截图路径生效）
            use zhishi_calendar::todo::Todo;
            ui.todos = vec![
                Todo { id: 1, date: today, text: "取快递".into(), time: Some((9, 0)), done: false, notified: true },
                Todo { id: 2, date: today, text: "写周报".into(), time: Some((18, 0)), done: false, notified: false },
                Todo { id: 3, date: today, text: "买菜".into(), time: None, done: true, notified: false },
                Todo { id: 4, date: today.add_days(2), text: "牙医复诊".into(), time: Some((14, 30)), done: false, notified: false },
            ];
            ui.rebuild();
            let mut a = zhishi_calendar::anim::OneShot::done();
            a.fire(0.0);
            if state == "todos" {
                ui.todos_modal = Some(zhishi_calendar::ui::TodosModal {
                    date: Some(today), tab: 0, input: String::new(), focus: false,
                    pending: Some((15, 30)), picker: None, anim: a,
                });
            } else if state == "todos_ov" {
                ui.todos_modal = Some(zhishi_calendar::ui::TodosModal {
                    date: None, tab: 2, input: String::new(), focus: false,
                    pending: None, picker: None, anim: a,
                });
            } else {
                ui.reminder = Some(zhishi_calendar::ui::Reminder { id: 2 });
                ui.reminder_anim = Some(a);
            }
        }
        "settings" | "settings_city" | "settings_sug" | "settings_sug6" | "about" | "settings_help" => {
            use zhishi_calendar::ui_settings::{Settings, StTab, WxMode};
            let mut st = Settings::new(WxMode::Auto, "北京");
            st.geo_failed = true;
            ui.geo_failed = true;
            let auto_on = std::env::var("ZHISHI_AUTOSTART").as_deref() != Ok("0");
            ui.auto_start = auto_on;
            st.auto_start = auto_on;
            // 截图验收：ZHISHI_QW=1 模拟已配置和风数据源（仅离屏截图路径生效）
            if std::env::var("ZHISHI_QW").as_deref() == Ok("1") {
                st.wx_provider = 1;
                ui.wx_provider = 1;
                st.qw_host = "abcd1234.qweatherapi.com".into();
                st.qw_key = "demo-key-0123456789".into();
                ui.qw_host.clone_from(&st.qw_host);
                ui.qw_key.clone_from(&st.qw_key);
            }
            st.tray_icon = ui.tray_icon;
            match state.as_str() {
                "settings_city" => {
                    st.mode = WxMode::City;
                }
                "settings_sug" => {
                    st.mode = WxMode::City;
                    st.query = "上".into();
                    st.focus = true;
                    st.suggest = Some(Vec::new());
                }
                "settings_sug6" => {
                    st.mode = WxMode::City;
                    st.query = "上".into();
                    st.focus = true;
                    let items = [
                        ("上海", "上海市"),
                        ("上饶", "江西省"),
                        ("上虞", "浙江省"),
                        ("上杭", "福建省"),
                        ("上栗", "江西省"),
                        ("上蔡", "河南省"),
                    ];
                    st.suggest = Some(
                        items
                            .iter()
                            .map(|(n, sub)| SgItem {
                                name: (*n).into(),
                                sub: (*sub).into(),
                                lat: 0.0,
                                lon: 0.0,
                            })
                            .collect(),
                    );
                }
                "about" => {
                    st.tab = StTab::About;
                }
                _ => {}
            }
            if let Ok(v) = std::env::var("ZHISHI_SCROLL") {
                st.scroll = v.parse::<f32>().unwrap_or(0.0);
            }
            ui.settings = Some(st);
            if state == "settings_help" {
                ui.hover = Some(zhishi_calendar::interact::Hot::Help);
            }
        }
        "pick_y" | "pick_m" => {
            use zhishi_calendar::ui::{Picker, PickerKind};
            let kind = if state == "pick_y" { PickerKind::Year } else { PickerKind::Month };
            ui.picker = Some(Picker {
                kind,
                base: ui.view_y.div_euclid(12) * 12,
            });
        }
        "wxw_small" | "wxw_h_small" => {
            use zhishi_calendar::ui::WxModal;
            let tab = if state == "wxw_small" { WxTab::Daily } else { WxTab::Hourly };
            ui.wxw = Some(WxModal {
                tab,
                anim: zhishi_calendar::anim::OneShot::done(),
                spin: None,
            });
        }
        _ => {}
    }

    let (lw, lh): (f32, f32) = match state.as_str() {
        "wxc" => (236.0, 270.0),
        "wxw" => (452.0, 440.0),
        "wxw_h" => (452.0, 378.0),
        _ => (ui.panel_w(), zhishi_calendar::ui::panel_height(&painter, &ui)),
    };
    let pw = dpi_pixels(lw as i32, scale) as u32;
    let ph = (lh * scale).round() as u32;
    let rt = device.create_render_target(pw, ph)?;
    rt.draw(|s| {
        s.set_transform(&Matrix3x2::scale(scale, scale));
        match state.as_str() {
            "wxc" => {
                if let zhishi_calendar::ui::WxView::Ok(w) = &ui.wx {
                    zhishi_calendar::ui_wx::draw_wx_card(&painter, s, 0.0, 0.0, w, false);
                }
            }
            "wxw" | "wxw_h" => {
                if let zhishi_calendar::ui::WxView::Ok(w) = &ui.wx {
                    let tab = if state == "wxw" { WxTab::Daily } else { WxTab::Hourly };
                    zhishi_calendar::ui_wx::draw_wx_window(&painter, s, &ui, 0.0, 0.0, 452.0, w, tab, false);
                }
            }
            _ => zhishi_calendar::ui::draw(&painter, s, &ui),
        }
        Ok(())
    })?;
    let px = rt.read_pixels()?;
    if write_bmp(std::path::Path::new(path), pw, ph, &px).is_err() {
        let _ = std::fs::write(
            std::env::temp_dir().join("zhishi-proto-error.log"),
            "write_bmp failed",
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 运行态
// ---------------------------------------------------------------------------

struct App {
    ui: Ui,
    t0: Instant,
    hwnd: *mut c_void,
    scale: f32,
    cur_dpi: u32,
    dragging: bool,
    drag_cursor: (i32, i32),
    drag_win: (i32, i32),
    tracking: bool,
    timer_ms: i32,
    /// 当前逻辑面板宽度（竖版 372 / 左右布局 744）
    panel_w: f32,
    /// 当前逻辑面板高度（内容超出 668 时增长）
    panel_h: f32,

    // 网络 / 持久化
    cfg: store::SavedConfig,
    city: api::City,
    mock_mode: bool,
    tx: Sender<NetMsg>,
    rx: Receiver<NetMsg>,
    seq_wx: u64,
    seq_geo: u64,
    seq_search: u64,
    last_fetch: Option<Instant>,
    wx_loading: bool,
    /// 节假日自动拉取：是否正在拉取 / 上次尝试时间（10~12 月缺下一年数据时每小时重试一次）
    holiday_fetching: bool,
    last_holiday_try: Option<Instant>,

    // 托盘 / 显隐
    visible: bool,
    was_active: bool,
    /// 右键菜单「设置…」打开的设置页：常驻显示，点击别处不自动收起（直到关闭/返回）
    settings_pinned: bool,
    last_hide: Option<Instant>,
    last_toggle: Option<Instant>,

    // 任务栏时钟接管（注入 explorer 的时钟子类化 DLL）
    clock_dll: *mut c_void,
    clock_install: Option<ClockInstallFn>,
    clock_uninstall: Option<ClockUninstallFn>,
    clock_detach: Option<ClockDetachFn>,
    clock_hook: isize,
    last_clock_check: f64,

    /// 上次检查系统深浅色（跟随系统时周期刷新）
    last_theme_check: Option<Instant>,
    /// 正在退出：已还原时钟并卸载钩子，禁止任何再次附着（消息循环收尾还会再跑一帧 render）
    quitting: bool,

    // 自动更新
    update_zip: Option<(String, std::path::PathBuf)>,
    update_started: bool,
    /// 残留「已接管」属性的清理重试次数（先等旧 DLL 自行还原，多次无效后直接清属性）
    stale_detach_tries: u8,
}

impl App {
    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    fn sync_now(&mut self) {
        self.ui.now = self.now();
    }

    /// 指定布局偏好（0=自动 1=竖版 2=左右）下实际是否使用左右布局。
    fn landscape_for(&self, layout: u8) -> bool {
        match layout {
            1 => false,
            2 => true,
            _ => work_area_h_logical(self.scale) < H as f32 + 24.0,
        }
    }

    fn cursor(&self) -> *mut c_void {
        unsafe {
            if self.dragging {
                return LoadCursorW(std::ptr::null_mut(), IDC_SIZEALL);
            }
            let c = match self.ui.hover {
                Some(Hot::Titlebar) => LoadCursorW(std::ptr::null_mut(), IDC_SIZEALL),
                Some(Hot::StInput) => LoadCursorW(std::ptr::null_mut(), IDC_IBEAM),
                Some(
                    Hot::SettingsBtn
                    | Hot::CloseBtn
                    | Hot::WxTrigger
                    | Hot::YearBtn
                    | Hot::MonthBtn
                    | Hot::PrevBtn
                    | Hot::TodayBtn
                    | Hot::NextBtn
                    | Hot::Cell(_)
                    | Hot::PickerNav(_)
                    | Hot::PickerCell(_)
                    | Hot::StBack
                    | Hot::StTab(_)
                    | Hot::Opt(_)
                    | Hot::StChip(_)
                    | Hot::SgItem(_)
                    | Hot::AutoStart
                    | Hot::Theme(_)
                    | Hot::Layout(_)
                    | Hot::Help
                    | Hot::RepoLink
                    | Hot::UpdateAction
                    | Hot::WxwLoc
                    | Hot::WxwClose
                    | Hot::WxwRefresh
                    | Hot::WxwTab(_),
                ) => LoadCursorW(std::ptr::null_mut(), IDC_HAND),
                _ => LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            };
            c
        }
    }

    fn request_wx(&mut self, city: api::City) {
        self.seq_wx += 1;
        let seq = self.seq_wx;
        let tx = self.tx.clone();
        let c2 = city.clone();
        // 同城刷新保留旧数据；换城或首次进入 Loading 态
        let same = match &self.ui.wx {
            WxView::Ok(w) => w.city == city.name,
            WxView::Loading { city: c } => *c == city.name,
            _ => false,
        };
        if !same {
            // 有本地缓存先展示缓存（秒开/离线可用），后台请求成功后替换
            match api::cached_weather(&city) {
                Some(w) => self.ui.wx = WxView::Ok(w),
                None => {
                    self.ui.wx = WxView::Loading {
                        city: city.name.clone(),
                    }
                }
            }
        }
        self.ui.city_name = city.name.clone();
        self.city = city.clone();
        self.wx_loading = true;
        let spawn = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn({
                let provider = self.cfg.wx_provider.clone();
                let qhost = self.cfg.qw_host.clone();
                let qkey = self.cfg.qw_key.clone();
                move || {
                    let res = api::fetch_weather(&c2, &provider, &qhost, &qkey);
                    let _ = tx.send(NetMsg::Wx { seq, city: c2, res });
                    wake_ui();
                }
            });
        let _ = spawn;
    }

    fn request_locate(&mut self) {
        self.seq_wx += 1; // 作废进行中的天气请求
        self.seq_geo += 1;
        let seq = self.seq_geo;
        let tx = self.tx.clone();
        self.ui.wx = WxView::Loading {
            city: "定位中…".into(),
        };
        self.ui.city_name = "定位中…".into();
        self.wx_loading = true;
        let spawn = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let res = api::geolocate();
                let _ = tx.send(NetMsg::Located { seq, res });
                wake_ui();
            });
        let _ = spawn;
    }

    fn request_search(&mut self, q: String) {
        self.seq_search += 1;
        let seq = self.seq_search;
        let tx = self.tx.clone();
        let q2 = q.clone();
        let spawn = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let res = api::search_cities(&q2);
                let _ = tx.send(NetMsg::Search { seq, q: q2, res });
                wake_ui();
            });
        let _ = spawn;
    }

    fn drain_net(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                NetMsg::Wx { seq, city, res } => {
                    if seq != self.seq_wx {
                        continue;
                    }
                    self.wx_loading = false;
                    self.last_fetch = Some(Instant::now());
                    match res {
                        Ok(w) => {
                            self.ui.wx = WxView::Ok(w);
                            self.ui.geo_failed = false;
                            if let Some(st) = &mut self.ui.settings {
                                st.geo_failed = false;
                            }
                        }
                        Err(msg) => {
                            let keep_stale = matches!(&self.ui.wx, WxView::Ok(w) if w.city == city.name);
                            if keep_stale {
                                if let WxView::Ok(w) = &mut self.ui.wx {
                                    w.stale = true;
                                }
                            } else {
                                self.ui.wx = WxView::Error {
                                    city: city.name.clone(),
                                    msg,
                                };
                            }
                        }
                    }
                }
                NetMsg::Search { seq, q, res } => {
                    if seq != self.seq_search {
                        continue;
                    }
                    if let Some(st) = &mut self.ui.settings {
                        if st.query.trim() == q {
                            st.suggest = Some(res.unwrap_or_default());
                        }
                    }
                }
                NetMsg::Located { seq, res } => {
                    if seq != self.seq_geo {
                        continue;
                    }
                    match res {
                        Ok(c) => {
                            self.ui.geo_failed = false;
                            if let Some(st) = &mut self.ui.settings {
                                st.geo_failed = false;
                                st.city_name = c.name.clone();
                            }
                            self.request_wx(c);
                        }
                        Err(_) => {
                            self.ui.geo_failed = true;
                            if let Some(st) = &mut self.ui.settings {
                                st.geo_failed = true;
                            }
                            let c = api::default_city();
                            if let Some(st) = &mut self.ui.settings {
                                st.city_name = c.name.clone();
                            }
                            self.request_wx(c);
                        }
                    }
                }
                NetMsg::Holiday(res) => {
                    self.holiday_fetching = false;
                    if let Ok(d) = res {
                        holiday::store_online(&d);
                        self.ui.rebuild();
                    }
                }
                NetMsg::Update(ev) => match ev {
                    UpdateEvent::Checking => {
                        self.ui.update = UpdateUi::Checking;
                    }
                    UpdateEvent::UpToDate => {
                        self.ui.update = UpdateUi::UpToDate;
                        self.update_zip = None;
                    }
                    UpdateEvent::Downloading { version } => {
                        self.ui.update = UpdateUi::Downloading { version };
                    }
                    UpdateEvent::Ready { version, notes_url, zip_path } => {
                        self.ui.update = UpdateUi::Ready { version: version.clone(), notes_url };
                        self.update_zip = Some((version, zip_path));
                    }
                    UpdateEvent::Failed { msg } => {
                        self.ui.update = UpdateUi::Failed { msg };
                    }
                },
            }
        }
    }

    /// 在线拉取一次节假日数据（本地无缓存或未覆盖下一年时；失败静默回退内置数据）。
    fn request_holiday_check(&mut self) {
        let tx = self.tx.clone();
        let year = self.ui.today.y;
        self.holiday_fetching = true;
        self.last_holiday_try = Some(Instant::now());
        holiday::spawn_fetch(year, move |res| {
            let _ = tx.send(NetMsg::Holiday(res));
            wake_ui();
        });
    }

    /// 每年 10~12 月（国务院通常在这时发布下一年放假通知）：
    /// 若本地节假日数据还没覆盖到下一年，就每 1 小时自动重试一次拉取，直到成功写入为止。
    fn maybe_holiday_refresh(&mut self) {
        if self.mock_mode || self.holiday_fetching || std::env::var("ZHISHI_NO_HOLIDAY").is_ok() {
            return;
        }
        if !(10..=12).contains(&self.ui.today.m) {
            return;
        }
        if !holiday::needs_next_year(self.ui.today.y) {
            return;
        }
        if self.last_holiday_try.is_some_and(|t| t.elapsed().as_secs() < 3600) {
            return;
        }
        self.request_holiday_check();
    }

    /// 启动后后台检查更新（商店版不检查，由商店负责更新）。
    fn request_update_check(&mut self) {
        if cfg!(feature = "store") {
            return;
        }
        if self.update_started && matches!(self.ui.update, UpdateUi::Checking | UpdateUi::Downloading { .. } | UpdateUi::Ready { .. }) {
            return;
        }
        self.update_started = true;
        self.ui.update = UpdateUi::Checking;
        let tx = self.tx.clone();
        update::spawn_update_check(move |ev| {
            let _ = tx.send(NetMsg::Update(ev));
            wake_ui();
        });
    }

    /// 点击「立即更新」：把当前 exe 复制为更新助手，助手等待本进程退出后替换文件并重启。
    fn apply_update(&mut self) {
        let Some((_, zip)) = self.update_zip.clone() else {
            self.request_update_check();
            return;
        };
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(_) => {
                self.ui.update = UpdateUi::Failed { msg: "无法定位程序路径".into() };
                return;
            }
        };
        let Some(target) = exe.parent() else {
            return;
        };
        let dir = update::update_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            self.ui.update = UpdateUi::Failed { msg: "无法创建更新目录".into() };
            return;
        }
        let helper = dir.join("zhishi-updater.exe");
        if std::fs::copy(&exe, &helper).is_err() {
            self.ui.update = UpdateUi::Failed { msg: "无法准备更新程序".into() };
            return;
        }
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(&helper);
        cmd.arg("--apply-update")
            .arg(&zip)
            .arg(target)
            .arg(std::process::id().to_string())
            .creation_flags(0x0800_0000 /*CREATE_NO_WINDOW*/);
        match cmd.spawn() {
            Ok(_) => {
                // 助手已启动：正常退出（恢复任务栏时钟、卸载钩子），由助手替换文件并重新拉起
                self.stop_clock();
                remove_tray_icon(self.hwnd);
                windows_window::quit();
                unsafe { DestroyWindow(self.hwnd) };
            }
            Err(_) => {
                self.ui.update = UpdateUi::Failed { msg: "无法启动更新程序".into() };
            }
        }
    }

    /// 显示面板：贴在主屏工作区右下角（任务栏上方）。
    fn show_panel(&mut self) {
        let mut rc = WinRect::default();
        unsafe { SystemParametersInfoW(0x0030 /*SPI_GETWORKAREA*/, 0, &mut rc as *mut WinRect as *mut c_void, 0) };
        let px_w = dpi_pixels(self.panel_w.round() as i32, self.scale);
        let px_h = (self.panel_h * self.scale).round() as i32;
        let margin = (8.0 * self.scale).round() as i32;
        let x = (rc.right - px_w - margin).max(rc.left);
        let y = (rc.bottom - px_h - margin).max(rc.top);
        unsafe {
            // 后台弹出时直接 SetForegroundWindow 可能被系统拒绝：临时挂接当前前台线程的输入队列
            let fg = GetForegroundWindow();
            let my_tid = GetCurrentThreadId();
            let fg_tid = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, std::ptr::null_mut()) };
            let attached = fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, 1) != 0;
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, px_w, px_h, 0x0040 /*SWP_SHOWWINDOW*/);
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            if attached {
                AttachThreadInput(my_tid, fg_tid, 0);
            }
            // 守卫定时器：在面板外按下鼠标即自动收起（不依赖窗口激活状态）
            SetTimer(self.hwnd, 2, 60, std::ptr::null_mut());
        }
        self.visible = true;
        self.was_active = true;
    }

    fn hide_panel(&mut self) {
        unsafe {
            hide_overlay_edit();
            KillTimer(self.hwnd, 2);
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
        self.was_active = false;
        self.settings_pinned = false;
        self.last_hide = Some(Instant::now());
        self.ui.pointer_leave();
        self.ui.hover = None;
        // 收起即重置浮层状态：下次打开回到初始界面（不残留待办弹窗/提醒/设置页）
        self.ui.todos_modal = None;
        self.ui.reminder = None;
        self.ui.reminder_anim = None;
        self.ui.settings = None;
        self.ui.picker = None;
        self.ui.caret.set(None);
        self.ui.edit_req.take();
        self.ui.last_cell = None;
    }

    fn flush_acts(&mut self) {
        let acts = self.ui.take_acts();
        for a in acts {
            match a {
                Act::TodosChanged => {
                    zhishi_calendar::todo::save(&self.ui.todos);
                }
                Act::GrabFocus => {
                    // 待办输入需要键盘焦点：与 show_panel 相同的AttachThreadInput兜底
                    unsafe {
                        let fg = GetForegroundWindow();
                        let my_tid = GetCurrentThreadId();
                        let fg_tid = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, std::ptr::null_mut()) };
                        let attached = fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, 1) != 0;
                        SetForegroundWindow(self.hwnd);
                        if attached {
                            AttachThreadInput(my_tid, fg_tid, 0);
                        }
                        // 有编辑框请求 → 弹出系统 EDIT 覆盖层（输入法候选窗随之定位）
                        if let Some((kind, rect, text)) = self.ui.edit_req.take() {
                            show_overlay_edit(self.hwnd, kind, rect, &text, self.scale);
                        } else {
                            SetFocus(self.hwnd);
                        }
                    }
                }
                Act::CloseWindow => {
                    self.hide_panel();
                }
                Act::Refresh => {
                    let city = self.city.clone();
                    self.request_wx(city);
                }
                Act::Locate => self.request_locate(),
                Act::SetModeCity => {
                    let c = self.cfg.city.clone().unwrap_or_else(api::default_city);
                    if let Some(st) = &mut self.ui.settings {
                        st.city_name = c.name.clone();
                    }
                    self.request_wx(c);
                }
                Act::PickChip(i) => {
                    if let Some(c) = api::quick_city(i) {
                        self.cfg.mode = "city".into();
                        self.cfg.city = Some(c.clone());
                        store::save(&self.cfg);
                        self.ui.wx_mode = WxMode::City;
                        self.request_wx(c);
                    }
                }
                Act::PickSuggest { name, lat, lon } => {
                    let c = api::City {
                        name,
                        lat,
                        lon,
                        geo: false,
                    };
                    self.cfg.mode = "city".into();
                    self.cfg.city = Some(c.clone());
                    store::save(&self.cfg);
                    self.ui.wx_mode = WxMode::City;
                    self.request_wx(c);
                }
                Act::SearchCity(q) => self.request_search(q),
                Act::OpenRepo => {
                    let op = wide16("open");
                    let url = wide16(zhishi_calendar::REPO_URL);
                    unsafe {
                        ShellExecuteW(
                            self.hwnd,
                            op.as_ptr(),
                            url.as_ptr(),
                            std::ptr::null(),
                            std::ptr::null(),
                            1, // SW_SHOWNORMAL
                        );
                    }
                }
                Act::SetAutoStart(v) => {
                    self.cfg.auto_start = Some(v);
                    store::save(&self.cfg);
                    store::set_auto_start(v);
                }
                Act::SetTheme(i) => {
                    self.ui.theme = i;
                    self.cfg.theme = theme::theme_pref(i).to_string();
                    store::save(&self.cfg);
                    theme::apply_pref(&self.cfg.theme);
                }
                Act::SetLayout(i) => {
                    self.cfg.layout = store::layout_pref(i).to_string();
                    store::save(&self.cfg);
                    self.ui.layout = i;
                    // 立即生效：按新布局重算横/竖版并重置设置滚动
                    let land = self.landscape_for(i);
                    if self.ui.landscape != land {
                        self.ui.landscape = land;
                        self.ui.pointer_leave();
                    }
                    if let Some(st) = &mut self.ui.settings {
                        st.scroll = 0.0;
                    }
                    wake_ui();
                }
                Act::SetWxProvider(i) => {
                    self.cfg.wx_provider = if i == 1 { "qweather".into() } else { "openmeteo".into() };
                    store::save(&self.cfg);
                    // 立即用新数据源刷新天气
                    let c = self.city.clone();
                    self.request_wx(c);
                }
                Act::SaveQwCreds { host, key } => {
                    if self.cfg.qw_host != host || self.cfg.qw_key != key {
                        self.cfg.qw_host = host.clone();
                        self.cfg.qw_key = key.clone();
                        self.ui.qw_host = host;
                        self.ui.qw_key = key;
                        store::save(&self.cfg);
                        // 凭据变化后刷新（Host/Key 留空会自动回退 Open-Meteo）
                        let c = self.city.clone();
                        self.request_wx(c);
                    }
                }
                Act::SetTrayIcon(v) => {
                    self.cfg.tray_icon = v;
                    store::save(&self.cfg);
                    set_tray_visible(self.hwnd, v);
                }
                Act::UpdateAction => {
                    if matches!(self.ui.update, UpdateUi::Ready { .. }) && self.update_zip.is_some() {
                        self.apply_update();
                    } else {
                        self.update_started = false;
                        self.request_update_check();
                    }
                }
            }
        }
        // 设置页已退出（点了返回/收起等）→ 取消常驻，恢复正常「点外自动收起」
        if self.settings_pinned && self.ui.settings.is_none() {
            self.settings_pinned = false;
        }
    }

    fn set_timer(&mut self, ms: u32) {
        let want = if ms == 0 { 0 } else { 1 };
        let ms_i = if ms == 0 { 0 } else { ms as i32 };
        if self.timer_ms == ms_i {
            return;
        }
        unsafe {
            if want == 0 {
                KillTimer(self.hwnd, 1);
            } else if self.timer_ms == 0 {
                SetTimer(self.hwnd, 1, ms, std::ptr::null_mut());
            } else {
                KillTimer(self.hwnd, 1);
                SetTimer(self.hwnd, 1, ms, std::ptr::null_mut());
            }
        }
        self.timer_ms = ms_i;
    }

    /// 确保任务栏时钟已被接管：DLL 缺失/任务栏重建/explorer 重启时自动重试。
    fn ensure_clock(&mut self, now: f64) {
        if self.quitting || now - self.last_clock_check < 3.0 {
            return;
        }
        self.last_clock_check = now;
        unsafe {
            // 逐级查找任务栏时钟窗口（Win10: TrayNotifyWnd 下；Win11 可能直接挂在 Shell_TrayWnd 下）
            let clock = find_clock_window();
            CLOCK_HWND.store(clock as isize, Ordering::Relaxed);
            update_clock_rect(clock);
            if clock.is_null() {
                return;
            }
            let prop = wide16("ZhishiClockOn");
            if !GetPropW(clock, prop.as_ptr()).is_null() {
                if self.clock_hook != 0 {
                    // 本实例已接管
                    return;
                }
                // 属性还在但本实例未接管：多为上次进程被强杀（安装/更新/任务管理器）留下的残留标志。
                // 先请可能仍驻留的旧 DLL 自行还原（0x8007 同步处理完会清掉属性）；若旧 DLL 已不在、
                // 消息没人处理，重试两次后直接移除残留属性并继续附着，否则会被误判为已接管而永不恢复。
                if self.stale_detach_tries < 2 {
                    self.stale_detach_tries += 1;
                    self.last_clock_check = now - 2.4; // 约 0.6s 后重试
                    PostMessageW(clock, 0x8007, 0, 0);
                    return;
                }
                RemovePropW(clock, prop.as_ptr());
                self.stale_detach_tries = 0;
            } else {
                self.stale_detach_tries = 0;
            }
            if self.clock_dll.is_null() {
                let dll_name = std::env::var("ZHISHI_CLOCK_DLL").unwrap_or_else(|_| "zhishi_clock.dll".into());
                let path = match std::env::current_exe() {
                    Ok(p) => match p.parent() {
                        Some(d) => d.join(dll_name),
                        None => return,
                    },
                    Err(_) => return,
                };
                let pw = wide16(&path.to_string_lossy());
                let h = LoadLibraryW(pw.as_ptr());
                if h.is_null() {
                    return;
                }
                self.clock_dll = h;
                let p_install = GetProcAddress(h, b"zhishi_clock_install\0".as_ptr());
                let p_uninstall = GetProcAddress(h, b"zhishi_clock_uninstall\0".as_ptr());
                let p_detach = GetProcAddress(h, b"zhishi_clock_detach\0".as_ptr());
                self.clock_install = if p_install.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, ClockInstallFn>(p_install))
                };
                self.clock_uninstall = if p_uninstall.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, ClockUninstallFn>(p_uninstall))
                };
                self.clock_detach = if p_detach.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, ClockDetachFn>(p_detach))
                };
            }
            if self.clock_hook != 0 {
                if let Some(f) = self.clock_uninstall {
                    f(self.clock_hook);
                }
                self.clock_hook = 0;
            }
            if let Some(f) = self.clock_install {
                let hk = f();
                self.clock_hook = hk;
                if hk != 0 {
                    PostMessageW(clock, 0x8005, 0, 0);
                }
            }
        }
    }

    /// 退出前恢复任务栏时钟原样并卸载钩子。
    fn stop_clock(&mut self) {
        self.quitting = true;
        unsafe {
            let hk = MOUSE_HOOK.swap(0, Ordering::Relaxed);
            if hk != 0 {
                UnhookWindowsHookEx(hk);
            }
            if let Some(f) = self.clock_detach {
                f();
            }
            if self.clock_hook != 0 {
                if let Some(f) = self.clock_uninstall {
                    f(self.clock_hook);
                }
                self.clock_hook = 0;
            }
        }
    }
}

/// 查找任务栏时钟窗口：先试常见层级，再递归枚举 Shell_TrayWnd 子树。
unsafe fn find_clock_window() -> *mut c_void {
    let tray = FindWindowW(wide16("Shell_TrayWnd").as_ptr(), std::ptr::null());
    if tray.is_null() {
        return std::ptr::null_mut();
    }
    let cls = wide16("TrayClockWClass");
    let c = FindWindowExW(tray, std::ptr::null_mut(), cls.as_ptr(), std::ptr::null());
    if !c.is_null() {
        return c;
    }
    let notify = FindWindowExW(tray, std::ptr::null_mut(), wide16("TrayNotifyWnd").as_ptr(), std::ptr::null());
    if !notify.is_null() {
        let c = FindWindowExW(notify, std::ptr::null_mut(), cls.as_ptr(), std::ptr::null());
        if !c.is_null() {
            return c;
        }
    }
    let mut found: *mut c_void = std::ptr::null_mut();
    EnumChildWindows(
        tray,
        enum_find_clock_cb as usize,
        &mut found as *mut *mut c_void as isize,
    );
    found
}

unsafe extern "system" fn enum_find_clock_cb(hwnd: *mut c_void, lparam: isize) -> i32 {
    let mut buf = [0u16; 48];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), 48);
    if n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == "TrayClockWClass" {
        *(lparam as *mut *mut c_void) = hwnd;
        return 0;
    }
    1
}

/// 刷新时钟热区缓存：优先取时钟窗口矩形；找不到或尺寸异常时按任务栏右下角估算（Win11 XAML 任务栏兜底）。
unsafe fn update_clock_rect(clock: *mut c_void) {
    let mut ok = false;
    if !clock.is_null() {
        let mut r = WinRect::default();
        if GetWindowRect(clock, &mut r) != 0 && r.right - r.left >= 8 && r.bottom - r.top >= 8 {
            CLOCK_RECT[0].store(r.left, Ordering::Relaxed);
            CLOCK_RECT[1].store(r.top, Ordering::Relaxed);
            CLOCK_RECT[2].store(r.right, Ordering::Relaxed);
            CLOCK_RECT[3].store(r.bottom, Ordering::Relaxed);
            ok = true;
        }
    }
    if ok {
        return;
    }
    let tray = FindWindowW(wide16("Shell_TrayWnd").as_ptr(), std::ptr::null());
    if tray.is_null() {
        for v in CLOCK_RECT.iter() {
            v.store(0, Ordering::Relaxed);
        }
        return;
    }
    let mut tr = WinRect::default();
    if GetWindowRect(tray, &mut tr) == 0 {
        for v in CLOCK_RECT.iter() {
            v.store(0, Ordering::Relaxed);
        }
        return;
    }
    let tw = tr.right - tr.left;
    let th = tr.bottom - tr.top;
    if tw < th * 4 || th < 24 || th > 128 {
        // 只支持底部水平任务栏的估算；竖直/自动隐藏任务栏时放弃热区
        for v in CLOCK_RECT.iter() {
            v.store(0, Ordering::Relaxed);
        }
        return;
    }
    // Win11 任务栏右下角：时钟位于最右端（避开最右侧显示桌面窄条），宽度约 2.5 倍任务栏高度
    let right = tr.right - (th / 8).max(2);
    let left = right - (th * 5 / 2);
    CLOCK_RECT[0].store(left, Ordering::Relaxed);
    CLOCK_RECT[1].store(tr.top, Ordering::Relaxed);
    CLOCK_RECT[2].store(right, Ordering::Relaxed);
    CLOCK_RECT[3].store(tr.bottom, Ordering::Relaxed);
}

/// 低级鼠标钩子：在时钟热区内按下/抬起时吞掉事件并通知主窗口。
/// 不依赖时钟窗口过程，Win10（GDI 时钟）与 Win11（XAML 任务栏）通用；DLL 子类化点击作为 Win10 兜底。
unsafe extern "system" fn ll_mouse_proc(ncode: i32, wparam: usize, lparam: isize) -> isize {
    if ncode >= 0 && lparam != 0 {
        let info = &*(lparam as *const MsllHookStruct);
        let (l, t, r, b) = (
            CLOCK_RECT[0].load(Ordering::Relaxed),
            CLOCK_RECT[1].load(Ordering::Relaxed),
            CLOCK_RECT[2].load(Ordering::Relaxed),
            CLOCK_RECT[3].load(Ordering::Relaxed),
        );
        if r > l && b > t {
            let inside = info.pt.x >= l && info.pt.x < r && info.pt.y >= t && info.pt.y < b;
            if inside {
                // 菜单打开期间，或光标下的窗口是本程序自己的窗口（右键菜单 / 面板 / 按钮）时放行：
                // 否则菜单或面板落在时钟热区内时点击会被钩子吞掉，表现为「点不动」。
                let mut pass = MENU_OPEN.load(Ordering::Relaxed) != 0;
                if !pass {
                    let under = WindowFromPoint(info.pt);
                    if !under.is_null() {
                        let mut pid: u32 = 0;
                        GetWindowThreadProcessId(under, &mut pid);
                        pass = pid == GetCurrentProcessId();
                    }
                }
                if pass {
                    LL_LEFT.store(0, Ordering::Relaxed);
                    LL_RIGHT.store(0, Ordering::Relaxed);
                    return CallNextHookEx(0, ncode, wparam, lparam);
                }
            }
            let app = APP_HWND.load(Ordering::Relaxed) as *mut c_void;
            match wparam as u32 {
                // 0x0201 WM_LBUTTONDOWN / 0x0203 WM_LBUTTONDBLCLK
                0x0201 | 0x0203 => {
                    LL_LEFT.store(inside as u32, Ordering::Relaxed);
                    if inside {
                        return 1;
                    }
                }
                // 0x0202 WM_LBUTTONUP
                0x0202 => {
                    let down_inside = LL_LEFT.swap(0, Ordering::Relaxed) != 0;
                    if down_inside {
                        if inside && !app.is_null() {
                            PostMessageW(app, TOGGLE_MSG, 0, 0);
                        }
                        return 1;
                    }
                }
                // 0x0204 WM_RBUTTONDOWN / 0x0206 WM_RBUTTONDBLCLK
                0x0204 | 0x0206 => {
                    LL_RIGHT.store(inside as u32, Ordering::Relaxed);
                    if inside {
                        return 1;
                    }
                }
                // 0x0205 WM_RBUTTONUP
                0x0205 => {
                    let down_inside = LL_RIGHT.swap(0, Ordering::Relaxed) != 0;
                    if down_inside {
                        if inside && !app.is_null() {
                            PostMessageW(app, CLOCK_MENU_MSG, 0, 0);
                        }
                        return 1;
                    }
                }
                _ => {}
            }
        }
    }
    CallNextHookEx(0, ncode, wparam, lparam)
}

fn lp_xy(lparam: isize) -> (i32, i32) {
    let x = (lparam & 0xffff) as i16 as i32;
    let y = ((lparam >> 16) & 0xffff) as i16 as i32;
    (x, y)
}

/// 托盘图标 / 任务栏时钟右键菜单：显示日历、设置、退出。
fn show_app_menu(app: &Rc<RefCell<App>>, hwnd: *mut c_void) {
    // 菜单已打开时忽略重复请求（例如双击右键 / 嵌套消息循环里再次收到菜单消息）
    if MENU_OPEN.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    unsafe {
        let menu = CreatePopupMenu();
        let w1 = wide16("显示日历");
        let w2 = wide16("设置…");
        let w3 = wide16("退出");
        AppendMenuW(menu, 0, 1, w1.as_ptr());
        AppendMenuW(menu, 0, 2, w2.as_ptr());
        AppendMenuW(menu, 0x0800 /*MF_SEPARATOR*/, 0, std::ptr::null());
        AppendMenuW(menu, 0, 3, w3.as_ptr());
        let mut pt = Point::default();
        GetCursorPos(&mut pt);
        // 菜单需要焦点：临时挂接前台线程输入队列后置前，随即解除（挂接期间弹菜单会把光标状态留给任务栏线程）
        let fg = GetForegroundWindow();
        let my_tid = GetCurrentThreadId();
        let fg_tid = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, std::ptr::null_mut()) };
        let attached = fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, 1) != 0;
        SetForegroundWindow(hwnd);
        if attached {
            AttachThreadInput(my_tid, fg_tid, 0);
        }
        let cmd = TrackPopupMenu(
            menu,
            0x0100 /*TPM_RETURNCMD*/ | 0x0002 /*TPM_RIGHTBUTTON*/ | 0x0020 /*TPM_BOTTOMALIGN*/,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        MENU_OPEN.store(0, Ordering::Relaxed);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if let Ok(mut a) = app.try_borrow_mut() {
            match cmd {
                1 => {
                    a.sync_now();
                    if a.visible {
                        a.hide_panel();
                    } else {
                        a.show_panel();
                    }
                }
                2 => {
                    a.sync_now();
                    a.show_panel();
                    a.ui.open_settings();
                    // 从右键菜单进入设置：常驻显示，直到用户关闭/返回（左键面板的自动收起逻辑不变）
                    a.settings_pinned = true;
                }
                3 => {
                    a.stop_clock();
                    remove_tray_icon(hwnd);
                    windows_window::quit();
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
        }
    }
}

fn handle_message(app: &Rc<RefCell<App>>, hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let show_msg = SHOW_MSG.load(Ordering::Relaxed);
    if show_msg != 0 && msg == show_msg {
        if let Ok(mut a) = app.try_borrow_mut() {
            a.sync_now();
            a.show_panel();
        }
        return Some(0);
    }
    if msg == TOGGLE_MSG {
        if MENU_OPEN.load(Ordering::Relaxed) != 0 {
            return Some(0);
        }
        if let Ok(mut a) = app.try_borrow_mut() {
            // 双击/钩子与 DLL 双通道去重：300ms 内只切换一次
            if a.last_toggle.map_or(false, |t| t.elapsed().as_millis() < 300) {
                return Some(0);
            }
            a.last_toggle = Some(Instant::now());
            a.sync_now();
            let recent = a.last_hide.map_or(false, |t| t.elapsed().as_millis() < 300);
            if a.visible {
                a.hide_panel();
            } else if !recent {
                a.show_panel();
            }
        }
        return Some(0);
    }
    if msg == CLOCK_MENU_MSG {
        show_app_menu(app, hwnd);
        return Some(0);
    }
    if msg == WM_APP_EXIT {
        if let Ok(mut a) = app.try_borrow_mut() {
            a.stop_clock();
            remove_tray_icon(hwnd);
            windows_window::quit();
            unsafe { DestroyWindow(hwnd) };
        }
        return Some(0);
    }
    match msg {
        WM_ACTIVATE => {
            if let Ok(mut a) = app.try_borrow_mut() {
                if (wparam & 0xffff) != 0 {
                    a.was_active = true;
                } else if a.visible && a.was_active && !a.dragging && !a.settings_pinned {
                    a.hide_panel();
                }
            }
            None
        }
        WM_CLOSE => {
            if let Ok(mut a) = app.try_borrow_mut() {
                a.hide_panel();
            }
            Some(0)
        }
        WM_APP_TRAY => {
            let lp = (lparam & 0xffff) as u32;
            if lp == 0x0205 {
                // 右键：弹出菜单（托盘与任务栏时钟共用）
                show_app_menu(app, hwnd);
                return Some(0);
            }
            let Ok(mut a) = app.try_borrow_mut() else { return Some(0) };
            if lp == 0x0202 {
                // 左键抬起：切换显隐（刚因点击托盘失活隐藏的不再弹出）
                let recent = a.last_hide.map_or(false, |t| t.elapsed().as_millis() < 300);
                if a.visible {
                    a.hide_panel();
                } else if !recent {
                    a.sync_now();
                    a.show_panel();
                }
            }
            Some(0)
        }
        WM_MOUSEMOVE => {
            let mut a = app.borrow_mut();
            if a.dragging {
                let mut pt = Point::default();
                unsafe { GetCursorPos(&mut pt) };
                let dx = pt.x - a.drag_cursor.0;
                let dy = pt.y - a.drag_cursor.1;
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        a.drag_win.0 + dx,
                        a.drag_win.1 + dy,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return Some(0);
            }
            if !a.tracking {
                let mut tme = TrackMouseEventArg {
                    cb_size: std::mem::size_of::<TrackMouseEventArg>() as u32,
                    flags: TME_LEAVE,
                    hwnd_track: hwnd,
                    hover_time: 0,
                };
                unsafe { TrackMouseEvent(&mut tme) };
                a.tracking = true;
            }
            let (px, py) = lp_xy(lparam);
            let sc = a.scale;
            a.sync_now();
            a.ui.pointer_move(px as f32 / sc, py as f32 / sc);
            a.flush_acts();
            Some(0)
        }
        WM_MOUSELEAVE => {
            let mut a = app.borrow_mut();
            a.tracking = false;
            if !a.dragging {
                a.ui.pointer_leave();
            }
            None
        }
        WM_LBUTTONDOWN => {
            // 面板收到按下 = 点击在编辑框之外：收起编辑框并同步失焦
            if EDIT_HWND.load(Ordering::Relaxed) != 0 {
                let kind = EDIT_KIND.load(Ordering::Relaxed);
                hide_overlay_edit();
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.ui.edit_closed(kind);
                }
            }
            let mut a = app.borrow_mut();
            let (px, py) = lp_xy(lparam);
            let sc = a.scale;
            let (lx, ly) = (px as f32 / sc, py as f32 / sc);
            a.sync_now();
            if a.ui.hit(lx, ly) == Some(Hot::Titlebar) && !a.dragging {
                let mut pt = Point::default();
                unsafe { GetCursorPos(&mut pt) };
                let mut rc = WinRect::default();
                unsafe { GetWindowRect(hwnd, &mut rc) };
                a.dragging = true;
                a.ui.dragging = true;
                a.drag_cursor = (pt.x, pt.y);
                a.drag_win = (rc.left, rc.top);
                a.ui.down = Some(Hot::Titlebar);
                a.ui.pointer = (lx, ly);
                a.ui.hover = Some(Hot::Titlebar);
                unsafe { SetCapture(hwnd) };
            } else {
                a.ui.mouse_down(lx, ly);
                a.flush_acts();
            }
            Some(0)
        }
        WM_LBUTTONUP => {
            let mut a = app.borrow_mut();
            let (px, py) = lp_xy(lparam);
            let sc = a.scale;
            let (lx, ly) = (px as f32 / sc, py as f32 / sc);
            a.sync_now();
            let was_drag = a.dragging;
            a.dragging = false;
            a.ui.dragging = false;
            if was_drag {
                a.ui.down = None;
                unsafe { ReleaseCapture() };
                a.ui.pointer_move(lx, ly);
            } else {
                a.ui.mouse_up(lx, ly);
            }
            a.flush_acts();
            Some(0)
        }
        WM_MOUSEWHEEL => {
            let mut a = app.borrow_mut();
            a.sync_now();
            let delta = (((wparam >> 16) & 0xffff) as i16) as f32;
            if a.ui.settings_wheel(delta) {
                a.flush_acts();
                wake_ui();
            }
            Some(0)
        }
        WM_SETCURSOR => {
            if (lparam & 0xffff) == 1 {
                let mut a = app.borrow_mut();
                a.sync_now();
                let cur = a.cursor();
                unsafe { SetCursor(cur) };
                return Some(1);
            }
            None
        }
        WM_KEYDOWN => {
            let mut a = app.borrow_mut();
            a.sync_now();
            let vk = wparam as u32;
            let handled = a.ui.key_down(vk);
            a.flush_acts();
            if handled {
                Some(0)
            } else if vk == 0x1B {
                // 无浮层可关闭时，Esc 收起面板（驻留托盘）
                a.hide_panel();
                Some(0)
            } else {
                None
            }
        }
        WM_CHAR => {
            let mut a = app.borrow_mut();
            a.sync_now();
            if let Some(ch) = char::from_u32(wparam as u32) {
                a.ui.char_input(ch);
                a.flush_acts();
            }
            Some(0)
        }
        // 系统编辑框：内容变化 / 回车提交 / Esc 收起
        WM_COMMAND => {
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            let id = (wparam & 0xFFFF) as u32;
            let ctl = lparam as *mut c_void;
            let e = EDIT_HWND.load(Ordering::Relaxed);
            if e != 0 && !ctl.is_null() && ctl as isize == e {
                let kind = EDIT_KIND.load(Ordering::Relaxed);
                if code == EN_CHANGE {
                    let mut buf = [0u16; 512];
                    let n = unsafe { GetWindowTextW(ctl, buf.as_mut_ptr(), buf.len() as i32) };
                    let s = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                    let mut a = app.borrow_mut();
                    a.ui.on_edit_text(kind, s);
                    a.flush_acts();
                    wake_ui();
                } else if code == BN_CLICKED && id == 0 {
                    // 回车（编辑框未设 ES_WANTRETURN 时 Enter 发 BN_CLICKED）
                    {
                        let mut a = app.borrow_mut();
                        a.ui.edit_enter(kind);
                        a.flush_acts();
                    }
                    if kind != 0 {
                        hide_overlay_edit();
                        unsafe { SetFocus(hwnd as *mut c_void) };
                    } else {
                        // 待办：保持编辑框打开以便连续添加，清空其文本
                        let empty = wide16("");
                        unsafe {
                            SetWindowTextW(e as *mut c_void, empty.as_ptr());
                            SetFocus(e as *mut c_void);
                        }
                    }
                    wake_ui();
                }
            }
            Some(0)
        }
        WM_APP_EDIT_CLOSE => {
            let kind = EDIT_KIND.load(Ordering::Relaxed);
            hide_overlay_edit();
            unsafe { SetFocus(hwnd as *mut c_void) };
            {
                let mut a = app.borrow_mut();
                a.ui.edit_closed(kind);
                a.flush_acts();
            }
            wake_ui();
            Some(0)
        }
        // 编辑框配色跟随面板主题
        WM_CTLCOLOREDIT => {
            let hdc = wparam as *mut c_void;
            let (bg, fg) = {
                let t = theme::pal();
                (colorref(t.surface), colorref(t.text))
            };
            unsafe {
                SetTextColor(hdc, fg);
                SetBkColor(hdc, bg);
            }
            static BRUSH: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
            static BRUSH_CLR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0xFFFF_FFFF);
            let cur = BRUSH_CLR.load(Ordering::Relaxed);
            if cur != bg {
                let old = BRUSH.swap(0, Ordering::SeqCst);
                if old != 0 {
                    unsafe { DeleteObject(old as *mut c_void) };
                }
                let b = unsafe { CreateSolidBrush(bg) };
                BRUSH.store(b as isize, Ordering::Relaxed);
                BRUSH_CLR.store(bg, Ordering::Relaxed);
            }
            Some(BRUSH.load(Ordering::Relaxed) as isize)
        }
        WM_TIMER => {
            // 守卫定时器：鼠标按下且位于面板外 → 自动收起（比等待失活更可靠）
            if wparam == 2 {
                if let Ok(mut a) = app.try_borrow_mut() {
                    if a.visible && !a.dragging {
                        let hwnd = a.hwnd;
                        let mut pt = Point::default();
                        unsafe { GetCursorPos(&mut pt) };
                        let mut rc = WinRect::default();
                        unsafe { GetWindowRect(hwnd, &mut rc) };
                        let inside = pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom;
                        if !inside {
                            let lb = unsafe { GetAsyncKeyState(1) } as u16 & 0x8000 != 0;
                            let rb = unsafe { GetAsyncKeyState(2) } as u16 & 0x8000 != 0;
                            let mb = unsafe { GetAsyncKeyState(4) } as u16 & 0x8000 != 0;
                            if (lb || rb || mb) && !a.settings_pinned {
                                a.hide_panel();
                            }
                        }
                    }
                }
            }
            None
        }
        WM_APP_TICK | WM_APP_NET => Some(0),
        _ => None,
    }
}

fn run() -> windows_canvas::Result<()> {
    // `zhishi-calendar.exe --exit`：安装包 / 更新流程用来请正在运行的实例正常退出（还原时钟并卸载钩子）
    if std::env::args().any(|a| a == "--exit") {
        let title = wide16("凡日历");
        let w = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !w.is_null() {
            unsafe { PostMessageW(w, WM_APP_EXIT, 0, 0) };
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        return Ok(());
    }
    update::cleanup_stale_files();
    let show_msg = unsafe { RegisterWindowMessageW(wide16("ZhishiCalendarShow").as_ptr()) };
    SHOW_MSG.store(show_msg, Ordering::Relaxed);
    // 单实例：已有实例则唤醒其显示并退出
    let mutex_name = wide16("Local\\ZhishiCalendar_SingleInstance");
    unsafe { SetLastError(0) };
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    if !mutex.is_null() && unsafe { GetLastError() } == 183 {
        unsafe { PostMessageW(0xFFFF as *mut c_void, show_msg, 0, 0) };
        return Ok(());
    }
    let sys_scale = dpi_scale(unsafe { GetDpiForSystem() });
    let t0 = Instant::now();
    let (today, hms) = now_parts();
    // 节假日：先应用本地缓存（如有），缺失或未覆盖下一年时再后台拉取一次
    let need_holiday = holiday::init(today.y);
    let mut ui = Ui::new(today, hms);
    let mut cfg = store::load();
    // 布局：自动=屏幕可用高度不足时使用左右布局；竖版 / 左右 按用户偏好
    ui.layout = store::layout_index(&cfg.layout);
    // 天气源与托盘偏好同步到视图层
    ui.wx_provider = if cfg.wx_provider == "qweather" { 1 } else { 0 };
    ui.qw_host = cfg.qw_host.clone();
    ui.qw_key = cfg.qw_key.clone();
    ui.tray_icon = cfg.tray_icon;
    // 待办数据加载（视图侧副本；变更由 flush_acts 落盘）
    ui.todos = zhishi_calendar::todo::load();
    ui.rebuild();
    ui.landscape = match ui.layout {
        1 => false,
        2 => true,
        _ => work_area_h_logical(sys_scale) < H as f32 + 24.0,
    };
    let mock_mode = std::env::var("ZHISHI_MOCK").is_ok();
    // 开机启动：默认开启，可在设置中关闭
    if cfg.auto_start.is_none() {
        cfg.auto_start = Some(true);
        store::save(&cfg);
    }
    let auto_start = cfg.auto_start.unwrap_or(true);
    if std::env::var_os("ZHISHI_DATA").is_none() {
        store::set_auto_start(auto_start);
    }
    ui.auto_start = auto_start;
    theme::apply_pref(&cfg.theme);
    ui.theme = theme::theme_index(&cfg.theme);
    if mock_mode {
        // 验收/调试：用内置模拟数据展示完整天气 UI
        ui.wx = WxView::Ok(zhishi_calendar::wx::mock());
    } else if cfg.is_city() {
        ui.wx_mode = WxMode::City;
        if let Some(c) = &cfg.city {
            ui.city_name = c.name.clone();
        }
        ui.wx = WxView::Loading {
            city: ui.city_name.clone(),
        };
    } else {
        ui.wx_mode = WxMode::Auto;
    }
    ui.pop.start = Some(0.0);
    ui.al_anim.start = Some(0.0);
    let (tx, rx) = channel::<NetMsg>();
    let app = Rc::new(RefCell::new(App {
        ui,
        t0,
        hwnd: std::ptr::null_mut(),
        scale: sys_scale,
        cur_dpi: 0,
        dragging: false,
        drag_cursor: (0, 0),
        drag_win: (0, 0),
        tracking: false,
        timer_ms: 0,
        panel_w: W as f32,
        panel_h: H as f32,
        cfg,
        city: api::default_city(),
        mock_mode,
        tx,
        rx,
        seq_wx: 0,
        seq_geo: 0,
        seq_search: 0,
        last_fetch: None,
        wx_loading: false,
        holiday_fetching: false,
        last_holiday_try: None,
        visible: false,
        was_active: false,
        settings_pinned: false,
        last_hide: None,
        last_toggle: None,
        clock_dll: std::ptr::null_mut(),
        clock_install: None,
        clock_uninstall: None,
        clock_detach: None,
        clock_hook: 0,
        last_clock_check: -100.0,
        last_theme_check: None,
        quitting: false,
        update_zip: None,
        update_started: false,
        stale_detach_tries: 0,
    }));
    let app_msg = app.clone();
    let window = Window::new("凡日历")
        .client_size(dpi_pixels(W, sys_scale), dpi_pixels(H, sys_scale))
        .style(WS_POPUP)
        .ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW)
        .visible(false)
        .on_message(move |hwnd, msg, wparam, lparam| handle_message(&app_msg, hwnd, msg, wparam, lparam))
        .create()?;

    let hwnd = window.hwnd() as usize;
    unsafe {
        // DWMWA_WINDOW_CORNER_PREFERENCE=33, DWMWCP_ROUND=2（Win11 22H2+ 生效，其余版本无操作）
        let pref: u32 = 2;
        DwmSetWindowAttribute(hwnd as *mut c_void, 33, &pref as *const u32 as *const c_void, 4);
        // DWMWA_BORDER_COLOR=34, DWMWA_COLOR_NONE（去掉 1px 系统描边）
        let none: u32 = 0xFFFF_FFFE;
        DwmSetWindowAttribute(hwnd as *mut c_void, 34, &none as *const u32 as *const c_void, 4);
    }
    let mut cur_dpi = unsafe { GetDpiForWindow(hwnd as *mut c_void) };
    if cur_dpi == 0 {
        cur_dpi = unsafe { GetDpiForSystem() };
    }
    let scale = dpi_scale(cur_dpi);
    APP_HWND.store(hwnd as isize, Ordering::Relaxed);
    // 低级鼠标钩子：拦截任务栏时钟区域点击（Win10/Win11 通用，不依赖时钟窗口消息）
    let mhook = unsafe {
        SetWindowsHookExW(
            14, // WH_MOUSE_LL
            (ll_mouse_proc as unsafe extern "system" fn(i32, usize, isize) -> isize) as usize,
            GetModuleHandleW(std::ptr::null()),
            0,
        )
    };
    MOUSE_HOOK.store(mhook, Ordering::Relaxed);
    let tray_visible = app.borrow().cfg.tray_icon;
    add_tray_icon(hwnd as *mut c_void, tray_visible);
    // GDI 光标（1px 宽，自绘闪烁光标另算）：主要供输入法定位候选窗
    unsafe { CreateCaret(hwnd as *mut c_void, std::ptr::null_mut(), 1, (22.0 * sys_scale) as u32) };
    {
        let mut a = app.borrow_mut();
        a.hwnd = hwnd as *mut c_void;
        a.cur_dpi = cur_dpi;
        a.scale = scale;
        if !a.mock_mode {
            if a.cfg.is_city() {
                let c = a.cfg.city.clone().unwrap_or_else(api::default_city);
                a.request_wx(c);
            } else {
                a.request_locate();
            }
        }
        // 凡日历：启动时不再自动检查更新（避免被上游版本覆盖）；
        // 手动入口保留在「设置 → 关于」，更新源已指向自己的 fork。
        if need_holiday && std::env::var("ZHISHI_NO_HOLIDAY").is_err() {
            a.request_holiday_check();
        }
    }
    // 默认走 WARP 软渲染（内存远低于硬件 D3D11）；ZHISHI_GPU=1 时启用硬件设备（调试用）。
    let device = if std::env::var("ZHISHI_GPU").is_ok() {
        GpuDevice::new_or_warp()?
    } else {
        GpuDevice::new_warp()?
    };
    let painter = Painter::new(&device);

    let (init_w, init_h) = {
        let a = app.borrow();
        (a.ui.panel_w(), zhishi_calendar::ui::panel_height(&painter, &a.ui))
    };
    app.borrow_mut().panel_w = init_w;
    app.borrow_mut().panel_h = init_h;
    let want_w = dpi_pixels(init_w.round() as i32, scale);
    let want_h = (init_h * scale).round() as i32;
    let (cw, ch) = window.client_size();
    if (cw, ch) != (want_w, want_h) {
        unsafe {
            SetWindowPos(
                hwnd as *mut c_void,
                std::ptr::null_mut(),
                0,
                0,
                want_w,
                want_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }
    let mut chain = device.create_swap_chain_for_window(&window, want_w as u32, want_h as u32)?;
    chain.set_dpi(96.0 * scale, 96.0 * scale);
    {
        let mut a = app.borrow_mut();
        a.panel_h = init_h;
        // 常驻托盘：默认不显示面板，点击任务栏时钟/托盘图标时才弹出（调试可用 ZHISHI_SHOW=1）
        if std::env::var("ZHISHI_SHOW").is_ok() {
            a.show_panel();
        }
    }

    // 计时线程：每秒唤醒重绘一次；启动后 3s 与之后每 60s 裁剪工作集。
    // 若设置了 ZHISHI_NOW（截图调试），不启动时钟线程。
    if std::env::var("ZHISHI_NOW").is_err() {
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut last = 255u16;
                let mut ticks: u32 = 0;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let mut st = SystemTime::default();
                    unsafe { GetLocalTime(&mut st) };
                    if st.second != last {
                        last = st.second;
                        ticks += 1;
                        unsafe { PostMessageW(hwnd as *mut c_void, WM_APP_TICK, 0, 0) };
                        if ticks == 3 || ticks % 60 == 0 {
                            trim_working_set();
                        }
                    }
                }
            })
            .ok();
    }

    let app_draw = app.clone();
    let mut caches_released = false;
    run_with(move || {
        // DPI 变化处理
        let dpi = unsafe { GetDpiForWindow(hwnd as *mut c_void) };
        if dpi != 0 && dpi != cur_dpi {
            let new_scale = dpi_scale(dpi);
            let logical_w = app_draw.borrow().panel_w;
            let logical_h = app_draw.borrow().panel_h;
            let (pw, ph) = (dpi_pixels(logical_w.round() as i32, new_scale), (logical_h * new_scale).round() as i32);
            unsafe {
                SetWindowPos(
                    hwnd as *mut c_void,
                    std::ptr::null_mut(),
                    0,
                    0,
                    pw,
                    ph,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if chain.resize(pw as u32, ph as u32).is_ok() {
                chain.set_dpi(96.0 * new_scale, 96.0 * new_scale);
                cur_dpi = dpi;
                app_draw.borrow_mut().scale = new_scale;
            }
        }

        let now = app_draw.borrow().now();
        // 布局选择：自动=可用高度不足时左右；竖版/左右=按用户偏好（不再因打开设置页切回竖版）
        {
            let mut a = app_draw.borrow_mut();
            let land = a.landscape_for(a.ui.layout);
            if a.ui.landscape != land {
                a.ui.landscape = land;
                a.ui.pointer_leave();
                a.ui.hover = None;
            }
        }
        // 尺寸自适应：宽度随布局变化、高度随内容增长；以右下角为锚点（弹窗从任务栏右下角弹出）
        let (need_w, need_h) = {
            let a = app_draw.borrow();
            (a.ui.panel_w(), zhishi_calendar::ui::panel_height(&painter, &a.ui))
        };
        if (need_w - app_draw.borrow().panel_w).abs() > 0.01 || (need_h - app_draw.borrow().panel_h).abs() > 0.01 {
            let mut a = app_draw.borrow_mut();
            let px_w = dpi_pixels(need_w.round() as i32, a.scale);
            let px_h = (need_h * a.scale).round() as i32;
            let mut rc = WinRect::default();
            unsafe { GetWindowRect(hwnd as *mut c_void, &mut rc) };
            unsafe {
                SetWindowPos(
                    hwnd as *mut c_void,
                    std::ptr::null_mut(),
                    rc.right - px_w,
                    rc.bottom - px_h,
                    px_w,
                    px_h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if chain.resize(px_w as u32, px_h as u32).is_ok() {
                chain.set_dpi(96.0 * a.scale, 96.0 * a.scale);
            }
            a.panel_w = need_w;
            a.panel_h = need_h;
        }
        // 面板隐藏一段时间后释放渲染缓存并裁剪工作集；重新显示时按需重建
        {
            let hidden = {
                let a = app_draw.borrow();
                !a.visible && a.last_hide.is_some_and(|t| t.elapsed().as_secs_f32() >= 20.0)
            };
            if !hidden {
                caches_released = false;
            } else if !caches_released {
                painter.release_caches();
                trim_working_set();
                caches_released = true;
            }
        }
        {
            let mut a = app_draw.borrow_mut();
            a.drain_net();
            // 刷新时钟与跨天状态
            let (today, hms) = now_parts();
            let date_changed = today != a.ui.today;
            a.ui.hms = hms;
            if date_changed {
                let was_today = a.ui.selected == a.ui.today;
                a.ui.today = today;
                if was_today {
                    a.ui.selected = today;
                    a.ui.view_y = today.y;
                    a.ui.view_m = today.m;
                }
                a.ui.rebuild();
            }
            a.ui.step(now);
            a.flush_acts();
            // 到点主动提醒：今日待办中 time <= now 且未提醒 → 弹置顶面板（休眠唤醒后同样补触发）
            if !a.mock_mode && a.ui.reminder.is_none() {
                let hm = (hms.0 as u8, hms.1 as u8);
                let due = zhishi_calendar::todo::due_now(&a.ui.todos, today, hm);
                if let Some(id) = due.first().copied() {
                    zhishi_calendar::todo::mark_notified(&mut a.ui.todos, id);
                    let mut anim = zhishi_calendar::anim::OneShot::new(0.2);
                    anim.fire(a.ui.now);
                    a.ui.reminder = Some(zhishi_calendar::ui::Reminder { id });
                    a.ui.reminder_anim = Some(anim);
                    zhishi_calendar::todo::save(&a.ui.todos);
                    // 面板未显示时强制弹出，确保提醒可见
                    if !a.visible {
                        a.show_panel();
                    }
                }
                // 跨日重置：昨日未触发的带时刻项不再自动弹
                if date_changed {
                    zhishi_calendar::todo::day_rollover(&mut a.ui.todos, today);
                    zhishi_calendar::todo::save(&a.ui.todos);
                }
            }
            if now - a.last_clock_check >= 3.0 {
                a.ensure_clock(now);
            }
            // 跟随系统外观：每 2 秒检查一次系统深浅色
            if a.ui.theme == 0 && a.last_theme_check.is_none_or(|t| t.elapsed().as_secs() >= 2) {
                a.last_theme_check = Some(Instant::now());
                let dark = store::system_dark_theme();
                if dark != theme::is_dark() {
                    theme::set_dark(dark);
                }
            }
            // 每 30 分钟自动刷新一次天气
            if !a.mock_mode
                && !a.wx_loading
                && a.last_fetch.is_none_or(|t| t.elapsed().as_secs() >= 1800)
            {
                let city = a.city.clone();
                a.request_wx(city);
            }
            // 每年 10~12 月：节假日数据缺下一年时自动每小时重试拉取，直到成功
            a.maybe_holiday_refresh();
        }

        {
            let a = app_draw.borrow();
            let s = chain.begin_draw()?;
            zhishi_calendar::ui::draw(&painter, &s, &a.ui);
            drop(s);
            let _ = chain.present()?;
            // 同步 GDI 光标位置：仅在系统编辑框未显示时接管（否则会与编辑框自身的光标打架，
            // 导致输入法候选窗在空输入时跑到左上角）
            if EDIT_SHOWN.load(Ordering::Relaxed) == 0 {
            unsafe {
                match a.ui.caret.get() {
                    Some((cx, cy)) => {
                        let px = (cx * a.scale).round() as i32;
                        let py = (cy * a.scale).round() as i32;
                        SetCaretPos(px, py);
                        ShowCaret(a.hwnd);
                        // 候选窗跟随光标（微软拼音等按此位置弹出）
                        set_ime_caret_pos(a.hwnd, px, py + (24.0 * a.scale) as i32);
                    }
                    None => {
                        HideCaret(a.hwnd);
                    }
                }
            }
            }
        }

        // 动画期间以 ~60fps 定时重绘，静止时停表（依赖秒级时钟线程唤醒）
        let anim = app_draw.borrow().ui.animating(now);
        app_draw.borrow_mut().set_timer(if anim { 15 } else { 0 });
        Ok(false)
    })?;
    Ok(())
}

fn main() {
    // 更新助手模式：`zhishi-calendar.exe --apply-update <zip> <target_dir> <pid>`
    if let Some(code) = update::maybe_run_helper() {
        std::process::exit(code);
    }
    let result = if let Ok(path) = std::env::var("ZHISHI_CAPTURE") {
        capture(&path)
    } else {
        run()
    };
    if let Err(e) = result {
        let _ = std::fs::write(
            std::env::temp_dir().join("zhishi-proto-error.log"),
            format!("{e:?}"),
        );
    }
}
