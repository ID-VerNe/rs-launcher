//! Windows clipboard helpers for Unicode text and file drop lists.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND, POINT};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::Shell::DROPFILES;

use super::format::to_wide;

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

struct GlobalLockGuard(*mut c_void);

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        unsafe {
            GlobalUnlock(self.0);
        }
    }
}

fn alloc_global_bytes(bytes: &[u8]) -> Option<*mut c_void> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len());
        if hmem.is_null() {
            return None;
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            GlobalFree(hmem);
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        GlobalUnlock(hmem);
        Some(hmem)
    }
}

trait ClipboardOps {
    type Handle: Copy;
    fn alloc(&mut self, bytes: &[u8]) -> Option<Self::Handle>;
    fn free(&mut self, handle: Self::Handle);
    fn open(&mut self, hwnd: isize) -> bool;
    fn empty(&mut self);
    fn set_data(&mut self, format: u32, handle: Self::Handle) -> bool;
    fn close(&mut self);
}

struct OpsCloseGuard<'a, Ops: ClipboardOps>(&'a mut Ops);

impl<Ops: ClipboardOps> Drop for OpsCloseGuard<'_, Ops> {
    fn drop(&mut self) {
        self.0.close();
    }
}

struct Win32ClipboardOps;

impl ClipboardOps for Win32ClipboardOps {
    type Handle = *mut c_void;

    fn alloc(&mut self, bytes: &[u8]) -> Option<Self::Handle> {
        alloc_global_bytes(bytes)
    }

    fn free(&mut self, handle: Self::Handle) {
        unsafe {
            GlobalFree(handle);
        }
    }

    fn open(&mut self, hwnd: isize) -> bool {
        unsafe { OpenClipboard(hwnd as HWND) != 0 }
    }

    fn empty(&mut self) {
        unsafe {
            EmptyClipboard();
        }
    }

    fn set_data(&mut self, format: u32, handle: Self::Handle) -> bool {
        unsafe { !SetClipboardData(format, handle as HANDLE).is_null() }
    }

    fn close(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn with_clipboard_entries_with<Ops: ClipboardOps>(
    ops: &mut Ops,
    hwnd: isize,
    entries: &[(u32, &[u8])],
) -> bool {
    let mut allocated: Vec<(u32, Ops::Handle)> = Vec::with_capacity(entries.len());
    for &(format, bytes) in entries {
        let Some(hmem) = ops.alloc(bytes) else {
            for (_, handle) in allocated {
                ops.free(handle);
            }
            return false;
        };
        allocated.push((format, hmem));
    }
    if allocated.is_empty() {
        return false;
    }

    if !ops.open(hwnd) {
        for (_, handle) in allocated {
            ops.free(handle);
        }
        return false;
    }
    let guard = OpsCloseGuard(ops);
    guard.0.empty();
    let mut any_ok = false;
    for (format, hmem) in allocated {
        if !guard.0.set_data(format, hmem) {
            guard.0.free(hmem);
        } else {
            any_ok = true;
        }
    }
    any_ok
}

fn with_clipboard_entries(hwnd: isize, entries: &[(u32, &[u8])]) -> bool {
    let mut ops = Win32ClipboardOps;
    with_clipboard_entries_with(&mut ops, hwnd, entries)
}

fn decode_utf16_clipboard_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 2 {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let text = super::format::from_wide(&units);
    if text.is_empty() { None } else { Some(text) }
}

fn build_dropfiles_buffer(paths: &[String]) -> Option<Vec<u8>> {
    if paths.is_empty() {
        return None;
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(p.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0); // double-NUL terminator

    let header_size = std::mem::size_of::<DROPFILES>();
    let mut buffer = Vec::with_capacity(header_size + wide_list.len() * 2);
    buffer.resize(header_size, 0);

    let df = DROPFILES {
        pFiles: header_size as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };

    unsafe {
        std::ptr::copy_nonoverlapping(
            &df as *const DROPFILES as *const u8,
            buffer.as_mut_ptr(),
            header_size,
        );
    }
    for unit in wide_list {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }
    Some(buffer)
}

fn drop_effect_bytes(cut: bool) -> [u8; 4] {
    (if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    })
    .to_le_bytes()
}

/// Reads Unicode text (`CF_UNICODETEXT`) from the Windows clipboard, if present.
pub fn read_text_from_clipboard(hwnd: isize) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd as HWND) == 0 {
            return None;
        }
        let _guard = ClipboardGuard;
        let hmem = GetClipboardData(CF_UNICODETEXT);
        if hmem.is_null() {
            return None;
        }
        let bytes_len = GlobalSize(hmem);
        let ptr = GlobalLock(hmem) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let _lock_guard = GlobalLockGuard(hmem);
        if bytes_len < 2 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, bytes_len);
        decode_utf16_clipboard_bytes(bytes)
    }
}

/// Copies UTF-8 text to the Windows clipboard as Unicode (`CF_UNICODETEXT`).
pub fn copy_text_to_clipboard(hwnd: isize, text: &str) -> bool {
    let wide = to_wide(text);
    let byte_slice =
        unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };

    with_clipboard_entries(hwnd, &[(CF_UNICODETEXT, byte_slice)])
}

/// Copies or cuts one or more file paths to the clipboard using `CF_HDROP`
/// and `Preferred DropEffect` (`DROPEFFECT_COPY` or `DROPEFFECT_MOVE`).
pub fn copy_files_to_clipboard(hwnd: isize, paths: &[String], cut: bool) -> bool {
    let Some(buffer) = build_dropfiles_buffer(paths) else {
        return false;
    };

    let effect_name = to_wide("Preferred DropEffect");
    let cf_drop_effect = unsafe { RegisterClipboardFormatW(effect_name.as_ptr()) };
    let effect_bytes = drop_effect_bytes(cut);
    if cf_drop_effect != 0 {
        with_clipboard_entries(
            hwnd,
            &[(CF_HDROP, &buffer), (cf_drop_effect, &effect_bytes)],
        )
    } else {
        with_clipboard_entries(hwnd, &[(CF_HDROP, &buffer)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn utf16le_bytes(s: &str, nul: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        if nul {
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        out
    }

    #[test]
    fn decode_utf16_clipboard_bytes_handles_edge_cases() {
        assert_eq!(decode_utf16_clipboard_bytes(&[]), None);
        assert_eq!(decode_utf16_clipboard_bytes(&[0x41]), None);
        assert_eq!(decode_utf16_clipboard_bytes(&[0, 0]), None);

        // Odd byte count ignores trailing dangling byte.
        let mut odd = utf16le_bytes("Hi", false);
        odd.push(0xFF);
        assert_eq!(decode_utf16_clipboard_bytes(&odd).as_deref(), Some("Hi"));

        // Embedded NUL terminates string early.
        let mut embedded = utf16le_bytes("abc", true);
        embedded.extend_from_slice(&utf16le_bytes("def", true));
        assert_eq!(
            decode_utf16_clipboard_bytes(&embedded).as_deref(),
            Some("abc")
        );

        // ASCII, CJK, and UTF-16 surrogate pairs (emoji).
        let mixed = utf16le_bytes("Hello 中文 🚀", true);
        assert_eq!(
            decode_utf16_clipboard_bytes(&mixed).as_deref(),
            Some("Hello 中文 🚀")
        );
    }

    #[test]
    fn build_dropfiles_buffer_and_drop_effect_bytes() {
        assert_eq!(build_dropfiles_buffer(&[]), None);

        let paths = vec![
            r"C:\Users\Alice\doc.txt".to_string(),
            r"D:\资料\测试 file.pdf".to_string(),
        ];
        let buf = build_dropfiles_buffer(&paths).expect("non-empty path list builds buffer");
        let header_size = std::mem::size_of::<DROPFILES>();
        assert!(buf.len() > header_size);

        let df = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const DROPFILES) };
        let (p_files, f_wide, f_nc, pt) = (df.pFiles, df.fWide, df.fNC, df.pt);
        assert_eq!(p_files, header_size as u32);
        assert_eq!(f_wide, 1);
        assert_eq!(f_nc, 0);
        assert_eq!(pt.x, 0);
        assert_eq!(pt.y, 0);

        let payload_bytes = &buf[header_size..];
        assert_eq!(payload_bytes.len() % 2, 0);
        let units: Vec<u16> = payload_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();

        // Must end with double-NUL terminator.
        assert!(units.len() >= 2);
        assert_eq!(&units[units.len() - 2..], &[0, 0]);

        // Splitting the payload (minus trailing double-NUL) on 0 recovers the exact paths.
        let decoded: Vec<String> = units[..units.len() - 2]
            .split(|&u| u == 0)
            .map(String::from_utf16_lossy)
            .collect();
        assert_eq!(decoded, paths);

        assert_eq!(drop_effect_bytes(false), DROPEFFECT_COPY.to_le_bytes());
        assert_eq!(drop_effect_bytes(true), DROPEFFECT_MOVE.to_le_bytes());
    }

    struct MockClipboardOps {
        next_handle: usize,
        fail_alloc_on: Option<usize>,
        alloc_calls: usize,
        open_ok: bool,
        fail_set_formats: HashSet<u32>,
        live_handles: HashSet<usize>,
        freed_handles: Vec<usize>,
        transferred: Vec<(u32, usize)>,
        open_calls: usize,
        empty_calls: usize,
        close_calls: usize,
    }

    impl MockClipboardOps {
        fn new() -> Self {
            Self {
                next_handle: 1,
                fail_alloc_on: None,
                alloc_calls: 0,
                open_ok: true,
                fail_set_formats: HashSet::new(),
                live_handles: HashSet::new(),
                freed_handles: Vec::new(),
                transferred: Vec::new(),
                open_calls: 0,
                empty_calls: 0,
                close_calls: 0,
            }
        }
    }

    impl ClipboardOps for MockClipboardOps {
        type Handle = usize;

        fn alloc(&mut self, bytes: &[u8]) -> Option<Self::Handle> {
            self.alloc_calls += 1;
            if bytes.is_empty() || self.fail_alloc_on == Some(self.alloc_calls) {
                return None;
            }
            let h = self.next_handle;
            self.next_handle += 1;
            self.live_handles.insert(h);
            Some(h)
        }

        fn free(&mut self, handle: Self::Handle) {
            assert!(
                self.live_handles.remove(&handle),
                "double-free or unknown handle {handle}"
            );
            self.freed_handles.push(handle);
        }

        fn open(&mut self, _hwnd: isize) -> bool {
            self.open_calls += 1;
            self.open_ok
        }

        fn empty(&mut self) {
            self.empty_calls += 1;
        }

        fn set_data(&mut self, format: u32, handle: Self::Handle) -> bool {
            if self.fail_set_formats.contains(&format) {
                false
            } else {
                assert!(
                    self.live_handles.remove(&handle),
                    "transferring unknown/freed handle {handle}"
                );
                self.transferred.push((format, handle));
                true
            }
        }

        fn close(&mut self) {
            self.close_calls += 1;
        }
    }

    #[test]
    fn with_clipboard_entries_frees_on_alloc_failure() {
        let mut ops = MockClipboardOps::new();
        ops.fail_alloc_on = Some(2);

        let ok = with_clipboard_entries_with(&mut ops, 0, &[(CF_HDROP, b"ab"), (99, b"cd")]);
        assert!(!ok);
        assert!(ops.live_handles.is_empty(), "zero leaked handles");
        assert_eq!(ops.freed_handles, vec![1]);
        assert_eq!(ops.open_calls, 0);
        assert_eq!(ops.empty_calls, 0);
        assert_eq!(ops.close_calls, 0);
    }

    #[test]
    fn with_clipboard_entries_frees_all_on_open_failure() {
        let mut ops = MockClipboardOps::new();
        ops.open_ok = false;

        let ok = with_clipboard_entries_with(&mut ops, 0, &[(CF_HDROP, b"ab"), (99, b"cd")]);
        assert!(!ok);
        assert!(ops.live_handles.is_empty(), "zero leaked handles");
        assert_eq!(ops.freed_handles, vec![1, 2]);
        assert_eq!(ops.open_calls, 1);
        assert_eq!(ops.empty_calls, 0);
        assert_eq!(ops.close_calls, 0);
    }

    #[test]
    fn with_clipboard_entries_frees_failed_entry_on_partial_set_failure() {
        let mut ops = MockClipboardOps::new();
        ops.fail_set_formats.insert(99);

        let ok = with_clipboard_entries_with(&mut ops, 0, &[(CF_HDROP, b"ab"), (99, b"cd")]);
        assert!(ok);
        assert!(ops.live_handles.is_empty(), "zero leaked handles");
        assert_eq!(ops.transferred, vec![(CF_HDROP, 1)]);
        assert_eq!(ops.freed_handles, vec![2]);
        assert_eq!(ops.empty_calls, 1);
        assert_eq!(ops.close_calls, 1);

        // When every SetClipboardData fails, all handles are freed and return is false.
        let mut ops_all_fail = MockClipboardOps::new();
        ops_all_fail.fail_set_formats.insert(CF_HDROP);
        ops_all_fail.fail_set_formats.insert(99);
        let ok_fail =
            with_clipboard_entries_with(&mut ops_all_fail, 0, &[(CF_HDROP, b"ab"), (99, b"cd")]);
        assert!(!ok_fail);
        assert!(ops_all_fail.live_handles.is_empty(), "zero leaked handles");
        assert_eq!(ops_all_fail.freed_handles, vec![1, 2]);
        assert_eq!(ops_all_fail.close_calls, 1);
    }

    #[test]
    fn with_clipboard_entries_rejects_empty_and_transfers_on_success() {
        let mut ops_empty = MockClipboardOps::new();
        assert!(!with_clipboard_entries_with(&mut ops_empty, 0, &[]));
        assert_eq!(ops_empty.open_calls, 0);
        assert_eq!(ops_empty.close_calls, 0);

        let mut ops = MockClipboardOps::new();
        let ok = with_clipboard_entries_with(&mut ops, 0, &[(CF_HDROP, b"ab"), (99, b"cd")]);
        assert!(ok);
        assert!(ops.live_handles.is_empty());
        assert!(ops.freed_handles.is_empty());
        assert_eq!(ops.transferred, vec![(CF_HDROP, 1), (99, 2)]);
        assert_eq!(ops.empty_calls, 1);
        assert_eq!(ops.close_calls, 1);
    }
}
