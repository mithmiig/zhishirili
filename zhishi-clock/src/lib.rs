//! 任务栏时钟接管（注入 explorer.exe 的子类化模块，仅本地使用）。
//!
//! 由主程序 `LoadLibrary` 后调用 `zhishi_clock_install()` 注入任务栏线程：
//! 子类化 `TrayClockWClass` 窗口，拦截绘制为两行（时间+星期 / 日期），
//! 并拦截左键单击，通知凡日历主窗口弹出/收起面板。

#![allow(non_snake_case, unused)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, AtomicIsize, AtomicU32, Ordering};
use std::sync::LazyLock;

type Hwnd = *mut c_void;
type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;
type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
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
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    cx: i32,
    cy: i32,
}

#[repr(C)]
struct WndclassexW {
    cb_size: u32,
    style: u32,
    lpfn_wndproc: usize,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    hinstance: *mut c_void,
    hicon: *mut c_void,
    hcursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    hicon_sm: *mut c_void,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(ex: u32, cls: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: usize, hmod: *mut c_void, param: *mut c_void) -> Hwnd;
    fn RegisterClassExW(cls: *const WndclassexW) -> u16;
    fn SetLayeredWindowAttributes(hwnd: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
    fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn LoadCursorW(hmod: *mut c_void, name: *const u16) -> *mut c_void;
    fn CallNextHookEx(hhk: *mut c_void, code: i32, wparam: usize, lparam: isize) -> isize;
    fn CallWindowProcW(prev: *mut c_void, hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowsHookExW(idhook: i32, lpfn: *const c_void, hmod: *mut c_void, tid: u32) -> *mut c_void;
    fn UnhookWindowsHookEx(hhk: *mut c_void) -> i32;
    fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, v: isize) -> isize;
    fn GetPropW(hwnd: Hwnd, name: *const u16) -> *mut c_void;
    fn SetPropW(hwnd: Hwnd, name: *const u16, data: *mut c_void) -> i32;
    fn RemovePropW(hwnd: Hwnd, name: *const u16) -> *mut c_void;
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class: *const u16, title: *const u16) -> Hwnd;
    fn EnumWindows(cb: usize, lparam: isize) -> i32;
    fn EnumChildWindows(parent: Hwnd, cb: usize, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    fn GetClassNameW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SendMessageTimeoutW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize, flags: u32, timeout: u32, result: *mut usize) -> isize;
    fn InvalidateRect(hwnd: Hwnd, rect: *const c_void, erase: i32) -> i32;
    fn UpdateWindow(hwnd: Hwnd) -> i32;
    fn SetTimer(hwnd: Hwnd, id: usize, elapse: u32, func: usize) -> usize;
    fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDC(hwnd: Hwnd) -> *mut c_void;
    fn ReleaseDC(hwnd: Hwnd, dc: *mut c_void) -> i32;
    fn GetPixel(dc: *mut c_void, x: i32, y: i32) -> u32;
    fn GetDpiForWindow(hwnd: Hwnd) -> u32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn SetCapture(hwnd: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn GetLocalTime(st: *mut SystemTime);
    fn DrawTextW(hdc: *mut c_void, text: *const u16, len: i32, rect: *mut Rect, flags: u32) -> i32;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> *mut c_void;
    fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> i32;
    fn FillRect(hdc: *mut c_void, rect: *const Rect, brush: *mut c_void) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetParent(hwnd: Hwnd) -> Hwnd;
    fn MapWindowPoints(from: Hwnd, to: Hwnd, pts: *mut Point, n: u32) -> i32;
    fn GetDoubleClickTime() -> u32;
}

#[repr(C)]
struct PaintStruct {
    hdc: *mut c_void,
    f_erase: i32,
    rc_paint: Rect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_prec: u32,
        clip_prec: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, obj: *mut c_void) -> *mut c_void;
    fn DeleteObject(obj: *mut c_void) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, s: *const u16, len: i32, sz: *mut Size) -> i32;
    fn CreateSolidBrush(color: u32) -> *mut c_void;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn Sleep(ms: u32);
}

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    csd: [u16; 128],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
}

/// 是否 Windows 11（内部版本 >= 22000）。
/// Win11 任务栏是 XAML 合成的，TrayClockWClass 的 GDI 自绘叠加方式与 Win10 不同，
/// 在 Win11 上保持系统原生绘制，只保留点击/右键拦截，避免背景块或双绘风险。
fn is_win11() -> bool {
    static CACHE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let mut vi: OsVersionInfoW = std::mem::zeroed();
        vi.size = std::mem::size_of::<OsVersionInfoW>() as u32;
        RtlGetVersion(&mut vi) == 0 && vi.major >= 10 && vi.build >= 22000
    })
}


const WM_SETTEXT: u32 = 0x000C;
const WM_PAINT: u32 = 0x000F;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const GWLP_WNDPROC: i32 = -4;
const TIMER_ID: usize = 0x7A69;
const ATTACH_MSG: u32 = 0x8005; // 与主程序约定的触发附着消息

static HOOK: AtomicIsize = AtomicIsize::new(0);
static LAST_KEY: AtomicI64 = AtomicI64::new(0);
/// 上次检测到的任务栏明暗：2 = 未检测，1 = 浅色，0 = 深色
static LIGHT_STATE: AtomicU32 = AtomicU32::new(2);

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

static PROP_ORIG: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiClockOrigProc"));
static PROP_ON: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiClockOn"));
static CLS_SHELL: LazyLock<Vec<u16>> = LazyLock::new(|| w("Shell_TrayWnd"));
static CLS_SECONDARY: LazyLock<Vec<u16>> = LazyLock::new(|| w("Shell_SecondaryTrayWnd"));
static CLS_NOTIFY: LazyLock<Vec<u16>> = LazyLock::new(|| w("TrayNotifyWnd"));
static CLS_CLOCK: LazyLock<Vec<u16>> = LazyLock::new(|| w("TrayClockWClass"));
static MAIN_TITLE: LazyLock<Vec<u16>> = LazyLock::new(|| w("凡日历"));
const TOGGLE_MSG_ID: u32 = 0x8006;
const DETACH_MSG_ID: u32 = 0x8007;
const MENU_MSG_ID: u32 = 0x8008;

static FACE: LazyLock<Vec<u16>> = LazyLock::new(|| w("Microsoft YaHei UI"));
static EMPTY: LazyLock<Vec<u16>> = LazyLock::new(|| w(""));

// ---------------------------------------------------------------------------
// 对外接口
// ---------------------------------------------------------------------------

/// 安装全局消息钩子（注入任务栏线程），返回钩子句柄（0 = 失败）。
#[no_mangle]
pub extern "system" fn zhishi_clock_install() -> isize {
    unsafe {
        let cur = HOOK.load(Ordering::Relaxed);
        if cur != 0 {
            // 已安装过：补发一次附着消息（任务栏可能被重建）
            send_attach();
            return cur;
        }
        let mut hmod: *mut c_void = std::ptr::null_mut();
        // GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS(4) | UNCHANGED_REFCOUNT(2)
        GetModuleHandleExW(0x6, zhishi_clock_install as *const u16, &mut hmod);
        if hmod.is_null() {
            return 0;
        }
        MODULE.store(hmod as isize, Ordering::Relaxed);
        let tray = FindWindowW(CLS_SHELL.as_ptr(), std::ptr::null());
        if tray.is_null() {
            return 0;
        }
        let tid = GetWindowThreadProcessId(tray, std::ptr::null_mut());
        if tid == 0 {
            return 0;
        }
        let hk = SetWindowsHookExW(4 /*WH_CALLWNDPROC*/, zhishi_clock_hook as usize as *const c_void, hmod, tid);
        if hk.is_null() {
            return 0;
        }
        HOOK.store(hk as isize, Ordering::Relaxed);
        send_attach();
        hk as isize
    }
}

/// 卸载钩子（主程序退出时调用）。
#[no_mangle]
pub extern "system" fn zhishi_clock_uninstall(hk: isize) {
    unsafe {
        destroy_overlay();
        if hk != 0 {
            UnhookWindowsHookEx(hk as *mut c_void);
        }
        let cur = HOOK.load(Ordering::Relaxed);
        if cur == hk {
            HOOK.store(0, Ordering::Relaxed);
        }
    }
}

/// 通知任务栏时钟窗口还原为系统原生样式（同步等待处理完成，确保之后卸载钩子安全）。
///
/// 必须先确认时钟窗口上的接管属性已被清掉才能返回：只要还有一个窗口仍是我们的子类化窗口过程，
/// 主程序随后 `UnhookWindowsHookEx` 会让本 DLL 从 explorer 卸载，窗口过程指针就悬空了，
/// explorer 下次绘制时钟时会触发 CFG 快速失败（0xc0000409）崩溃。
/// 因此这里带重试与校验：explorer 线程偶尔繁忙导致单次 3s 超时时，继续等待并重试几轮。
#[no_mangle]
pub extern "system" fn zhishi_clock_detach() {
    unsafe {
        for attempt in 0..4 {
            let mut cs = Clocks {
                arr: [std::ptr::null_mut(); 8],
                n: 0,
            };
            EnumWindows(enum_tray as usize, &mut cs as *mut Clocks as isize);
            let mut pending = false;
            for i in 0..cs.n {
                let hwnd = cs.arr[i];
                let mut out: usize = 0;
                SendMessageTimeoutW(hwnd, DETACH_MSG_ID, 0, 0, 0x0002, 3000, &mut out);
                if !GetPropW(hwnd, PROP_ON.as_ptr()).is_null() {
                    pending = true;
                }
            }
            if !pending {
                return;
            }
            if attempt < 3 {
                Sleep(120);
            }
        }
    }
}

/// WH_CALLWNDPROC 的 lParam 结构。
#[repr(C)]
struct CwpStruct {
    lparam: isize,
    wparam: usize,
    message: u32,
    hwnd: Hwnd,
}

/// 线程钩子回调（在任务栏线程执行）：收到触发消息时执行附着。
#[no_mangle]
pub extern "system" fn zhishi_clock_hook(code: i32, wparam: usize, lparam: isize) -> isize {
    unsafe {
        if code >= 0 && lparam != 0 {
            let c = &*(lparam as *const CwpStruct);
            if c.message == ATTACH_MSG {
                attach_all();
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }
}

// ---------------------------------------------------------------------------
// 查找与附着
// ---------------------------------------------------------------------------

struct Clocks {
    arr: [Hwnd; 8],
    n: usize,
}

/// 同步发送触发消息（CALLWNDPROC 钩子只拦截 SendMessage，不拦截 posted 消息）。
fn send_attach() {
    unsafe {
        let mut cs = Clocks {
            arr: [std::ptr::null_mut(); 8],
            n: 0,
        };
        EnumWindows(enum_tray as usize, &mut cs as *mut Clocks as isize);
        for i in 0..cs.n {
            SendMessageW(cs.arr[i], ATTACH_MSG, 0, 0);
        }
    }
}

unsafe extern "system" fn enum_tray(hwnd: Hwnd, lparam: isize) -> i32 {
    let mut buf = [0u16; 48];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), 48);
    if n <= 0 {
        return 1;
    }
    let name = &buf[..n as usize];
    let shell: &[u16] = &CLS_SHELL[..CLS_SHELL.len() - 1];
    let sec: &[u16] = &CLS_SECONDARY[..CLS_SECONDARY.len() - 1];
    if name == shell || name == sec {
        if let Some(c) = find_clock(hwnd) {
            let cs = &mut *(lparam as *mut Clocks);
            if cs.n < cs.arr.len() {
                cs.arr[cs.n] = c;
                cs.n += 1;
            }
        }
    }
    1
}

unsafe fn find_clock(tray: Hwnd) -> Option<Hwnd> {
    let notify = FindWindowExW(tray, std::ptr::null_mut(), CLS_NOTIFY.as_ptr(), std::ptr::null());
    if !notify.is_null() {
        let c = FindWindowExW(notify, std::ptr::null_mut(), CLS_CLOCK.as_ptr(), std::ptr::null());
        if !c.is_null() {
            return Some(c);
        }
    }
    let c = FindWindowExW(tray, std::ptr::null_mut(), CLS_CLOCK.as_ptr(), std::ptr::null());
    if !c.is_null() {
        return Some(c);
    }
    let mut found: Hwnd = std::ptr::null_mut();
    EnumChildWindows(tray, enum_find_clock as usize, &mut found as *mut Hwnd as isize);
    if found.is_null() {
        None
    } else {
        Some(found)
    }
}

unsafe extern "system" fn enum_find_clock(hwnd: Hwnd, lparam: isize) -> i32 {
    let mut buf = [0u16; 48];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), 48);
    let clock: &[u16] = &CLS_CLOCK[..CLS_CLOCK.len() - 1];
    if n > 0 && &buf[..n as usize] == clock {
        *(lparam as *mut Hwnd) = hwnd;
        return 0;
    }
    1
}

unsafe fn attach_all() {
    let mut cs = Clocks {
        arr: [std::ptr::null_mut(); 8],
        n: 0,
    };
    EnumWindows(enum_tray as usize, &mut cs as *mut Clocks as isize);
    for i in 0..cs.n {
        attach_clock(cs.arr[i]);
    }
}

/// 加宽时钟窗口以容纳两行文本。
/// 时钟是 TrayNotifyWnd 的子窗口：先向左加宽父窗口，再把子窗口向左扩展（右缘不动）。
/// 安全策略：每一步都校验结果，父窗口不配合或子窗口被推出可视区时，
/// 恢复原始几何并放弃加宽（保持原生宽度，时间开头可见，绝不出现整块空白）。
static CLOCK_ORIG: std::sync::Mutex<Option<(Rect, Rect)>> = std::sync::Mutex::new(None);
/// 0=尝试加宽；1=已放弃（保持原生几何）
static CLOCK_GIVEUP: AtomicU32 = AtomicU32::new(0);

unsafe fn ensure_clock_width(hwnd: Hwnd) {
    const SWP: u32 = 0x4 | 0x10; // SWP_NOZORDER | SWP_NOACTIVATE
    if CLOCK_GIVEUP.load(Ordering::Relaxed) != 0 {
        return;
    }
    let mut wr = Rect::default();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return;
    }
    let h = wr.bottom - wr.top;
    if h <= 6 {
        return;
    }
    // 目标宽度随任务栏高度缩放（更宽 → 字号可以更大）
    let target = ((h as f32) * 6.2).round() as i32;
    let parent = GetParent(hwnd);
    if parent.is_null() {
        return;
    }
    let mut pr = Rect::default();
    if GetWindowRect(parent, &mut pr) == 0 {
        return;
    }
    // 记录原始几何（首次）
    {
        let mut guard = CLOCK_ORIG.lock().unwrap();
        if guard.is_none() {
            *guard = Some((wr, pr));
        }
    }
    let cur = wr.right - wr.left;
    let child_new_left = wr.right - target;
    let parent_ok = pr.left <= child_new_left - 4;
    let child_ok = cur >= target - 2;
    if parent_ok && child_ok {
        return; // 已达标
    }
    let pw = pr.right - pr.left;
    let ph = pr.bottom - pr.top;
    // 1) 父窗口加宽（带范围保护）
    if !parent_ok {
        let d = pr.left - (child_new_left - 4);
        if d <= 0 || d > 320 || pw + d > pw * 3 {
            CLOCK_GIVEUP.store(1, Ordering::Relaxed);
            return;
        }
        SetWindowPos(parent, std::ptr::null_mut(), pr.left - d, pr.top, pw + d, ph, SWP);
        GetWindowRect(parent, &mut pr);
        if pr.left > child_new_left - 4 {
            // explorer 拒绝了父窗口调整：不动子窗口，保持原生避免空白
            CLOCK_GIVEUP.store(1, Ordering::Relaxed);
            return;
        }
    }
    // 2) 子窗口加宽并校验与父窗口的相交性
    if !child_ok {
        let mut np = Point { x: child_new_left, y: wr.top };
        MapWindowPoints(std::ptr::null_mut(), parent, &mut np, 1);
        SetWindowPos(hwnd, std::ptr::null_mut(), np.x, np.y, target, h, SWP);
        let mut nr = Rect::default();
        GetWindowRect(hwnd, &mut nr);
        let overlap = nr.right > pr.left && nr.left < pr.right && nr.bottom > pr.top && nr.top < pr.bottom;
        let sane = nr.right - nr.left >= target - 4 && nr.top >= pr.top - 4 && nr.bottom <= pr.bottom + 4;
        if !overlap || !sane {
            // 结果异常：恢复原始几何并放弃
            let orig = CLOCK_ORIG.lock().unwrap().map(|(c, _)| c).unwrap_or(nr);
            let mut op = Point { x: orig.left, y: orig.top };
            MapWindowPoints(std::ptr::null_mut(), parent, &mut op, 1);
            SetWindowPos(hwnd, std::ptr::null_mut(), op.x, op.y, orig.right - orig.left, orig.bottom - orig.top, SWP);
            CLOCK_GIVEUP.store(1, Ordering::Relaxed);
        }
    }
}

unsafe fn attach_clock(hwnd: Hwnd) {
    if hwnd.is_null() || !GetPropW(hwnd, PROP_ON.as_ptr()).is_null() {
        return;
    }
    let orig = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
    if orig == 0 {
        return;    }
    SetPropW(hwnd, PROP_ORIG.as_ptr(), orig as *mut c_void);
    SetPropW(hwnd, PROP_ON.as_ptr(), 1 as *mut c_void);
    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, clock_wndproc as usize as isize);
    SetTimer(hwnd, TIMER_ID, 1000, 0);
    LAST_KEY.store(0, Ordering::Relaxed);
    LIGHT_STATE.store(2, Ordering::Relaxed);
    // 新附着：重置加宽状态并重试（任务栏可能已重建）
    CLOCK_GIVEUP.store(0, Ordering::Relaxed);
    *CLOCK_ORIG.lock().unwrap() = None;
    ensure_clock_width(hwnd);
    // 顶层覆盖窗口：不受 TrayNotifyWnd 198px 宽度裁剪限制，两行大字完整显示
    let mut cr = Rect::default();
    if GetWindowRect(hwnd, &mut cr) != 0 {
        ensure_overlay(&cr);
    }
    InvalidateRect(hwnd, std::ptr::null(), 1);
    UpdateWindow(hwnd);
}

unsafe fn detach_clock(hwnd: Hwnd) {
    let orig = GetPropW(hwnd, PROP_ORIG.as_ptr()) as isize;
    if orig == 0 {
        return;
    }
    destroy_overlay();
    KillTimer(hwnd, TIMER_ID);
    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, orig);
    RemovePropW(hwnd, PROP_ORIG.as_ptr());
    RemovePropW(hwnd, PROP_ON.as_ptr());
    LAST_KEY.store(0, Ordering::Relaxed);
    LIGHT_STATE.store(2, Ordering::Relaxed);
    // 让时钟恢复系统绘制（只在返回后由消息循环异步重绘，避免在原窗口过程帧内同步重入绘制）
    InvalidateRect(hwnd, std::ptr::null(), 1);
}

// ---------------------------------------------------------------------------
// 子类化窗口过程
// ---------------------------------------------------------------------------

unsafe extern "system" fn clock_wndproc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    let orig = GetPropW(hwnd, PROP_ORIG.as_ptr()) as isize;
    if orig == 0 {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let call_orig = |m: u32, wp: usize, lp: isize| -> isize {
        CallWindowProcW(orig as *mut c_void, hwnd, m, wp, lp)
    };
    if msg == WM_LBUTTONDOWN {
        SetCapture(hwnd);
        return 0;
    }
    if msg == WM_LBUTTONUP {
        ReleaseCapture();
        notify_toggle();
        return 0;
    }
    if msg == WM_RBUTTONDOWN {
        return 0;
    }
    if msg == WM_RBUTTONUP {
        notify_menu();
        return 0;
    }
    if msg == DETACH_MSG_ID {
        detach_clock(hwnd);
        return 0;
    }
    match msg {
        WM_TIMER => {
            if wparam == TIMER_ID {
                if is_win11() {
                    // Win11 保持系统原生绘制，系统自己的计时器负责刷新
                    return 0;
                }
                let mut st = SystemTime::default();
                GetLocalTime(&mut st);
                // LAST_KEY 纳入秒：显示到秒后需每秒重绘（WM_TIMER 已是 1000ms）
                let key = (st.year as i64) * 100_000_000_00
                    + (st.month as i64) * 1_000_000_00
                    + (st.day as i64) * 1_000_000
                    + (st.hour as i64) * 10_000
                    + (st.minute as i64) * 100
                    + st.second as i64;
                let key_changed = key != LAST_KEY.load(Ordering::Relaxed);
                if key_changed {
                    LAST_KEY.store(key, Ordering::Relaxed);
                }
                // 宽度可能被 explorer 重置（任务栏重建/缩放），每秒纠偏
                ensure_clock_width(hwnd);
                // 任务栏主题（深/浅）变化时重绘一次：浅色主题下交回系统原生绘制
                let light = taskbar_is_light(hwnd) as u32;
                let prev = LIGHT_STATE.swap(light, Ordering::Relaxed);
                // 覆盖层跟随重绘与定位（任务栏移动/重建时纠偏）
                let oh = OVERLAY_HWND.load(Ordering::Relaxed);
                if oh != 0 {
                    let mut cr = Rect::default();
                    if GetWindowRect(hwnd, &mut cr) != 0 {
                        ensure_overlay(&cr);
                    }
                }
                if prev != 2 && prev != light {
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                    if oh != 0 {
                        InvalidateRect(oh as Hwnd, std::ptr::null(), 1);
                    }
                } else if key_changed {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    if oh != 0 {
                        InvalidateRect(oh as Hwnd, std::ptr::null(), 1);
                    }
                }
                0
            } else {
                call_orig(WM_TIMER, wparam, lparam)
            }
        }
        WM_PAINT => {
            if is_win11() || taskbar_is_light(hwnd) {
                // Win11：保持系统原生样式；浅色任务栏：黑色加法填充会变成白字贴浅底，同样交回原窗口过程
                call_orig(WM_PAINT, wparam, lparam)
            } else {
                paint_clock(hwnd);
                0
            }
        }
        WM_ERASEBKGND => {
            if is_win11() || taskbar_is_light(hwnd) {
                call_orig(WM_ERASEBKGND, wparam, lparam)
            } else {
                1
            }
        }
        WM_LBUTTONDBLCLK => 0,
        _ => call_orig(msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// 任务栏明暗检测
// ---------------------------------------------------------------------------

unsafe fn screen_pixel(x: i32, y: i32) -> Option<u32> {
    let sw = GetSystemMetrics(0 /*SM_CXSCREEN*/);
    let sh = GetSystemMetrics(1 /*SM_CYSCREEN*/);
    if x < 0 || y < 0 || x >= sw || y >= sh {
        return None;
    }
    let sdc = GetDC(std::ptr::null_mut());
    if sdc.is_null() {
        return None;
    }
    let px = GetPixel(sdc, x, y);
    ReleaseDC(std::ptr::null_mut(), sdc);
    if px == 0xFFFF_FFFF || px == 0xFFFF_FFFE {
        None
    } else {
        Some(px)
    }
}

/// 采样时钟窗口紧邻的任务栏像素，平均亮度 >= 150 认为是浅色任务栏。
unsafe fn taskbar_is_light(hwnd: Hwnd) -> bool {
    let mut wr = Rect::default();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return false;
    }
    let cy = (wr.top + wr.bottom) / 2 + (wr.bottom - wr.top) / 6;
    // 只取时钟左右两侧（同一任务栏横带内）；上下方向可能超出任务栏落到桌面壁纸
    let pts = [
        (wr.left - 4, cy),
        (wr.left - 10, cy),
        (wr.right + 4, cy),
        (wr.right + 10, cy),
    ];
    let mut sum = 0u32;
    let mut n = 0u32;
    for (x, y) in pts {
        if let Some(px) = screen_pixel(x, y) {
            let r = px & 0xff;
            let g = (px >> 8) & 0xff;
            let b = (px >> 16) & 0xff;
            sum += (r * 299 + g * 587 + b * 114) / 1000;
            n += 1;
        }
    }
    n > 0 && sum / n >= 150
}

unsafe fn notify_toggle() {
    let app = FindWindowW(std::ptr::null(), MAIN_TITLE.as_ptr());
    if app.is_null() {
        return;
    }
    PostMessageW(app, TOGGLE_MSG_ID, 0, 0);
}

unsafe fn notify_menu() {
    let app = FindWindowW(std::ptr::null(), MAIN_TITLE.as_ptr());
    if app.is_null() {
        return;
    }
    PostMessageW(app, MENU_MSG_ID, 0, 0);
}

// ---------------------------------------------------------------------------
// 农历与节日（路线 A：DLL 自包含，用 tyme4rs 本地计算，不依赖主进程）
// 规则与主程序 calendar.rs 保持一致，注意双向同步。
// ---------------------------------------------------------------------------

use tyme4rs::tyme::solar::SolarDay;
use tyme4rs::tyme::Culture;

const L_MONTH: [&str; 12] = ["正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "冬", "腊"];
const L_DAY_1_10: [&str; 10] = ["初", "十", "廿", "三", "四", "五", "六", "七", "八", "九"];

fn lunar_day_name(d: i32) -> String {
    if d <= 10 {
        format!("初{}", ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"][d as usize - 1])
    } else if d < 20 {
        format!("十{}", ["一", "二", "三", "四", "五", "六", "七", "八", "九"][d as usize - 11])
    } else if d == 20 {
        "二十".to_string()
    } else if d < 30 {
        format!("廿{}", ["一", "二", "三", "四", "五", "六", "七", "八", "九"][d as usize - 21])
    } else {
        "三十".to_string()
    }
}

fn lunar_month_cn(month: i32, is_leap: bool) -> String {
    format!("{}{}月", if is_leap { "闰" } else { "" }, L_MONTH[(month - 1).clamp(0, 11) as usize])
}

/// 公历节日表（比主程序旧表更全，含圣诞节；与 calendar.rs SOLAR_FEST 保持同步）。
const SOLAR_FEST: [(u32, u32, &str); 12] = [
    (1, 1, "元旦"),
    (2, 14, "情人节"),
    (3, 8, "妇女节"),
    (5, 1, "劳动节"),
    (5, 4, "青年节"),
    (6, 1, "儿童节"),
    (7, 1, "建党节"),
    (8, 1, "建军节"),
    (9, 10, "教师节"),
    (10, 1, "国庆节"),
    (12, 24, "平安夜"),
    (12, 25, "圣诞节"),
];

fn lunar_festival(month: i32, day: i32, is_leap: bool, month_days: i32) -> &'static str {
    if is_leap {
        return "";
    }
    match (month, day) {
        (1, 1) => "春节",
        (1, 15) => "元宵节",
        (5, 5) => "端午节",
        (7, 7) => "七夕",
        (8, 15) => "中秋节",
        (9, 9) => "重阳节",
        (12, 8) => "腊八节",
        (12, d) if d == month_days => "除夕",
        _ => "",
    }
}

/// 当日展示信息：(节日名, 农历「冬月十七」式短写)。
fn day_texts(y: i32, m: u32, d: u32) -> (String, String) {
    let s = SolarDay::from_ymd(y as isize, m as usize, d as usize);
    let l = s.get_lunar_day();
    let is_leap = l.get_lunar_month().is_leap();
    let lm = l.get_month().abs() as i32;
    let ld = l.get_day() as i32;
    let lmd = l.get_lunar_month().get_day_count() as i32;
    let mut fest = SOLAR_FEST
        .iter()
        .find(|(fm, fd, _)| *fm == m && *fd == d)
        .map(|(_, _, n)| n.to_string())
        .unwrap_or_default();
    if fest.is_empty() {
        fest = lunar_festival(lm, ld, is_leap, lmd).to_string();
    }
    if fest.is_empty() {
        let td = s.get_term_day();
        if td.get_day_index() == 0 {
            fest = td.get_solar_term().get_name();
        }
    }
    let lunar = format!("{}{}", lunar_month_cn(lm, is_leap), lunar_day_name(ld));
    (fest, lunar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_texts_xmas_2026() {
        // 与主程序/目标效果图一致：2026-12-25 = 农历冬月十七，圣诞节
        let (fest, lunar) = day_texts(2026, 12, 25);
        assert_eq!(fest, "圣诞节");
        assert_eq!(lunar, "冬月十七");
    }

    #[test]
    fn day_texts_lunar_festival() {
        // 2026-02-17 = 农历正月初一（春节）
        let (fest, lunar) = day_texts(2026, 2, 17);
        assert_eq!(fest, "春节");
        assert_eq!(lunar, "正月初一");
    }

    #[test]
    fn day_texts_plain_day() {
        // 无节日无节气时留空，农历正常
        let (fest, lunar) = day_texts(2026, 12, 26);
        assert_eq!(fest, "");
        assert_eq!(lunar, "冬月十八");
    }
}

// ---------------------------------------------------------------------------
// 绘制（完全自绘：填任务栏底色 + 两行文字）
// ---------------------------------------------------------------------------

unsafe fn paint_clock(hwnd: Hwnd) {
    let mut ps: PaintStruct = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }
    let mut rc = Rect::default();
    GetClientRect(hwnd, &mut rc);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w <= 6 || h <= 6 {
        EndPaint(hwnd, &ps);
        return;
    }

    // 窗口表面按加法方式合成：纯黑填充等于透明（透出任务栏底色），文字用白色叠加。
    let brush = CreateSolidBrush(0x0000_0000);
    if !brush.is_null() {
        FillRect(hdc, &rc, brush);
        DeleteObject(brush);
    }
    // 顶层覆盖窗口存在时：原生时钟只压黑（文字由覆盖层绘制），避免双重影
    if OVERLAY_HWND.load(Ordering::Relaxed) != 0 {
        EndPaint(hwnd, &ps);
        return;
    }
    draw_clock_text(hdc, w, h);
    EndPaint(hwnd, &ps);
}

/// 两行时钟文字（原生时钟窗口与顶层覆盖窗口共用）。
unsafe fn draw_clock_text(hdc: *mut c_void, w: i32, h: i32) {
    let mut st = SystemTime::default();
    GetLocalTime(&mut st);
    let wd = ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"];
    let (fest, lunar) = day_texts(st.year as i32, st.month as u32, st.day as u32);
    // 第一行：时间(到秒) + 周几 + 节日；第二行：阳历年月日 + 农历月日（目标效果图）
    let line1 = if fest.is_empty() {
        format!("{:02}:{:02}:{:02} {}", st.hour, st.minute, st.second, wd[(st.dow as usize).min(6)])
    } else {
        format!("{:02}:{:02}:{:02} {} {}", st.hour, st.minute, st.second, wd[(st.dow as usize).min(6)], fest)
    };
    let line2 = format!("{:04}年{:02}月{:02}日 {}", st.year, st.month, st.day, lunar);
    let w1: Vec<u16> = line1.encode_utf16().collect();
    let w2: Vec<u16> = line2.encode_utf16().collect();

    // 字号自适应：从「两行刚好占满任务栏高度」的大字号起步，宽度放不下才逐级缩小。
    // （此前只从 36% 高度起步且不会放大，窗口加宽后字号白白浪费）
    let pad = (w / 28).max(2);
    let max_w = w - pad * 2;
    let mut fpx = ((h as f32) * 0.42).floor() as i32;
    if fpx < 8 {
        fpx = 8;
    }
    let mut font: *mut c_void = std::ptr::null_mut();
    let mut old_font: *mut c_void = std::ptr::null_mut();
    for _ in 0..12 {
        let f = CreateFontW(
            -fpx,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            FACE.as_ptr(),
        );
        if f.is_null() {
            break;
        }
        old_font = SelectObject(hdc, f);
        let mut s1 = Size::default();
        let mut s2 = Size::default();
        GetTextExtentPoint32W(hdc, w1.as_ptr(), w1.len() as i32, &mut s1);
        GetTextExtentPoint32W(hdc, w2.as_ptr(), w2.len() as i32, &mut s2);
        if s1.cx.max(s2.cx) <= max_w || fpx <= 8 {
            font = f;
            break;
        }
        SelectObject(hdc, old_font);
        DeleteObject(f);
        old_font = std::ptr::null_mut();
        fpx -= 1;
    }

    if !font.is_null() {
        SetBkMode(hdc, 1 /*TRANSPARENT*/);
        SetTextColor(hdc, 0x00FF_FFFF);
        let lh = ((fpx as f32) * 1.18).round() as i32;
        let total = lh * 2;
        let top = (h - total) / 2;
        // 目标效果图为左对齐排版
        let mut r1 = Rect {
            left: pad,
            top,
            right: w - pad,
            bottom: top + lh,
        };
        let mut r2 = Rect {
            left: pad,
            top: top + lh,
            right: w - pad,
            bottom: top + total,
        };
        let flags = 0x0000 /*DT_LEFT*/ | 0x0004 /*DT_VCENTER*/ | 0x0020 /*DT_SINGLELINE*/ | 0x8000 /*DT_NOPREFIX*/;
        DrawTextW(hdc, w1.as_ptr(), w1.len() as i32, &mut r1, flags);
        DrawTextW(hdc, w2.as_ptr(), w2.len() as i32, &mut r2, flags);
        SelectObject(hdc, old_font);
        DeleteObject(font);
    }
}

// ---------------------------------------------------------------------------
// 顶层覆盖窗口（学优效日历的宽时钟思路）
// TrayNotifyWnd 只有 ~198px 且 explorer 拒绝其变宽，子窗口超出父边界会被裁剪。
// 因此另建一个顶层分层窗口（黑色为透明色键、只占任务栏高度条带），
// 悬浮绘制两行大字；透明区域点击可穿透到下层图标，文字区域点击弹面板。
// ---------------------------------------------------------------------------

static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static MODULE: AtomicIsize = AtomicIsize::new(0);
static CLASS_OK: AtomicU32 = AtomicU32::new(0);
static OVERLAY_CLASS: LazyLock<Vec<u16>> = LazyLock::new(|| w("FanCalClockOverlay"));

unsafe extern "system" fn overlay_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_PAINT => {
            let mut ps: PaintStruct = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                let mut rc = Rect::default();
                GetClientRect(hwnd, &mut rc);
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                // 色键色填充 = 全透明，只留文字
                let brush = CreateSolidBrush(0x0000_0000);
                if !brush.is_null() {
                    FillRect(hdc, &rc, brush);
                    DeleteObject(brush);
                }
                if w > 6 && h > 6 {
                    draw_clock_text(hdc, w, h);
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_LBUTTONUP => {
            notify_toggle();
            0
        }
        WM_RBUTTONUP => {
            notify_menu();
            0
        }
        WM_DESTROY => {
            OVERLAY_HWND.store(0, Ordering::Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 创建（幂等）并把覆盖层摆到时钟位置。clock_rect = TrayClockWClass 屏幕矩形。
unsafe fn ensure_overlay(clock_rect: &Rect) {
    let mut oh = OVERLAY_HWND.load(Ordering::Relaxed);
    if oh == 0 {
        if CLASS_OK.load(Ordering::Relaxed) == 0 {
            let cursor = LoadCursorW(std::ptr::null_mut(), 32512usize as *const u16); // IDC_ARROW
            let wc = WndclassexW {
                cb_size: std::mem::size_of::<WndclassexW>() as u32,
                style: 0,
                lpfn_wndproc: overlay_proc as usize,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                hinstance: MODULE.load(Ordering::Relaxed) as *mut c_void,
                hicon: std::ptr::null_mut(),
                hcursor: cursor,
                hbr_background: std::ptr::null_mut(),
                lpsz_menu_name: std::ptr::null(),
                lpsz_class_name: OVERLAY_CLASS.as_ptr(),
                hicon_sm: std::ptr::null_mut(),
            };
            if RegisterClassExW(&wc) == 0 {
                return;
            }
            CLASS_OK.store(1, Ordering::Relaxed);
        }
        let h = clock_rect.bottom - clock_rect.top;
        let wdt = (h as f32 * 6.2) as i32;
        let x = clock_rect.right - wdt;
        oh = CreateWindowExW(
            0x0008_0000 /*WS_EX_LAYERED*/ | 0x0000_0008 /*WS_EX_TOPMOST*/ | 0x0000_0080 /*WS_EX_TOOLWINDOW*/,
            OVERLAY_CLASS.as_ptr(),
            std::ptr::null(),
            0x8000_0000 /*WS_POPUP*/,
            x,
            clock_rect.top,
            wdt,
            h,
            std::ptr::null_mut(),
            0,
            MODULE.load(Ordering::Relaxed) as *mut c_void,
            std::ptr::null_mut(),
        ) as isize;
        if oh == 0 {
            return;
        }
        // 黑色 = 透明；非黑像素可见且可点，透明像素点击穿透
        SetLayeredWindowAttributes(oh as Hwnd, 0x0000_0000, 0, 0x1 /*LWA_COLORKEY*/);
        ShowWindow(oh as Hwnd, 4 /*SW_SHOWNOACTIVATE*/);
        OVERLAY_HWND.store(oh, Ordering::Relaxed);
    } else {
        let h = clock_rect.bottom - clock_rect.top;
        let wdt = (h as f32 * 6.2) as i32;
        let x = clock_rect.right - wdt;
        SetWindowPos(oh as Hwnd, 0 as Hwnd, x, clock_rect.top, wdt, h, 0x10 /*SWP_NOACTIVATE*/);
    }
}

unsafe fn destroy_overlay() {
    let oh = OVERLAY_HWND.swap(0, Ordering::Relaxed);
    if oh != 0 {
        DestroyWindow(oh as Hwnd);
    }
}
