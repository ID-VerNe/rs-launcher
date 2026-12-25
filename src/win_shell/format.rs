//! Wide-string conversion, shared platform constants, atomic file IO, and formatting helpers.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::SYSTEMTIME;

/// Win32 process creation flag to suppress spawning a console window for CLI helpers.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Returns current UNIX timestamp in seconds (0 if clock precedes epoch).
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Replaces `dst` with `src`, overwriting any existing file atomically on Windows via
/// `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn move_file_replace(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let src_w = to_wide(&src.to_string_lossy());
        let dst_w = to_wide(&dst.to_string_lossy());
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(src, dst)
    }
}

/// Writes `data` to a unique temporary file in the same directory as `path`, flushes it,
/// and atomically replaces `path`.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = parent {
        fs::create_dir_all(dir)?;
    }
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".{file_name}.{}.{}.tmp", std::process::id(), seq);
    let tmp_path = match parent {
        Some(dir) => dir.join(tmp_name),
        None => Path::new(&tmp_name).to_path_buf(),
    };
    let write_res = (|| -> io::Result<()> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = move_file_replace(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Converts a UTF-8 Rust string into a NUL-terminated UTF-16 vector.
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Converts a UTF-16 slice (stopping at the first NUL) into a UTF-8 `String`.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Formats a byte count into a human-readable size string (e.g. `204.77 MB`).
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.2} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

/// Formats a Win32 `SYSTEMTIME` as `YYYY-MM-DD HH:MM:SS`.
pub fn format_systemtime(st: SYSTEMTIME) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Returns a concise Chinese file-type label matching the preview panel.
pub fn file_type_label(path: &str, is_dir: bool) -> String {
    if is_dir {
        return "文件夹".to_string();
    }
    let lower = path.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.ends_with(".url") {
        return "网址".to_string();
    }
    if let Some(ext) = Path::new(path.trim()).extension().and_then(|e| e.to_str()) {
        let upper = ext.to_ascii_uppercase();
        if !upper.is_empty() {
            return format!("{upper}文件");
        }
    }
    "文件".to_string()
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = s.as_bytes().get(..prefix.len())?;
    if bytes.eq_ignore_ascii_case(prefix.as_bytes()) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Normalizes user-entered URLs (`http://`, `https://`, or bare domain -> `https://...`).
/// Returns `None` for empty, whitespace-containing, or invalid inputs.
pub fn normalize_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return None;
    }

    let (scheme, rest) = if let Some(r) = strip_ascii_prefix_ignore_case(trimmed, "https://") {
        ("https://", r)
    } else if let Some(r) = strip_ascii_prefix_ignore_case(trimmed, "http://") {
        ("http://", r)
    } else if trimmed.contains("://")
        || strip_ascii_prefix_ignore_case(trimmed, "javascript:").is_some()
        || strip_ascii_prefix_ignore_case(trimmed, "data:").is_some()
    {
        return None;
    } else {
        ("https://", trimmed)
    };

    if rest.is_empty() {
        return None;
    }

    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");

    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || (!host.contains('.') && !host.eq_ignore_ascii_case("localhost"))
    {
        return None;
    }

    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return None;
    }

    Some(format!("{scheme}{rest}"))
}

/// Returns a display name derived from a path or URL.
/// Strips trailing `.lnk` or `.url` (case-insensitively).
pub fn display_name_from_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let cleaned = trimmed.trim_end_matches(['\\', '/']);
    if cleaned.is_empty() {
        return trimmed.to_string();
    }
    let file_name = cleaned.rsplit(['\\', '/']).next().unwrap_or(cleaned);

    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".lnk") || lower.ends_with(".url") {
        let stem = &file_name[..file_name.len() - 4];
        if !stem.is_empty() {
            return stem.to_string();
        }
    }
    file_name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_string_roundtrip() {
        for s in [
            "",
            "hello",
            "打开文件所在位置",
            "C:\\Program Files\\App.exe",
        ] {
            let w = to_wide(s);
            assert_eq!(w.last().copied(), Some(0));
            assert_eq!(from_wide(&w), s);
        }
        let with_nul = to_wide("abc\0def");
        assert_eq!(from_wide(&with_nul), "abc");
    }

    #[test]
    fn format_size_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1024), "1.00 KB");
        assert_eq!(format_size(1536), "1.50 KB");
        let mb_204_77 = (204.77_f64 * 1024.0 * 1024.0).round() as u64;
        assert_eq!(format_size(mb_204_77), "204.77 MB");
        assert_eq!(format_size(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(format_size(2 * 1024 * 1024 * 1024 * 1024), "2.00 TB");
    }

    #[test]
    fn format_systemtime_padding() {
        let st = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 21,
            wHour: 17,
            wMinute: 47,
            wSecond: 46,
            wMilliseconds: 0,
            wDayOfWeek: 1,
        };
        assert_eq!(format_systemtime(st), "2026-12-21 17:47:46");

        let padded = SYSTEMTIME {
            wYear: 2025,
            wMonth: 3,
            wDay: 5,
            wHour: 4,
            wMinute: 9,
            wSecond: 1,
            wMilliseconds: 0,
            wDayOfWeek: 0,
        };
        assert_eq!(format_systemtime(padded), "2025-03-05 04:09:01");
    }

    #[test]
    fn file_type_label_cases() {
        assert_eq!(file_type_label(r"C:\Users\Test", true), "文件夹");
        assert_eq!(file_type_label(r"C:\app\demo.exe", false), "EXE文件");
        assert_eq!(file_type_label(r"C:\app\demo.LNK", false), "LNK文件");
        assert_eq!(file_type_label(r"C:\app\site.url", false), "网址");
        assert_eq!(file_type_label("https://github.com", false), "网址");
        assert_eq!(file_type_label("http://example.com", false), "网址");
        assert_eq!(file_type_label(r"C:\docs\readme.txt", false), "TXT文件");
        assert_eq!(file_type_label(r"C:\docs\LICENSE", false), "文件");
    }

    #[test]
    fn normalize_url_cases() {
        assert_eq!(
            normalize_url("https://github.com/rust-lang"),
            Some("https://github.com/rust-lang".to_string())
        );
        assert_eq!(
            normalize_url("  http://example.com:8080/path?q=1  "),
            Some("http://example.com:8080/path?q=1".to_string())
        );
        assert_eq!(
            normalize_url("github.com"),
            Some("https://github.com".to_string())
        );
        assert_eq!(
            normalize_url("localhost:3000"),
            Some("https://localhost:3000".to_string())
        );

        assert_eq!(normalize_url(""), None);
        assert_eq!(normalize_url("   "), None);
        assert_eq!(normalize_url("https://"), None);
        assert_eq!(normalize_url("not a url"), None);
        assert_eq!(normalize_url("github"), None);
        assert_eq!(normalize_url("ftp://example.com"), None);
        assert_eq!(normalize_url("javascript:alert(1)"), None);
        assert_eq!(normalize_url(".example.com"), None);
        assert_eq!(normalize_url("example.com."), None);
        assert_eq!(normalize_url("exa..mple.com"), None);
    }

    #[test]
    fn normalize_url_case_insensitive_schemes() {
        assert_eq!(
            normalize_url("HTTPS://example.com"),
            Some("https://example.com".to_string())
        );
        assert_eq!(
            normalize_url("HTTPS://Example.COM/Path?Q=1"),
            Some("https://Example.COM/Path?Q=1".to_string())
        );
        assert_eq!(
            normalize_url("Http://example.com"),
            Some("http://example.com".to_string())
        );
        assert_eq!(
            normalize_url("hTtP://example.com:8080/test"),
            Some("http://example.com:8080/test".to_string())
        );
        assert_eq!(normalize_url("HTTPS://"), None);
        assert_eq!(normalize_url("JavaScript:alert(1)"), None);
        assert_eq!(normalize_url("JAVASCRIPT:void(0)"), None);
        assert_eq!(
            normalize_url("DATA:text/html,<script>alert(1)</script>"),
            None
        );
        assert_eq!(normalize_url("Data:text/plain;base64,SGVsbG8="), None);
    }

    #[test]
    fn display_name_from_path_cases() {
        assert_eq!(
            display_name_from_path(r"C:\Users\Me\Desktop\WeChat.lnk"),
            "WeChat"
        );
        assert_eq!(
            display_name_from_path(r"C:\Users\Me\Desktop\Docs.URL"),
            "Docs"
        );
        assert_eq!(
            display_name_from_path(r"C:\Program Files\App\app.exe"),
            "app.exe"
        );
        assert_eq!(display_name_from_path(r"C:\Projects\launcher\"), "launcher");
        assert_eq!(display_name_from_path(""), "");
    }
}
