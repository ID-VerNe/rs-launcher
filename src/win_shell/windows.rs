//! Native Win32 top-level window enumeration, focus activation, and graceful close (`WM_CLOSE`).
//!
//! Uses only existing `windows-sys` features (`Win32_UI_WindowsAndMessaging`,
//! `Win32_System_Threading`, `Win32_Graphics_Dwm`) with zero extra crate dependencies.

use crate::model::OpenWindow;

#[cfg(any(windows, test))]
const WS_EX_TOOLWINDOW_FLAG: u32 = 0x0000_0080;
#[cfg(any(windows, test))]
const WS_EX_APPWINDOW_FLAG: u32 = 0x0004_0000;

/// Pure filter determining whether a top-level Win32 window should appear in the window switcher.
///
/// Excludes null handles, the launcher's own `HWND`, invisible windows, DWM-cloaked UWP/shell
/// frames (`cloaked != 0`), tool windows (`WS_EX_TOOLWINDOW` without `WS_EX_APPWINDOW`), and
/// windows with empty/whitespace-only titles.
#[cfg(any(windows, test))]
fn should_include_window(
    hwnd: isize,
    exclude_hwnd: isize,
    visible: bool,
    cloaked: u32,
    ex_style: u32,
    title: &str,
) -> bool {
    if hwnd == 0 || hwnd == exclude_hwnd {
        return false;
    }
    if !visible || cloaked != 0 {
        return false;
    }
    let is_tool = (ex_style & WS_EX_TOOLWINDOW_FLAG) != 0;
    let is_app = (ex_style & WS_EX_APPWINDOW_FLAG) != 0;
    if is_tool && !is_app {
        return false;
    }
    !title.trim().is_empty()
}

/// Extracts the display process name (file name component) from a full executable path.
#[cfg(any(windows, test))]
fn process_name_from_exe_path(exe_path: &str) -> String {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// Enumerates visible, non-cloaked top-level desktop windows excluding `exclude_hwnd`.
#[cfg(windows)]
pub fn enumerate_open_windows(exclude_hwnd: isize) -> Vec<OpenWindow> {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible,
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    struct EnumCtx {
        exclude_hwnd: isize,
        windows: Vec<OpenWindow>,
    }

    unsafe fn query_process_exe_path(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return String::new();
        }
        let _guard = HandleGuard(handle);

        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
        if ok == 0 || len == 0 {
            return String::new();
        }
        let actual = (len as usize).min(buf.len());
        String::from_utf16_lossy(&buf[..actual]).trim().to_string()
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        if lparam == 0 {
            return 0;
        }
        let ctx = unsafe { &mut *(lparam as *mut EnumCtx) };
        let raw_hwnd = hwnd as isize;
        if raw_hwnd == 0 || raw_hwnd == ctx.exclude_hwnd {
            return 1;
        }
        let visible = unsafe { IsWindowVisible(hwnd) } != 0;
        if !visible {
            return 1;
        }

        let mut cloaked: u32 = 0;
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        let effective_cloaked = if hr == 0 { cloaked } else { 0 };
        if effective_cloaked != 0 {
            return 1;
        }

        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if !should_include_window(
            raw_hwnd,
            ctx.exclude_hwnd,
            visible,
            effective_cloaked,
            ex_style,
            "_",
        ) {
            return 1;
        }

        let title_len = unsafe { GetWindowTextLengthW(hwnd) };
        if title_len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; title_len as usize + 1];
        let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if copied <= 0 {
            return 1;
        }
        let title = super::format::from_wide(&buf[..copied as usize])
            .trim()
            .to_string();
        if !should_include_window(
            raw_hwnd,
            ctx.exclude_hwnd,
            visible,
            effective_cloaked,
            ex_style,
            &title,
        ) {
            return 1;
        }

        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        let exe_path = unsafe { query_process_exe_path(pid) };
        let process_name = process_name_from_exe_path(&exe_path);

        ctx.windows.push(OpenWindow {
            hwnd: raw_hwnd,
            title,
            process_name,
            exe_path,
        });
        1
    }

    let mut ctx = EnumCtx {
        exclude_hwnd,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_proc), (&mut ctx as *mut EnumCtx) as LPARAM);
    }
    ctx.windows
}

#[cfg(not(windows))]
pub fn enumerate_open_windows(_exclude_hwnd: isize) -> Vec<OpenWindow> {
    Vec::new()
}

/// Validates `hwnd`, restores it if minimized, and brings it to the foreground.
/// Returns `false` if the window handle is invalid or no longer exists.
#[cfg(windows)]
pub fn activate_window(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    if hwnd == 0 {
        return false;
    }
    let h = hwnd as HWND;
    if unsafe { IsWindow(h) } == 0 {
        return false;
    }
    if unsafe { IsIconic(h) } != 0 {
        unsafe {
            ShowWindow(h, SW_RESTORE);
        }
    }
    unsafe {
        BringWindowToTop(h);
        SetForegroundWindow(h) != 0 || IsWindow(h) != 0
    }
}

#[cfg(not(windows))]
pub fn activate_window(_hwnd: isize) -> bool {
    false
}

/// Sends a graceful `WM_CLOSE` message to `hwnd` (never force-terminating the process).
/// Returns `false` if the window handle is invalid or posting failed.
#[cfg(windows)]
pub fn close_window(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_CLOSE};

    if hwnd == 0 {
        return false;
    }
    let h = hwnd as HWND;
    if unsafe { IsWindow(h) } == 0 {
        return false;
    }
    unsafe { PostMessageW(h, WM_CLOSE, 0, 0) != 0 }
}

#[cfg(not(windows))]
pub fn close_window(_hwnd: isize) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_include_window_filters_self_invisible_cloaked_tool_and_empty_titles() {
        assert!(should_include_window(
            100,
            999,
            true,
            0,
            0,
            "Visual Studio Code"
        ));
        // Excludes null handle and launcher's own HWND.
        assert!(!should_include_window(0, 999, true, 0, 0, "Window"));
        assert!(!should_include_window(999, 999, true, 0, 0, "rs-launcher"));
        // Excludes invisible and DWM-cloaked UWP frames.
        assert!(!should_include_window(100, 999, false, 0, 0, "Hidden"));
        assert!(!should_include_window(100, 999, true, 1, 0, "Cloaked UWP"));
        assert!(!should_include_window(
            100,
            999,
            true,
            2,
            0,
            "Cloaked Shell"
        ));
        // Excludes tool windows unless WS_EX_APPWINDOW is also set.
        assert!(!should_include_window(
            100,
            999,
            true,
            0,
            WS_EX_TOOLWINDOW_FLAG,
            "Floating Tool"
        ));
        assert!(should_include_window(
            100,
            999,
            true,
            0,
            WS_EX_TOOLWINDOW_FLAG | WS_EX_APPWINDOW_FLAG,
            "App Tool Window"
        ));
        // Excludes empty or whitespace-only titles.
        assert!(!should_include_window(100, 999, true, 0, 0, ""));
        assert!(!should_include_window(100, 999, true, 0, 0, "   \t "));
    }

    #[test]
    fn process_name_from_exe_path_extracts_filename() {
        assert_eq!(
            process_name_from_exe_path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            "chrome.exe"
        );
        assert_eq!(
            process_name_from_exe_path("C:/Windows/System32/notepad.exe"),
            "notepad.exe"
        );
        assert_eq!(process_name_from_exe_path("   "), "");
    }
}
