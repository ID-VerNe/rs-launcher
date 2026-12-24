//! Win32 window utilities: DPI centering, rounded corners, IME positioning, message helpers.

#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, GetDC, GetDeviceCaps, GetMonitorInfoW,
    GetTextExtentPoint32W, HMONITOR, LOGPIXELSX, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject, SetWindowRgn,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, HICON, LoadIconW, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
};

use launcher::ui_paint::{F_INPUT, F_NAME};
use launcher::ui_state::{self, AddTab, UrlField, ViewMode};
use launcher::win_shell;

use crate::App;

/// Unpacks signed 16-bit `(x, y)` coordinates from a Win32 mouse message `LPARAM`.
#[inline]
pub fn unpack_lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Transfers ownership of `payload` to `hwnd` via `PostMessageW`, freeing it if posting fails.
pub unsafe fn post_boxed<T>(hwnd: HWND, msg: u32, payload: T) -> bool {
    let ptr = Box::into_raw(Box::new(payload));
    if PostMessageW(hwnd, msg, 0, ptr as LPARAM) == 0 {
        let _ = Box::from_raw(ptr);
        false
    } else {
        true
    }
}

/// Loads the embedded custom application icon (resource ID 1 in `app.rc`).
pub unsafe fn load_app_icon() -> HICON {
    let hi = GetModuleHandleW(null());
    // MAKEINTRESOURCE(1): LoadIconW reads small pointer values as resource IDs, and
    // app.rc declares the app icon as resource 1. std::ptr::dangling::<u16>() is 2
    // (alignment-based), which would miss resource 1 and return NULL.
    #[allow(clippy::manual_dangling_ptr)]
    LoadIconW(hi, 1usize as *const u16)
}

/// Queries the effective DPI scale factor for a monitor using `shcore.dll!GetDpiForMonitor`
/// when available (Win 8.1+), falling back to the primary DC logical DPI.
unsafe fn monitor_dpi_scale(hmon: HMONITOR) -> f32 {
    if !hmon.is_null() {
        type GetDpiForMonitorFn =
            unsafe extern "system" fn(HMONITOR, i32, *mut u32, *mut u32) -> i32;
        let lib_name = win_shell::to_wide("shcore.dll");
        let hmod = GetModuleHandleW(lib_name.as_ptr());
        let hmod = if hmod.is_null() {
            LoadLibraryW(lib_name.as_ptr())
        } else {
            hmod
        };
        if !hmod.is_null() {
            let proc = GetProcAddress(hmod, b"GetDpiForMonitor\0".as_ptr());
            if let Some(f) = proc {
                let get_dpi: GetDpiForMonitorFn = std::mem::transmute(f);
                let mut dpi_x: u32 = 96;
                let mut dpi_y: u32 = 96;
                // MDT_EFFECTIVE_DPI = 0
                if get_dpi(hmon, 0, &mut dpi_x, &mut dpi_y) == 0 && dpi_x > 0 {
                    return (dpi_x as f32 / 96.0).max(1.0);
                }
            }
        }
    }
    let dc = GetDC(null_mut());
    let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
    ReleaseDC(null_mut(), dc);
    (dpi as f32 / 96.0).max(1.0)
}

/// Returns the DPI scale factor of the monitor currently containing the mouse cursor.
pub unsafe fn cursor_monitor_scale() -> f32 {
    let mut pt: POINT = zeroed();
    let hmon = if GetCursorPos(&mut pt) != 0 {
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    } else {
        null_mut()
    };
    monitor_dpi_scale(hmon)
}

/// Returns the DPI scale factor of the monitor containing `hwnd`.
pub unsafe fn window_monitor_scale(hwnd: HWND) -> f32 {
    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    monitor_dpi_scale(hmon)
}

/// Centers `(win_w, win_h)` on the monitor containing the mouse cursor, clamping width and
/// height to the monitor's work area so the footer is never clipped off-screen on high DPI.
/// Returns `(x, y, clamped_w, clamped_h)`.
pub unsafe fn center_window_pos_clamped(win_w: i32, win_h: i32) -> (i32, i32, i32, i32) {
    let mut pt: POINT = zeroed();
    if GetCursorPos(&mut pt) != 0 {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                let work = mi.rcWork;
                let mw = (work.right - work.left).max(100);
                let mh = (work.bottom - work.top).max(100);
                let cw = win_w.min(mw);
                let ch = win_h.min(mh);
                let x = work.left + (mw - cw) / 2;
                let y = work.top + (mh - ch) / 2;
                return (x, y, cw, ch);
            }
        }
    }
    let sw = GetSystemMetrics(SM_CXSCREEN).max(100);
    let sh = GetSystemMetrics(SM_CYSCREEN).max(100);
    let cw = win_w.min(sw);
    let ch = win_h.min(sh);
    ((sw - cw) / 2, (sh - ch) / 2, cw, ch)
}

/// Applies Windows 11 DWM rounded corners, falling back to a `CreateRoundRectRgn` clip on Win10.
pub unsafe fn apply_rounded_window(hwnd: HWND, w: i32, h: i32, radius: i32) {
    // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2 (Windows 11)
    let pref: u32 = 2;
    let hr = DwmSetWindowAttribute(
        hwnd,
        33,
        &pref as *const u32 as *const _,
        size_of::<u32>() as u32,
    );
    if hr != 0 {
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2);
        if !rgn.is_null() && SetWindowRgn(hwnd, rgn, 1) == 0 {
            DeleteObject(rgn as _);
        }
    }
}

/// Measures the pixel width of `text` using the specified GDI font handle on `hwnd`'s DC.
unsafe fn measure_text_px(hwnd: HWND, font: isize, text: &str) -> i32 {
    if text.is_empty() || font == 0 {
        return 0;
    }
    let dc = GetDC(hwnd);
    if dc.is_null() {
        return 0;
    }
    let w: Vec<u16> = text.encode_utf16().collect();
    let old = SelectObject(dc, font as _);
    let mut sz = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut sz);
    SelectObject(dc, old);
    ReleaseDC(hwnd, dc);
    sz.cx
}

/// Positions the IME composition text centered in the active input box and candidates below it,
/// using real GDI text width measurement so CJK and mixed-width text align with the caret.
pub unsafe fn update_ime_position(hwnd: HWND) {
    let pts_opt = App::with(|app| {
        let (comp_pt, cand_pt) = match app.ui.view {
            ViewMode::Grid | ViewMode::SearchList => {
                let (win_w, _) = app.ui.window_size();
                let left_px = app.px(ui_state::OUTER_PAD + 42);
                let right_px = app.px(win_w - ui_state::OUTER_PAD - 18);
                let prefix = app.ui.query_edit.prefix_to_cursor(&app.ui.query);
                let text_w = measure_text_px(hwnd, app.fonts[F_INPUT], prefix);
                let x = (left_px + text_w).min(right_px.max(left_px));
                let comp_y = app.px(ui_state::SEARCH_Y + (ui_state::SEARCH_H - 22) / 2);
                let cand_y = app.px(ui_state::SEARCH_Y + ui_state::SEARCH_H + 2);
                ((x, comp_y), (x, cand_y))
            }
            ViewMode::AddView(AddTab::Url) => {
                let (win_w, _) = app.ui.window_size();
                let (r, text, edit) = match app.ui.url_focus {
                    UrlField::Title => (
                        ui_state::url_title_input_w(win_w),
                        app.ui.url_title.as_str(),
                        &app.ui.url_title_edit,
                    ),
                    UrlField::Url => (
                        ui_state::url_value_input_w(win_w),
                        app.ui.url_value.as_str(),
                        &app.ui.url_value_edit,
                    ),
                };
                let left_px = app.px(r.left + 12);
                let right_px = app.px(r.right - 16);
                let prefix = edit.prefix_to_cursor(text);
                let text_w = measure_text_px(hwnd, app.fonts[F_NAME], prefix);
                let x = (left_px + text_w).min(right_px.max(left_px));
                let comp_y = app.px(r.top + (r.height() - 18) / 2);
                let cand_y = app.px(r.bottom + 2);
                ((x, comp_y), (x, cand_y))
            }
            _ => {
                let x = app.px(ui_state::OUTER_PAD + 42);
                (
                    (x, app.px(ui_state::SEARCH_Y + 14)),
                    (x, app.px(ui_state::SEARCH_Y + ui_state::SEARCH_H + 2)),
                )
            }
        };
        (
            POINT {
                x: comp_pt.0,
                y: comp_pt.1,
            },
            POINT {
                x: cand_pt.0,
                y: cand_pt.1,
            },
        )
    });
    let Some((comp_pt, cand_pt)) = pts_opt else {
        return;
    };
    let himc = ImmGetContext(hwnd);
    if himc.is_null() {
        return;
    }
    let comp = COMPOSITIONFORM {
        dwStyle: CFS_POINT,
        ptCurrentPos: comp_pt,
        rcArea: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
    };
    ImmSetCompositionWindow(himc, &comp);
    let cand = CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: CFS_CANDIDATEPOS,
        ptCurrentPos: cand_pt,
        rcArea: zeroed(),
    };
    ImmSetCandidateWindow(himc, &cand);
    ImmReleaseContext(hwnd, himc);
}
