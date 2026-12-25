//! Command execution and background worker coordination.
//!
//! Uses a single dedicated search worker thread (Mutex + Condvar slot) so rapid keystrokes
//! coalesce to the latest query instead of spawning overlapping IPC calls against Everything.

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use launcher::everything_mgr;
use launcher::model::{SearchResult, Shortcut, ShortcutKind};
use launcher::search;
use launcher::ui_state::{ActionItem, UiCommand};
use launcher::updater::{self, UpdateInfo, UpdateStatus};
use launcher::win_shell;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};

use super::hotkey::apply_hotkey_setting;
use super::win_util::post_boxed;
use crate::{
    APP_NAME, App, SEARCH_SEQ, TIMER_SEARCH, WM_APPS_DONE, WM_EV_STATUS, WM_LAUNCH_DONE,
    WM_META_DONE, WM_SEARCH_DONE, WM_UPDATE_STATUS, hide_window,
};

pub(crate) static UPDATE_CHECK_SEQ: AtomicU64 = AtomicU64::new(0);

/// Debounce before the Everything IPC phase starts. Kept short (a couple of timer ticks) so
/// fast key bursts still coalesce into one IPC on the worker thread while the pause after the
/// last keystroke adds as little as possible to the Everything round-trip.
const SEARCH_DEBOUNCE_MS: u32 = 30;

struct SearchJob {
    hwnd: isize,
    seq: u64,
    query: String,
    shortcuts: Vec<Shortcut>,
    installed: Vec<SearchResult>,
    max_results: usize,
}

#[derive(Default)]
struct SearchSlot {
    pending: Option<SearchJob>,
}

fn search_worker() -> &'static Arc<(Mutex<SearchSlot>, Condvar)> {
    static WORKER: OnceLock<Arc<(Mutex<SearchSlot>, Condvar)>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let shared = Arc::new((Mutex::new(SearchSlot::default()), Condvar::new()));
        let bg = Arc::clone(&shared);
        std::thread::spawn(move || loop {
            let job = {
                let (lock, cv) = &*bg;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                while guard.pending.is_none() {
                    guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                guard.pending.take()
            };
            let Some(job) = job else { continue };
            // The job was superseded by a newer keystroke while it sat in the slot: skip the
            // Everything IPC entirely (the newer job is already queued behind it).
            if job.seq != SEARCH_SEQ.load(Ordering::Relaxed) {
                continue;
            }
            let outcome = search::search_all_with_status(
                &job.query,
                &job.shortcuts,
                &job.installed,
                job.max_results,
            );
            unsafe {
                post_boxed(
                    job.hwnd as HWND,
                    WM_SEARCH_DONE,
                    (
                        job.seq,
                        outcome.results,
                        outcome.everything_running,
                        outcome.everything_timed_out,
                    ),
                );
            }
        });
        shared
    })
}

/// Runs `win_shell::open_target` on a worker thread so the UI thread and `WH_KEYBOARD_LL` hook
/// never block inside `ShellExecuteW`, then reports success/failure via `WM_LAUNCH_DONE`.
pub unsafe fn spawn_open_target(
    hwnd: HWND,
    target: String,
    shortcut_id: Option<i64>,
    record_search: bool,
) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let ok = win_shell::open_target(&target);
        unsafe {
            post_boxed(
                hw as HWND,
                WM_LAUNCH_DONE,
                (ok, shortcut_id, record_search, false),
            );
        }
    });
}

/// Runs `win_shell::reveal_in_explorer` on a worker thread and reports result via `WM_LAUNCH_DONE`.
pub unsafe fn spawn_reveal_target(hwnd: HWND, target: String) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let ok = win_shell::reveal_in_explorer(&target);
        unsafe {
            post_boxed(hw as HWND, WM_LAUNCH_DONE, (ok, None::<i64>, false, true));
        }
    });
}

pub unsafe fn handle_command(hwnd: HWND, cmd: UiCommand) {
    match cmd {
        UiCommand::None => {}
        UiCommand::HideWindow => hide_window(hwnd),
        UiCommand::QueryChanged(q) => {
            // Every edit advances the generation. The debounced phase-2 job carries this
            // generation, so a late Everything reply for an older prefix is dropped in
            // `WM_SEARCH_DONE` instead of overwriting the freshly rendered list.
            SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
            if q.trim().is_empty() {
                KillTimer(hwnd, TIMER_SEARCH);
                App::with(|app| {
                    app.ui.search_pending = false;
                    app.ui.results.clear();
                    app.ensure_visible_icons();
                    app.invalidate();
                });
            } else {
                // Phase 1: render pure in-memory results immediately on the keystroke frame.
                let skip_everything = App::with(|app| {
                    let (instant, skip) = search::search_instant(
                        &q,
                        &app.ui.shortcuts,
                        &app.ui.installed_apps,
                        app.ui.settings.max_results,
                    );
                    app.ui.set_results(instant);
                    app.ui.search_pending = !skip;
                    app.ensure_visible_icons();
                    app.invalidate();
                    skip
                })
                .unwrap_or(false);
                if skip_everything {
                    KillTimer(hwnd, TIMER_SEARCH);
                } else {
                    // Phase 2: short debounce, then the dedicated worker runs Everything IPC.
                    SetTimer(hwnd, TIMER_SEARCH, SEARCH_DEBOUNCE_MS, None);
                }
            }
        }
        UiCommand::Launch {
            target,
            kind: _,
            shortcut_id,
        } => {
            if let Some(val) = target.strip_prefix("calc:") {
                let ok = win_shell::copy_text_to_clipboard(hwnd as isize, val);
                App::with(|app| {
                    app.show_toast(if ok {
                        "已复制计算结果"
                    } else {
                        "复制计算结果失败"
                    });
                });
                return;
            }
            if let Some(raw_cmd) = target.strip_prefix("cmd:") {
                // Guard: only allow live command-mode items, never persisted shortcuts,
                // to execute shell commands under requireAdministrator.
                if shortcut_id.is_some() {
                    App::with(|app| app.show_toast("已阻止从快捷方式直接执行命令"));
                    return;
                }
                let cmd_str = raw_cmd.trim();
                if cmd_str.is_empty() {
                    App::with(|app| app.show_toast("请输入要执行的命令"));
                    return;
                }
                let params = format!("/c {cmd_str}");
                let res = win_shell::shell_execute(
                    hwnd as isize,
                    "open",
                    "cmd.exe",
                    Some(&params),
                    None,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                );
                if res > 32 {
                    hide_window(hwnd);
                } else {
                    App::with(|app| app.show_toast("命令启动失败"));
                }
                return;
            }
            spawn_open_target(hwnd, target, shortcut_id, true);
        }
        UiCommand::ExecuteAction {
            action,
            target,
            kind: _,
        } => execute_action(hwnd, action, target),
        UiCommand::RequestFileMeta { target, kind } => {
            let hw = hwnd as isize;
            std::thread::spawn(move || {
                let meta = win_shell::get_file_meta(&target, kind);
                unsafe {
                    post_boxed(hw as HWND, WM_META_DONE, (target, meta));
                }
            });
        }
        UiCommand::TogglePinResult { name, target, kind } => {
            App::with(|app| {
                if app.ui.is_target_pinned(&target) {
                    let _ = app.db.delete_shortcut_by_target(&target);
                    app.reload_shortcuts();
                    app.show_toast("已从主面板移除");
                } else if app.db.add_shortcut(&name, &target, kind, None).is_ok() {
                    app.reload_shortcuts();
                    app.show_toast("已固定到主面板");
                }
            });
        }
        UiCommand::RevealTarget(target) => {
            spawn_reveal_target(hwnd, target);
        }
        UiCommand::AddShortcut { name, target, kind } => {
            App::with(|app| match app.db.add_shortcut(&name, &target, kind, None) {
                Ok(_) => {
                    app.reload_shortcuts();
                    app.ensure_visible_icons();
                    app.show_toast("已添加");
                }
                Err(e) => app.show_toast(e.to_string()),
            });
        }
        UiCommand::RemoveShortcutByTarget(target) => {
            App::with(|app| {
                let _ = app.db.delete_shortcut_by_target(&target);
                app.reload_shortcuts();
                app.show_toast("已移除");
            });
        }
        UiCommand::RestartAsAdmin => {
            if let Ok(exe) = std::env::current_exe() {
                let res = win_shell::shell_execute(
                    hwnd as isize,
                    "runas",
                    &exe.to_string_lossy(),
                    None,
                    exe.parent().map(|d| d.to_string_lossy()).as_deref(),
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW,
                );
                if res > 32 {
                    windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                } else {
                    App::with(|app| app.show_toast("未获得管理员权限"));
                }
            }
        }
        UiCommand::UpdateAction => handle_update_action(hwnd),
        UiCommand::OpenPortableFilePicker => pick_and_add_file(hwnd, true),
        UiCommand::OpenFilePicker => pick_and_add_file(hwnd, false),
        UiCommand::OpenFolderPicker => pick_and_add_folder(hwnd),
        UiCommand::UpdateSettings {
            settings: mut new_settings,
            prev_autostart,
        } => {
            let mut saved_ok = false;
            App::with(|app| {
                let prev_persisted = app.db.load_settings().ok();
                let mut autostart_updated = false;
                if new_settings.autostart != prev_autostart {
                    let autostart_res = std::env::current_exe()
                        .map_err(|e| e.to_string())
                        .and_then(|exe| {
                            win_shell::set_autostart(
                                APP_NAME,
                                &exe.to_string_lossy(),
                                new_settings.autostart,
                            )
                        });
                    if autostart_res.is_err() {
                        new_settings.autostart = prev_autostart;
                        app.ui.settings = new_settings;
                        app.show_toast("设置开机自启动失败");
                        return;
                    }
                    autostart_updated = true;
                }
                if app.db.save_settings(&new_settings).is_err() {
                    if autostart_updated {
                        if let Ok(exe) = std::env::current_exe() {
                            let _ = win_shell::set_autostart(
                                APP_NAME,
                                &exe.to_string_lossy(),
                                prev_autostart,
                            );
                        }
                    }
                    if let Some(mut rolled_back) = prev_persisted {
                        rolled_back.autostart = prev_autostart;
                        app.ui.settings = rolled_back;
                    } else {
                        new_settings.autostart = prev_autostart;
                        app.ui.settings = new_settings;
                    }
                    app.show_toast("保存设置失败");
                    return;
                }
                app.ui.settings = new_settings;
                app.invalidate();
                saved_ok = true;
            });
            if saved_ok {
                apply_hotkey_setting(hwnd);
            }
        }
        UiCommand::ScanInstalledApps => spawn_apps_scan(hwnd),
    }
}

unsafe fn execute_action(hwnd: HWND, action: ActionItem, target: String) {
    match action {
        ActionItem::Open => {
            spawn_open_target(hwnd, target, None, false);
        }
        ActionItem::OpenWith => {
            hide_window(hwnd);
            std::thread::spawn(move || {
                win_shell::open_with(&target);
            });
        }
        ActionItem::RunAsAdmin => {
            win_shell::run_as_admin(&target);
            hide_window(hwnd);
        }
        ActionItem::Reveal => {
            spawn_reveal_target(hwnd, target);
        }
        ActionItem::CopyPath => {
            let ok = win_shell::copy_text_to_clipboard(hwnd as isize, &target);
            App::with(|app| {
                app.show_toast(if ok {
                    "已复制文件路径"
                } else {
                    "复制文件路径失败"
                });
            });
        }
        ActionItem::Copy => {
            let ok = win_shell::copy_files_to_clipboard(hwnd as isize, &[target], false);
            App::with(|app| {
                app.show_toast(if ok { "已复制文件" } else { "复制文件失败" });
            });
        }
        ActionItem::Cut => {
            let ok = win_shell::copy_files_to_clipboard(hwnd as isize, &[target], true);
            App::with(|app| {
                app.show_toast(if ok { "已剪切文件" } else { "剪切文件失败" });
            });
        }
        ActionItem::Properties => {
            win_shell::show_properties(hwnd as isize, &target);
        }
    }
}

unsafe fn pick_and_add_file(hwnd: HWND, exe_filter: bool) {
    App::with(|app| app.busy_dialog = true);
    let picked = win_shell::pick_file_dialog(hwnd as isize, exe_filter);
    App::with(|app| app.busy_dialog = false);
    if let Some(path) = picked {
        let name = win_shell::display_name_from_path(&path);
        let kind = if exe_filter { ShortcutKind::App } else { ShortcutKind::File };
        handle_command(hwnd, UiCommand::AddShortcut { name, target: path, kind });
    }
}

unsafe fn pick_and_add_folder(hwnd: HWND) {
    App::with(|app| app.busy_dialog = true);
    let picked = win_shell::pick_folder_dialog(hwnd as isize);
    App::with(|app| app.busy_dialog = false);
    if let Some(path) = picked {
        let name = win_shell::display_name_from_path(&path);
        handle_command(
            hwnd,
            UiCommand::AddShortcut {
                name,
                target: path,
                kind: ShortcutKind::Folder,
            },
        );
    }
}

pub unsafe fn spawn_apps_scan(hwnd: HWND) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let apps = search::scan_installed_apps();
        unsafe {
            post_boxed(hw as HWND, WM_APPS_DONE, apps);
        }
    });
}

/// Enqueues a search job onto the single dedicated worker thread, coalescing stale queries.
///
/// The job carries the generation advanced by the last `QueryChanged`, so `WM_SEARCH_DONE`
/// can recognise (and discard) replies for prefixes the user has already moved past.
pub unsafe fn spawn_search(hwnd: HWND) {
    let params = App::with(|app| {
        let q = app.ui.query.clone();
        if q.trim().is_empty() {
            return None;
        }
        Some((
            q,
            app.ui.shortcuts.clone(),
            app.ui.installed_apps.clone(),
            app.ui.settings.max_results,
        ))
    })
    .flatten();

    let Some((query, shortcuts, installed, max_results)) = params else {
        return;
    };
    let seq = SEARCH_SEQ.load(Ordering::Relaxed);
    let worker = search_worker();
    let (lock, cv) = &**worker;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.pending = Some(SearchJob {
        hwnd: hwnd as isize,
        seq,
        query,
        shortcuts,
        installed,
        max_results,
    });
    cv.notify_one();
}

pub unsafe fn spawn_everything_bootstrap(hwnd: HWND) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let status = everything_mgr::ensure_running();
        let running = match status {
            everything_mgr::EverythingStatus::Running => true,
            everything_mgr::EverythingStatus::Starting(_) => {
                let mut ok = false;
                for _ in 0..20 {
                    if search::is_everything_running() {
                        ok = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                ok
            }
            _ => false,
        };
        PostMessageW(hw as HWND, WM_EV_STATUS, usize::from(running), 0);
    });
}

pub unsafe fn handle_update_action(hwnd: HWND) {
    let status = App::with(|app| app.ui.update_status.clone()).unwrap_or_default();
    match status {
        UpdateStatus::Checking | UpdateStatus::Downloading(_) => {}
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Failed(_) => {
            spawn_update_check(hwnd, true);
        }
        UpdateStatus::Available(info) => {
            spawn_update_download(hwnd, info);
        }
        UpdateStatus::Ready { installer_path, .. } => {
            let res = win_shell::shell_execute(
                hwnd as isize,
                "open",
                &installer_path.to_string_lossy(),
                Some("/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH"),
                installer_path.parent().map(|d| d.to_string_lossy()).as_deref(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW,
            );
            if res > 32 {
                windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            } else {
                App::with(|app| app.show_toast("启动安装程序失败"));
            }
        }
    }
}

pub unsafe fn spawn_update_check(hwnd: HWND, manual: bool) {
    let seq = UPDATE_CHECK_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    if manual {
        App::with(|app| {
            app.ui.update_status = UpdateStatus::Checking;
            app.invalidate();
        });
    }
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let state_file = updater::state_path();
        if !manual {
            std::thread::sleep(Duration::from_secs(5));
            if seq != UPDATE_CHECK_SEQ.load(Ordering::Relaxed) {
                return;
            }
            if !updater::should_auto_check(&state_file) {
                return;
            }
        }
        let result = updater::check_for_updates();
        if seq != UPDATE_CHECK_SEQ.load(Ordering::Relaxed) {
            return;
        }
        updater::record_check_now(&state_file);
        let next = match result {
            Ok(Some(info)) => UpdateStatus::Available(info),
            Ok(None) => UpdateStatus::UpToDate,
            Err(e) => {
                if manual {
                    UpdateStatus::Failed(e)
                } else {
                    return;
                }
            }
        };
        unsafe {
            post_boxed(hw as HWND, WM_UPDATE_STATUS, (seq, next, manual));
        }
    });
}

pub unsafe fn spawn_update_download(hwnd: HWND, info: UpdateInfo) {
    let seq = UPDATE_CHECK_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    App::with(|app| {
        app.ui.update_status = UpdateStatus::Downloading(info.clone());
        app.invalidate();
    });
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let next = match updater::download_and_verify(&info) {
            Ok(installer_path) => UpdateStatus::Ready {
                info,
                installer_path,
            },
            Err(e) => UpdateStatus::Failed(e),
        };
        unsafe {
            post_boxed(hw as HWND, WM_UPDATE_STATUS, (seq, next, true));
        }
    });
}
