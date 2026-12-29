//! Command execution and background worker coordination.
//!
//! Uses a single dedicated search worker thread (Mutex + Condvar slot) so rapid keystrokes
//! coalesce to the latest query instead of spawning overlapping IPC calls against Everything.

#![allow(unsafe_op_in_unsafe_fn)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use launcher::db::{Database, DbError, DbResult};
use launcher::everything_mgr::{self, EverythingStatus};
use launcher::model::{
    AppSettings, CommandShell, OpenWindow, SearchResult, Shortcut, ShortcutKind, WebEngine,
};
use launcher::search::{self, AppScanConfig};
use launcher::ui_state::{ActionItem, BuiltinAppSource, UiCommand, UiState, ViewMode};
use launcher::updater::{self, UpdateInfo, UpdateStatus};
use launcher::win_shell;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::hotkey::{apply_hotkey_setting, is_hotkey_suspended, suspend_hotkey};
use super::win_util::post_boxed;
use crate::{
    APP_NAME, APPS_SCAN_SEQ, App, SEARCH_SEQ, TIMER_SEARCH, WM_APPS_DONE, WM_EV_STATUS,
    WM_LAUNCH_DONE, WM_META_DONE, WM_SEARCH_DONE, WM_SHELL_ACTION_DONE, WM_SYS_CMD_DONE,
    WM_UPDATE_STATUS, hide_window,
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
    open_windows: Vec<OpenWindow>,
    installed: Vec<SearchResult>,
    web_engines: Vec<WebEngine>,
    max_results: usize,
}

#[derive(Default)]
struct SearchSlot {
    pending: Option<SearchJob>,
}

impl SearchSlot {
    fn submit(&mut self, job: SearchJob) {
        self.pending = Some(job);
    }

    fn take_if_current(&mut self, current_seq: u64) -> Option<SearchJob> {
        let job = self.pending.take()?;
        (job.seq == current_seq).then_some(job)
    }
}

const INSTALLER_SILENT_ARGS: &str =
    "/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH";
/// Minimum interval between automatic background Everything IPC liveness probes.
const EVERYTHING_RECONNECT_THROTTLE: Duration = Duration::from_secs(2);
static EV_PROBE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Message payload sent over `WM_EV_STATUS` from background Everything tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EverythingStatusUpdate {
    /// Full status transition produced by `ensure_running_with_custom_path`.
    Bootstrap {
        status: EverythingStatus,
        notify_on_failure: bool,
    },
    /// Live IPC liveness check result (`search::is_everything_running()`).
    Probe { running: bool },
}

#[derive(Debug, PartialEq, Eq)]
enum LaunchOutcome {
    Toast(&'static str),
    HideWindow,
    ActivateWindow {
        hwnd: isize,
    },
    SpawnSysCmd {
        target: String,
    },
    SpawnOpen {
        target: String,
        shortcut_id: Option<i64>,
    },
}

fn build_command_shell_invocation(
    shell: CommandShell,
    keep_open: bool,
    cmd_str: &str,
) -> (&'static str, String) {
    match shell {
        CommandShell::Cmd => {
            let flag = if keep_open { "/k" } else { "/c" };
            ("cmd.exe", format!("{flag} {cmd_str}"))
        }
        CommandShell::PowerShell => {
            let params = if keep_open {
                format!("-NoExit -Command {cmd_str}")
            } else {
                format!("-Command {cmd_str}")
            };
            ("powershell.exe", params)
        }
        CommandShell::WindowsTerminal => {
            let flag = if keep_open { "/k" } else { "/c" };
            ("wt.exe", format!("cmd.exe {flag} {cmd_str}"))
        }
    }
}

fn route_launch(
    target: String,
    shortcut_id: Option<i64>,
    command_shell: CommandShell,
    keep_cmd_shell_open: bool,
    copy_clipboard: impl FnOnce(&str) -> bool,
    mut exec_cmd: impl FnMut(&str, &str) -> isize,
) -> LaunchOutcome {
    if let Some(val) = target.strip_prefix("calc:") {
        let ok = copy_clipboard(val);
        return LaunchOutcome::Toast(if ok {
            "已复制计算结果"
        } else {
            "复制计算结果失败"
        });
    }
    if let Some(raw_cmd) = target.strip_prefix("cmd:") {
        // Guard: only allow live command-mode items, never persisted shortcuts,
        // to execute shell commands under requireAdministrator.
        if shortcut_id.is_some() {
            return LaunchOutcome::Toast("已阻止从快捷方式直接执行命令");
        }
        let cmd_str = raw_cmd.trim();
        if cmd_str.is_empty() {
            return LaunchOutcome::Toast("请输入要执行的命令");
        }
        let (exe, params) =
            build_command_shell_invocation(command_shell, keep_cmd_shell_open, cmd_str);
        let mut res = exec_cmd(exe, &params);
        if res <= 32 && command_shell == CommandShell::WindowsTerminal {
            let (fallback_exe, fallback_params) =
                build_command_shell_invocation(CommandShell::Cmd, keep_cmd_shell_open, cmd_str);
            res = exec_cmd(fallback_exe, &fallback_params);
        }
        return if res > 32 {
            LaunchOutcome::HideWindow
        } else {
            LaunchOutcome::Toast("命令启动失败")
        };
    }
    if target.starts_with("sys:") {
        // Guard: only allow live built-in system commands, never persisted shortcuts.
        if shortcut_id.is_some() {
            return LaunchOutcome::Toast("已阻止从快捷方式直接执行系统命令");
        }
        return LaunchOutcome::SpawnSysCmd { target };
    }
    if target.starts_with("win:") {
        // Guard: never allow persisted shortcuts in SQLite to trigger `win:` targets.
        if shortcut_id.is_some() {
            return LaunchOutcome::Toast("已阻止从快捷方式直接切换窗口");
        }
        let Some(hwnd) = launcher::model::parse_win_target(&target) else {
            return LaunchOutcome::Toast("无效的窗口句柄");
        };
        return LaunchOutcome::ActivateWindow { hwnd };
    }
    LaunchOutcome::SpawnOpen {
        target,
        shortcut_id,
    }
}

fn reload_shortcuts_into(db: &Database, ui: &mut UiState) {
    if let Ok(list) = db.list_shortcuts() {
        ui.set_shortcuts(list);
    }
}

fn apply_toggle_pin_result_with(
    ui: &mut UiState,
    target: &str,
    delete_by_target: impl FnOnce() -> DbResult<bool>,
    add_shortcut: impl FnOnce() -> DbResult<()>,
    reload_shortcuts: impl FnOnce(&mut UiState),
) -> Option<&'static str> {
    if ui.is_target_pinned(target) {
        let msg = match delete_by_target() {
            Ok(true) => "已从主面板移除",
            Ok(false) => "快捷方式不存在或已被移除",
            Err(e) => e.user_message(),
        };
        reload_shortcuts(ui);
        Some(msg)
    } else {
        let msg = match add_shortcut() {
            Ok(()) => "已固定到主面板",
            Err(e) => e.user_message(),
        };
        reload_shortcuts(ui);
        Some(msg)
    }
}

fn apply_toggle_pin_result(
    db: &Database,
    ui: &mut UiState,
    name: &str,
    target: &str,
    kind: ShortcutKind,
) -> Option<&'static str> {
    apply_toggle_pin_result_with(
        ui,
        target,
        || db.delete_shortcut_by_target(target),
        || db.add_shortcut(name, target, kind, None).map(|_| ()),
        |ui| reload_shortcuts_into(db, ui),
    )
}

fn apply_add_shortcut(
    db: &Database,
    ui: &mut UiState,
    name: &str,
    target: &str,
    kind: ShortcutKind,
) -> Result<&'static str, &'static str> {
    match db.add_shortcut(name, target, kind, None) {
        Ok(_) => {
            reload_shortcuts_into(db, ui);
            Ok("已添加")
        }
        Err(e) => Err(e.user_message()),
    }
}

fn apply_remove_shortcut_by_target_with(
    ui: &mut UiState,
    delete_by_target: impl FnOnce() -> DbResult<bool>,
    reload_shortcuts: impl FnOnce(&mut UiState),
) -> &'static str {
    let msg = match delete_by_target() {
        Ok(true) => "已移除",
        Ok(false) => "快捷方式不存在或已被移除",
        Err(e) => e.user_message(),
    };
    reload_shortcuts(ui);
    msg
}

fn apply_remove_shortcut_by_target(db: &Database, ui: &mut UiState, target: &str) -> &'static str {
    apply_remove_shortcut_by_target_with(
        ui,
        || db.delete_shortcut_by_target(target),
        |ui| reload_shortcuts_into(db, ui),
    )
}

#[derive(Debug, PartialEq, Eq)]
enum ShellActionOutcome {
    HideWindow,
    ShowToast(&'static str),
}

fn plan_shell_action_outcome(ok: bool, fail_msg: &'static str) -> ShellActionOutcome {
    if ok {
        ShellActionOutcome::HideWindow
    } else {
        ShellActionOutcome::ShowToast(fail_msg)
    }
}

fn apply_update_shortcut(
    db: &Database,
    ui: &mut UiState,
    id: i64,
    name: &str,
    target: &str,
    kind: ShortcutKind,
    icon_path: Option<&str>,
) -> Option<&'static str> {
    match db.update_shortcut(id, name, target, kind, icon_path) {
        Ok(updated) => {
            if let Ok(list) = db.list_shortcuts() {
                ui.reload_shortcuts_preserving_id(list, Some(updated.id));
            }
            ui.clear_edit_shortcut();
            ui.view = ViewMode::Grid;
            Some("已保存修改")
        }
        Err(DbError::DuplicateTarget(_)) => {
            ui.edit_error = Some("该目标已存在，请勿重复添加".to_string());
            None
        }
        Err(e) => {
            ui.edit_error = Some(e.user_message().to_string());
            None
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct UpdateSettingsOutcome {
    saved_ok: bool,
    toast: Option<&'static str>,
}

fn apply_update_settings_with<FLoad, FSave, FAuto>(
    ui: &mut UiState,
    mut new_settings: AppSettings,
    prev_autostart: bool,
    load_settings: FLoad,
    save_settings: FSave,
    mut set_autostart: FAuto,
) -> UpdateSettingsOutcome
where
    FLoad: FnOnce() -> Option<AppSettings>,
    FSave: FnOnce(&AppSettings) -> Result<(), String>,
    FAuto: FnMut(bool) -> Result<(), String>,
{
    let prev_persisted = load_settings();
    let mut autostart_updated = false;
    if new_settings.autostart != prev_autostart {
        if set_autostart(new_settings.autostart).is_err() {
            new_settings.autostart = prev_autostart;
            ui.settings = new_settings;
            return UpdateSettingsOutcome {
                saved_ok: false,
                toast: Some("设置开机自启动失败"),
            };
        }
        autostart_updated = true;
    }
    if save_settings(&new_settings).is_err() {
        if autostart_updated {
            let _ = set_autostart(prev_autostart);
        }
        if let Some(mut rolled_back) = prev_persisted {
            rolled_back.autostart = prev_autostart;
            ui.settings = rolled_back;
        } else {
            new_settings.autostart = prev_autostart;
            ui.settings = new_settings;
        }
        return UpdateSettingsOutcome {
            saved_ok: false,
            toast: Some("保存设置失败"),
        };
    }
    ui.settings = new_settings;
    UpdateSettingsOutcome {
        saved_ok: true,
        toast: None,
    }
}

fn apply_update_settings<FAuto>(
    db: &mut Database,
    ui: &mut UiState,
    new_settings: AppSettings,
    prev_autostart: bool,
    set_autostart: FAuto,
) -> UpdateSettingsOutcome
where
    FAuto: FnMut(bool) -> Result<(), String>,
{
    let prev_persisted = db.load_settings().ok();
    apply_update_settings_with(
        ui,
        new_settings,
        prev_autostart,
        || prev_persisted,
        |s| db.save_settings(s).map_err(|e| e.to_string()),
        set_autostart,
    )
}

#[derive(Debug, PartialEq, Eq)]
enum EverythingActionOutcome {
    NoOp,
    RetryBootstrap,
    PickExecutable,
}

fn plan_everything_action(status: &EverythingStatus) -> EverythingActionOutcome {
    match status {
        EverythingStatus::Running | EverythingStatus::Starting(_) => EverythingActionOutcome::NoOp,
        EverythingStatus::StartFailed { .. } => EverythingActionOutcome::RetryBootstrap,
        EverythingStatus::NotInstalled => EverythingActionOutcome::PickExecutable,
    }
}

fn should_probe_everything_reconnect(
    status: &EverythingStatus,
    last_probe: Option<Instant>,
    now: Instant,
    min_interval: Duration,
    in_flight: bool,
) -> bool {
    if in_flight || matches!(status, EverythingStatus::Starting(_)) {
        return false;
    }
    last_probe.is_none_or(|t| now.saturating_duration_since(t) >= min_interval)
}

fn apply_custom_everything_path(
    db: &mut Database,
    ui: &mut UiState,
    raw_path: &str,
) -> Result<PathBuf, &'static str> {
    let trimmed = raw_path.trim();
    let valid = everything_mgr::validate_everything_exe_path(Path::new(trimmed))?;
    let prev = ui.settings.everything_path.clone();
    ui.settings.everything_path = Some(trimmed.to_string());
    if db.save_settings(&ui.settings).is_err() {
        ui.settings.everything_path = prev;
        return Err("保存设置失败");
    }
    ui.everything_status = EverythingStatus::Starting(valid.clone());
    Ok(valid)
}

fn resolve_everything_bootstrap(
    initial: EverythingStatus,
    mut is_running: impl FnMut() -> bool,
    mut sleep_step: impl FnMut(),
) -> EverythingStatus {
    match initial {
        EverythingStatus::Running => EverythingStatus::Running,
        EverythingStatus::Starting(path) => {
            for _ in 0..20 {
                if is_running() {
                    return EverythingStatus::Running;
                }
                sleep_step();
            }
            EverythingStatus::StartFailed {
                path,
                error: "启动超时，未检测到 Everything 响应".to_string(),
            }
        }
        other @ (EverythingStatus::StartFailed { .. } | EverythingStatus::NotInstalled) => other,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum UpdateActionOutcome {
    NoOp,
    StartCheck,
    StartDownload(UpdateInfo),
    DestroyWindow,
    ShowToast(&'static str),
}

fn plan_update_action(
    status: UpdateStatus,
    launch_installer: impl FnOnce(&Path, &str) -> isize,
) -> UpdateActionOutcome {
    match status {
        UpdateStatus::Checking | UpdateStatus::Downloading(_) => UpdateActionOutcome::NoOp,
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Failed(_) => {
            UpdateActionOutcome::StartCheck
        }
        UpdateStatus::Available(info) => UpdateActionOutcome::StartDownload(info),
        UpdateStatus::Ready { installer_path, .. } => {
            let res = launch_installer(&installer_path, INSTALLER_SILENT_ARGS);
            if res > 32 {
                UpdateActionOutcome::DestroyWindow
            } else {
                UpdateActionOutcome::ShowToast("启动安装程序失败")
            }
        }
    }
}

fn search_worker() -> &'static Arc<(Mutex<SearchSlot>, Condvar)> {
    static WORKER: OnceLock<Arc<(Mutex<SearchSlot>, Condvar)>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let shared = Arc::new((Mutex::new(SearchSlot::default()), Condvar::new()));
        let bg = Arc::clone(&shared);
        std::thread::spawn(move || {
            loop {
                let job = {
                    let (lock, cv) = &*bg;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while guard.pending.is_none() {
                        guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    // The job was superseded by a newer keystroke while it sat in the slot: skip the
                    // Everything IPC entirely (the newer job is already queued behind it).
                    guard.take_if_current(SEARCH_SEQ.load(Ordering::Relaxed))
                };
                let Some(job) = job else { continue };
                let outcome = search::search_all_with_status(
                    &job.query,
                    &job.shortcuts,
                    &job.open_windows,
                    &job.installed,
                    &job.web_engines,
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

/// Runs `win_shell::execute_sys_command` on a worker thread so power/session/Recycle Bin calls
/// never stall the UI thread or `WH_KEYBOARD_LL` hook, reporting `Result<(), String>` via
/// `WM_SYS_CMD_DONE`.
pub unsafe fn spawn_sys_command(hwnd: HWND, target: String) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let result = win_shell::execute_sys_command(&target);
        unsafe {
            post_boxed(hw as HWND, WM_SYS_CMD_DONE, result);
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
                        &app.ui.open_windows,
                        &app.ui.installed_apps,
                        &app.ui.web_engines,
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
            let (command_shell, keep_cmd_shell_open) = App::with(|app| {
                (
                    app.ui.settings.command_shell,
                    app.ui.settings.keep_cmd_shell_open,
                )
            })
            .unwrap_or_else(|| {
                let defaults = AppSettings::default();
                (defaults.command_shell, defaults.keep_cmd_shell_open)
            });
            match route_launch(
                target,
                shortcut_id,
                command_shell,
                keep_cmd_shell_open,
                |val| win_shell::copy_text_to_clipboard(hwnd as isize, val),
                |exe, params| {
                    win_shell::shell_execute(
                        hwnd as isize,
                        "open",
                        exe,
                        Some(params),
                        None,
                        windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                    )
                },
            ) {
                LaunchOutcome::Toast(msg) => {
                    App::with(|app| app.show_toast(msg));
                }
                LaunchOutcome::HideWindow => hide_window(hwnd),
                LaunchOutcome::ActivateWindow { hwnd: target_hwnd } => {
                    if win_shell::activate_window(target_hwnd) {
                        hide_window(hwnd);
                    } else {
                        App::with(|app| {
                            app.ui.remove_open_window(target_hwnd);
                            app.ensure_visible_icons();
                            app.show_toast("目标窗口已关闭或不可用");
                        });
                    }
                }
                LaunchOutcome::SpawnSysCmd { target } => spawn_sys_command(hwnd, target),
                LaunchOutcome::SpawnOpen {
                    target,
                    shortcut_id,
                } => spawn_open_target(hwnd, target, shortcut_id, true),
            }
        }
        UiCommand::ExecuteAction {
            action,
            target,
            kind,
        } => execute_action(hwnd, action, target, kind),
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
                if let Some(msg) =
                    apply_toggle_pin_result(&app.db, &mut app.ui, &name, &target, kind)
                {
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::RevealTarget(target) => {
            spawn_reveal_target(hwnd, target);
        }
        UiCommand::CloseWindow(target_hwnd) => {
            let ok = win_shell::close_window(target_hwnd);
            App::with(|app| {
                app.ui.remove_open_window(target_hwnd);
                app.ensure_visible_icons();
                app.show_toast(if ok {
                    "已发送关闭窗口请求"
                } else {
                    "目标窗口已关闭或不可用"
                });
            });
        }
        UiCommand::AddShortcut { name, target, kind } => {
            App::with(
                |app| match apply_add_shortcut(&app.db, &mut app.ui, &name, &target, kind) {
                    Ok(msg) => {
                        app.ensure_visible_icons();
                        app.show_toast(msg);
                    }
                    Err(e) => app.show_toast(e),
                },
            );
        }
        UiCommand::UpdateShortcut {
            id,
            name,
            target,
            kind,
            icon_path,
        } => {
            App::with(|app| {
                if let Some(msg) = apply_update_shortcut(
                    &app.db,
                    &mut app.ui,
                    id,
                    &name,
                    &target,
                    kind,
                    icon_path.as_deref(),
                ) {
                    app.ensure_visible_icons();
                    app.show_toast(msg);
                } else {
                    app.invalidate();
                }
            });
        }
        UiCommand::RemoveShortcutByTarget(target) => {
            App::with(|app| {
                let msg = apply_remove_shortcut_by_target(&app.db, &mut app.ui, &target);
                app.show_toast(msg);
            });
        }
        UiCommand::EverythingAction => handle_everything_action(hwnd),
        UiCommand::RestartAsAdmin => {
            if is_hotkey_suspended() {
                apply_hotkey_setting(hwnd);
            }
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
        UiCommand::UpdateAction => {
            if is_hotkey_suspended() {
                apply_hotkey_setting(hwnd);
            }
            handle_update_action(hwnd);
        }
        UiCommand::OpenPortableFilePicker => pick_and_add_file(hwnd, true),
        UiCommand::OpenFilePicker => pick_and_add_file(hwnd, false),
        UiCommand::OpenFolderPicker => pick_and_add_folder(hwnd),
        UiCommand::UpdateSettings {
            settings: new_settings,
            prev_autostart,
        } => {
            let mut saved_ok = false;
            App::with(|app| {
                let outcome = apply_update_settings(
                    &mut app.db,
                    &mut app.ui,
                    new_settings,
                    prev_autostart,
                    |enable| {
                        std::env::current_exe()
                            .map_err(|e| e.to_string())
                            .and_then(|exe| {
                                win_shell::set_autostart(APP_NAME, &exe.to_string_lossy(), enable)
                            })
                    },
                );
                if let Some(msg) = outcome.toast {
                    app.show_toast(msg);
                } else if outcome.saved_ok {
                    app.invalidate();
                }
                saved_ok = outcome.saved_ok;
            });
            if saved_ok || is_hotkey_suspended() {
                apply_hotkey_setting(hwnd);
            }
        }
        UiCommand::SetHotkeyRecording(recording) => {
            if recording {
                suspend_hotkey(hwnd);
            } else {
                apply_hotkey_setting(hwnd);
            }
        }
        UiCommand::ScanInstalledApps => spawn_apps_scan(hwnd),
        UiCommand::SaveWebEngine {
            id,
            keyword,
            label,
            url_template,
            home_url,
        } => {
            App::with(|app| {
                let res = match id {
                    Some(engine_id) => app.db.update_web_engine(
                        engine_id,
                        &keyword,
                        &label,
                        &url_template,
                        &home_url,
                    ),
                    None => app.db.add_web_engine(
                        &keyword,
                        &label,
                        &url_template,
                        &home_url,
                        false,
                        true,
                    ),
                };
                match res {
                    Ok(saved) => {
                        if let Ok(list) = app.db.list_web_engines() {
                            let saved_idx = list.iter().position(|e| e.id == saved.id);
                            app.ui.set_web_engines(list);
                            if let Some(idx) = saved_idx {
                                app.ui.web_engine_sel = idx;
                                app.ui.ensure_web_engine_visible();
                            }
                        }
                        app.ui.web_engine_error = None;
                        app.show_toast("已保存搜索引擎");
                    }
                    Err(e) => {
                        let msg = e.web_engine_user_message().into_owned();
                        app.ui.web_engine_error = Some(msg.clone());
                        app.show_toast(msg);
                    }
                }
            });
        }
        UiCommand::SetDefaultWebEngine(id) => {
            App::with(|app| match app.db.set_default_web_engine(id) {
                Ok(()) => {
                    if let Ok(list) = app.db.list_web_engines() {
                        app.ui.set_web_engines(list);
                    }
                    app.ui.web_engine_error = None;
                    app.show_toast("已设为默认搜索引擎");
                }
                Err(e) => {
                    let msg = e.web_engine_user_message().into_owned();
                    app.ui.web_engine_error = Some(msg.clone());
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::ToggleWebEngineEnabled { id, enabled } => {
            App::with(|app| match app.db.toggle_web_engine_enabled(id, enabled) {
                Ok(()) => {
                    if let Ok(list) = app.db.list_web_engines() {
                        app.ui.set_web_engines(list);
                    }
                    app.ui.web_engine_error = None;
                    app.show_toast(if enabled { "已启用" } else { "已停用" });
                }
                Err(e) => {
                    let msg = e.web_engine_user_message().into_owned();
                    app.ui.web_engine_error = Some(msg.clone());
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::DeleteWebEngine(id) => {
            App::with(|app| match app.db.delete_web_engine(id) {
                Ok(()) => {
                    if let Ok(list) = app.db.list_web_engines() {
                        app.ui.set_web_engines(list);
                    }
                    app.ui.web_engine_error = None;
                    app.show_toast("已删除");
                }
                Err(e) => {
                    let msg = e.web_engine_user_message().into_owned();
                    app.ui.web_engine_error = Some(msg.clone());
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::ReorderWebEngines(ids) => {
            App::with(|app| match app.db.reorder_web_engines(&ids) {
                Ok(()) => {
                    if let Ok(list) = app.db.list_web_engines() {
                        app.ui.set_web_engines(list);
                    }
                    app.ui.web_engine_error = None;
                    app.invalidate();
                }
                Err(e) => {
                    let msg = e.web_engine_user_message().into_owned();
                    app.ui.web_engine_error = Some(msg.clone());
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::ResetWebEngines => {
            App::with(|app| match app.db.reset_web_engines_to_defaults() {
                Ok(list) => {
                    app.ui.set_web_engines(list);
                    app.ui.web_engine_sel = 0;
                    app.ui.web_engine_scroll = 0;
                    app.ui.web_engine_error = None;
                    app.show_toast("已恢复默认搜索引擎");
                }
                Err(e) => {
                    let msg = e.web_engine_user_message().into_owned();
                    app.ui.web_engine_error = Some(msg.clone());
                    app.show_toast(msg);
                }
            });
        }
        UiCommand::PickAppScanSourceFolder => pick_and_add_app_scan_source(hwnd),
        UiCommand::ToggleBuiltinAppSource(source) => {
            let should_rescan = App::with(|app| {
                match apply_toggle_builtin_app_source(&mut app.db, &mut app.ui, source) {
                    Ok(msg) => {
                        app.show_toast(msg);
                        true
                    }
                    Err(msg) => {
                        app.show_toast(msg);
                        false
                    }
                }
            })
            .unwrap_or(false);
            if should_rescan {
                spawn_apps_scan(hwnd);
            }
        }
        UiCommand::ToggleAppScanSource { id, enabled } => {
            let should_rescan = App::with(|app| {
                match apply_toggle_app_scan_source(&app.db, &mut app.ui, id, enabled) {
                    Ok(msg) => {
                        app.show_toast(msg);
                        true
                    }
                    Err(msg) => {
                        app.show_toast(msg);
                        false
                    }
                }
            })
            .unwrap_or(false);
            if should_rescan {
                spawn_apps_scan(hwnd);
            }
        }
        UiCommand::RemoveAppScanSource(id) => {
            let should_rescan =
                App::with(
                    |app| match apply_remove_app_scan_source(&app.db, &mut app.ui, id) {
                        Ok(msg) => {
                            app.show_toast(msg);
                            true
                        }
                        Err(msg) => {
                            app.show_toast(msg);
                            false
                        }
                    },
                )
                .unwrap_or(false);
            if should_rescan {
                spawn_apps_scan(hwnd);
            }
        }
        UiCommand::MoveGridTile {
            src,
            dst_row,
            dst_col,
        } => {
            crate::apply_grid_tile_move(src, (dst_row, dst_col));
        }
    }
}

fn action_allowed_for_target(action: ActionItem, kind: ShortcutKind, target: &str) -> bool {
    match action {
        ActionItem::Open | ActionItem::CopyPath => true,
        ActionItem::OpenWith
        | ActionItem::RunAsAdmin
        | ActionItem::Reveal
        | ActionItem::Copy
        | ActionItem::Cut
        | ActionItem::Properties => launcher::ui_state::target_supports_file_actions(kind, target),
    }
}

unsafe fn execute_action(hwnd: HWND, action: ActionItem, target: String, kind: ShortcutKind) {
    if !action_allowed_for_target(action, kind, &target) {
        return;
    }
    match action {
        ActionItem::Open => {
            spawn_open_target(hwnd, target, None, false);
        }
        ActionItem::OpenWith => {
            App::with(|app| app.busy_dialog = true);
            let hw = hwnd as isize;
            std::thread::spawn(move || {
                let ok = win_shell::open_with(&target);
                unsafe {
                    post_boxed(
                        hw as HWND,
                        WM_SHELL_ACTION_DONE,
                        (ok, "无法打开「打开方式」对话框"),
                    );
                }
            });
        }
        ActionItem::RunAsAdmin => {
            App::with(|app| app.busy_dialog = true);
            let hw = hwnd as isize;
            std::thread::spawn(move || {
                let ok = win_shell::run_as_admin(&target);
                unsafe {
                    post_boxed(
                        hw as HWND,
                        WM_SHELL_ACTION_DONE,
                        (ok, "无法以管理员身份运行"),
                    );
                }
            });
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
                app.show_toast(if ok {
                    "已复制文件"
                } else {
                    "复制文件失败"
                });
            });
        }
        ActionItem::Cut => {
            let ok = win_shell::copy_files_to_clipboard(hwnd as isize, &[target], true);
            App::with(|app| {
                app.show_toast(if ok {
                    "已剪切文件"
                } else {
                    "剪切文件失败"
                });
            });
        }
        ActionItem::Properties => {
            let ok = win_shell::show_properties(hwnd as isize, &target);
            match plan_shell_action_outcome(ok, "无法打开文件属性") {
                ShellActionOutcome::HideWindow => hide_window(hwnd),
                ShellActionOutcome::ShowToast(msg) => {
                    App::with(|app| app.show_toast(msg));
                }
            }
        }
    }
}

unsafe fn pick_and_add_file(hwnd: HWND, exe_filter: bool) {
    App::with(|app| app.busy_dialog = true);
    let picked = win_shell::pick_file_dialog(hwnd as isize, exe_filter);
    App::with(|app| app.busy_dialog = false);
    if let Some(path) = picked {
        let name = win_shell::display_name_from_path(&path);
        let kind = if exe_filter {
            ShortcutKind::App
        } else {
            ShortcutKind::File
        };
        handle_command(
            hwnd,
            UiCommand::AddShortcut {
                name,
                target: path,
                kind,
            },
        );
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

fn apply_add_app_scan_source(
    db: &Database,
    ui: &mut UiState,
    path: &str,
) -> Result<&'static str, String> {
    match db.add_app_scan_source(path) {
        Ok(saved) => {
            if let Ok(list) = db.list_app_scan_sources() {
                let saved_idx = list.iter().position(|s| s.id == saved.id);
                ui.set_app_scan_sources(list);
                if let Some(idx) = saved_idx {
                    ui.app_source_sel = BuiltinAppSource::COUNT + idx;
                    ui.ensure_app_source_visible();
                }
            }
            ui.app_sources_error = None;
            Ok("已添加文件夹，正在重新扫描")
        }
        Err(e) => {
            let msg = e.app_scan_source_user_message().into_owned();
            ui.app_sources_error = Some(msg.clone());
            Err(msg)
        }
    }
}

fn apply_toggle_builtin_app_source(
    db: &mut Database,
    ui: &mut UiState,
    source: BuiltinAppSource,
) -> Result<&'static str, String> {
    let mut next = ui.settings.clone();
    let enabled = match source {
        BuiltinAppSource::StartMenu => {
            next.scan_start_menu = !next.scan_start_menu;
            next.scan_start_menu
        }
        BuiltinAppSource::Desktop => {
            next.scan_desktop = !next.scan_desktop;
            next.scan_desktop
        }
        BuiltinAppSource::UwpApps => {
            next.scan_uwp_apps = !next.scan_uwp_apps;
            next.scan_uwp_apps
        }
        BuiltinAppSource::PathEnv => {
            next.scan_path_env = !next.scan_path_env;
            next.scan_path_env
        }
    };
    match db.save_settings(&next) {
        Ok(()) => {
            ui.settings = next;
            ui.app_sources_error = None;
            Ok(if enabled {
                "已启用，正在重新扫描"
            } else {
                "已停用，正在重新扫描"
            })
        }
        Err(e) => {
            let msg = e.app_scan_source_user_message().into_owned();
            ui.app_sources_error = Some(msg.clone());
            Err(msg)
        }
    }
}

fn apply_toggle_app_scan_source(
    db: &Database,
    ui: &mut UiState,
    id: i64,
    enabled: bool,
) -> Result<&'static str, String> {
    match db.toggle_app_scan_source_enabled(id, enabled) {
        Ok(()) => {
            if let Ok(list) = db.list_app_scan_sources() {
                ui.set_app_scan_sources(list);
            }
            ui.app_sources_error = None;
            Ok(if enabled {
                "已启用，正在重新扫描"
            } else {
                "已停用，正在重新扫描"
            })
        }
        Err(e) => {
            let msg = e.app_scan_source_user_message().into_owned();
            ui.app_sources_error = Some(msg.clone());
            Err(msg)
        }
    }
}

fn apply_remove_app_scan_source(
    db: &Database,
    ui: &mut UiState,
    id: i64,
) -> Result<&'static str, String> {
    match db.delete_app_scan_source(id) {
        Ok(()) => {
            if let Ok(list) = db.list_app_scan_sources() {
                ui.set_app_scan_sources(list);
            }
            ui.app_sources_error = None;
            Ok("已删除，正在重新扫描")
        }
        Err(e) => {
            let msg = e.app_scan_source_user_message().into_owned();
            ui.app_sources_error = Some(msg.clone());
            Err(msg)
        }
    }
}

unsafe fn pick_and_add_app_scan_source(hwnd: HWND) {
    App::with(|app| app.busy_dialog = true);
    let picked = win_shell::pick_folder_dialog(hwnd as isize);
    App::with(|app| app.busy_dialog = false);
    if let Some(path) = picked {
        let should_rescan =
            App::with(
                |app| match apply_add_app_scan_source(&app.db, &mut app.ui, &path) {
                    Ok(msg) => {
                        app.show_toast(msg);
                        true
                    }
                    Err(msg) => {
                        app.show_toast(msg);
                        false
                    }
                },
            )
            .unwrap_or(false);
        if should_rescan {
            spawn_apps_scan(hwnd);
        }
    }
}

pub unsafe fn spawn_apps_scan(hwnd: HWND) {
    let seq = APPS_SCAN_SEQ
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1);
    let config = App::with(|app| {
        app.ui.installed_apps_loading = true;
        app.invalidate();
        AppScanConfig::from_settings(&app.ui.settings, &app.ui.app_scan_sources)
    })
    .unwrap_or_default();
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let apps = search::scan_installed_apps(&config);
        unsafe {
            post_boxed(hw as HWND, WM_APPS_DONE, (seq, apps));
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
            app.ui.open_windows.clone(),
            app.ui.installed_apps.clone(),
            app.ui.web_engines.clone(),
            app.ui.settings.max_results,
        ))
    })
    .flatten();

    let Some((query, shortcuts, open_windows, installed, web_engines, max_results)) = params else {
        return;
    };
    let seq = SEARCH_SEQ.load(Ordering::Relaxed);
    let worker = search_worker();
    let (lock, cv) = &**worker;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.submit(SearchJob {
        hwnd: hwnd as isize,
        seq,
        query,
        shortcuts,
        open_windows,
        installed,
        web_engines,
        max_results,
    });
    cv.notify_one();
}

pub unsafe fn spawn_everything_bootstrap(hwnd: HWND) {
    let custom_path = App::with(|app| {
        app.ui
            .settings
            .everything_path
            .as_deref()
            .map(PathBuf::from)
    })
    .flatten();
    spawn_everything_bootstrap_with(hwnd, custom_path, false);
}

unsafe fn spawn_everything_bootstrap_with(
    hwnd: HWND,
    custom_path: Option<PathBuf>,
    notify_on_failure: bool,
) {
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let final_status = resolve_everything_bootstrap(
            everything_mgr::ensure_running_with_custom_path(custom_path.as_deref()),
            search::is_everything_running,
            || std::thread::sleep(Duration::from_millis(200)),
        );
        unsafe {
            post_boxed(
                hw as HWND,
                WM_EV_STATUS,
                EverythingStatusUpdate::Bootstrap {
                    status: final_status,
                    notify_on_failure,
                },
            );
        }
    });
}

/// Triggers a throttled, non-blocking background IPC liveness probe whenever Everything is not
/// actively starting. Synchronizes `UiState` bidirectionally via `WM_EV_STATUS` (upgrading offline
/// states to `Running` when detected, and downgrading stale `Running` if Everything has exited).
pub unsafe fn spawn_everything_reconnect_probe(hwnd: HWND) {
    let now = Instant::now();
    let should_spawn = App::with(|app| {
        let allow = should_probe_everything_reconnect(
            &app.ui.everything_status,
            app.last_ev_probe,
            now,
            EVERYTHING_RECONNECT_THROTTLE,
            EV_PROBE_IN_FLIGHT.load(Ordering::Acquire),
        );
        if allow {
            app.last_ev_probe = Some(now);
        }
        allow
    })
    .unwrap_or(false);
    if !should_spawn {
        return;
    }
    if EV_PROBE_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let running = search::is_everything_running();
        EV_PROBE_IN_FLIGHT.store(false, Ordering::Release);
        unsafe {
            post_boxed(
                hw as HWND,
                WM_EV_STATUS,
                EverythingStatusUpdate::Probe { running },
            );
        }
    });
}

unsafe fn pick_and_start_everything(hwnd: HWND) {
    App::with(|app| app.busy_dialog = true);
    let picked = win_shell::pick_file_dialog(hwnd as isize, true);
    App::with(|app| app.busy_dialog = false);
    let Some(path) = picked else {
        return;
    };
    let launch_path =
        App::with(
            |app| match apply_custom_everything_path(&mut app.db, &mut app.ui, &path) {
                Ok(valid) => {
                    app.invalidate();
                    Some(valid)
                }
                Err(msg) => {
                    app.show_toast_for(msg, 3000);
                    None
                }
            },
        )
        .flatten();
    if let Some(valid) = launch_path {
        spawn_everything_bootstrap_with(hwnd, Some(valid), true);
    }
}

pub unsafe fn handle_everything_action(hwnd: HWND) {
    let (status, custom_path) = App::with(|app| {
        (
            app.ui.everything_status.clone(),
            app.ui
                .settings
                .everything_path
                .as_deref()
                .map(PathBuf::from),
        )
    })
    .unwrap_or((EverythingStatus::NotInstalled, None));
    match plan_everything_action(&status) {
        EverythingActionOutcome::NoOp => {}
        EverythingActionOutcome::RetryBootstrap => {
            App::with(|app| {
                app.ui.everything_status =
                    EverythingStatus::Starting(custom_path.clone().unwrap_or_default());
                app.invalidate();
            });
            spawn_everything_bootstrap_with(hwnd, custom_path, true);
        }
        EverythingActionOutcome::PickExecutable => {
            pick_and_start_everything(hwnd);
        }
    }
}

pub unsafe fn handle_update_action(hwnd: HWND) {
    let status = App::with(|app| app.ui.update_status.clone()).unwrap_or_default();
    match plan_update_action(status, |installer_path, args| {
        win_shell::shell_execute(
            hwnd as isize,
            "open",
            &installer_path.to_string_lossy(),
            Some(args),
            installer_path
                .parent()
                .map(|d| d.to_string_lossy())
                .as_deref(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW,
        )
    }) {
        UpdateActionOutcome::NoOp => {}
        UpdateActionOutcome::StartCheck => spawn_update_check(hwnd, true),
        UpdateActionOutcome::StartDownload(info) => spawn_update_download(hwnd, info),
        UpdateActionOutcome::DestroyWindow => {
            windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
        UpdateActionOutcome::ShowToast(msg) => {
            App::with(|app| app.show_toast(msg));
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

#[cfg(test)]
mod tests {
    use super::*;
    use launcher::model::{HotkeyMode, ThemeMode};
    use std::path::PathBuf;

    fn sample_update_info() -> UpdateInfo {
        UpdateInfo {
            version: "2026.1224.120000".to_string(),
            html_url: "https://example.com/release".to_string(),
            installer_name: "rs-launcher-setup.exe".to_string(),
            installer_url: "https://example.com/rs-launcher-setup.exe".to_string(),
            installer_sha256: Some("0".repeat(64)),
            notes: "release notes".to_string(),
        }
    }

    #[test]
    fn update_settings_autostart_failure_rolls_back_without_saving_db() {
        let mut db = Database::open_in_memory().unwrap();
        let initial = AppSettings {
            hotkey: HotkeyMode::AltSpace,
            theme: ThemeMode::Light,
            autostart: false,
            ..AppSettings::default()
        };
        db.save_settings(&initial).unwrap();
        let mut ui = UiState::new(initial.clone());

        let mut requested = initial.clone();
        requested.autostart = true;
        requested.theme = ThemeMode::Dark;

        let outcome = apply_update_settings(&mut db, &mut ui, requested, false, |_| {
            Err("registry access denied".to_string())
        });

        assert!(!outcome.saved_ok);
        assert_eq!(outcome.toast, Some("设置开机自启动失败"));
        assert!(!ui.settings.autostart);
        // DB must remain untouched when set_autostart fails.
        assert_eq!(db.load_settings().unwrap().theme, ThemeMode::Light);
    }

    #[test]
    fn update_settings_db_failure_rolls_back_autostart_and_persisted_settings() {
        let prev_persisted = AppSettings {
            hotkey: HotkeyMode::AltSpace,
            theme: ThemeMode::Light,
            autostart: false,
            ..AppSettings::default()
        };
        let mut ui = UiState::new(prev_persisted.clone());

        let new_settings = AppSettings {
            hotkey: HotkeyMode::DoubleCtrl,
            theme: ThemeMode::Dark,
            autostart: true,
            ..AppSettings::default()
        };

        let mut autostart_calls = Vec::new();
        let outcome = apply_update_settings_with(
            &mut ui,
            new_settings,
            false,
            || Some(prev_persisted.clone()),
            |_| Err("sqlite busy".to_string()),
            |enable| {
                autostart_calls.push(enable);
                Ok(())
            },
        );

        assert!(!outcome.saved_ok);
        assert_eq!(outcome.toast, Some("保存设置失败"));
        // Autostart was toggled on, then rolled back to prev_autostart (false).
        assert_eq!(autostart_calls, vec![true, false]);
        assert_eq!(ui.settings, prev_persisted);
    }

    #[test]
    fn update_settings_success_persists_and_signals_hotkey_apply() {
        let mut db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        let updated = AppSettings {
            hotkey: HotkeyMode::DoubleCtrl,
            theme: ThemeMode::Dark,
            autostart: true,
            grid_cols: 8,
            grid_rows: 5,
            ..AppSettings::default()
        };

        let mut autostart_calls = Vec::new();
        let outcome = apply_update_settings(&mut db, &mut ui, updated.clone(), false, |enable| {
            autostart_calls.push(enable);
            Ok(())
        });

        assert!(outcome.saved_ok);
        assert_eq!(outcome.toast, None);
        assert_eq!(autostart_calls, vec![true]);
        assert_eq!(ui.settings, updated);

        let persisted = db.load_settings().unwrap();
        assert_eq!(persisted.hotkey, HotkeyMode::DoubleCtrl);
        assert_eq!(persisted.theme, ThemeMode::Dark);
        assert_eq!(persisted.grid_cols, 8);
        assert_eq!(persisted.grid_rows, 5);
    }

    #[test]
    fn route_launch_handles_calc_clipboard_success_and_failure() {
        let mut copied = String::new();
        let ok = route_launch(
            "calc:42.5".to_string(),
            None,
            CommandShell::Cmd,
            true,
            |v| {
                copied = v.to_string();
                true
            },
            |_, _| unreachable!("calc must not invoke cmd"),
        );
        assert_eq!(copied, "42.5");
        assert_eq!(ok, LaunchOutcome::Toast("已复制计算结果"));

        let fail = route_launch(
            "calc:42.5".to_string(),
            None,
            CommandShell::Cmd,
            true,
            |_| false,
            |_, _| unreachable!(),
        );
        assert_eq!(fail, LaunchOutcome::Toast("复制计算结果失败"));
    }

    #[test]
    fn route_launch_cmd_enforces_security_guard_and_executes_live_commands() {
        // Persisted shortcut with cmd: is strictly blocked regardless of shell setting.
        for shell in [
            CommandShell::Cmd,
            CommandShell::PowerShell,
            CommandShell::WindowsTerminal,
        ] {
            let blocked = route_launch(
                "cmd:whoami".to_string(),
                Some(7),
                shell,
                true,
                |_| unreachable!(),
                |_, _| unreachable!("persisted cmd shortcut must be blocked"),
            );
            assert_eq!(
                blocked,
                LaunchOutcome::Toast("已阻止从快捷方式直接执行命令")
            );
        }

        // Empty live command is rejected.
        let empty = route_launch(
            "cmd:   ".to_string(),
            None,
            CommandShell::PowerShell,
            true,
            |_| unreachable!(),
            |_, _| unreachable!("empty cmd must not execute"),
        );
        assert_eq!(empty, LaunchOutcome::Toast("请输入要执行的命令"));

        // Verify all three shells across both keep-open states.
        let cases = [
            (CommandShell::Cmd, true, "cmd.exe", "/k echo hello"),
            (CommandShell::Cmd, false, "cmd.exe", "/c echo hello"),
            (
                CommandShell::PowerShell,
                true,
                "powershell.exe",
                "-NoExit -Command echo hello",
            ),
            (
                CommandShell::PowerShell,
                false,
                "powershell.exe",
                "-Command echo hello",
            ),
            (
                CommandShell::WindowsTerminal,
                true,
                "wt.exe",
                "cmd.exe /k echo hello",
            ),
            (
                CommandShell::WindowsTerminal,
                false,
                "wt.exe",
                "cmd.exe /c echo hello",
            ),
        ];
        for (shell, keep_open, want_exe, want_params) in cases {
            let mut calls = Vec::new();
            let ok = route_launch(
                "cmd:  echo hello  ".to_string(),
                None,
                shell,
                keep_open,
                |_| unreachable!(),
                |exe, params| {
                    calls.push((exe.to_string(), params.to_string()));
                    33
                },
            );
            assert_eq!(calls, vec![(want_exe.to_string(), want_params.to_string())]);
            assert_eq!(ok, LaunchOutcome::HideWindow);
        }

        // Windows Terminal falls back to cmd.exe with the same keep-open flag when wt.exe fails.
        for (keep_open, wt_params, cmd_params) in [
            (true, "cmd.exe /k dir", "/k dir"),
            (false, "cmd.exe /c dir", "/c dir"),
        ] {
            let mut calls = Vec::new();
            let ok = route_launch(
                "cmd:dir".to_string(),
                None,
                CommandShell::WindowsTerminal,
                keep_open,
                |_| unreachable!(),
                |exe, params| {
                    calls.push((exe.to_string(), params.to_string()));
                    if exe == "wt.exe" { 2 } else { 42 }
                },
            );
            assert_eq!(
                calls,
                vec![
                    ("wt.exe".to_string(), wt_params.to_string()),
                    ("cmd.exe".to_string(), cmd_params.to_string()),
                ]
            );
            assert_eq!(ok, LaunchOutcome::HideWindow);
        }

        // If both wt.exe and cmd.exe fallback return <= 32, emit failure toast.
        let mut wt_fail_calls = Vec::new();
        let wt_fail = route_launch(
            "cmd:badcmd".to_string(),
            None,
            CommandShell::WindowsTerminal,
            true,
            |_| unreachable!(),
            |exe, params| {
                wt_fail_calls.push((exe.to_string(), params.to_string()));
                2
            },
        );
        assert_eq!(
            wt_fail_calls,
            vec![
                ("wt.exe".to_string(), "cmd.exe /k badcmd".to_string()),
                ("cmd.exe".to_string(), "/k badcmd".to_string()),
            ]
        );
        assert_eq!(wt_fail, LaunchOutcome::Toast("命令启动失败"));

        // Non-WT ShellExecute return <= 32 emits failure toast without retry.
        let mut cmd_fail_calls = 0;
        let fail = route_launch(
            "cmd:badcmd".to_string(),
            None,
            CommandShell::Cmd,
            false,
            |_| unreachable!(),
            |_, _| {
                cmd_fail_calls += 1;
                32
            },
        );
        assert_eq!(cmd_fail_calls, 1);
        assert_eq!(fail, LaunchOutcome::Toast("命令启动失败"));

        // Persisted shortcuts cannot launch `sys:` targets, while live results spawn a worker.
        let blocked_sys = route_launch(
            "sys:shutdown".to_string(),
            Some(9),
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(
            blocked_sys,
            LaunchOutcome::Toast("已阻止从快捷方式直接执行系统命令")
        );

        let live_sys = route_launch(
            "sys:lock".to_string(),
            None,
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(
            live_sys,
            LaunchOutcome::SpawnSysCmd {
                target: "sys:lock".to_string(),
            }
        );

        // Persisted shortcuts cannot trigger `win:` targets, while live rows route to ActivateWindow.
        let blocked_win = route_launch(
            "win:12345".to_string(),
            Some(11),
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(
            blocked_win,
            LaunchOutcome::Toast("已阻止从快捷方式直接切换窗口")
        );

        let invalid_win = route_launch(
            "win:0".to_string(),
            None,
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(invalid_win, LaunchOutcome::Toast("无效的窗口句柄"));

        let live_win = route_launch(
            "win:12345".to_string(),
            None,
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(live_win, LaunchOutcome::ActivateWindow { hwnd: 12345 });

        // Normal targets route to SpawnOpen.
        let normal = route_launch(
            r"C:\Windows\notepad.exe".to_string(),
            Some(3),
            CommandShell::Cmd,
            true,
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(
            normal,
            LaunchOutcome::SpawnOpen {
                target: r"C:\Windows\notepad.exe".to_string(),
                shortcut_id: Some(3),
            }
        );
    }

    #[test]
    fn plan_update_action_covers_all_state_transitions() {
        let info = sample_update_info();

        assert_eq!(
            plan_update_action(UpdateStatus::Checking, |_, _| unreachable!()),
            UpdateActionOutcome::NoOp
        );
        assert_eq!(
            plan_update_action(
                UpdateStatus::Downloading(info.clone()),
                |_, _| unreachable!()
            ),
            UpdateActionOutcome::NoOp
        );
        assert_eq!(
            plan_update_action(UpdateStatus::Idle, |_, _| unreachable!()),
            UpdateActionOutcome::StartCheck
        );
        assert_eq!(
            plan_update_action(UpdateStatus::UpToDate, |_, _| unreachable!()),
            UpdateActionOutcome::StartCheck
        );
        assert_eq!(
            plan_update_action(UpdateStatus::Failed("net".into()), |_, _| unreachable!()),
            UpdateActionOutcome::StartCheck
        );
        assert_eq!(
            plan_update_action(UpdateStatus::Available(info.clone()), |_, _| unreachable!()),
            UpdateActionOutcome::StartDownload(info.clone())
        );

        let path = PathBuf::from(r"C:\Temp\rs-launcher-setup.exe");
        let mut seen = None;
        let ready_ok = plan_update_action(
            UpdateStatus::Ready {
                info: info.clone(),
                installer_path: path.clone(),
            },
            |p, args| {
                seen = Some((p.to_path_buf(), args.to_string()));
                42
            },
        );
        assert_eq!(ready_ok, UpdateActionOutcome::DestroyWindow);
        assert_eq!(
            seen,
            Some((path.clone(), INSTALLER_SILENT_ARGS.to_string()))
        );

        let ready_fail = plan_update_action(
            UpdateStatus::Ready {
                info,
                installer_path: path,
            },
            |_, _| 5,
        );
        assert_eq!(
            ready_fail,
            UpdateActionOutcome::ShowToast("启动安装程序失败")
        );
    }

    #[test]
    fn shortcut_pin_add_and_remove_helpers_sync_db_and_ui() {
        let db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        // TogglePinResult pins when absent, then unpins when present.
        let pinned_msg = apply_toggle_pin_result(
            &db,
            &mut ui,
            "Notepad",
            r"C:\Windows\notepad.exe",
            ShortcutKind::App,
        );
        assert_eq!(pinned_msg, Some("已固定到主面板"));
        assert!(ui.is_target_pinned(r"C:\Windows\notepad.exe"));
        assert_eq!(ui.shortcuts.len(), 1);

        let unpinned_msg = apply_toggle_pin_result(
            &db,
            &mut ui,
            "Notepad",
            r"C:\Windows\notepad.exe",
            ShortcutKind::App,
        );
        assert_eq!(unpinned_msg, Some("已从主面板移除"));
        assert!(!ui.is_target_pinned(r"C:\Windows\notepad.exe"));
        assert!(ui.shortcuts.is_empty());

        // AddShortcut adds and reloads UI; RemoveShortcutByTarget deletes and reloads UI.
        let added = apply_add_shortcut(
            &db,
            &mut ui,
            "Docs",
            r"C:\Users\me\Docs",
            ShortcutKind::Folder,
        );
        assert_eq!(added, Ok("已添加"));
        assert_eq!(ui.shortcuts.len(), 1);
        assert_eq!(ui.shortcuts[0].name, "Docs");

        let removed = apply_remove_shortcut_by_target(&db, &mut ui, r"C:\Users\me\Docs");
        assert_eq!(removed, "已移除");
        assert!(ui.shortcuts.is_empty());
        assert!(db.list_shortcuts().unwrap().is_empty());
    }

    #[test]
    fn apply_update_shortcut_preserves_grid_position_and_usage_and_surfaces_duplicates() {
        let mut db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        let sc1 = db
            .add_shortcut("GitHub", "https://github.com", ShortcutKind::Url, None)
            .unwrap();
        let sc2 = db
            .add_shortcut("Docs", "https://docs.rs", ShortcutKind::Url, None)
            .unwrap();
        db.set_shortcut_positions(&[(sc1.id, 3, 2), (sc2.id, 4, 2)])
            .unwrap();
        db.increment_usage(sc1.id).unwrap();
        db.increment_usage(sc1.id).unwrap();

        let reloaded = db.list_shortcuts().unwrap();
        ui.set_shortcuts(reloaded);
        let sc1_before = ui
            .shortcuts
            .iter()
            .find(|s| s.id == sc1.id)
            .unwrap()
            .clone();
        ui.open_edit_shortcut(&sc1_before);

        // Duplicate target fails inline and stays on EditShortcut.
        let dup_toast = apply_update_shortcut(
            &db,
            &mut ui,
            sc1.id,
            "Dup",
            "https://docs.rs",
            ShortcutKind::Url,
            None,
        );
        assert_eq!(dup_toast, None);
        assert_eq!(ui.view, ViewMode::EditShortcut);
        assert!(ui.edit_error.is_some());

        // Valid update succeeds, preserves grid coordinates/sort_order/use_count, returns to Grid.
        let ok_toast = apply_update_shortcut(
            &db,
            &mut ui,
            sc1.id,
            "GH",
            "https://github.com/ID-VerNe",
            ShortcutKind::Url,
            None,
        );
        assert_eq!(ok_toast, Some("已保存修改"));
        assert_eq!(ui.view, ViewMode::Grid);
        assert!(ui.edit_error.is_none());

        let updated = ui.shortcuts.iter().find(|s| s.id == sc1.id).unwrap();
        assert_eq!(updated.name, "GH");
        assert_eq!(updated.target, "https://github.com/ID-VerNe");
        assert_eq!(updated.grid_col, Some(3));
        assert_eq!(updated.grid_row, Some(2));
        assert_eq!(updated.sort_order, sc1_before.sort_order);
        assert_eq!(updated.use_count, 2);

        // Missing shortcut ID surfaces localized Chinese error without English prefixes.
        let missing_toast = apply_update_shortcut(
            &db,
            &mut ui,
            999_999,
            "Missing",
            "https://example.com",
            ShortcutKind::Url,
            None,
        );
        assert_eq!(missing_toast, None);
        let err = ui.edit_error.as_deref().unwrap_or("");
        assert_eq!(err, "快捷方式不存在或已被移除");
        assert!(!err.contains("Shortcut not found"));
    }

    #[test]
    fn search_slot_coalesces_latest_query_and_skips_stale_seq() {
        let mut slot = SearchSlot::default();
        let make_job = |seq: u64, query: &str| SearchJob {
            hwnd: 0,
            seq,
            query: query.to_string(),
            shortcuts: Vec::new(),
            open_windows: Vec::new(),
            installed: Vec::new(),
            web_engines: Vec::new(),
            max_results: 20,
        };

        // Rapid submissions coalesce to the latest query.
        slot.submit(make_job(1, "n"));
        slot.submit(make_job(2, "no"));
        slot.submit(make_job(3, "not"));

        // If current_seq has already moved past 3, stale job is skipped and slot emptied.
        assert!(slot.take_if_current(4).is_none());
        assert!(slot.pending.is_none());

        // Matching seq returns the latest job and empties the slot.
        slot.submit(make_job(5, "note"));
        let taken = slot
            .take_if_current(5)
            .expect("matching seq should be taken");
        assert_eq!(taken.query, "note");
        assert!(slot.pending.is_none());
    }

    #[test]
    fn resolve_everything_bootstrap_preserves_variants_and_handles_timeout() {
        let exe = PathBuf::from(r"C:\Everything\Everything.exe");

        assert_eq!(
            resolve_everything_bootstrap(EverythingStatus::Running, || unreachable!(), || {}),
            EverythingStatus::Running
        );
        assert_eq!(
            resolve_everything_bootstrap(EverythingStatus::NotInstalled, || unreachable!(), || {}),
            EverythingStatus::NotInstalled
        );
        let failed = EverythingStatus::StartFailed {
            path: exe.clone(),
            error: "UAC declined".into(),
        };
        assert_eq!(
            resolve_everything_bootstrap(failed.clone(), || unreachable!(), || {}),
            failed
        );

        // Starting polls until running succeeds.
        let mut checks = 0;
        let started = resolve_everything_bootstrap(
            EverythingStatus::Starting(exe.clone()),
            || {
                checks += 1;
                checks >= 3
            },
            || {},
        );
        assert_eq!(started, EverythingStatus::Running);
        assert_eq!(checks, 3);

        // Starting falls back to StartFailed after 20 failed polls.
        let mut sleeps = 0;
        let timed_out = resolve_everything_bootstrap(
            EverythingStatus::Starting(exe.clone()),
            || false,
            || sleeps += 1,
        );
        assert_eq!(sleeps, 20);
        assert!(matches!(
            timed_out,
            EverythingStatus::StartFailed { ref path, ref error }
                if path == &exe && !error.is_empty()
        ));
    }

    #[test]
    fn plan_everything_action_covers_all_statuses() {
        let exe = PathBuf::from(r"C:\Everything.exe");

        assert_eq!(
            plan_everything_action(&EverythingStatus::Running),
            EverythingActionOutcome::NoOp
        );
        assert_eq!(
            plan_everything_action(&EverythingStatus::Starting(exe.clone())),
            EverythingActionOutcome::NoOp
        );
        assert_eq!(
            plan_everything_action(&EverythingStatus::StartFailed {
                path: exe,
                error: "err".into(),
            }),
            EverythingActionOutcome::RetryBootstrap
        );
        assert_eq!(
            plan_everything_action(&EverythingStatus::NotInstalled),
            EverythingActionOutcome::PickExecutable
        );
    }

    #[test]
    fn should_probe_everything_reconnect_throttles_and_probes_running_and_offline_states() {
        let now = Instant::now();
        let min_interval = Duration::from_secs(2);
        let exe = PathBuf::from(r"C:\Everything.exe");

        // Running must also be probed so an exited Everything process does not leave Running stale.
        assert!(should_probe_everything_reconnect(
            &EverythingStatus::Running,
            None,
            now,
            min_interval,
            false
        ));
        assert!(!should_probe_everything_reconnect(
            &EverythingStatus::Running,
            Some(now),
            now + Duration::from_millis(500),
            min_interval,
            false
        ));
        assert!(should_probe_everything_reconnect(
            &EverythingStatus::Running,
            Some(now),
            now + min_interval,
            min_interval,
            false
        ));
        // Starting is skipped because the bootstrap thread is already polling startup.
        assert!(!should_probe_everything_reconnect(
            &EverythingStatus::Starting(exe.clone()),
            None,
            now,
            min_interval,
            false
        ));
        assert!(!should_probe_everything_reconnect(
            &EverythingStatus::NotInstalled,
            None,
            now,
            min_interval,
            true
        ));
        assert!(should_probe_everything_reconnect(
            &EverythingStatus::NotInstalled,
            None,
            now,
            min_interval,
            false
        ));
        assert!(!should_probe_everything_reconnect(
            &EverythingStatus::NotInstalled,
            Some(now),
            now + Duration::from_millis(500),
            min_interval,
            false
        ));
        assert!(should_probe_everything_reconnect(
            &EverythingStatus::StartFailed {
                path: exe,
                error: "timeout".into(),
            },
            Some(now),
            now + min_interval,
            min_interval,
            false
        ));
    }

    #[test]
    fn apply_custom_everything_path_validates_persists_and_sets_starting() {
        let dir = std::env::temp_dir().join(format!(
            "rs_launcher_custom_ev_cmd_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Everything.exe");
        let txt = dir.join("notes.txt");
        std::fs::write(&exe, b"stub").unwrap();
        std::fs::write(&txt, b"stub").unwrap();

        let mut db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        // Rejects non-.exe file without modifying settings or status.
        assert!(apply_custom_everything_path(&mut db, &mut ui, &txt.to_string_lossy()).is_err());
        assert_eq!(ui.settings.everything_path, None);
        assert_eq!(db.load_settings().unwrap().everything_path, None);

        // Accepts existing .exe, persists to SQLite, and marks Starting.
        let exe_str = exe.to_string_lossy().to_string();
        assert_eq!(
            apply_custom_everything_path(&mut db, &mut ui, &exe_str),
            Ok(exe.clone())
        );
        assert_eq!(
            ui.settings.everything_path.as_deref(),
            Some(exe_str.as_str())
        );
        assert_eq!(
            db.load_settings().unwrap().everything_path.as_deref(),
            Some(exe_str.as_str())
        );
        assert_eq!(ui.everything_status, EverythingStatus::Starting(exe));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_add_shortcut_returns_chinese_errors_for_duplicate_and_invalid() {
        let db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        assert_eq!(
            apply_add_shortcut(&db, &mut ui, "App", r"C:\app.exe", ShortcutKind::App),
            Ok("已添加")
        );

        let dup = apply_add_shortcut(&db, &mut ui, "App2", r"c:\APP.exe", ShortcutKind::App);
        assert_eq!(dup, Err("该快捷方式已存在"));

        let invalid = apply_add_shortcut(&db, &mut ui, "   ", r"C:\b.exe", ShortcutKind::App);
        assert_eq!(invalid, Err("输入内容无效，请检查名称和路径"));
    }

    #[test]
    fn toggle_pin_and_remove_surface_db_errors_without_false_success() {
        let db = Database::open_in_memory().unwrap();
        let mut ui = UiState::new(AppSettings::default());

        // Simulated DB error when pinning.
        let mut reloaded = false;
        let pin_err = apply_toggle_pin_result_with(
            &mut ui,
            r"C:\app.exe",
            || unreachable!("should attempt add when not pinned"),
            || Err(launcher::db::DbError::Sqlite(rusqlite::Error::InvalidQuery)),
            |_| reloaded = true,
        );
        assert_eq!(pin_err, Some("保存数据失败，请稍后重试"));
        assert!(reloaded);

        // Pin successfully, then simulate DB error when unpinning.
        apply_add_shortcut(&db, &mut ui, "App", r"C:\app.exe", ShortcutKind::App).unwrap();
        let mut reloaded = false;
        let unpin_err = apply_toggle_pin_result_with(
            &mut ui,
            r"C:\app.exe",
            || Err(launcher::db::DbError::Sqlite(rusqlite::Error::InvalidQuery)),
            || unreachable!("should attempt delete when pinned"),
            |_| reloaded = true,
        );
        assert_eq!(unpin_err, Some("保存数据失败，请稍后重试"));
        assert!(reloaded);

        // Simulated DB error in RemoveShortcutByTarget.
        let mut reloaded = false;
        let remove_err = apply_remove_shortcut_by_target_with(
            &mut ui,
            || Err(launcher::db::DbError::Sqlite(rusqlite::Error::InvalidQuery)),
            |_| reloaded = true,
        );
        assert_eq!(remove_err, "保存数据失败，请稍后重试");
        assert!(reloaded);

        // Missing target reports not-found Chinese message instead of false success.
        let missing = apply_remove_shortcut_by_target(&db, &mut ui, r"C:\missing.exe");
        assert_eq!(missing, "快捷方式不存在或已被移除");
    }

    #[test]
    fn plan_shell_action_outcome_hides_on_success_and_toasts_on_failure() {
        assert_eq!(
            plan_shell_action_outcome(true, "无法打开文件属性"),
            ShellActionOutcome::HideWindow
        );
        assert_eq!(
            plan_shell_action_outcome(false, "无法打开文件属性"),
            ShellActionOutcome::ShowToast("无法打开文件属性")
        );
    }

    #[test]
    fn action_allowed_for_target_blocks_file_actions_for_non_file_targets() {
        let file_only = [
            ActionItem::OpenWith,
            ActionItem::RunAsAdmin,
            ActionItem::Reveal,
            ActionItem::Copy,
            ActionItem::Cut,
            ActionItem::Properties,
        ];
        let non_files = [
            (ShortcutKind::Url, "https://github.com"),
            (
                ShortcutKind::App,
                r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            ),
            (ShortcutKind::App, "sys:shutdown"),
            (ShortcutKind::App, "calc:42"),
            (ShortcutKind::App, "cmd:ipconfig"),
            (ShortcutKind::App, "ms-settings:display"),
        ];

        for action in file_only {
            assert!(action_allowed_for_target(
                action,
                ShortcutKind::File,
                r"C:\Notes.txt"
            ));
            assert!(action_allowed_for_target(
                action,
                ShortcutKind::Folder,
                r"C:\Users\Demo"
            ));
            for (kind, target) in non_files {
                assert!(!action_allowed_for_target(action, kind, target));
            }
        }

        for (kind, target) in non_files {
            assert!(action_allowed_for_target(ActionItem::Open, kind, target));
            assert!(action_allowed_for_target(
                ActionItem::CopyPath,
                kind,
                target
            ));
        }
    }

    #[test]
    fn app_scan_source_command_helpers_update_db_and_ui_state() {
        let mut db = Database::open_in_memory().unwrap();
        let mut ui = UiState::default();

        // Toggle built-in PATH source on and persist to DB.
        assert!(!ui.settings.scan_path_env);
        let msg =
            apply_toggle_builtin_app_source(&mut db, &mut ui, BuiltinAppSource::PathEnv).unwrap();
        assert_eq!(msg, "已启用，正在重新扫描");
        assert!(ui.settings.scan_path_env);
        assert!(db.load_settings().unwrap().scan_path_env);

        // Toggle built-in Start Menu off.
        let msg =
            apply_toggle_builtin_app_source(&mut db, &mut ui, BuiltinAppSource::StartMenu).unwrap();
        assert_eq!(msg, "已停用，正在重新扫描");
        assert!(!ui.settings.scan_start_menu);

        // Add a valid custom folder.
        let dir =
            std::env::temp_dir().join(format!("rs_launcher_cmd_app_src_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dir_str = dir.to_string_lossy().to_string();

        let add_msg = apply_add_app_scan_source(&db, &mut ui, &dir_str).unwrap();
        assert_eq!(add_msg, "已添加文件夹，正在重新扫描");
        assert_eq!(ui.app_scan_sources.len(), 1);
        assert_eq!(ui.app_source_sel, BuiltinAppSource::COUNT);
        assert!(ui.app_sources_error.is_none());

        // Duplicate folder is rejected with localized Chinese error.
        let dup_err = apply_add_app_scan_source(&db, &mut ui, &dir_str).unwrap_err();
        assert_eq!(dup_err, "该文件夹已在索引源列表中");
        assert_eq!(ui.app_sources_error.as_deref(), Some(dup_err.as_str()));

        // Toggle custom folder disabled then remove it.
        let id = ui.app_scan_sources[0].id;
        let toggle_msg = apply_toggle_app_scan_source(&db, &mut ui, id, false).unwrap();
        assert_eq!(toggle_msg, "已停用，正在重新扫描");
        assert!(!ui.app_scan_sources[0].enabled);

        let rm_msg = apply_remove_app_scan_source(&db, &mut ui, id).unwrap();
        assert_eq!(rm_msg, "已删除，正在重新扫描");
        assert!(ui.app_scan_sources.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
