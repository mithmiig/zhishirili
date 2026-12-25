//! 最小 WinHTTP GET 封装：同步、带超时、支持 HTTPS（走系统 TLS / 自动代理）。
//! 支持跟随 HTTPS 重定向（GitHub Releases 下载会 302 到 objects.githubusercontent.com）。

use std::ffi::c_void;

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access_type: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> *mut c_void;
    fn WinHttpConnect(session: *mut c_void, host: *const u16, port: u16, reserved: u32) -> *mut c_void;
    fn WinHttpOpenRequest(
        connect: *mut c_void,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept_types: *const *const u16,
        flags: u32,
    ) -> *mut c_void;
    fn WinHttpSendRequest(
        request: *mut c_void,
        headers: *const u16,
        headers_len: u32,
        optional: *mut c_void,
        optional_len: u32,
        total_len: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: *mut c_void, reserved: *mut c_void) -> i32;
    fn WinHttpReadData(request: *mut c_void, buffer: *mut c_void, to_read: u32, read: *mut u32) -> i32;
    fn WinHttpQueryHeaders(
        request: *mut c_void,
        info_level: u32,
        name: *const u16,
        buffer: *mut c_void,
        len: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpSetTimeouts(session: *mut c_void, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpSetOption(option: *mut c_void, id: u32, buffer: *mut c_void, len: u32) -> i32;
    fn WinHttpCloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_LOCATION: u32 = 33;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
const ERROR_WINHTTP_TIMEOUT: u32 = 12002;
const MAX_REDIRECTS: usize = 6;
/// 请求级自动解压（Win8.1+）；和风常无视 Accept-Encoding 强制返回 gzip。
const WINHTTP_OPTION_DECOMPRESSION: u32 = 118;
const WINHTTP_DECOMPRESSION_FLAG_GZIP: u32 = 0x0000_0001;
const WINHTTP_DECOMPRESSION_FLAG_DEFLATE: u32 = 0x0000_0002;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn agent() -> Vec<u16> {
    wide(concat!("ZhishiCalendar/", env!("CARGO_PKG_VERSION")))
}

/// 兼容旧调用：直接给 host + path 的 HTTPS GET，错误串保持天气模块的中文提示。
pub fn get_https(host: &str, path: &str, timeout_ms: i32) -> Result<Vec<u8>, String> {
    let url = format!("https://{host}{path}");
    match get_raw(&url, timeout_ms, 4 * 1024 * 1024, "ZhishiCalendar/1.0", 0, &[]) {
        Ok(v) => Ok(v),
        Err(e) => {
            if e == "timeout" {
                Err("请求超时".into())
            } else if e.starts_with("HTTP ") || e == "redirect" || e == "bad-url" {
                Err(e)
            } else {
                Err("网络异常，未能获取天气".into())
            }
        }
    }
}

/// 通用 HTTPS GET（跟随重定向），错误串为简短中文或 "HTTP <code>"。
pub fn get_url(url: &str, timeout_ms: i32, max_bytes: usize) -> Result<Vec<u8>, String> {
    get_url_with(url, timeout_ms, max_bytes, &[])
}

/// 带自定义请求头的 HTTPS GET（和风需要 X-QW-Api-Key）。自动解压 gzip/deflate 响应。
pub fn get_url_with(url: &str, timeout_ms: i32, max_bytes: usize, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    match get_raw(url, timeout_ms, max_bytes, &String::from_utf16_lossy(&agent()[..agent().len() - 1]), 0, headers) {
        Ok(v) => Ok(v),
        Err(e) => {
            if e == "timeout" {
                Err("请求超时".into())
            } else if e == "redirect" {
                Err("重定向过多".into())
            } else if e == "bad-url" {
                Err("地址无效".into())
            } else if e.starts_with("HTTP ") {
                Err(e)
            } else {
                Err("网络异常".into())
            }
        }
    }
}

fn get_raw(url: &str, timeout_ms: i32, max_bytes: usize, user_agent: &str, depth: usize, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    if depth > MAX_REDIRECTS {
        return Err("redirect".into());
    }
    let rest = url.strip_prefix("https://").ok_or_else(|| "bad-url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return Err("bad-url".into());
    }
    unsafe {
        let ag = wide(user_agent);
        let session = WinHttpOpen(ag.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return Err("net".into());
        }
        let r = get_inner(session, host, path, timeout_ms, max_bytes, depth, headers);
        WinHttpCloseHandle(session);
        r
    }
}

unsafe fn get_inner(
    session: *mut c_void,
    host: &str,
    path: &str,
    timeout_ms: i32,
    max_bytes: usize,
    depth: usize,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    unsafe {
        WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
        let host_w = wide(host);
        let connect = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        if connect.is_null() {
            return Err("net".into());
        }
        let r = (|| -> Result<Vec<u8>, String> {
            let verb = wide("GET");
            let path_w = wide(path);
            let request = WinHttpOpenRequest(
                connect,
                verb.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            );
            if request.is_null() {
                return Err("net".into());
            }
            let res = (|| -> Result<Vec<u8>, String> {
                // 自动解压 gzip/deflate（失败不致命：部分旧系统不支持该选项时按原始响应处理）
                let mut dec: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
                WinHttpSetOption(request, WINHTTP_OPTION_DECOMPRESSION, &mut dec as *mut u32 as *mut c_void, 4);
                // 自定义请求头（"Name: value\r\n" 串联）
                let hdrs: Vec<u16> = if headers.is_empty() {
                    Vec::new()
                } else {
                    let mut s = String::new();
                    for (k, v) in headers {
                        s.push_str(k);
                        s.push_str(": ");
                        s.push_str(v);
                        s.push_str("\r\n");
                    }
                    s.encode_utf16().chain(std::iter::once(0)).collect()
                };
                let (hp, hl) = if hdrs.is_empty() { (std::ptr::null(), 0u32) } else { (hdrs.as_ptr(), 0) };
                if WinHttpSendRequest(request, hp, hl, std::ptr::null_mut(), 0, 0, 0) == 0 {
                    return Err(send_err());
                }
                if WinHttpReceiveResponse(request, std::ptr::null_mut()) == 0 {
                    return Err(send_err());
                }
                let mut status: u32 = 0;
                let mut len = 4u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_FLAG_NUMBER | WINHTTP_QUERY_STATUS_CODE,
                    std::ptr::null(),
                    &mut status as *mut u32 as *mut c_void,
                    &mut len,
                    std::ptr::null_mut(),
                );
                if matches!(status, 301 | 302 | 303 | 307 | 308) {
                    let loc = query_location(request);
                    if loc.is_empty() {
                        return Err(format!("HTTP {status}"));
                    }
                    if loc.starts_with('/') {
                        return get_raw(&format!("https://{host}{loc}"), timeout_ms, max_bytes, "ZhishiCalendar", depth + 1, headers);
                    }
                    return get_raw(&loc, timeout_ms, max_bytes, "ZhishiCalendar", depth + 1, headers);
                }
                if status != 200 {
                    return Err(format!("HTTP {status}"));
                }
                let mut out = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let mut n: u32 = 0;
                    if WinHttpReadData(request, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n) == 0 {
                        return Err(send_err());
                    }
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&buf[..n as usize]);
                    if out.len() > max_bytes {
                        return Err("too-large".into());
                    }
                }
                Ok(out)
            })();
            WinHttpCloseHandle(request);
            res
        })();
        WinHttpCloseHandle(connect);
        r
    }
}

unsafe fn query_location(request: *mut c_void) -> String {
    unsafe {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let ok = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            std::ptr::null(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return String::new();
        }
        let n = ((len as usize) / 2).min(buf.len());
        let end = buf[..n].iter().position(|&c| c == 0).unwrap_or(n);
        String::from_utf16_lossy(&buf[..end])
    }
}

fn send_err() -> String {
    let e = unsafe { GetLastError() };
    if e == ERROR_WINHTTP_TIMEOUT {
        "timeout".into()
    } else {
        "net".into()
    }
}
