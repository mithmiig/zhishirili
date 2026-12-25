//! 应用内自动更新：检查 GitHub Release → 后台下载并校验 → 关于页「立即更新」→ 助手进程替换并重启。
//!
//! 更新清单 update.json 作为 Release 附件发布：
//!   https://github.com/mithmiig/zhishirili/releases/latest/download/update.json
//! 失败时回退 gh-proxy 镜像与 GitHub API。下载的 zip 使用清单中的 SHA-256 校验。

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::net;
use crate::store;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
// 凡日历：更新源指向自己的 fork（fork 未发布 Release 时检查会安全失败）；
// 启动时的自动检查已在 main.rs 中关闭，仅保留「设置 → 关于」里的手动入口。
const REPO: &str = "mithmiig/zhishirili";
const TAG_PREFIX: &str = "https://github.com";
const PROXY_PREFIX: &str = "https://gh-proxy.com/";

// ---------------------------------------------------------------------------
// 界面状态
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateUi {
    /// 未开始（截图环境等）
    Idle,
    /// 正在检查版本
    Checking,
    /// 已是最新版本
    UpToDate,
    /// 发现新版本，正在下载
    Downloading { version: String },
    /// 新版本已下载并校验完成，可点「立即更新」
    Ready { version: String, notes_url: String },
    /// 出错（附简短原因）
    Failed { msg: String },
}

impl Default for UpdateUi {
    fn default() -> Self {
        Self::Idle
    }
}

/// 后台更新线程发给界面线程的事件。
#[derive(Clone, Debug)]
pub enum UpdateEvent {
    Checking,
    UpToDate,
    Downloading { version: String },
    Ready { version: String, notes_url: String, zip_path: PathBuf },
    Failed { msg: String },
}

pub fn update_dir() -> PathBuf {
    store::cache_dir().join("update")
}

// ---------------------------------------------------------------------------
// 版本与清单
// ---------------------------------------------------------------------------

fn parse_ver(s: &str) -> Option<(u32, u32, u32)> {
    let core = s.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    let a = it.next()??;
    let b = it.next().unwrap_or(Some(0))?;
    let c = it.next().unwrap_or(Some(0))?;
    Some((a, b, c))
}

/// latest 是否比 current 新。
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_ver(latest), parse_ver(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateAsset {
    pub name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateAssets {
    pub zip: UpdateAsset,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes_url: String,
    pub assets: UpdateAssets,
}

impl UpdateManifest {
    fn validate(self) -> Result<Self, String> {
        if parse_ver(&self.version).is_none() || self.assets.zip.name.is_empty() || self.assets.zip.sha256.len() != 64 {
            return Err("更新清单无效".into());
        }
        Ok(self)
    }
}

fn parse_manifest(raw: &[u8]) -> Result<UpdateManifest, String> {
    serde_json::from_slice::<UpdateManifest>(raw)
        .map_err(|_| "更新清单解析失败".to_string())?
        .validate()
}

fn fetch_manifest() -> Result<UpdateManifest, String> {
    // 1) 稳定地址：最新 Release 的 update.json（GitHub 会 302 到对象存储）
    // 2) gh-proxy 镜像
    let stable = format!("{TAG_PREFIX}/{REPO}/releases/latest/download/update.json");
    let candidates = [stable.clone(), format!("{PROXY_PREFIX}{stable}")];
    let mut last_err = String::from("检查更新失败");
    for url in &candidates {
        match net::get_url(url, 8000, 128 * 1024).and_then(|raw| parse_manifest(&raw)) {
            Ok(m) => return Ok(m),
            Err(e) => last_err = e,
        }
    }
    // 3) GitHub API 兜底
    match fetch_manifest_via_api() {
        Ok(m) => Ok(m),
        Err(_) => Err(last_err),
    }
}

fn fetch_manifest_via_api() -> Result<UpdateManifest, String> {
    let api = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let raw = net::get_url(&api, 8000, 512 * 1024)?;
    let v: Value = serde_json::from_slice(&raw).map_err(|_| "API 解析失败".to_string())?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).ok_or_else(|| "API 缺少版本号".to_string())?;
    let notes_url = v.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let assets = v.get("assets").and_then(|x| x.as_array()).ok_or_else(|| "API 缺少附件".to_string())?;
    let find = |name: &str| -> Option<(String, u64)> {
        assets.iter().find(|a| a.get("name").and_then(|x| x.as_str()) == Some(name)).and_then(|a| {
            Some((
                a.get("browser_download_url").and_then(|x| x.as_str())?.to_string(),
                a.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
            ))
        })
    };
    // 优先取 update.json 附件
    if let Some((url, _)) = find("update.json") {
        if let Ok(raw) = net::get_url(&url, 8000, 128 * 1024).and_then(|raw| parse_manifest(&raw)) {
            return Ok(raw);
        }
    }
    // 退化：从 SHA256SUMS.txt 里找 zip 的校验值
    let (zip_name, zip_size) = assets
        .iter()
        .filter_map(|a| {
            let name = a.get("name").and_then(|x| x.as_str())?;
            if name.ends_with("-windows-x64.zip") {
                Some((name.to_string(), a.get("size").and_then(|x| x.as_u64()).unwrap_or(0)))
            } else {
                None
            }
        })
        .next()
        .ok_or_else(|| "找不到安装包".to_string())?;
    let (sums_url, _) = find("SHA256SUMS.txt").ok_or_else(|| "找不到校验文件".to_string())?;
    let sums = String::from_utf8_lossy(&net::get_url(&sums_url, 8000, 64 * 1024)?).to_string();
    let sha = sums
        .lines()
        .find_map(|l| {
            let mut it = l.split_whitespace();
            let h = it.next()?;
            let n = it.next()?.trim_start_matches('*');
            (n == zip_name && h.len() == 64).then(|| h.to_string())
        })
        .ok_or_else(|| "找不到校验值".to_string())?;
    Ok(UpdateManifest {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes_url,
        assets: UpdateAssets {
            zip: UpdateAsset { name: zip_name, sha256: sha, size: zip_size },
        },
    })
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn sha256_file(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    Some(sha256_hex(&data))
}

// ---------------------------------------------------------------------------
// 后台线程：检查 → 下载 → 校验
// ---------------------------------------------------------------------------

pub fn spawn_update_check(send: impl Fn(UpdateEvent) + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        send(UpdateEvent::Checking);
        match check_and_download(&send) {
            Ok(()) => {}
            Err(msg) => {
                send(UpdateEvent::Failed { msg });
            }
        }
    });
}

fn check_and_download(mut emit: impl FnMut(UpdateEvent)) -> Result<(), String> {
    let manifest = fetch_manifest()?;
    if !is_newer(&manifest.version, CURRENT_VERSION) {
        emit(UpdateEvent::UpToDate);
        return Ok(());
    }
    let version = manifest.version.clone();
    emit(UpdateEvent::Downloading { version: version.clone() });

    let dir = update_dir();
    let _ = std::fs::create_dir_all(&dir);
    let zip_path = dir.join(&manifest.assets.zip.name);
    let sha = manifest.assets.zip.sha256.to_lowercase();

    // 已下载且校验通过则复用
    if sha256_file(&zip_path).as_deref() == Some(sha.as_str()) {
        emit(UpdateEvent::Ready { version, notes_url: manifest.notes_url, zip_path });
        return Ok(());
    }

    let named = format!("{TAG_PREFIX}/{REPO}/releases/download/v{version}/{}", manifest.assets.zip.name);
    let urls = [named.clone(), format!("{PROXY_PREFIX}{named}")];
    let mut last_err = String::from("下载失败");
    let mut data: Option<Vec<u8>> = None;
    for url in &urls {
        match net::get_url(url, 30000, 16 * 1024 * 1024) {
            Ok(d) => {
                data = Some(d);
                break;
            }
            Err(e) => last_err = e,
        }
    }
    let data = data.ok_or(last_err)?;
    if sha256_hex(&data) != sha {
        return Err("更新包校验失败".into());
    }
    let _ = std::fs::write(&zip_path, &data);
    emit(UpdateEvent::Ready { version, notes_url: manifest.notes_url, zip_path });
    Ok(())
}

// ---------------------------------------------------------------------------
// 助手进程：--apply-update <zip> <target_dir> <parent_pid>
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn Sleep(ms: u32);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, cap: *const u16, ty: u32) -> i32;
}

fn msg_box(text: &str, caption: &str, icon: u32) {
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = caption.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), icon) };
}

/// 自启动参数检测：若当前进程是更新助手，执行后返回退出码。
pub fn maybe_run_helper() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some("--apply-update") {
        return None;
    }
    let zip = args.get(2)?;
    let target = args.get(3)?;
    let pid: u32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    Some(run_helper(Path::new(zip), Path::new(target), pid))
}

fn wait_process_exit(pid: u32) {
    if pid == 0 {
        return;
    }
    for _ in 0..80 {
        unsafe {
            let h = OpenProcess(0x0010_0000 /*SYNCHRONIZE*/, 0, pid);
            if h.is_null() {
                return;
            }
            let r = WaitForSingleObject(h, 250);
            CloseHandle(h);
            if r == 0 {
                // 再留一点时间让钩子卸载、文件句柄释放
                Sleep(350);
                return;
            }
        }
    }
}

fn run_helper(zip: &Path, target: &Path, pid: u32) -> i32 {
    wait_process_exit(pid);
    let exe_name = "zhishi-calendar.exe";
    match apply_zip(zip, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(zip);
            let new_exe = target.join(exe_name);
            let mut cmd = Command::new(&new_exe);
            cmd.env("ZHISHI_SHOW", "1");
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000 /*CREATE_NO_WINDOW*/);
            match cmd.spawn() {
                Ok(_) => 0,
                Err(e) => {
                    msg_box(&format!("新版本已替换，但启动失败：{e}\n请手动运行 {exe_name}。"), "凡日历更新", 0x10);
                    1
                }
            }
        }
        Err(e) => {
            msg_box(
                &format!("更新未能完成：{e}\n\n应用将重新启动旧版本，你的设置与数据不受影响。"),
                "凡日历更新",
                0x10,
            );
            // 尽量把旧版本拉起来
            let old_exe = target.join(exe_name);
            let mut cmd = Command::new(&old_exe);
            cmd.env("ZHISHI_SHOW", "1");
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
            let _ = cmd.spawn();
            1
        }
    }
}

fn apply_zip(zip: &Path, target: &Path) -> Result<(), String> {
    let extract = update_dir().join("extract");
    if extract.exists() {
        let _ = std::fs::remove_dir_all(&extract);
    }
    std::fs::create_dir_all(&extract).map_err(|e| format!("无法创建临时目录：{e}"))?;

    // 用 Windows 10+ 自带的 tar.exe（bsdtar，支持 zip）解压；失败再退回 PowerShell
    use std::os::windows::process::CommandExt;
    let mut tar = Command::new("tar");
    tar.args(["-xf", &zip.to_string_lossy().to_string(), "-C", &extract.to_string_lossy().to_string()]);
    tar.creation_flags(0x0800_0000);
    let tar_ok = tar.output().map(|o| o.status.success()).unwrap_or(false);
    if !tar_ok {
        let _ = std::fs::remove_dir_all(&extract);
        let _ = std::fs::create_dir_all(&extract);
        let ps = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            zip.display().to_string().replace('\'', "''"),
            extract.display().to_string().replace('\'', "''")
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
        cmd.creation_flags(0x0800_0000);
        let ok = cmd.output().map(|o| o.status.success()).unwrap_or(false);
        if !ok {
            return Err("解压更新包失败".into());
        }
    }

    // zip 内顶层目录是 ZhishiCalendar/
    let src = if extract.join("zhishi-calendar.exe").is_file() {
        extract.clone()
    } else if extract.join("ZhishiCalendar").join("zhishi-calendar.exe").is_file() {
        extract.join("ZhishiCalendar")
    } else {
        return Err("更新包内容不完整".into());
    };

    for name in [
        "zhishi-calendar.exe",
        "zhishi_clock.dll",
        "使用说明.txt",
        "LICENSE",
        "THIRD-PARTY-NOTICES.md",
    ] {
        let s = src.join(name);
        if s.is_file() {
            replace_file(&s, &target.join(name))?;
        }
    }
    let _ = std::fs::remove_dir_all(&extract);
    Ok(())
}

/// 覆盖文件：直接写失败（文件被占用）时先把旧文件改名为 *.old 再写。
/// 已加载的 zhishi_clock.dll 可以被改名，但改名后仍被 Explorer 占用，留待下次清理。
fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        if std::fs::copy(src, dst).is_ok() {
            return Ok(());
        }
        let mut old_name = dst.as_os_str().to_os_string();
        old_name.push(".old");
        let old = PathBuf::from(old_name);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(dst, &old).map_err(|e| format!("无法替换 {}：{e}", dst.file_name().unwrap_or_default().to_string_lossy()))?;
        std::fs::copy(src, dst).map_err(|e| format!("写入 {} 失败：{e}", dst.file_name().unwrap_or_default().to_string_lossy()))?;
        let _ = std::fs::remove_file(&old);
        Ok(())
    } else {
        std::fs::copy(src, dst).map_err(|e| format!("写入 {} 失败：{e}", dst.file_name().unwrap_or_default().to_string_lossy()))?;
        Ok(())
    }
}

/// 清理上次更新遗留的 *.old（Explorer 重启后不再被占用时即可删除）。
pub fn cleanup_stale_files() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["zhishi-calendar.exe.old", "zhishi_clock.dll.old"] {
                let p = dir.join(name);
                if p.exists() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("1.2.0", "1.1.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(!is_newer("1.1.0", "1.1.0"));
        assert!(!is_newer("1.0.9", "1.1.0"));
        assert!(!is_newer("abc", "1.1.0"));
        assert!(is_newer("2.0", "1.9.9"));
    }

    #[test]
    fn manifest_parse() {
        let raw = br#"{"version":"1.2.0","notes_url":"https://example.com","assets":{"zip":{"name":"ZhishiCalendar-1.2.0-windows-x64.zip","size":10,"sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}}"#;
        let m = parse_manifest(raw).unwrap();
        assert_eq!(m.version, "1.2.0");
        assert!(parse_manifest(b"{}").is_err());
    }

    #[test]
    fn replace_file_overwrites() {
        let dir = std::env::temp_dir().join(format!("zhishi-upd-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("new.dll");
        let dst = dir.join("old.dll");
        std::fs::write(&src, b"new-bytes").unwrap();
        std::fs::write(&dst, b"old-bytes").unwrap();
        replace_file(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new-bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 手动联网校验：GitHub Release 下载会 302 到对象存储，需要跟随重定向（`cargo test -- --ignored`）。
    #[test]
    #[ignore]
    fn live_download_follows_redirect() {
        let url = format!("{TAG_PREFIX}/{REPO}/releases/download/v1.0.0/ZhishiCalendar.zip");
        let data = net::get_url(&url, 30000, 16 * 1024 * 1024).expect("下载应成功");
        assert!(data.starts_with(b"PK"), "应为 zip 数据");
    }
}
