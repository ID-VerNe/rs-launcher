//! System tray icon lifecycle and popup context menus.

#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use launcher::db::{Database, DbResult};
use launcher::model::Shortcut;
use launcher::ui_state::UiState;
use launcher::win_shell;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, IDI_APPLICATION,
    LoadIconW, MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu,
};

use crate::{App, WM_TRAY, show_window_at_grid, toggle_window};

const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1001;
const MENU_SETTINGS: usize = 1002;
const MENU_QUIT: usize = 1003;

const CTX_OPEN: usize = 2001;
const CTX_REVEAL: usize = 2002;
const CTX_EDIT: usize = 2005;
const CTX_CHANGE_ICON: usize = 2003;
const CTX_REMOVE: usize = 2004;

pub unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    let custom = super::win_util::load_app_icon();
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
    AppendMenuW(
        menu,
        MF_STRING,
        MENU_SHOW,
        win_shell::to_wide("显示 / 隐藏").as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING,
        MENU_SETTINGS,
        win_shell::to_wide("设置").as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(
        menu,
        MF_STRING,
        MENU_QUIT,
        win_shell::to_wide("退出").as_ptr(),
    );
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    match cmd as usize {
        MENU_SHOW => toggle_window(hwnd),
        MENU_SETTINGS => {
            show_window_at_grid(hwnd);
            App::with(|app| {
                app.ui.open_settings();
                app.invalidate();
            });
            super::commands::spawn_everything_reconnect_probe(hwnd);
        }
        MENU_QUIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

fn apply_change_shortcut_icon_with(
    ui: &mut UiState,
    update_shortcut: impl FnOnce() -> DbResult<()>,
    reload_shortcuts: impl FnOnce(&mut UiState),
) -> Result<&'static str, &'static str> {
    let res = update_shortcut();
    reload_shortcuts(ui);
    match res {
        Ok(()) => Ok("已更新图标"),
        Err(e) => Err(e.user_message()),
    }
}

fn apply_change_shortcut_icon(
    db: &Database,
    ui: &mut UiState,
    shortcut: &Shortcut,
    icon_path: &str,
) -> Result<&'static str, &'static str> {
    apply_change_shortcut_icon_with(
        ui,
        || {
            db.update_shortcut(
                shortcut.id,
                &shortcut.name,
                &shortcut.target,
                shortcut.kind,
                Some(icon_path),
            )
            .map(|_| ())
        },
        |ui| {
            if let Ok(list) = db.list_shortcuts() {
                ui.set_shortcuts(list);
            }
        },
    )
}

fn apply_remove_shortcut_with(
    ui: &mut UiState,
    delete_shortcut: impl FnOnce() -> DbResult<bool>,
    reload_shortcuts: impl FnOnce(&mut UiState),
) -> &'static str {
    let msg = match delete_shortcut() {
        Ok(true) => "已移除",
        Ok(false) => "快捷方式不存在或已被移除",
        Err(e) => e.user_message(),
    };
    reload_shortcuts(ui);
    msg
}

fn apply_remove_shortcut(db: &Database, ui: &mut UiState, shortcut_id: i64) -> &'static str {
    apply_remove_shortcut_with(
        ui,
        || db.delete_shortcut(shortcut_id),
        |ui| {
            if let Ok(list) = db.list_shortcuts() {
                ui.set_shortcuts(list);
            }
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridContextMenuItem {
    Command(usize, &'static str),
    Separator,
}

fn grid_context_menu_items(shortcut: &Shortcut) -> Vec<GridContextMenuItem> {
    let mut items = Vec::with_capacity(6);
    items.push(GridContextMenuItem::Command(CTX_OPEN, "打开"));
    if launcher::ui_state::shortcut_can_reveal(shortcut) {
        items.push(GridContextMenuItem::Command(CTX_REVEAL, "打开文件所在位置"));
    }
    items.push(GridContextMenuItem::Command(CTX_EDIT, "编辑"));
    items.push(GridContextMenuItem::Command(CTX_CHANGE_ICON, "更换图标"));
    items.push(GridContextMenuItem::Separator);
    items.push(GridContextMenuItem::Command(CTX_REMOVE, "从主面板移除"));
    items
}

pub unsafe fn grid_tile_context_anchor(hwnd: HWND, idx: usize) -> Option<POINT> {
    let mut pt = App::with(|app| {
        let (_, abs_row, col) = app
            .ui
            .resolve_grid_positions()
            .into_iter()
            .find(|&(i, _, _)| i == idx)?;
        let vr = abs_row.saturating_sub(app.ui.grid_scroll_row);
        let cell = launcher::ui_state::grid_cell_rect(vr, col);
        Some(POINT {
            x: app.px((cell.left + cell.right) / 2),
            y: app.px((cell.top + cell.bottom) / 2),
        })
    })
    .flatten()?;
    ClientToScreen(hwnd, &mut pt);
    Some(pt)
}

pub unsafe fn show_grid_context_menu(hwnd: HWND, idx: usize) {
    show_grid_context_menu_at(hwnd, idx, None);
}

pub unsafe fn show_grid_context_menu_at(hwnd: HWND, idx: usize, anchor: Option<POINT>) {
    let target = App::with(|app| app.ui.shortcuts.get(idx).cloned()).flatten();
    let Some(shortcut) = target else { return };
    let menu = CreatePopupMenu();
    for item in grid_context_menu_items(&shortcut) {
        match item {
            GridContextMenuItem::Command(id, label) => {
                AppendMenuW(menu, MF_STRING, id, win_shell::to_wide(label).as_ptr());
            }
            GridContextMenuItem::Separator => {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
        }
    }
    let pt = anchor.unwrap_or_else(|| {
        let mut p: POINT = zeroed();
        GetCursorPos(&mut p);
        p
    });
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    match cmd as usize {
        CTX_OPEN => {
            super::commands::spawn_open_target(hwnd, shortcut.target, Some(shortcut.id), false);
        }
        CTX_REVEAL if launcher::ui_state::shortcut_can_reveal(&shortcut) => {
            super::commands::spawn_reveal_target(hwnd, shortcut.target);
        }
        CTX_EDIT => {
            App::with(|app| {
                app.ui.open_edit_shortcut(&shortcut);
                app.invalidate();
            });
            crate::sync_window_size(hwnd);
        }
        CTX_CHANGE_ICON => {
            App::with(|app| app.busy_dialog = true);
            let picked = win_shell::pick_file_dialog(hwnd as isize, false);
            App::with(|app| app.busy_dialog = false);
            if let Some(icon_path) = picked {
                App::with(|app| {
                    match apply_change_shortcut_icon(&app.db, &mut app.ui, &shortcut, &icon_path) {
                        Ok(msg) => {
                            let old_key = launcher::model::normalize_target_key(
                                shortcut.icon_path.as_deref().unwrap_or(&shortcut.target),
                            );
                            let new_key = launcher::model::normalize_target_key(&icon_path);
                            for k in [old_key, new_key] {
                                if let Some(h) = app.icons_large.remove(&k)
                                    && h != 0
                                {
                                    win_shell::destroy_hicon(h);
                                }
                                if let Some(h) = app.icons_small.remove(&k)
                                    && h != 0
                                {
                                    win_shell::destroy_hicon(h);
                                }
                                app.pending_icons.remove(&(k.clone(), true));
                                app.pending_icons.remove(&(k, false));
                            }
                            app.icon_gen = app.icon_gen.wrapping_add(1);
                            app.ensure_visible_icons();
                            app.show_toast(msg);
                        }
                        Err(msg) => {
                            app.show_toast(msg);
                        }
                    }
                });
            }
        }
        CTX_REMOVE => {
            App::with(|app| {
                let msg = apply_remove_shortcut(&app.db, &mut app.ui, shortcut.id);
                app.show_toast(msg);
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use launcher::db::DbError;
    use launcher::model::{AppSettings, ShortcutKind};

    #[test]
    fn change_icon_and_remove_check_db_results_and_reload_shortcuts() {
        let db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());
        let saved = db
            .add_shortcut("App", r"C:\app.exe", ShortcutKind::App, None)
            .unwrap();
        ui.set_shortcuts(db.list_shortcuts().unwrap());

        // Successful icon update reloads shortcuts with the new icon path.
        let ok = apply_change_shortcut_icon(&db, &mut ui, &saved, r"C:\custom.ico");
        assert_eq!(ok, Ok("已更新图标"));
        assert_eq!(ui.shortcuts[0].icon_path.as_deref(), Some(r"C:\custom.ico"));

        // Simulated DB error during icon update returns Chinese failure and still reloads.
        let mut reloaded = false;
        let fail_icon = apply_change_shortcut_icon_with(
            &mut ui,
            || Err(DbError::Sqlite(rusqlite::Error::InvalidQuery)),
            |_| reloaded = true,
        );
        assert_eq!(fail_icon, Err("保存数据失败，请稍后重试"));
        assert!(reloaded);

        // Simulated DB error during remove returns Chinese failure and still reloads.
        let mut reloaded = false;
        let fail_remove = apply_remove_shortcut_with(
            &mut ui,
            || Err(DbError::Sqlite(rusqlite::Error::InvalidQuery)),
            |_| reloaded = true,
        );
        assert_eq!(fail_remove, "保存数据失败，请稍后重试");
        assert!(reloaded);

        // Deleting an existing shortcut succeeds; deleting again reports not found.
        assert_eq!(apply_remove_shortcut(&db, &mut ui, saved.id), "已移除");
        assert!(ui.shortcuts.is_empty());
        assert_eq!(
            apply_remove_shortcut(&db, &mut ui, saved.id),
            "快捷方式不存在或已被移除"
        );
    }

    #[test]
    fn grid_context_menu_omits_reveal_for_url_and_uwp_shortcuts() {
        let mk_shortcut = |name: &str, target: &str, kind: ShortcutKind| Shortcut {
            id: 1,
            name: name.to_string(),
            target: target.to_string(),
            kind,
            icon_path: None,
            sort_order: 0,
            use_count: 0,
            last_used: None,
            created_at: 0,
            grid_col: None,
            grid_row: None,
        };

        let file_items =
            grid_context_menu_items(&mk_shortcut("Notes", r"C:\Notes.txt", ShortcutKind::File));
        assert!(file_items.contains(&GridContextMenuItem::Command(
            CTX_REVEAL,
            "打开文件所在位置"
        )));

        let folder_items = grid_context_menu_items(&mk_shortcut(
            "Docs",
            r"C:\Users\Demo\Documents",
            ShortcutKind::Folder,
        ));
        assert!(folder_items.contains(&GridContextMenuItem::Command(
            CTX_REVEAL,
            "打开文件所在位置"
        )));

        for shortcut in [
            mk_shortcut("GitHub", "https://github.com", ShortcutKind::Url),
            mk_shortcut(
                "计算器",
                r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                ShortcutKind::App,
            ),
        ] {
            let items = grid_context_menu_items(&shortcut);
            assert!(!items.contains(&GridContextMenuItem::Command(
                CTX_REVEAL,
                "打开文件所在位置"
            )));
            assert!(items.contains(&GridContextMenuItem::Command(CTX_OPEN, "打开")));
            assert!(items.contains(&GridContextMenuItem::Command(CTX_EDIT, "编辑")));
            assert!(items.contains(&GridContextMenuItem::Command(CTX_CHANGE_ICON, "更换图标")));
            assert!(items.contains(&GridContextMenuItem::Command(CTX_REMOVE, "从主面板移除")));
        }
    }
}
