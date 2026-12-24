use std::collections::VecDeque;
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetWindowLongPtrW, GWLP_USERDATA, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetWindowLongPtrW, TranslateMessage, WM_COPYDATA,
    WNDCLASSW,
};

use crate::win_shell::{from_wide, to_wide};

/// Default timeout for Everything IPC `SendMessageTimeoutW` calls.
/// Set to 3000 ms so large indices (~1 GB) do not falsely time out under load.
pub const DEFAULT_EVERYTHING_TIMEOUT_MS: u32 = 3000;

/// Maximum number of cached Everything queries.
const QUERY_CACHE_CAPACITY: usize = 32;

/// Time-to-live for cached Everything query results.
const QUERY_CACHE_TTL: Duration = Duration::from_secs(15);

const EVERYTHING_WINDOW_CLASS: &str = "EVERYTHING_TASKBAR_NOTIFICATION";
const EVERYTHING_IPC_COPYDATAQUERYW: usize = 2;
const EVERYTHING_IPC_REPLY_MSG: u32 = 0x4C52_0001; // "LR" reply tag
const EVERYTHING_IPC_FOLDER: u32 = 0x0000_0001;
const EVERYTHING_IPC_DRIVE: u32 = 0x0000_0002;
const EVERYTHING_REPLY_CLASS: &str = "RsLauncherEverythingReplyWindow";

static REGISTER_REPLY_CLASS: Once = Once::new();
static QUERY_CACHE: OnceLock<Mutex<QueryCache>> = OnceLock::new();

/// Outcome of a single Everything IPC query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcQueryOutcome {
    Ok(Vec<(String, bool)>),
    NotRunning,
    Timeout,
}

impl IpcQueryOutcome {
    /// Extracts hits if `Ok`, otherwise returns an empty `Vec`.
    pub fn into_hits(self) -> Vec<(String, bool)> {
        match self {
            Self::Ok(hits) => hits,
            Self::NotRunning | Self::Timeout => Vec::new(),
        }
    }
}

struct CacheEntry {
    key: (String, usize),
    hits: Vec<(String, bool)>,
    inserted_at: Instant,
}

struct QueryCache {
    capacity: usize,
    ttl: Duration,
    entries: VecDeque<CacheEntry>,
}

impl QueryCache {
    fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            capacity,
            ttl,
            entries: VecDeque::with_capacity(capacity),
        }
    }

    fn get(&mut self, query: &str, max_results: usize, now: Instant) -> Option<Vec<(String, bool)>> {
        self.evict_expired(now);
        let key = (query.to_lowercase(), max_results);
        let pos = self.entries.iter().position(|e| e.key == key)?;
        let entry = self.entries.remove(pos)?;
        let hits = entry.hits.clone();
        self.entries.push_back(entry);
        Some(hits)
    }

    fn insert(&mut self, query: &str, max_results: usize, hits: Vec<(String, bool)>, now: Instant) {
        if self.capacity == 0 {
            return;
        }
        self.evict_expired(now);
        let key = (query.to_lowercase(), max_results);
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(CacheEntry {
            key,
            hits,
            inserted_at: now,
        });
    }

    fn evict_expired(&mut self, now: Instant) {
        self.entries
            .retain(|entry| now.saturating_duration_since(entry.inserted_at) < self.ttl);
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.entries.clear();
    }
}

fn global_cache() -> &'static Mutex<QueryCache> {
    QUERY_CACHE.get_or_init(|| Mutex::new(QueryCache::new(QUERY_CACHE_CAPACITY, QUERY_CACHE_TTL)))
}

/// Clears the in-memory Everything IPC query cache.
#[cfg(test)]
pub fn clear_query_cache() {
    if let Ok(mut cache) = global_cache().lock() {
        cache.clear();
    }
}

#[repr(C)]
struct EverythingIpcQueryHeader {
    reply_hwnd: u32,
    reply_copydata_message: u32,
    search_flags: u32,
    offset: u32,
    max_results: u32,
}

#[repr(C)]
struct EverythingIpcListHeader {
    totfolders: u32,
    totfiles: u32,
    totitems: u32,
    numfolders: u32,
    numfiles: u32,
    numitems: u32,
    offset: u32,
}

#[repr(C)]
struct EverythingIpcItem {
    flags: u32,
    filename_offset: u32,
    path_offset: u32,
}

struct ReplyCapture {
    expected_msg: usize,
    bytes: Option<Vec<u8>>,
}

unsafe extern "system" fn reply_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA && lparam != 0 {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ReplyCapture;
        if !ptr.is_null() {
            let capture = unsafe { &mut *ptr };
            let cds = unsafe { &*(lparam as *const COPYDATASTRUCT) };
            if cds.dwData == capture.expected_msg && !cds.lpData.is_null() && cds.cbData > 0 {
                let slice = unsafe {
                    std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
                };
                capture.bytes = Some(slice.to_vec());
                return 1;
            }
        }
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn ensure_reply_window_class() {
    REGISTER_REPLY_CLASS.call_once(|| unsafe {
        let class_name = to_wide(EVERYTHING_REPLY_CLASS);
        let hinstance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(reply_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);
    });
}

fn find_everything_hwnd() -> Option<HWND> {
    let class_name = to_wide(EVERYTHING_WINDOW_CLASS);
    let hwnd = unsafe { FindWindowW(class_name.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() { None } else { Some(hwnd) }
}

/// Returns `true` if Everything's IPC notification window is currently present.
pub fn is_everything_running() -> bool {
    find_everything_hwnd().is_some()
}

fn create_reply_window() -> Option<HWND> {
    ensure_reply_window_class();
    let class_name = to_wide(EVERYTHING_REPLY_CLASS);
    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    // Regular hidden window (not HWND_MESSAGE) so Everything's WM_COPYDATA reply is delivered reliably.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() { None } else { Some(hwnd) }
}

fn pump_reply_messages(reply_hwnd: HWND, capture: *mut ReplyCapture, remaining: Duration) {
    let deadline = Instant::now() + remaining;
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // Read `bytes.is_none()` via raw pointer so no `&mut ReplyCapture` stays live across
    // `DispatchMessageW` when `reply_wnd_proc` re-enters and constructs `&mut *ptr`.
    while unsafe { (*capture).bytes.is_none() } && Instant::now() < deadline {
        let mut pumped = false;
        unsafe {
            while PeekMessageW(&mut msg, reply_hwnd, 0, 0, PM_REMOVE) != 0 {
                pumped = true;
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if !pumped {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Appends `!` exclusions for `ranking::SYSTEM_JUNK_PATTERNS` so Everything excludes noisy
/// system directories (e.g. `$Recycle.Bin`, `WinSxS`) *before* applying `max_results`.
/// Dev/build/cache directories are excluded at index level in `Everything.ini` (`exclude_folders`)
/// and post-filtered by `ranking::is_junk_path` to avoid slow multi-pattern IPC queries.
pub fn build_everything_search_query(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len() + 128);
    out.push_str(trimmed);
    for pat in crate::search::ranking::SYSTEM_JUNK_PATTERNS {
        out.push_str(" !");
        out.push_str(pat);
    }
    out
}

/// Queries Everything over Win32 `WM_COPYDATA` and distinguishes `Ok`, `NotRunning`, and `Timeout`.
///
/// Successful (`Ok`) responses are cached in memory for a short TTL; timeouts and errors are not cached.
pub fn query_everything_status(query: &str, max_results: usize, timeout_ms: u32) -> IpcQueryOutcome {
    let trimmed = query.trim();
    if trimmed.is_empty() || max_results == 0 {
        return IpcQueryOutcome::Ok(Vec::new());
    }

    let now = Instant::now();
    if let Ok(mut cache) = global_cache().lock() {
        if let Some(hits) = cache.get(trimmed, max_results, now) {
            return IpcQueryOutcome::Ok(hits);
        }
    }

    let Some(everything_hwnd) = find_everything_hwnd() else {
        return IpcQueryOutcome::NotRunning;
    };
    let Some(reply_hwnd) = create_reply_window() else {
        return IpcQueryOutcome::Timeout;
    };

    let mut capture = ReplyCapture {
        expected_msg: EVERYTHING_IPC_REPLY_MSG as usize,
        bytes: None,
    };
    unsafe {
        SetWindowLongPtrW(
            reply_hwnd,
            GWLP_USERDATA,
            (&mut capture as *mut ReplyCapture) as isize,
        );
    }

    let ipc_query = build_everything_search_query(trimmed);
    let payload = build_everything_query_payload(
        reply_hwnd as usize as u32,
        EVERYTHING_IPC_REPLY_MSG,
        0,
        0,
        max_results.min(u32::MAX as usize) as u32,
        &ipc_query,
    );

    let cds = COPYDATASTRUCT {
        dwData: EVERYTHING_IPC_COPYDATAQUERYW,
        cbData: payload.len() as u32,
        lpData: payload.as_ptr() as *mut _,
    };

    let start = Instant::now();
    let budget = Duration::from_millis(timeout_ms.max(1) as u64);
    let mut result: usize = 0;
    let send_ok = unsafe {
        SendMessageTimeoutW(
            everything_hwnd,
            WM_COPYDATA,
            reply_hwnd as usize,
            (&cds as *const COPYDATASTRUCT) as isize,
            SMTO_ABORTIFHUNG,
            timeout_ms.max(1),
            &mut result,
        )
    };

    let remaining = budget.saturating_sub(start.elapsed());
    if send_ok != 0 && capture.bytes.is_none() && !remaining.is_zero() {
        pump_reply_messages(reply_hwnd, &mut capture as *mut ReplyCapture, remaining);
    }

    unsafe {
        SetWindowLongPtrW(reply_hwnd, GWLP_USERDATA, 0);
        DestroyWindow(reply_hwnd);
    }

    if send_ok == 0 {
        return IpcQueryOutcome::Timeout;
    }

    match capture.bytes.as_deref() {
        Some(bytes) => {
            let hits = parse_everything_list_w(bytes);
            if let Ok(mut cache) = global_cache().lock() {
                cache.insert(trimmed, max_results, hits.clone(), Instant::now());
            }
            IpcQueryOutcome::Ok(hits)
        }
        None => IpcQueryOutcome::Timeout,
    }
}

/// Queries Everything over Win32 `WM_COPYDATA` without spawning any subprocess.
///
/// Returns an empty `Vec` gracefully if Everything is not running, the query is empty,
/// or the timeout expires.
pub fn query_everything(query: &str, max_results: usize, timeout_ms: u32) -> Vec<(String, bool)> {
    query_everything_status(query, max_results, timeout_ms).into_hits()
}

/// Convenience wrapper for `query_everything` using `Duration`.
pub fn query_everything_with_timeout(
    query: &str,
    max_results: usize,
    timeout: Duration,
) -> Vec<(String, bool)> {
    let ms = timeout.as_millis().clamp(1, u32::MAX as u128) as u32;
    query_everything(query, max_results, ms)
}

/// Builds a raw `EVERYTHING_IPC_QUERYW` byte buffer.
pub fn build_everything_query_payload(
    reply_hwnd: u32,
    reply_copydata_message: u32,
    search_flags: u32,
    offset: u32,
    max_results: u32,
    query: &str,
) -> Vec<u8> {
    let wide = to_wide(query);
    let header = EverythingIpcQueryHeader {
        reply_hwnd,
        reply_copydata_message,
        search_flags,
        offset,
        max_results,
    };
    let header_size = std::mem::size_of::<EverythingIpcQueryHeader>();
    let mut buf = Vec::with_capacity(header_size + wide.len() * 2);
    buf.extend_from_slice(&header.reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&header.reply_copydata_message.to_le_bytes());
    buf.extend_from_slice(&header.search_flags.to_le_bytes());
    buf.extend_from_slice(&header.offset.to_le_bytes());
    buf.extend_from_slice(&header.max_results.to_le_bytes());
    for ch in wide {
        buf.extend_from_slice(&ch.to_le_bytes());
    }
    buf
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes = buf.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_wide_cstr_at(buf: &[u8], offset: usize) -> Option<String> {
    if offset >= buf.len() {
        return None;
    }
    let slice = &buf[offset..];
    let mut units = Vec::new();
    let mut pos = 0;
    while pos + 2 <= slice.len() {
        let code = u16::from_le_bytes([slice[pos], slice[pos + 1]]);
        if code == 0 {
            return Some(from_wide(&units));
        }
        units.push(code);
        pos += 2;
    }
    None
}

fn join_windows_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        return name.to_string();
    }
    if name.is_empty() {
        return dir.to_string();
    }
    if dir.ends_with('\\') || dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

/// Parses an `EVERYTHING_IPC_LISTW` reply buffer into `(full_path, is_dir)` pairs.
///
/// Malformed, truncated, or overflowing buffers return only valid entries parsed safely
/// (or an empty `Vec` if the header itself is invalid).
pub fn parse_everything_list_w(buf: &[u8]) -> Vec<(String, bool)> {
    let header_size = std::mem::size_of::<EverythingIpcListHeader>();
    let item_size = std::mem::size_of::<EverythingIpcItem>();
    if buf.len() < header_size {
        return Vec::new();
    }

    let Some(num_items) = read_u32_le(buf, 20) else {
        return Vec::new();
    };
    let count = num_items as usize;
    let Some(items_bytes) = count.checked_mul(item_size) else {
        return Vec::new();
    };
    if header_size.saturating_add(items_bytes) > buf.len() {
        return Vec::new();
    }

    let mut results = Vec::with_capacity(count);
    for i in 0..count {
        let base = header_size + i * item_size;
        let Some(flags) = read_u32_le(buf, base) else {
            break;
        };
        let Some(filename_offset) = read_u32_le(buf, base + 4) else {
            break;
        };
        let Some(path_offset) = read_u32_le(buf, base + 8) else {
            break;
        };

        let Some(name) = read_wide_cstr_at(buf, filename_offset as usize) else {
            continue;
        };
        let dir = read_wide_cstr_at(buf, path_offset as usize).unwrap_or_default();
        let full_path = join_windows_path(&dir, &name);
        if full_path.is_empty() {
            continue;
        }
        let is_dir = (flags & (EVERYTHING_IPC_FOLDER | EVERYTHING_IPC_DRIVE)) != 0;
        results.push((full_path, is_dir));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_everything_list_w(items: &[(u32, &str, &str)]) -> Vec<u8> {
        let header_size = std::mem::size_of::<EverythingIpcListHeader>();
        let item_size = std::mem::size_of::<EverythingIpcItem>();
        let mut strings = Vec::new();
        let mut item_headers = Vec::new();
        let strings_base = header_size + items.len() * item_size;

        for (flags, dir, name) in items {
            let path_offset = (strings_base + strings.len()) as u32;
            for ch in to_wide(dir) {
                strings.extend_from_slice(&ch.to_le_bytes());
            }
            let filename_offset = (strings_base + strings.len()) as u32;
            for ch in to_wide(name) {
                strings.extend_from_slice(&ch.to_le_bytes());
            }
            item_headers.push((*flags, filename_offset, path_offset));
        }

        let num_folders = items
            .iter()
            .filter(|(f, _, _)| (f & (EVERYTHING_IPC_FOLDER | EVERYTHING_IPC_DRIVE)) != 0)
            .count() as u32;
        let num_files = items.len() as u32 - num_folders;

        let mut buf = Vec::with_capacity(strings_base + strings.len());
        for v in [
            num_folders,
            num_files,
            items.len() as u32,
            num_folders,
            num_files,
            items.len() as u32,
            0u32,
        ] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        for (flags, filename_offset, path_offset) in item_headers {
            buf.extend_from_slice(&flags.to_le_bytes());
            buf.extend_from_slice(&filename_offset.to_le_bytes());
            buf.extend_from_slice(&path_offset.to_le_bytes());
        }
        buf.extend_from_slice(&strings);
        buf
    }

    #[test]
    fn parse_everything_list_w_handles_valid_and_malformed_buffers() {
        let buf = encode_everything_list_w(&[
            (0, r"C:\Tools", "notepad.exe"),
            (EVERYTHING_IPC_FOLDER, r"D:\Projects\", "launcher"),
            (0, r"C:\中文目录", "测试.txt"),
            (EVERYTHING_IPC_DRIVE, "", "C:"),
        ]);

        let parsed = parse_everything_list_w(&buf);
        assert_eq!(
            parsed,
            vec![
                (r"C:\Tools\notepad.exe".to_string(), false),
                (r"D:\Projects\launcher".to_string(), true),
                (r"C:\中文目录\测试.txt".to_string(), false),
                ("C:".to_string(), true),
            ]
        );

        assert!(parse_everything_list_w(&buf[..10]).is_empty());
        let header_size = std::mem::size_of::<EverythingIpcListHeader>();
        assert!(parse_everything_list_w(&buf[..header_size + 4]).is_empty());
    }

    #[test]
    fn build_everything_query_payload_encodes_header_and_utf16() {
        let payload = build_everything_query_payload(0x1234, 0x5678, 0, 0, 25, "微信");
        assert_eq!(read_u32_le(&payload, 0), Some(0x1234));
        assert_eq!(read_u32_le(&payload, 4), Some(0x5678));
        assert_eq!(read_u32_le(&payload, 16), Some(25));
        assert_eq!(read_wide_cstr_at(&payload, 20), Some("微信".to_string()));
    }

    #[test]
    fn query_cache_hits_expires_and_evicts_lru() {
        let t0 = Instant::now();
        let mut cache = QueryCache::new(2, Duration::from_secs(10));
        let hit_a = vec![(r"C:\a.exe".to_string(), false)];
        let hit_b = vec![(r"C:\b.exe".to_string(), false)];
        let hit_c = vec![(r"C:\c.exe".to_string(), false)];

        cache.insert("Alpha", 20, hit_a.clone(), t0);
        cache.insert("Beta", 20, hit_b.clone(), t0);
        // Case-insensitive hit refreshes "alpha" recency
        assert_eq!(cache.get("alpha", 20, t0 + Duration::from_secs(1)), Some(hit_a.clone()));
        assert_eq!(cache.get("alpha", 10, t0 + Duration::from_secs(1)), None);

        // Inserting "Gamma" should evict least-recently-used "Beta"
        cache.insert("Gamma", 20, hit_c.clone(), t0 + Duration::from_secs(2));
        assert_eq!(cache.get("beta", 20, t0 + Duration::from_secs(3)), None);
        assert_eq!(cache.get("alpha", 20, t0 + Duration::from_secs(3)), Some(hit_a));
        assert_eq!(cache.get("gamma", 20, t0 + Duration::from_secs(3)), Some(hit_c));

        // Expired after TTL
        assert_eq!(cache.get("alpha", 20, t0 + Duration::from_secs(11)), None);
        assert_eq!(cache.get("gamma", 20, t0 + Duration::from_secs(12)), None);
    }

    #[test]
    fn build_everything_search_query_excludes_all_junk_patterns() {
        assert_eq!(build_everything_search_query("   "), "");
        let q = build_everything_search_query("  rea  ");
        assert!(q.starts_with("rea "));
        for pat in crate::search::ranking::SYSTEM_JUNK_PATTERNS {
            assert!(
                q.contains(&format!("!{pat}")),
                "missing exclusion !{pat} in {q}"
            );
        }
    }

    #[test]
    fn default_timeout_is_generous_for_large_indices() {
        // Compile-time guard: large NTFS indices must not falsely time out, so lowering
        // DEFAULT_EVERYTHING_TIMEOUT_MS below 1500 fails this const block at compile time.
        // A runtime assert here would be constant-valued (clippy::assertions_on_constants).
        const { assert!(DEFAULT_EVERYTHING_TIMEOUT_MS >= 1500) };
    }
}
