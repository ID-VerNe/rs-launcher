//! Real favicon decoding (GDI+ from memory), built-in search-engine favicons, and
//! asynchronous favicon fetching for arbitrary custom URLs (cached via `crate::icon_cache`).

#![allow(unsafe_op_in_unsafe_fn)]

#[cfg(windows)]
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::process::Command;
#[cfg(windows)]
use std::ptr::null_mut;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromStream, GdipCreateHICONFromBitmap, GdipDisposeImage, GpBitmap,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

const FAVICON_GOOGLE: &[u8] = include_bytes!("../assets/favicons/google.png");
const FAVICON_BAIDU: &[u8] = include_bytes!("../assets/favicons/baidu.png");
const FAVICON_FANYI: &[u8] = include_bytes!("../assets/favicons/fanyi.png");
const FAVICON_GITHUB: &[u8] = include_bytes!("../assets/favicons/github.png");

#[cfg(windows)]
use crate::win_shell::format::CREATE_NO_WINDOW;

#[cfg(windows)]
#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHCreateMemStream(p_init: *const u8, cb_init: u32) -> *mut c_void;
}

#[cfg(windows)]
#[link(name = "ole32")]
unsafe extern "system" {
    // Only Release is needed via IUnknown vtable slot 2.
}

#[cfg(windows)]
unsafe fn release_iunknown(ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    let vtable = *(ptr as *const *const *const c_void);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtable.add(2));
    release(ptr);
}

/// Extracts the normalized lowercase host (without port/path) from an `http(s)` URL.
/// Returns `None` for non-HTTP URLs, `localhost`, and IPv4 literals.
pub fn extract_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host_port = rest.split(['/', '?', '#']).next()?;
    let host = host_port.split(':').next()?.trim().trim_end_matches('.');
    if host.is_empty()
        || host == "localhost"
        || host.starts_with('-')
        || host.ends_with('-')
        || host.starts_with('.')
        || host.contains("..")
    {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    let is_ipv4 = host
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if is_ipv4 {
        return None;
    }
    Some(host.to_string())
}

/// Returns the cache key used for a URL's favicon (shared per host).
pub fn favicon_cache_target(url: &str) -> Option<String> {
    extract_host(url).map(|h| format!("favicon://{h}"))
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

/// Returns the embedded PNG bytes for built-in search engines, if the URL matches one.
pub fn builtin_favicon_bytes(url: &str) -> Option<&'static [u8]> {
    let host = extract_host(url)?;
    if host_matches_domain(&host, "fanyi.baidu.com") {
        Some(FAVICON_FANYI)
    } else if host_matches_domain(&host, "baidu.com") {
        Some(FAVICON_BAIDU)
    } else if host_matches_domain(&host, "github.com") {
        Some(FAVICON_GITHUB)
    } else if host_matches_domain(&host, "google.com") {
        Some(FAVICON_GOOGLE)
    } else {
        None
    }
}

/// Decodes raw PNG/ICO/BMP/JPEG bytes into a Win32 `HICON` via GDI+.
/// Caller owns the returned `HICON` and must free it with `win_shell::destroy_hicon`.
#[cfg(windows)]
pub fn decode_bytes_to_hicon(bytes: &[u8]) -> Option<isize> {
    if bytes.is_empty() || bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    unsafe {
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() {
            return None;
        }
        let mut bitmap: *mut GpBitmap = null_mut();
        let status = GdipCreateBitmapFromStream(stream as _, &mut bitmap);
        release_iunknown(stream);
        if status != 0 || bitmap.is_null() {
            return None;
        }
        let mut hicon: HICON = null_mut();
        let st2 = GdipCreateHICONFromBitmap(bitmap, &mut hicon);
        GdipDisposeImage(bitmap as _);
        if st2 != 0 || hicon.is_null() {
            None
        } else {
            Some(hicon as isize)
        }
    }
}

#[cfg(not(windows))]
pub fn decode_bytes_to_hicon(_bytes: &[u8]) -> Option<isize> {
    None
}

fn fetch_url_bytes(url: &str) -> Option<Vec<u8>> {
    let tmp = std::env::temp_dir().join(format!(
        "rs_launcher_fav_{}_{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let mut cmd = Command::new(crate::updater::system_curl_path());
    cmd.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "6",
        "-A",
        "Mozilla/5.0",
        "-o",
        &tmp.to_string_lossy(),
        "--",
        url,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let ok = cmd.status().is_ok_and(|s| s.success());
    let data = if ok { fs::read(&tmp).ok() } else { None };
    let _ = fs::remove_file(&tmp);
    data.filter(|b| b.len() >= 16)
}

/// Resolves a URL's favicon to an `HICON`:
/// 1. Built-in embedded PNG for Google / Baidu / Baidu Translate / GitHub (zero latency).
/// 2. Disk cache (`icon_cache`) keyed by `favicon://<host>`.
/// 3. Remote fetch via system `curl.exe` (`google.com/s2/favicons` -> `/favicon.ico`), decoded
///    via GDI+ and saved to `cache_dir`.
pub fn load_or_fetch_favicon(cache_dir: &Path, url: &str) -> Option<isize> {
    if let Some(bytes) = builtin_favicon_bytes(url) {
        return decode_bytes_to_hicon(bytes);
    }
    let cache_key = favicon_cache_target(url)?;
    if let Some(h) = crate::icon_cache::load_hicon(cache_dir, &cache_key, false) {
        return Some(h);
    }
    let host = extract_host(url)?;
    let candidates = [
        format!("https://www.google.com/s2/favicons?sz=64&domain={host}"),
        format!("https://{host}/favicon.ico"),
    ];
    for candidate in candidates {
        if let Some(bytes) = fetch_url_bytes(&candidate) {
            if let Some(hicon) = decode_bytes_to_hicon(&bytes) {
                let _ = crate::icon_cache::save_hicon(cache_dir, &cache_key, false, hicon);
                return Some(hicon);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_host_filters_local_and_invalid() {
        assert_eq!(
            extract_host("https://www.Google.com/search?q=hi").as_deref(),
            Some("www.google.com")
        );
        assert_eq!(
            extract_host("http://github.com:443/rust-lang").as_deref(),
            Some("github.com")
        );
        assert_eq!(extract_host("http://localhost:3000"), None);
        assert_eq!(extract_host("http://192.168.1.1/admin"), None);
        assert_eq!(extract_host("https://[::1]/admin"), None);
        assert_eq!(extract_host("https://-flag.example.com/"), None);
        assert_eq!(extract_host(r"C:\Windows\notepad.exe"), None);
    }

    #[test]
    fn builtin_favicons_present_for_all_engines() {
        assert!(builtin_favicon_bytes("https://www.google.com/search?udm=50&q=a").is_some());
        assert!(builtin_favicon_bytes("https://google.com/search?q=a").is_some());
        assert!(builtin_favicon_bytes("https://www.baidu.com/s?wd=a").is_some());
        assert!(builtin_favicon_bytes("https://baidu.com/s?wd=a").is_some());
        assert!(
            builtin_favicon_bytes("https://fanyi.baidu.com/mtpe-individual/transText").is_some()
        );
        assert!(builtin_favicon_bytes("https://github.com/search?q=a").is_some());
        assert!(builtin_favicon_bytes("https://gist.github.com/").is_some());
        assert!(builtin_favicon_bytes("https://example.com").is_none());
    }

    #[test]
    fn builtin_favicons_reject_spoofed_domain_suffixes() {
        assert!(builtin_favicon_bytes("https://evilgithub.com/").is_none());
        assert!(builtin_favicon_bytes("https://not-github.com/").is_none());
        assert!(builtin_favicon_bytes("https://fakebaidu.com/").is_none());
        assert!(builtin_favicon_bytes("https://evilgoogle.com/").is_none());
        assert!(builtin_favicon_bytes("https://notfanyi.baidu.com/") == Some(FAVICON_BAIDU));
    }
}
