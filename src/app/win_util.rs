//! Win32 window utilities: DPI centering, rounded corners, IME positioning, message helpers.

#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    SetWindowRgn,
};
use windows_sys::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
};

use launcher::ui_state::{self, AddTab, UrlField, ViewMode};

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

/// Centers a window of size `(win_w, win_h)` on the monitor containing the mouse cursor.
pub unsafe fn center_window_pos(win_w: i32, win_h: i32) -> (i32, i32) {
    let mut pt: POINT = zeroed();
    if GetCursorPos(&mut pt) != 0 {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                let work = mi.rcWork;
                let mw = work.right - work.left;
                let mh = work.bottom - work.top;
                let x = (work.left + (mw - win_w) / 2)
                    .clamp(work.left, (work.right - win_w).max(work.left));
                let y = (work.top + (mh - win_h) / 2)
                    .clamp(work.top, (work.bottom - win_h).max(work.top));
                return (x, y);
            }
        }
    }
    let sw = GetSystemMetrics(SM_CXSCREEN);
    let sh = GetSystemMetrics(SM_CYSCREEN);
    ((sw - win_w) / 2, (sh - win_h) / 2)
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
        SetWindowRgn(hwnd, rgn, 1);
    }
}

/// Positions the IME composition text centered in the active input box and candidates below it.
pub unsafe fn update_ime_position(hwnd: HWND) {
    let pts_opt = App::with(|app| {
        let (comp_pt, cand_pt) = match app.ui.view {
            ViewMode::Grid | ViewMode::SearchList => {
                let x = ui_state::OUTER_PAD
                    + 44
                    + (app.ui.query_edit.cursor.min(app.ui.query.chars().count()) as i32 * 10)
                        .min(360);
                let comp_y = ui_state::SEARCH_Y + (ui_state::SEARCH_H - 20) / 2;
                let cand_y = ui_state::SEARCH_Y + ui_state::SEARCH_H + 2;
                ((x, comp_y), (x, cand_y))
            }
            ViewMode::AddView(AddTab::Url) => {
                let (win_w, _) = app.ui.window_size();
                let (r, cursor) = match app.ui.url_focus {
                    UrlField::Title => (ui_state::url_title_input_w(win_w), app.ui.url_title_edit.cursor),
                    UrlField::Url => (ui_state::url_value_input_w(win_w), app.ui.url_value_edit.cursor),
                };
                let x = r.left + 12 + (cursor as i32 * 9).min(r.width() - 32);
                let comp_y = r.top + (r.height() - 18) / 2;
                let cand_y = r.bottom + 2;
                ((x, comp_y), (x, cand_y))
            }
            _ => {
                let x = ui_state::OUTER_PAD + 44;
                (
                    (x, ui_state::SEARCH_Y + 14),
                    (x, ui_state::SEARCH_Y + ui_state::SEARCH_H + 2),
                )
            }
        };
        (
            POINT {
                x: app.px(comp_pt.0),
                y: app.px(comp_pt.1),
            },
            POINT {
                x: app.px(cand_pt.0),
                y: app.px(cand_pt.1),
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
