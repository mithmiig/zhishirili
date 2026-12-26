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

// 诊断日志（问题已定位，保留函数但默认关闭；需要排查时把 false 改成 true）
fn dbg_log(_msg: &str) {
    const ENABLED: bool = false;
    if !ENABLED {
        return;
    }
    #[allow(unreachable_code)]
    {
        use std::io::Write;
        let path = r"C:\Users\A\AppData\Local\Temp\fanclock.log";
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", _msg);
        }
    }
}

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

#[repr(C)]
#[derive(Clone, Copy)]
struct BlendFunction {
    blend_op: u8,              // AC_SRC_OVER
    blend_flags: u8,           // 0
    source_constant_alpha: u8, // 0-255
    alpha_format: u8,          // AC_SRC_ALPHA
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_ppm: i32,
    bi_y_ppm: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(ex: u32, cls: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: usize, hmod: *mut c_void, param: *mut c_void) -> Hwnd;
    fn RegisterClassExW(cls: *const WndclassexW) -> u16;
    fn SetLayeredWindowAttributes(hwnd: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
    fn UpdateLayeredWindow(hwnd: Hwnd, hdc_dst: *mut c_void, pos: *const Point, size: *const Point, src_dc: *mut c_void, src_pt: *const Point, key: u32, blend: *const BlendFunction, flags: u32) -> i32;
    fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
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
    fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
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
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(hdc: *mut c_void, bmi: *const BitmapInfo, usage: u32, bits: *mut *mut c_void, sec: *mut c_void, ofs: u32) -> *mut c_void;
    fn CreateCompatibleBitmap(hdc: *mut c_void, w: i32, h: i32) -> *mut c_void;
    fn BitBlt(dst: *mut c_void, x: i32, y: i32, w: i32, h: i32, src: *mut c_void, sx: i32, sy: i32, rop: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
    fn Sleep(ms: u32);
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(hkey: *mut c_void, subkey: *const u16, value: *const u16, flags: u32, typ: *mut u32, data: *mut c_void, cb: *mut u32) -> u32;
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


const WM_DESTROY: u32 = 0x0002;
const WM_SETTEXT: u32 = 0x000C;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const GWLP_WNDPROC: i32 = -4;
const TIMER_ID: usize = 0x7A69;
const ATTACH_MSG: u32 = 0x8005; // 与主程序约定的触发附着消息
/// 自投递消息：把「按文字实测宽度调整时钟窗口」推迟到正常消息循环里做
/// （不能在钩子回调 WH_CALLWNDPROC 里直接 SetWindowPos，避免重入 explorer 的消息处理）
const CLOCK_RESIZE_MSG: u32 = 0x0401;
/// 任务栏内部「问尺寸」消息（动态实测优效日历确认）：
///   · 发给 TrayClockWClass → 返回 (高 << 16) | 宽；
///   · 发给 TrayNotifyWnd   → 返回托盘期望尺寸（原值 + 时钟加宽的增量）。
/// explorer 重新布局托盘时会发它；不按协议回答，explorer 仍按 73px 布局并崩溃(0xc0000409)。
const CLOCK_QUERY_MSG: u32 = 0x0464;
const WM_WINDOWPOSCHANGING: u32 = 0x0046;
const WM_NOTIFY: u32 = 0x004E;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_NOOWNERZORDER: u32 = 0x0200;
const GWL_STYLE: i32 = -16;
const GW_HWNDNEXT: u32 = 2;
const WS_VISIBLE: isize = 0x1000_0000;
/// 时钟文字左右内边距（像素）
const CLOCK_PAD: i32 = 6;
/// 额外留白（像素）：实测 GetTextExtentPoint32W 返回的步进宽度比真实绘制墨迹窄 1~3px，
/// 再加几像素缓冲，避免最后一列笔画被裁（如「周六」的「六」）。
const CLOCK_EXTRA: i32 = 8;

// UpdateLayeredWindow 按像素 alpha 用
const ULW_ALPHA: u32 = 0x0000_0002;
const AC_SRC_OVER: u8 = 0x00;
const AC_SRC_ALPHA: u8 = 0x01;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const ANTIALIASED_QUALITY: u32 = 4;

static HOOK: AtomicIsize = AtomicIsize::new(0);
static LAST_KEY: AtomicI64 = AtomicI64::new(0);
/// 上次检测到的任务栏明暗：2 = 未检测，1 = 浅色，0 = 深色
static LIGHT_STATE: AtomicU32 = AtomicU32::new(2);
/// 时钟窗口期望的宽/高/字号（按两行文字实测宽度计算）
static DESIRED_W: AtomicU32 = AtomicU32::new(0);
static DESIRED_H: AtomicU32 = AtomicU32::new(0);
static DESIRED_FPX: AtomicU32 = AtomicU32::new(14);
/// 时钟窗口原生宽度（未接管前 explorer 给的宽度），退出/还原时用
static CLOCK_ORIG_W: AtomicU32 = AtomicU32::new(0);
/// explorer 最近一次给时钟窗口的「原始尺寸」（不含我们的加宽）。
/// TrayNotifyWnd 的 0x464 应答要加上 (期望宽 - 原始宽) 的增量，explorer 才会把托盘撑宽。
static ORIG_W: AtomicU32 = AtomicU32::new(0);
static ORIG_H: AtomicU32 = AtomicU32::new(0);
/// 被我们子类化的 TrayNotifyWnd 窗口
static NOTIFY_HWND: AtomicIsize = AtomicIsize::new(0);

#[repr(C)]
struct WindowPos {
    hwnd: Hwnd,
    hwnd_insert_after: Hwnd,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: u32,
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

static PROP_ORIG: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiClockOrigProc"));
static PROP_ON: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiClockOn"));
static PROP_NOTIFY_ORIG: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiNotifyOrigProc"));
static PROP_NOTIFY_ON: LazyLock<Vec<u16>> = LazyLock::new(|| w("ZhishiNotifyOn"));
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
        // 安装 panic 钩子（进程级，仅一次）：把 panic 信息写进日志，避免静默崩溃
        static HOOK_ONCE: std::sync::Once = std::sync::Once::new();
        HOOK_ONCE.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                dbg_log(&format!("!!! PANIC: {}", info));
            }));
        });
        if code >= 0 && lparam != 0 {
            let c = &*(lparam as *const CwpStruct);
            if c.message == ATTACH_MSG {
                // 用 catch_unwind 兜底，防止 panic 跨 FFI 边界把 explorer 整个搞崩
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    attach_all();
                }));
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
    dbg_log(&format!("attach_all: found {} clock(s)", cs.n));
    for i in 0..cs.n {
        attach_clock(cs.arr[i]);
    }
}

// ---------------------------------------------------------------------------
// 时钟窗口宽度自适应（参照优效日历 SystemClockHook 的动态实测结论）
//   · 动态观察优效日历启用时钟后的任务栏：TrayClockWClass 被加宽到 157px，
//     父窗口 TrayNotifyWnd 随之从 198 扩到 281，^ 按钮与 SysPager 图标自动左移、不遮不挡，
//     explorer 保持稳定不崩。它那边只是 SetWindowPos(clock, NULL, 0,0,宽,高,
//     SWP_NOMOVE|SWP_NOZORDER|SWP_NOACTIVATE|SWP_NOOWNERZORDER) —— 只改时钟窗口自己的尺寸，
//     不移动窗口、不碰父窗口，剩下的重排是 explorer 自己做的。
//   · 因此这里照做：实测文字宽度 → 只改时钟窗口自身的宽高。
// ---------------------------------------------------------------------------

/// 用桌面 DC 实测当前两行文本在指定字号下的最大像素宽度（纯测量）。
unsafe fn measure_clock_text_width(fpx: i32) -> i32 {
    let (line1, line2, _) = clock_lines();
    let w1: Vec<u16> = line1.encode_utf16().collect();
    let w2: Vec<u16> = line2.encode_utf16().collect();
    let sdc = GetDC(std::ptr::null_mut());
    if sdc.is_null() {
        return 0;
    }
    let font = CreateFontW(-fpx, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, FACE.as_ptr());
    if font.is_null() {
        ReleaseDC(std::ptr::null_mut(), sdc);
        return 0;
    }
    let old = SelectObject(sdc, font);
    let mut s1 = Size::default();
    let mut s2 = Size::default();
    GetTextExtentPoint32W(sdc, w1.as_ptr(), w1.len() as i32, &mut s1);
    GetTextExtentPoint32W(sdc, w2.as_ptr(), w2.len() as i32, &mut s2);
    SelectObject(sdc, old);
    DeleteObject(font);
    ReleaseDC(std::ptr::null_mut(), sdc);
    s1.cx.max(s2.cx)
}

/// 计算时钟窗口的目标 (宽, 高, 字号)：字号从「两行刚好占满任务栏高度」起步，
/// 宽度 = 文字实测宽度 + 左右内边距。
unsafe fn calc_clock_layout(hwnd: Hwnd) -> (i32, i32, i32) {
    let mut wr = Rect::default();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return (0, 0, 14);
    }
    let h = wr.bottom - wr.top;
    if h <= 6 {
        return (0, 0, 14);
    }
    // 字号系数 0.30：40px 高任务栏 → 12px 字，与优效日历一致（其 config 为 9pt，96DPI 下 = 12px，
    // 实测其截图：第一行墨迹宽 84px、第二行 143px，恰好等于本机 12px 微软雅黑的 88/144 步进宽）
    let mut fpx = ((h as f32) * 0.30).floor() as i32;
    if fpx < 8 {
        fpx = 8;
    }
    loop {
        let tw = measure_clock_text_width(fpx);
        if tw <= 0 {
            // 测量失败：保持现状
            return (wr.right - wr.left, h, fpx);
        }
        let want = tw + CLOCK_PAD * 2 + CLOCK_EXTRA;
        if want <= 480 || fpx <= 9 {
            return (want.max(73).min(480), h, fpx);
        }
        fpx -= 1;
    }
}

/// 幂等地按文字实测宽度调整时钟窗口的宽高。
/// 照抄优效日历 UpdateClockSize 的完整三连：
///   ① 让任务栏（Shell_TrayWnd）重排：InvalidateRect + SendMessage(WM_SIZE)
///      → explorer 重排时会发 0x464 问 TrayNotifyWnd / TrayClockWClass 要尺寸，
///        由 notify_wndproc / clock_wndproc 按协议回答（含加宽增量），
///        explorer 才会把 TrayNotifyWnd 撑宽、把 ^ 按钮和 SysPager 图标左移；
///   ② 再 SetWindowPos 把时钟窗口自身调到目标宽高（SWP_NOMOVE，不碰位置/父窗口）。
unsafe fn ensure_clock_size(hwnd: Hwnd) {
    if is_win11() {
        return;
    }
    let mut wr = Rect::default();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return;
    }
    if wr.bottom - wr.top <= 6 {
        return;
    }
    if CLOCK_ORIG_W.load(Ordering::Relaxed) == 0 {
        CLOCK_ORIG_W.store((wr.right - wr.left) as u32, Ordering::Relaxed);
    }
    if ORIG_W.load(Ordering::Relaxed) == 0 {
        ORIG_W.store(CLOCK_ORIG_W.load(Ordering::Relaxed), Ordering::Relaxed);
        ORIG_H.store((wr.bottom - wr.top) as u32, Ordering::Relaxed);
    }
    if taskbar_is_light(hwnd) {
        // 浅色任务栏交回系统原生绘制：保持原生宽度
        DESIRED_W.store(0, Ordering::Relaxed);
        return;
    }
    let (w, h, fpx) = calc_clock_layout(hwnd);
    if w <= 0 || h <= 0 {
        return;
    }
    DESIRED_W.store(w as u32, Ordering::Relaxed);
    DESIRED_H.store(h as u32, Ordering::Relaxed);
    DESIRED_FPX.store(fpx as u32, Ordering::Relaxed);
    if (wr.right - wr.left) == w && (wr.bottom - wr.top) == h {
        return; // 已达标
    }
    dbg_log(&format!(
        "ensure_clock_size: {}x{} -> {}x{} fpx={} orig={}x{}",
        wr.right - wr.left,
        wr.bottom - wr.top,
        w,
        h,
        fpx,
        ORIG_W.load(Ordering::Relaxed),
        ORIG_H.load(Ordering::Relaxed)
    ));
    let notify = GetParent(hwnd); // TrayNotifyWnd
    let tray = if notify.is_null() { notify } else { GetParent(notify) }; // Shell_TrayWnd
    if !tray.is_null() {
        InvalidateRect(tray, std::ptr::null(), 1);
        SendMessageW(tray, 0x0005 /*WM_SIZE*/, 0, 0);
    }
    SetWindowPos(
        hwnd,
        std::ptr::null_mut(),
        0,
        0,
        w,
        h,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
    );
}

/// 子类化 TrayNotifyWnd（托盘容器）：响应 0x464 尺寸询问 + 重排时钟右侧兄弟窗口。
unsafe fn attach_notify(notify: Hwnd) {
    if notify.is_null() {
        return;
    }
    if GetPropW(notify, PROP_NOTIFY_ON.as_ptr()).is_null() {
        let orig = GetWindowLongPtrW(notify, GWLP_WNDPROC);
        if orig == 0 {
            return;
        }
        SetPropW(notify, PROP_NOTIFY_ORIG.as_ptr(), orig as *mut c_void);
        SetPropW(notify, PROP_NOTIFY_ON.as_ptr(), 1 as *mut c_void);
        SetWindowLongPtrW(notify, GWLP_WNDPROC, notify_wndproc as usize as isize);
        dbg_log(&format!("attach_notify hwnd={:p} orig={:#x}", notify, orig));
    }
    NOTIFY_HWND.store(notify as isize, Ordering::Relaxed);
}

unsafe fn detach_notify() {
    let n = NOTIFY_HWND.swap(0, Ordering::Relaxed) as Hwnd;
    if n.is_null() {
        return;
    }
    let orig = GetPropW(n, PROP_NOTIFY_ORIG.as_ptr()) as isize;
    if orig != 0 {
        SetWindowLongPtrW(n, GWLP_WNDPROC, orig);
    }
    RemovePropW(n, PROP_NOTIFY_ORIG.as_ptr());
    RemovePropW(n, PROP_NOTIFY_ON.as_ptr());
}

unsafe fn attach_clock(hwnd: Hwnd) {
    dbg_log(&format!("attach_clock hwnd={:p}", hwnd));
    if hwnd.is_null() || !GetPropW(hwnd, PROP_ON.as_ptr()).is_null() {
        dbg_log("attach_clock: skip (null or already attached)");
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
    // 新附着：重置几何缓存；调整宽度必须延后到消息循环里做（钩子回调里不能同步 SetWindowPos）
    CLOCK_ORIG_W.store(0, Ordering::Relaxed);
    DESIRED_W.store(0, Ordering::Relaxed);
    DESIRED_H.store(0, Ordering::Relaxed);
    ORIG_W.store(0, Ordering::Relaxed);
    ORIG_H.store(0, Ordering::Relaxed);
    attach_notify(GetParent(hwnd));
    PostMessageW(hwnd, CLOCK_RESIZE_MSG, 0, 0);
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
    // 还原原生宽度（退出后交还系统）
    let ow = CLOCK_ORIG_W.load(Ordering::Relaxed) as i32;
    let want_before = DESIRED_W.load(Ordering::Relaxed) as i32;
    DESIRED_W.store(0, Ordering::Relaxed);
    DESIRED_H.store(0, Ordering::Relaxed);
    ORIG_W.store(0, Ordering::Relaxed);
    ORIG_H.store(0, Ordering::Relaxed);
    if ow > 0 && want_before != 0 && !is_win11() {
        let mut wr = Rect::default();
        if GetWindowRect(hwnd, &mut wr) != 0 && (wr.right - wr.left) != ow {
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, ow, wr.bottom - wr.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // 通知托盘重排回原生宽度
        let notify = GetParent(hwnd);
        let tray = if notify.is_null() { notify } else { GetParent(notify) };
        if !tray.is_null() {
            SendMessageW(tray, 0x0005 /*WM_SIZE*/, 0, 0);
        }
    }
    detach_notify();
    CLOCK_ORIG_W.store(0, Ordering::Relaxed);
    // 让时钟恢复系统绘制（只在返回后由消息循环异步重绘，避免在原窗口过程帧内同步重入绘制）
    InvalidateRect(hwnd, std::ptr::null(), 1);
}

// ---------------------------------------------------------------------------
// TrayNotifyWnd 子类过程（照抄优效日历 0x18001aa30）
//   · 0x464：先让 explorer 原窗口过程算原生应答，再把 low 字(水平任务栏的宽)
//            加上 (期望宽 - 原始宽) 的增量 → explorer 把 TrayNotifyWnd 撑宽；
//   · WM_NOTIFY 且 NMHDR.code == -902(0xFFFFFC7A)：explorer 重排托盘后，
//            把时钟右侧的兄弟窗口（铃铛等）从时钟右缘起依次摆开。
// ---------------------------------------------------------------------------

unsafe extern "system" fn notify_wndproc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    let orig = GetPropW(hwnd, PROP_NOTIFY_ORIG.as_ptr()) as isize;
    if orig == 0 {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let call_orig = |m: u32, wp: usize, lp: isize| -> isize {
        CallWindowProcW(orig as *mut c_void, hwnd, m, wp, lp)
    };
    if msg == CLOCK_QUERY_MSG {
        let dw = DESIRED_W.load(Ordering::Relaxed) as i32;
        let dh = DESIRED_H.load(Ordering::Relaxed) as i32;
        if dw > 0 && dh > 0 && !is_win11() {
            let res = call_orig(msg, wparam, lparam);
            let mut low = (res & 0xFFFF) as i32;
            let mut high = ((res >> 16) & 0xFFFF) as i32;
            let ow = ORIG_W.load(Ordering::Relaxed) as i32;
            let oh = ORIG_H.load(Ordering::Relaxed) as i32;
            let ow = if ow > 0 { ow } else { CLOCK_ORIG_W.load(Ordering::Relaxed) as i32 };
            let oh = if oh > 0 { oh } else { dh };
            if low > high {
                low += dw - ow;
            } else {
                high += dh - oh;
            }
            return (((high & 0xFFFF) as isize) << 16) | ((low & 0xFFFF) as isize);
        }
        return call_orig(msg, wparam, lparam);
    }
    if msg == WM_NOTIFY && lparam != 0 {
        let code = *((lparam + 0x10) as *const i32);
        let res = call_orig(msg, wparam, lparam);
        if code == -902 && !is_win11() {
            reposition_tray_siblings(hwnd);
        }
        return res;
    }
    call_orig(msg, wparam, lparam)
}

fn contains_u16(hay: &[u16], needle: &[u16]) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    for i in 0..=(hay.len() - needle.len()) {
        if &hay[i..i + needle.len()] == needle {
            return true;
        }
    }
    false
}

/// 时钟右侧的兄弟窗口（铃铛 TrayButton、显示桌面按钮等）从时钟右缘起依次摆开（不动 HwTrayWnd）。
unsafe fn reposition_tray_siblings(notify: Hwnd) {
    let clock = FindWindowExW(notify, std::ptr::null_mut(), CLS_CLOCK.as_ptr(), std::ptr::null());
    if clock.is_null() {
        return;
    }
    let mut cr = Rect::default();
    if GetClientRect(clock, &mut cr) == 0 {
        return;
    }
    let cw = cr.right;
    let ch = cr.bottom;
    if cw <= 0 || ch <= 0 {
        return;
    }
    let mut pt = Point { x: cr.left, y: cr.top };
    MapWindowPoints(clock, notify, &mut pt, 1);
    let horizontal = cw >= ch;
    let base = if horizontal { pt.x } else { pt.y };
    let mut start = if horizontal { pt.x + cw } else { pt.y + ch };
    let hwtray: [u16; 8] = ['H' as u16, 'w' as u16, 'T' as u16, 'r' as u16, 'a' as u16, 'y' as u16, 'W' as u16, 'n' as u16];
    let mut sib = GetWindow(clock, GW_HWNDNEXT);
    while !sib.is_null() {
        let mut sr = Rect::default();
        if GetClientRect(sib, &mut sr) != 0 {
            let sw = sr.right;
            let sh = sr.bottom;
            let mut sp = Point { x: sr.left, y: sr.top };
            MapWindowPoints(sib, notify, &mut sp, 1);
            let mut buf = [0u16; 64];
            let n = GetClassNameW(sib, buf.as_mut_ptr(), 64);
            let name = if n > 0 { &buf[..n as usize] } else { &buf[..0] };
            if !contains_u16(name, &hwtray) {
                if horizontal {
                    if sp.x >= base {
                        SetWindowPos(sib, std::ptr::null_mut(), start, sp.y, 0, 0, 0x0015 /*NOSIZE|NOZORDER|NOACTIVATE*/);
                        start += sw;
                    }
                } else if sp.y >= base {
                    SetWindowPos(sib, std::ptr::null_mut(), sp.x, start, 0, 0, 0x0015 /*NOSIZE|NOZORDER|NOACTIVATE*/);
                    start += sh;
                }
            }
        }
        sib = GetWindow(sib, GW_HWNDNEXT);
    }
}

// ---------------------------------------------------------------------------
// 子类化窗口过程
// ---------------------------------------------------------------------------

unsafe extern "system" fn clock_wndproc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    let orig = GetPropW(hwnd, PROP_ORIG.as_ptr()) as isize;
    if orig == 0 {
        dbg_log("clock_wndproc: orig=0 (not subclassed)");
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
        // 自投递：在正常消息循环里按文字实测宽度调整时钟窗口（钩子回调里不能同步 SetWindowPos）
        CLOCK_RESIZE_MSG => {
            ensure_clock_size(hwnd);
            0
        }
        // explorer 问时钟窗口「想要多大」：返回 (高 << 16) | 宽（同优效日历）
        CLOCK_QUERY_MSG => {
            let dw = DESIRED_W.load(Ordering::Relaxed) as isize;
            let dh = DESIRED_H.load(Ordering::Relaxed) as isize;
            if dw > 0 && dh > 0 && !is_win11() {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                if (style & WS_VISIBLE) != 0 {
                    return (dh << 16) | dw;
                }
                return 0;
            }
            call_orig(msg, wparam, lparam)
        }
        // explorer 想改时钟窗口尺寸时：记下它给的「原始尺寸」，并把尺寸钉回我们的目标宽高
        WM_WINDOWPOSCHANGING => {
            let dw = DESIRED_W.load(Ordering::Relaxed) as i32;
            let dh = DESIRED_H.load(Ordering::Relaxed) as i32;
            if dw > 0 && dh > 0 && !is_win11() && lparam != 0 {
                let wp = &mut *(lparam as *mut WindowPos);
                if (wp.flags & (SWP_NOSIZE | SWP_NOMOVE)) != 0 {
                    return 0;
                }
                if wp.cx > 0 && wp.cx != dw {
                    ORIG_W.store(wp.cx as u32, Ordering::Relaxed);
                }
                if wp.cy > 0 && wp.cy != dh {
                    ORIG_H.store(wp.cy as u32, Ordering::Relaxed);
                }
                if wp.x >= wp.y {
                    // 横向任务栏
                    wp.cx = dw;
                    wp.cy = dh;
                } else {
                    wp.cy = dh;
                }
                return 0;
            }
            call_orig(msg, wparam, lparam)
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                if is_win11() {
                    // Win11 保持系统原生绘制，系统自己的计时器负责刷新
                    return 0;
                }
                let mut st = SystemTime::default();
                GetLocalTime(&mut st);
                // 第一行带秒：每秒重绘一次（绘制用双缓冲，避免闪烁）
                let key = (st.year as i64) * 100_000_000_000
                    + (st.month as i64) * 1_000_000_000
                    + (st.day as i64) * 10_000_000
                    + (st.hour as i64) * 100_000
                    + (st.minute as i64) * 1_000
                    + (st.second as i64);
                let key_changed = key != LAST_KEY.load(Ordering::Relaxed);
                if key_changed {
                    LAST_KEY.store(key, Ordering::Relaxed);
                }
                // 尺寸纠偏：万一 explorer 把时钟改回原生宽度，就再按实测宽度调一次
                let want = DESIRED_W.load(Ordering::Relaxed) as i32;
                let mut wr = Rect::default();
                if want > 0 && GetWindowRect(hwnd, &mut wr) != 0 && (wr.right - wr.left) != want {
                    ensure_clock_size(hwnd);
                }
                // 任务栏主题（深/浅）变化时重绘一次：浅色主题下交回系统原生绘制
                let light = taskbar_is_light(hwnd) as u32;
                let prev = LIGHT_STATE.swap(light, Ordering::Relaxed);
                if prev != 2 && prev != light {
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                } else if key_changed {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            } else {
                call_orig(WM_TIMER, wparam, lparam)
            }
        }
        WM_PAINT => {
            static PAINT_LOGGED: AtomicU32 = AtomicU32::new(0);
            if PAINT_LOGGED.load(Ordering::Relaxed) < 3 {
                PAINT_LOGGED.fetch_add(1, Ordering::Relaxed);
                dbg_log(&format!("clock WM_PAINT win11={} light={}", is_win11(), taskbar_is_light(hwnd)));
            }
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
    // 临时：禁用 GetPixel 采样，测试它是否为 explorer 崩溃源
    if true {
        return None;
    }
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

/// 读注册表 AppsUseLightTheme 判断是否为浅色应用/任务栏模式。
/// 关键：绝不能用 GetPixel 采样任务栏——在任务栏线程消息循环里反复 GetPixel
/// 会导致 explorer.exe 崩溃（0xc0000409），这正是之前"全黑、点一下才出来"的真凶。
unsafe fn apps_use_light_theme() -> bool {
    let sub = w("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    // 任务栏/开始菜单的深浅色由 SystemUsesLightTheme 决定（AppsUseLightTheme 只管应用窗口）
    let val = w("SystemUsesLightTheme");
    let mut data: u32 = 0;
    let mut cb: u32 = 4;
    let res = RegGetValueW(
        0x8000_0001usize as *mut c_void, // HKEY_CURRENT_USER
        sub.as_ptr(),
        val.as_ptr(),
        0x10, // RRF_RT_REG_DWORD
        std::ptr::null_mut(),
        &mut data as *mut u32 as *mut c_void,
        &mut cb,
    );
    res == 0 && data == 1
}

/// 浅色任务栏判定（注册表代理，不用 GetPixel）。
unsafe fn taskbar_is_light(_hwnd: Hwnd) -> bool {
    apps_use_light_theme()
}

/// 自绘背景色（COLORREF 0x00BBGGRR）。
/// 实测任务栏（DWM 合成）会把子窗口画面与毛玻璃背景按约 0.72:0.28 混合：
/// 原来填 RGB(26,40,64) 实际显示成 (44,70,114)，比旁边的任务栏 (27,41,64) 明显发亮。
/// 任务栏自身底色接近纯黑，所以这里填纯黑，混合后正好与旁边的任务栏颜色一致。
unsafe fn taskbar_bg_color(_hwnd: Hwnd) -> u32 {
    0x0000_0000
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

    // 用采样到的任务栏底色填充（与任务栏融为一体，不再是突兀黑块），再直接画两行文字。
    let bg = taskbar_bg_color(hwnd);
    static PAINT2_LOGGED: AtomicU32 = AtomicU32::new(0);
    if PAINT2_LOGGED.load(Ordering::Relaxed) < 3 {
        PAINT2_LOGGED.fetch_add(1, Ordering::Relaxed);
        dbg_log(&format!("paint_clock: client w={} h={} bg={:06x}", w, h, bg));
    }
    // 必须用不透明底色填充：盖住原生时钟文字（否则会与自绘文字叠成重影）。
    // 底色填纯黑，经任务栏毛玻璃混合后与旁边任务栏同色（不能用 GetPixel 采样——那会崩 explorer）。
    // 双缓冲：先画到内存 DC 再一次性 BitBlt 到窗口，避免带秒每秒重绘时闪烁。
    let mem_dc = CreateCompatibleDC(hdc);
    let mem_bmp = if mem_dc.is_null() { std::ptr::null_mut() } else { CreateCompatibleBitmap(hdc, w, h) };
    if !mem_dc.is_null() && !mem_bmp.is_null() {
        let old = SelectObject(mem_dc, mem_bmp);
        let brush = CreateSolidBrush(bg);
        if !brush.is_null() {
            FillRect(mem_dc, &rc, brush);
            DeleteObject(brush);
        }
        draw_clock_text(mem_dc, w, h);
        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, 0x00CC_0020 /*SRCCOPY*/);
        SelectObject(mem_dc, old);
        DeleteObject(mem_bmp);
        DeleteDC(mem_dc);
    } else {
        if !mem_dc.is_null() {
            DeleteDC(mem_dc);
        }
        if !mem_bmp.is_null() {
            DeleteObject(mem_bmp);
        }
        let brush = CreateSolidBrush(bg);
        if !brush.is_null() {
            FillRect(hdc, &rc, brush);
            DeleteObject(brush);
        }
        draw_clock_text(hdc, w, h);
    }
    EndPaint(hwnd, &ps);
}

/// 两行时钟文字内容（同优效日历默认样式）：
///   第一行：时:分:秒 + 星期全称（有节日/节气时拼在行尾，如「16:40:05 星期六 圣诞节」）
///   第二行：公历年月日 + 农历（如「2026年12月26日 冬月十八」）
/// 第三项 has_fest：第一行是否带节日；无节日时第一行按优效日历的做法居中显示。
fn clock_lines() -> (String, String, bool) {
    let mut st = SystemTime::default();
    unsafe {
        GetLocalTime(&mut st);
    }
    let wd = ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"];
    let (fest, lunar) = day_texts(st.year as i32, st.month as u32, st.day as u32);
    let base = format!(
        "{:02}:{:02}:{:02} {}",
        st.hour,
        st.minute,
        st.second,
        wd[(st.dow as usize).min(6)]
    );
    let has_fest = !fest.is_empty();
    let line1 = if has_fest { format!("{} {}", base, fest) } else { base };
    let line2 = format!("{}年{}月{}日 {}", st.year, st.month, st.day, lunar);
    (line1, line2, has_fest)
}

/// 两行时钟文字（原生时钟窗口用，ClearType 实心背景）。
/// 字号取 calc_clock_layout 选好并存进 DESIRED_FPX 的值（窗口宽度已按该字号的实测文字宽扩好）。
unsafe fn draw_clock_text(hdc: *mut c_void, w: i32, h: i32) {
    let (line1, line2, has_fest) = clock_lines();
    let w1: Vec<u16> = line1.encode_utf16().collect();
    let w2: Vec<u16> = line2.encode_utf16().collect();

    let fpx = {
        let v = DESIRED_FPX.load(Ordering::Relaxed) as i32;
        if v >= 8 { v } else { 12 }
    };
    let pad = CLOCK_PAD;
    let font = CreateFontW(-fpx, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, FACE.as_ptr());
    if font.is_null() {
        return;
    }
    let old_font = SelectObject(hdc, font);
    SetBkMode(hdc, 1 /*TRANSPARENT*/);
    SetTextColor(hdc, 0x00FF_FFFF);
    // 行高取任务栏高度的一半（同优效日历：40px 任务栏 = 两行各 20px，文字在各自 20px 内垂直居中）
    let lh = (h / 2).max(1);
    let total = lh * 2;
    let top = (h - total) / 2;
    static DT_LOGGED: AtomicU32 = AtomicU32::new(0);
    if DT_LOGGED.load(Ordering::Relaxed) < 3 {
        DT_LOGGED.fetch_add(1, Ordering::Relaxed);
        dbg_log(&format!("draw_clock_text: w={} fpx={} line1=[{}] line2=[{}]", w, fpx, line1, line2));
    }
    // 第一行：无节日时整行居中（同优效日历）；带节日时左对齐
    let base_flags = 0x0004 /*DT_VCENTER*/ | 0x0020 /*DT_SINGLELINE*/ | 0x8000 /*DT_NOPREFIX*/;
    let mut r1 = if has_fest {
        Rect { left: pad, top, right: w - pad, bottom: top + lh }
    } else {
        Rect { left: 0, top, right: w, bottom: top + lh }
    };
    let f1 = if has_fest { 0x0000 /*DT_LEFT*/ } else { 0x0001 /*DT_CENTER*/ } | base_flags;
    // 第二行：左对齐（同优效日历）
    let mut r2 = Rect { left: pad, top: top + lh, right: w - pad, bottom: top + total };
    let f2 = 0x0000 /*DT_LEFT*/ | base_flags;
    DrawTextW(hdc, w1.as_ptr(), w1.len() as i32, &mut r1, f1);
    DrawTextW(hdc, w2.as_ptr(), w2.len() as i32, &mut r2, f2);
    SelectObject(hdc, old_font);
    DeleteObject(font);
}

// ---------------------------------------------------------------------------
// 顶层覆盖窗口（学优效日历的宽时钟思路）
// TrayNotifyWnd 只有 ~198px，时钟原生仅 73px，放不下两行大字；加宽父窗口 explorer 不配合。
// 因此另建一个顶层分层窗口，用 UpdateLayeredWindow 按像素 alpha 绘制：
//   · 只有文字像素不透明，其余全透明 → 透明区点击穿透到下层图标（音量/网络等可点），
//     文字区左键弹面板、右键菜单；
//   · 不用色键（color key），避免 ClearType 抗锯齿灰边导致的黑块。
// 覆盖层右缘对齐时钟右缘（铃铛左侧），左缘最多到 TrayNotifyWnd 左缘，文字右对齐，
// 秒数变化时每秒重绘一帧；创建即绘制，避免启动黑块或要点一下才出内容。
// ---------------------------------------------------------------------------

static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static MODULE: AtomicIsize = AtomicIsize::new(0);
static CLASS_OK: AtomicU32 = AtomicU32::new(0);
static OVERLAY_CLASS: LazyLock<Vec<u16>> = LazyLock::new(|| w("FanCalClockOverlay"));

unsafe extern "system" fn overlay_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        // 内容由 UpdateLayeredWindow 驱动，这里只做空验证避免重绘循环
        WM_PAINT => {
            let mut ps: PaintStruct = std::mem::zeroed();
            BeginPaint(hwnd, &mut ps);
            EndPaint(hwnd, &ps);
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
            dbg_log(&format!("overlay WM_DESTROY hwnd={:p}", hwnd));
            OVERLAY_HWND.store(0, Ordering::Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 创建（幂等）并把覆盖层摆到时钟位置。clock_rect = TrayClockWClass 屏幕矩形。
unsafe fn ensure_overlay(clock_hwnd: Hwnd, clock_rect: &Rect) {
    // 顶层覆盖层方案停用：每秒 UpdateLayeredWindow 重绘会触发 explorer 原生崩溃（0xc0000409），
    // 且顶层窗口难以盖在任务栏之上。改为在时钟窗口内直接绘制（见 paint_clock）。
    if true {
        return;
    }
    let h = clock_rect.bottom - clock_rect.top;
    if h <= 6 {
        return;
    }
    // install() 只在主程序进程里跑过；本函数在 explorer 进程内执行，
    // MODULE 是按进程隔离的静态变量，这里必须自己取一次 DLL 模块句柄，
    // 否则 RegisterClass/CreateWindow 用 NULL 实例句柄会失败。
    if MODULE.load(Ordering::Relaxed) == 0 {
        let mut hmod: *mut c_void = std::ptr::null_mut();
        // GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS(4) | UNCHANGED_REFCOUNT(2)
        GetModuleHandleExW(0x6, zhishi_clock_hook as usize as *const u16, &mut hmod);
        dbg_log(&format!("ensure_overlay: self GetModuleHandleExW hmod={:p} gle={}", hmod, GetLastError()));
        if !hmod.is_null() {
            MODULE.store(hmod as isize, Ordering::Relaxed);
        }
    }
    let right = clock_rect.right;
    // 左边界取父窗口（TrayNotifyWnd）左缘；找不到父时退化为时钟左缘。
    let mut left_bound = clock_rect.left;
    let parent = GetParent(clock_hwnd);
    if !parent.is_null() {
        let mut pr = Rect::default();
        if GetWindowRect(parent, &mut pr) != 0 {
            left_bound = pr.left;
        }
    }
    let w = (right - left_bound).max(40).min(320);
    let x = right - w;
    dbg_log(&format!("ensure_overlay: h={} right={} left_bound={} w={} x={} top={}", h, right, left_bound, w, x, clock_rect.top));

    let mut oh = OVERLAY_HWND.load(Ordering::Relaxed);
    if oh == 0 {
        if CLASS_OK.load(Ordering::Relaxed) == 0 {
            SetLastError(0);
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
            SetLastError(0);
            let atom = RegisterClassExW(&wc);
            let gle = GetLastError();
            dbg_log(&format!("ensure_overlay: RegisterClassExW atom={} gle={} module={:p} cursor={:p}", atom, gle, MODULE.load(Ordering::Relaxed) as *mut c_void, cursor));
            if atom == 0 && gle != 183 /*ERROR_CLASS_ALREADY_EXISTS*/ && gle != 1410 {
                dbg_log("ensure_overlay: RegisterClassExW FAILED, abort");
                return;
            }
            CLASS_OK.store(1, Ordering::Relaxed);
        }
        SetLastError(0);
        oh = CreateWindowExW(
            0x0008_0000 /*WS_EX_LAYERED*/
                | 0x0000_0008 /*WS_EX_TOPMOST*/
                | 0x0000_0080 /*WS_EX_TOOLWINDOW*/
                | 0x0800_0000, /*WS_EX_NOACTIVATE*/
            OVERLAY_CLASS.as_ptr(),
            std::ptr::null(),
            0x8000_0000, /*WS_POPUP*/
            x,
            clock_rect.top,
            w,
            h,
            std::ptr::null_mut(),
            0,
            MODULE.load(Ordering::Relaxed) as *mut c_void,
            std::ptr::null_mut(),
        ) as isize;
        if oh == 0 {
            dbg_log(&format!("ensure_overlay: CreateWindowExW FAILED gle={} x={} top={} w={} h={} module={:p}", GetLastError(), x, clock_rect.top, w, h, MODULE.load(Ordering::Relaxed) as *mut c_void));
            return;
        }
        // 不调用 SetLayeredWindowAttributes：内容完全由 UpdateLayeredWindow 按像素 alpha 驱动
        ShowWindow(oh as Hwnd, 4 /*SW_SHOWNOACTIVATE*/);
        OVERLAY_HWND.store(oh, Ordering::Relaxed);
        dbg_log(&format!("ensure_overlay: created oh={:p} visible={}", oh as Hwnd, IsWindowVisible(oh as Hwnd) != 0));
    } else {
        // 任务栏移动/重建/缩放：纠偏位置与尺寸
        SetWindowPos(oh as Hwnd, 0 as Hwnd, x, clock_rect.top, w, h, 0x10 /*SWP_NOACTIVATE*/);
    }
    // 立即绘制（含创建首帧），避免启动时黑块或要点一下才出内容
    overlay_redraw();
}

/// 用 32 位 BGRA 位图 + UpdateLayeredWindow 重绘覆盖层：文字白色、其余像素 alpha=0。
unsafe fn overlay_redraw() {
    let oh = OVERLAY_HWND.load(Ordering::Relaxed) as Hwnd;
    if oh.is_null() {
        return;
    }
    let mut wr = Rect::default();
    if GetWindowRect(oh, &mut wr) == 0 {
        return;
    }
    let w = wr.right - wr.left;
    let h = wr.bottom - wr.top;
    if w <= 4 || h <= 4 {
        return;
    }

    let screen_dc = GetDC(std::ptr::null_mut());
    let mem_dc = CreateCompatibleDC(screen_dc);
    let mut bmi = BitmapInfo {
        header: BitmapInfoHeader {
            bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            bi_width: w,
            bi_height: -h, // 顶向下
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: BI_RGB,
            bi_size_image: 0,
            bi_x_ppm: 0,
            bi_y_ppm: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        },
        colors: 0,
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    ReleaseDC(std::ptr::null_mut(), screen_dc);
    if mem_dc.is_null() || bmp.is_null() || bits.is_null() {
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !mem_dc.is_null() {
            DeleteDC(mem_dc);
        }
        return;
    }
    // 先清零：所有像素 (B,G,R,A)=(0,0,0,0) 完全透明
    std::ptr::write_bytes(bits as *mut u8, 0u8, (w as usize) * (h as usize) * 4);
    let old_bmp = SelectObject(mem_dc, bmp);
    draw_overlay_text(mem_dc, w, h);
    premultiply_white(bits, w, h);
    // 诊断：统计不透明像素数量，确认文字是否真的画进了位图
    {
        let mut opaque = 0usize;
        let npx = (w as usize) * (h as usize);
        let pb = bits as *mut u8;
        for i in 0..npx {
            if *pb.add(i * 4 + 3) > 0 {
                opaque += 1;
            }
        }
        static PIX_LOGGED: AtomicU32 = AtomicU32::new(0);
        if PIX_LOGGED.swap(1, Ordering::Relaxed) == 0 {
            dbg_log(&format!("overlay_redraw: opaque_pixels={}/{}", opaque, npx));
        }
    }

    let blend = BlendFunction {
        blend_op: AC_SRC_OVER,
        blend_flags: 0,
        source_constant_alpha: 255,
        alpha_format: AC_SRC_ALPHA,
    };
    let src_pt = Point { x: 0, y: 0 };
    // 关键：位图此刻仍选入 mem_dc，UpdateLayeredWindow 才能读到画好的文字；
    // 必须等它返回后再取消选入，否则传到窗口的是默认 1×1 空位图（什么都不显示）。
    let r = UpdateLayeredWindow(
        oh,
        std::ptr::null_mut(),
        std::ptr::null(),
        std::ptr::null(),
        mem_dc,
        &src_pt,
        0,
        &blend,
        ULW_ALPHA,
    );
    static ULW_LOGGED: AtomicU32 = AtomicU32::new(0);
    if ULW_LOGGED.swap(1, Ordering::Relaxed) == 0 {
        dbg_log(&format!("overlay_redraw: w={} h={} ULW ret={} gle={}", w, h, r, GetLastError()));
    }

    SelectObject(mem_dc, old_bmp);
    DeleteObject(bmp);
    DeleteDC(mem_dc);
}

/// 在内存 DC 上右对齐绘制两行时钟文字（白色、灰度抗锯齿、透明背景）。
unsafe fn draw_overlay_text(hdc: *mut c_void, w: i32, h: i32) {
    let (line1, line2, _) = clock_lines();
    let w1: Vec<u16> = line1.encode_utf16().collect();
    let w2: Vec<u16> = line2.encode_utf16().collect();
    let pad = (w / 28).max(2);
    let max_w = w - pad * 2;
    let mut fpx = ((h as f32) * 0.42).floor() as i32;
    if fpx < 8 {
        fpx = 8;
    }
    let mut s1 = Size::default();
    let mut s2 = Size::default();
    let mut font: *mut c_void = std::ptr::null_mut();
    let mut old_font: *mut c_void = std::ptr::null_mut();
    for _ in 0..14 {
        let f = CreateFontW(
            -fpx, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0,
            ANTIALIASED_QUALITY, // 灰度 AA：透明背景上无 ClearType 彩色镶边
            0,
            FACE.as_ptr(),
        );
        if f.is_null() {
            break;
        }
        old_font = SelectObject(hdc, f);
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
        SetTextColor(hdc, 0x00FF_FFFF); // 白 (BGR)
        let lh = ((fpx as f32) * 1.18).round() as i32;
        let total = lh * 2;
        let top = (h - total) / 2;
        // 右对齐：每行右缘 = 覆盖层右缘 - 内边距（停在铃铛左侧），向左延伸
        let right = w - pad;
        let mut r1 = Rect { left: right - s1.cx, top, right, bottom: top + lh };
        let mut r2 = Rect { left: right - s2.cx, top: top + lh, right, bottom: top + total };
        let flags = 0x0000 /*DT_LEFT*/ | 0x0004 /*DT_VCENTER*/ | 0x0020 /*DT_SINGLELINE*/ | 0x8000 /*DT_NOPREFIX*/;
        DrawTextW(hdc, w1.as_ptr(), w1.len() as i32, &mut r1, flags);
        DrawTextW(hdc, w2.as_ptr(), w2.len() as i32, &mut r2, flags);
        SelectObject(hdc, old_font);
        DeleteObject(font);
    }
}

/// 把位图中文字像素的灰度当作 alpha，并预乘为白色（B=G=R=A）。
/// 背景已清零为 (0,0,0,0) 保持全透明。
unsafe fn premultiply_white(bits: *mut c_void, w: i32, h: i32) {
    let n = (w as usize) * (h as usize);
    let p = bits as *mut u8;
    for i in 0..n {
        let b = *p.add(i * 4);
        let g = *p.add(i * 4 + 1);
        let r = *p.add(i * 4 + 2);
        let a = b.max(g).max(r);
        *p.add(i * 4) = a;
        *p.add(i * 4 + 1) = a;
        *p.add(i * 4 + 2) = a;
        *p.add(i * 4 + 3) = a;
    }
}

unsafe fn destroy_overlay() {
    let oh = OVERLAY_HWND.swap(0, Ordering::Relaxed);
    if oh != 0 {
        DestroyWindow(oh as Hwnd);
    }
}
