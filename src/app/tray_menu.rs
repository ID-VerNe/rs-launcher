//! System tray icon lifecycle and popup context menus.

#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use launcher::win_shell;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, IDI_APPLICATION,
    LoadIconW, MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu,
};

use crate::{App, WM_TRAY, hide_window, show_window_at_grid, toggle_window};

const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1001;
const MENU_SETTINGS: usize = 1002;
const MENU_QUIT: usize = 1003;

const CTX_OPEN: usize = 2001;
const CTX_REVEAL: usize = 2002;
const CTX_CHANGE_ICON: usize = 2003;
const CTX_REMOVE: usize = 2004;

pub unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    let hi = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
    // MAKEINTRESOURCE(1): resource ID as pointer value; app.rc declares the icon as 1.
    // std::ptr::dangling::<u16>() is 2, which would miss resource 1 and fall through
    // to the IDI_APPLICATION fallback below.
    #[allow(clippy::manual_dangling_ptr)]
    let custom = LoadIconW(hi, 1usize as *const u16);
    nid.hIcon = if !custom.is_null() {
        custom
    } else {
        LoadIconW(null_mut(), IDI_APPLICATION)
    };
    let tip = win_shell::to_wide("rs-launcher");
    let copy_len = tip.len().min(nid.szTip.len());
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

pub unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

pub unsafe fn show_tray_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, MENU_SHOW, win_shell::to_wide("显示 / 隐藏").as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_SETTINGS, win_shell::to_wide("设置").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_QUIT, win_shell::to_wide("退出").as_ptr());
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
    DestroyMenu(menu);
    match cmd as usize {
        MENU_SHOW => toggle_window(hwnd),
        MENU_SETTINGS => {
            show_window_at_grid(hwnd);
            App::with(|app| {
                app.ui.open_settings();
                app.invalidate();
            });
        }
        MENU_QUIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

pub unsafe fn show_grid_context_menu(hwnd: HWND, idx: usize) {
    let target = App::with(|app| app.ui.shortcuts.get(idx).cloned()).flatten();
    let Some(shortcut) = target else { return };
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, CTX_OPEN, win_shell::to_wide("打开").as_ptr());
    AppendMenuW(menu, MF_STRING, CTX_REVEAL, win_shell::to_wide("打开文件所在位置").as_ptr());
    AppendMenuW(menu, MF_STRING, CTX_CHANGE_ICON, win_shell::to_wide("更换图标").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, CTX_REMOVE, win_shell::to_wide("从主面板移除").as_ptr());
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
    DestroyMenu(menu);
    match cmd as usize {
        CTX_OPEN => {
            win_shell::open_target(&shortcut.target);
            App::with(|app| {
                let _ = app.db.increment_usage(shortcut.id);
            });
            hide_window(hwnd);
        }
        CTX_REVEAL => {
            win_shell::reveal_in_explorer(&shortcut.target);
            hide_window(hwnd);
        }
        CTX_CHANGE_ICON => {
            App::with(|app| app.busy_dialog = true);
            let picked = win_shell::pick_file_dialog(hwnd as isize, false);
            App::with(|app| app.busy_dialog = false);
            if let Some(icon_path) = picked {
                App::with(|app| {
                    let old_key = launcher::model::normalize_target_key(
                        shortcut.icon_path.as_deref().unwrap_or(&shortcut.target),
                    );
                    let new_key = launcher::model::normalize_target_key(&icon_path);
                    for k in [old_key, new_key] {
                        if let Some(h) = app.icons_large.remove(&k) {
                            if h != 0 {
                                win_shell::destroy_hicon(h);
                            }
                        }
                        if let Some(h) = app.icons_small.remove(&k) {
                            if h != 0 {
                                win_shell::destroy_hicon(h);
                            }
                        }
                        app.pending_icons.remove(&(k.clone(), true));
                        app.pending_icons.remove(&(k, false));
                    }
                    let _ = app.db.update_shortcut(
                        shortcut.id,
                        &shortcut.name,
                        &shortcut.target,
                        shortcut.kind,
                        Some(&icon_path),
                    );
                    app.reload_shortcuts();
                    app.ensure_visible_icons();
                    app.show_toast("已更新图标");
                });
            }
        }
        CTX_REMOVE => {
            App::with(|app| {
                let _ = app.db.delete_shortcut(shortcut.id);
                app.reload_shortcuts();
                app.show_toast("已移除");
            });
        }
        _ => {}
    }
}
