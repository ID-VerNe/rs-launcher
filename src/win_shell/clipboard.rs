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

fn with_clipboard_entries(hwnd: isize, entries: &[(u32, &[u8])]) -> bool {
    let mut allocated: Vec<(u32, *mut c_void)> = Vec::with_capacity(entries.len());
    for &(format, bytes) in entries {
        let Some(hmem) = alloc_global_bytes(bytes) else {
            unsafe {
                for (_, ptr) in allocated {
                    GlobalFree(ptr);
                }
            }
            return false;
        };
        allocated.push((format, hmem));
    }
    if allocated.is_empty() {
        return false;
    }

    unsafe {
        if OpenClipboard(hwnd as HWND) == 0 {
            for (_, ptr) in allocated {
                GlobalFree(ptr);
            }
            return false;
        }
    }
    let _guard = ClipboardGuard;
    unsafe {
        EmptyClipboard();
    }
    let mut any_ok = false;
    for (format, hmem) in allocated {
        unsafe {
            if SetClipboardData(format, hmem as HANDLE).is_null() {
                GlobalFree(hmem);
            } else {
                any_ok = true;
            }
        }
    }
    any_ok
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
        let ptr = GlobalLock(hmem) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let _lock_guard = GlobalLockGuard(hmem);
        if bytes_len < 2 {
            return None;
        }
        let units = std::slice::from_raw_parts(ptr, bytes_len / 2);
        let text = super::format::from_wide(units);
        if text.is_empty() { None } else { Some(text) }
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
    if paths.is_empty() {
        return false;
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(p.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0); // double-NUL terminator

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_size = header_size + wide_list.len() * 2;
    let mut buffer = vec![0u8; total_size];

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
        std::ptr::copy_nonoverlapping(
            wide_list.as_ptr() as *const u8,
            buffer.as_mut_ptr().add(header_size),
            wide_list.len() * 2,
        );
    }

    let effect_name = to_wide("Preferred DropEffect");
    let cf_drop_effect = unsafe { RegisterClipboardFormatW(effect_name.as_ptr()) };
    let effect_bytes = (if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY }).to_le_bytes();
    if cf_drop_effect != 0 {
        with_clipboard_entries(hwnd, &[(CF_HDROP, &buffer), (cf_drop_effect, &effect_bytes)])
    } else {
        with_clipboard_entries(hwnd, &[(CF_HDROP, &buffer)])
    }
}
