//! 配置持久化：%APPDATA%\ZhishiCalendar\config.json（天气模式 + 指定城市 + 开机启动偏好），
//! 以及 HKCU\...\Run 开机启动项读写。

use std::ffi::c_void;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::api::City;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedConfig {
    /// "auto" | "city"
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub city: Option<City>,
    /// 开机自动启动偏好；None = 尚未设置（按默认开启处理）
    #[serde(default)]
    pub auto_start: Option<bool>,
    /// 外观："system"（默认，跟随系统）| "light" | "dark"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 布局："auto"（默认，可用高度不足时切左右）| "portrait" | "landscape"
    #[serde(default = "default_layout")]
    pub layout: String,
    /// 天气数据源："openmeteo"（默认）| "qweather"
    #[serde(default = "default_wx_provider")]
    pub wx_provider: String,
    /// 和风账号专属 API Host（形如 xxx.qweatherapi.com，不含 https://）。
    /// 凭据只存本机 config.json，绝不写入源码或提交到仓库。
    #[serde(default)]
    pub qw_host: String,
    /// 和风 API Key（同上，仅本地保存）
    #[serde(default)]
    pub qw_key: String,
    /// 是否显示托盘图标（凡日历默认隐藏；任务栏时钟右键菜单可完成全部操作）
    #[serde(default)]
    pub tray_icon: bool,
}

fn default_wx_provider() -> String {
    "openmeteo".into()
}

fn default_mode() -> String {
    "auto".into()
}

fn default_theme() -> String {
    "system".into()
}

fn default_layout() -> String {
    "auto".into()
}

/// 布局偏好（0=自动，1=竖版，2=左右）→ 配置字符串。
pub fn layout_pref(i: u8) -> &'static str {
    match i {
        1 => "portrait",
        2 => "landscape",
        _ => "auto",
    }
}

/// 配置字符串 → 布局偏好索引。
pub fn layout_index(pref: &str) -> u8 {
    match pref {
        "portrait" => 1,
        "landscape" => 2,
        _ => 0,
    }
}

impl Default for SavedConfig {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            city: None,
            auto_start: None,
            theme: default_theme(),
            layout: default_layout(),
            wx_provider: default_wx_provider(),
            qw_host: String::new(),
            qw_key: String::new(),
            tray_icon: false,
        }
    }
}

impl SavedConfig {
    pub fn is_city(&self) -> bool {
        self.mode == "city"
    }
}

/// 配置目录：%APPDATA%\ZhishiCalendar；设置 ZHISHI_DATA 时改用它（测试实例与真实实例隔离）。
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZHISHI_DATA") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ZhishiCalendar")
}

/// 缓存目录：%LOCALAPPDATA%\ZhishiCalendar（更新包、天气/节假日缓存）；设置 ZHISHI_DATA 时共用该目录。
pub fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZHISHI_DATA") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ZhishiCalendar")
}

fn file() -> PathBuf {
    dir().join("config.json")
}

pub fn load() -> SavedConfig {
    std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice::<SavedConfig>(&b).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &SavedConfig) {
    let d = dir();
    if std::fs::create_dir_all(&d).is_err() {
        return;
    }
    if let Ok(b) = serde_json::to_vec_pretty(cfg) {
        let _ = std::fs::write(file(), b);
    }
}

// ---------------------------------------------------------------------------
// 开机启动：HKCU\Software\Microsoft\Windows\CurrentVersion\Run
// ---------------------------------------------------------------------------

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(hkey: *mut c_void, sub: *const u16, options: u32, sam: u32, result: *mut *mut c_void) -> i32;
    fn RegSetValueExW(hkey: *mut c_void, name: *const u16, reserved: u32, ty: u32, data: *const u8, cb: u32) -> i32;
    fn RegDeleteValueW(hkey: *mut c_void, name: *const u16) -> i32;
    fn RegCloseKey(hkey: *mut c_void) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const HKEY_CURRENT_USER: usize = 0x8000_0001;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_NAME: &str = "ZhishiCalendar";

fn open_run(sam: u32) -> *mut c_void {
    let sub = wide(RUN_KEY);
    let mut h: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER as *mut c_void, sub.as_ptr(), 0, sam, &mut h) };
    if rc == 0 { h } else { std::ptr::null_mut() }
}

/// 写入或移除开机启动项；返回是否成功（移除时本就不存在也算成功）。
pub fn set_auto_start(enabled: bool) -> bool {
    let h = open_run(if enabled { 0x0002 /*KEY_SET_VALUE*/ } else { 0x0002 });
    if h.is_null() {
        return false;
    }
    let name = wide(RUN_NAME);
    let ok = if enabled {
        match std::env::current_exe() {
            Ok(p) => {
                let cmd = format!("\"{}\"", p.display());
                let w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                unsafe {
                    RegSetValueExW(
                        h,
                        name.as_ptr(),
                        0,
                        1, /*REG_SZ*/
                        w.as_ptr() as *const u8,
                        (w.len() * 2) as u32,
                    ) == 0
                }
            }
            Err(_) => false,
        }
    } else {
        let rc = unsafe { RegDeleteValueW(h, name.as_ptr()) };
        rc == 0 || rc == 2 /*ERROR_FILE_NOT_FOUND*/
    };
    unsafe { RegCloseKey(h) };
    ok
}

// ---------------------------------------------------------------------------
// 系统深浅色：HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme
// ---------------------------------------------------------------------------

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegQueryValueExW(
        hkey: *mut c_void,
        name: *const u16,
        reserved: *mut u32,
        ty: *mut u32,
        data: *mut u8,
        cb: *mut u32,
    ) -> i32;
}

/// 系统（应用）是否处于深色模式；读不到时按浅色处理。
pub fn system_dark_theme() -> bool {
    let sub = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let mut h: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER as *mut c_void, sub.as_ptr(), 0, 0x0001 /*KEY_QUERY_VALUE*/, &mut h) };
    if rc != 0 || h.is_null() {
        return false;
    }
    let name = wide("AppsUseLightTheme");
    let mut ty: u32 = 0;
    let mut val: u32 = 1;
    let mut cb: u32 = 4;
    let rc = unsafe { RegQueryValueExW(h, name.as_ptr(), std::ptr::null_mut(), &mut ty, &mut val as *mut u32 as *mut u8, &mut cb) };
    unsafe { RegCloseKey(h) };
    rc == 0 && ty == 4 /*REG_DWORD*/ && val == 0
}
