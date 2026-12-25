//! Win32 window utilities: DPI centering, rounded corners, IME positioning, message helpers.

#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, GetDC, GetDeviceCaps, GetMonitorInfoW, GetTextExtentPoint32W,
    HMONITOR, LOGPIXELSX, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, ReleaseDC, SelectObject, SetWindowRgn,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, HICON, LoadIconW, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
};

use launcher::ui_paint::{F_INPUT, F_NAME};
use launcher::ui_state::{self, AddTab, EditField, UrlField, ViewMode, WebEngineField};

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

/// Queries the effective DPI scale factor for a monitor using `GetDpiForMonitor`,
/// falling back to the primary DC logical DPI.
unsafe fn monitor_dpi_scale(hmon: HMONITOR) -> f32 {
    if !hmon.is_null() {
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0 && dpi_x > 0 {
            return (dpi_x as f32 / 96.0).max(1.0);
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

/// Centers `(win_w, win_h)` within a work-area rectangle `(work_left, work_top, work_right, work_bottom)`,
/// clamping width and height to the work area (with a 100 px minimum floor).
/// Returns `(x, y, clamped_w, clamped_h)`.
pub fn center_in_work_area(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    win_w: i32,
    win_h: i32,
) -> (i32, i32, i32, i32) {
    let mw = (work_right - work_left).max(100);
    let mh = (work_bottom - work_top).max(100);
    let cw = win_w.min(mw);
    let ch = win_h.min(mh);
    let x = work_left + (mw - cw) / 2;
    let y = work_top + (mh - ch) / 2;
    (x, y, cw, ch)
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
                return center_in_work_area(
                    work.left,
                    work.top,
                    work.right,
                    work.bottom,
                    win_w,
                    win_h,
                );
            }
        }
    }
    let sw = GetSystemMetrics(SM_CXSCREEN);
    let sh = GetSystemMetrics(SM_CYSCREEN);
    center_in_work_area(0, 0, sw, sh, win_w, win_h)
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
            ViewMode::AddView(AddTab::Software) => {
                let (win_w, _) = app.ui.window_size();
                let r = ui_state::add_sw_filter_rect_w(win_w);
                let left_px = app.px(r.left + 12);
                let right_px = app.px(r.right - 16);
                let prefix = app
                    .ui
                    .add_sw_filter_edit
                    .prefix_to_cursor(&app.ui.add_sw_filter);
                let text_w = measure_text_px(hwnd, app.fonts[F_NAME], prefix);
                let x = (left_px + text_w).min(right_px.max(left_px));
                let comp_y = app.px(r.top + (r.height() - 18) / 2);
                let cand_y = app.px(r.bottom + 2);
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
            ViewMode::EditShortcut => {
                let (win_w, _) = app.ui.window_size();
                let (r, text, edit) = match app.ui.edit_focus {
                    EditField::Name => (
                        ui_state::url_title_input_w(win_w),
                        app.ui.edit_name.as_str(),
                        &app.ui.edit_name_edit,
                    ),
                    EditField::Target => (
                        ui_state::url_value_input_w(win_w),
                        app.ui.edit_target.as_str(),
                        &app.ui.edit_target_edit,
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
            ViewMode::WebEngines => {
                if let Some(form) = &app.ui.web_engine_form {
                    let (win_w, _) = app.ui.window_size();
                    let r = ui_state::web_engine_field_rect_w(form.focus, win_w);
                    let (text, edit) = match form.focus {
                        WebEngineField::Label => (form.label.as_str(), &form.label_edit),
                        WebEngineField::Keyword => (form.keyword.as_str(), &form.keyword_edit),
                        WebEngineField::UrlTemplate => {
                            (form.url_template.as_str(), &form.url_template_edit)
                        }
                        WebEngineField::HomeUrl => (form.home_url.as_str(), &form.home_url_edit),
                    };
                    let left_px = app.px(r.left + 12);
                    let right_px = app.px(r.right - 16);
                    let prefix = edit.prefix_to_cursor(text);
                    let text_w = measure_text_px(hwnd, app.fonts[F_NAME], prefix);
                    let x = (left_px + text_w).min(right_px.max(left_px));
                    let comp_y = app.px(r.top + (r.height() - 18) / 2);
                    let cand_y = app.px(r.bottom + 2);
                    ((x, comp_y), (x, cand_y))
                } else {
                    let x = app.px(ui_state::OUTER_PAD + 42);
                    (
                        (x, app.px(ui_state::SEARCH_Y + 14)),
                        (x, app.px(ui_state::SEARCH_Y + ui_state::SEARCH_H + 2)),
                    )
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_lparam(x: i16, y: i16) -> LPARAM {
        let lo = (x as u16) as usize;
        let hi = ((y as u16) as usize) << 16;
        (lo | hi) as LPARAM
    }

    #[test]
    fn unpack_lparam_xy_handles_positive_zero_and_negative_coords() {
        assert_eq!(unpack_lparam_xy(pack_lparam(0, 0)), (0, 0));
        assert_eq!(unpack_lparam_xy(pack_lparam(320, 240)), (320, 240));
        assert_eq!(unpack_lparam_xy(pack_lparam(-1, -1)), (-1, -1));
        assert_eq!(unpack_lparam_xy(pack_lparam(-1920, -1080)), (-1920, -1080));
        assert_eq!(unpack_lparam_xy(pack_lparam(-500, 600)), (-500, 600));
        assert_eq!(unpack_lparam_xy(pack_lparam(500, -600)), (500, -600));
        assert_eq!(
            unpack_lparam_xy(pack_lparam(i16::MIN, i16::MAX)),
            (i16::MIN as i32, i16::MAX as i32)
        );
    }

    #[test]
    fn center_in_work_area_centers_within_primary_monitor() {
        // 1920x1040 work area (40px bottom taskbar)
        assert_eq!(
            center_in_work_area(0, 0, 1920, 1040, 720, 500),
            (600, 270, 720, 500)
        );
    }

    #[test]
    fn center_in_work_area_clamps_oversized_window() {
        assert_eq!(
            center_in_work_area(0, 40, 1280, 720, 1600, 900),
            (0, 40, 1280, 680)
        );
    }

    #[test]
    fn center_in_work_area_handles_negative_multi_monitor_coords() {
        // Secondary monitor to the left of primary: [-1920, 0) x [0, 1040)
        assert_eq!(
            center_in_work_area(-1920, 0, 0, 1040, 800, 540),
            (-1360, 250, 800, 540)
        );
        // Secondary monitor above primary: [0, 1920) x [-1080, 0)
        assert_eq!(
            center_in_work_area(0, -1080, 1920, 0, 800, 540),
            (560, -810, 800, 540)
        );
    }

    #[test]
    fn center_in_work_area_enforces_minimum_100px_floor() {
        assert_eq!(
            center_in_work_area(10, 20, 50, 60, 400, 300),
            (10, 20, 100, 100)
        );
        assert_eq!(
            center_in_work_area(10, 20, 50, 60, 80, 60),
            (20, 40, 80, 60)
        );
    }
}
