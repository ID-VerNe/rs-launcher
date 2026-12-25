#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]

mod app;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use launcher::db::{self, Database};
use launcher::icon_cache;
use launcher::model::{FileMeta, SearchResult, ShortcutKind};
use launcher::search;
use launcher::theme;
use launcher::ui_paint::{self, Fonts, PaintCtx};
use launcher::ui_state::{self, AddTab, GridHit, Key, UiCommand, UiState, ViewMode};
use launcher::win_shell;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::Graphics::GdiPlus::{GdiplusShutdown, GdiplusStartup, GdiplusStartupInput};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ── Window messages, timers, and IDs ─────────────────────────────────────────────────────────────

pub(crate) const WM_TRAY: u32 = WM_APP + 1;
pub(crate) const WM_SEARCH_DONE: u32 = WM_APP + 2;
pub(crate) const WM_APPS_DONE: u32 = WM_APP + 3;
pub(crate) const WM_META_DONE: u32 = WM_APP + 4;
pub(crate) const WM_ICON_DONE: u32 = WM_APP + 5;
pub(crate) const WM_TOGGLE_SHOW: u32 = WM_APP + 6;
pub(crate) const WM_EV_STATUS: u32 = WM_APP + 7;
pub(crate) const WM_SHOW_EXISTING: u32 = WM_APP + 8;
pub(crate) const WM_UPDATE_STATUS: u32 = WM_APP + 9;
pub(crate) const WM_LAUNCH_DONE: u32 = WM_APP + 10;
pub(crate) const WM_DROP_DONE: u32 = WM_APP + 11;

const VK_PROCESSKEY: u16 = 0xE5;

pub(crate) const HOTKEY_ALT_SPACE_ID: i32 = 1;

pub(crate) const TIMER_SEARCH: usize = 1;
const TIMER_CARET: usize = 2;
const TIMER_TOAST: usize = 3;

pub(crate) const APP_NAME: &str = "rs-launcher";
pub(crate) static SEARCH_SEQ: AtomicU64 = AtomicU64::new(0);

const ICON_WORKER_THREADS: usize = 3;
const ICON_JOB_QUEUE_CAPACITY: usize = 128;

#[derive(Debug, PartialEq, Eq)]
struct IconJob {
    hwnd: isize,
    cache_dir: PathBuf,
    target: String,
    key: String,
    large: bool,
    is_http: bool,
    icon_gen: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum EnqueueOutcome {
    Enqueued,
    Deduplicated,
    EvictedOldest(IconJob),
}

/// Bounded FIFO queue for icon extraction jobs with `(key, large)` deduplication.
struct IconJobQueue {
    queue: VecDeque<IconJob>,
    capacity: usize,
}

impl IconJobQueue {
    fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            queue: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.queue.len()
    }

    fn push(&mut self, job: IconJob) -> EnqueueOutcome {
        if let Some(existing) = self
            .queue
            .iter_mut()
            .find(|e| e.key == job.key && e.large == job.large)
        {
            *existing = job;
            return EnqueueOutcome::Deduplicated;
        }
        if self.queue.len() >= self.capacity {
            let evicted = self.queue.pop_front();
            self.queue.push_back(job);
            if let Some(old) = evicted {
                return EnqueueOutcome::EvictedOldest(old);
            }
        } else {
            self.queue.push_back(job);
        }
        EnqueueOutcome::Enqueued
    }

    fn pop(&mut self) -> Option<IconJob> {
        self.queue.pop_front()
    }
}

fn clear_evicted_pending_icon(
    pending_icons: &mut HashMap<(String, bool), u64>,
    evicted: &IconJob,
) {
    let k = (evicted.key.clone(), evicted.large);
    if pending_icons.get(&k) == Some(&evicted.icon_gen) {
        pending_icons.remove(&k);
    }
}

fn icon_worker_pool() -> &'static Arc<(Mutex<IconJobQueue>, Condvar)> {
    static POOL: OnceLock<Arc<(Mutex<IconJobQueue>, Condvar)>> = OnceLock::new();
    POOL.get_or_init(|| {
        let shared = Arc::new((
            Mutex::new(IconJobQueue::new(ICON_JOB_QUEUE_CAPACITY)),
            Condvar::new(),
        ));
        for _ in 0..ICON_WORKER_THREADS {
            let bg = Arc::clone(&shared);
            std::thread::spawn(move || loop {
                let job = {
                    let (lock, cv) = &*bg;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while guard.is_empty() {
                        guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    guard.pop()
                };
                let Some(job) = job else { continue };
                let hicon = if job.is_http {
                    icon_cache::load_hicon(&job.cache_dir, &job.key, false)
                        .or_else(|| {
                            launcher::favicon::load_or_fetch_favicon(&job.cache_dir, &job.target)
                        })
                        .unwrap_or(0)
                } else {
                    icon_cache::load_hicon(&job.cache_dir, &job.target, job.large).unwrap_or_else(
                        || {
                            let extracted =
                                win_shell::extract_icon_hicon(&job.target, job.large).unwrap_or(0);
                            if extracted != 0 {
                                icon_cache::save_hicon(
                                    &job.cache_dir,
                                    &job.target,
                                    job.large,
                                    extracted,
                                );
                            }
                            extracted
                        },
                    )
                };
                let ok = unsafe {
                    app::win_util::post_boxed(
                        job.hwnd as HWND,
                        WM_ICON_DONE,
                        (job.key, job.large, hicon, job.icon_gen),
                    )
                };
                if !ok && hicon != 0 {
                    win_shell::destroy_hicon(hicon);
                }
            });
        }
        shared
    })
}

fn enqueue_icon_job(job: IconJob) -> Option<IconJob> {
    let pool = icon_worker_pool();
    let (lock, cv) = &**pool;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let outcome = guard.push(job);
    cv.notify_one();
    match outcome {
        EnqueueOutcome::EvictedOldest(evicted) => Some(evicted),
        EnqueueOutcome::Enqueued | EnqueueOutcome::Deduplicated => None,
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub(crate) struct App {
    pub hwnd: HWND,
    pub db: Database,
    pub ui: UiState,
    pub scale: f32,
    pub fonts: Fonts,
    pub icons_large: HashMap<String, isize>,
    pub icons_small: HashMap<String, isize>,
    pub pending_icons: HashMap<(String, bool), u64>,
    pub icon_gen: u64,
    pub ime_composing: bool,
    pub pending_surrogate: Option<u16>,
    pub visible: bool,
    pub shown_at: Option<Instant>,
    pub busy_dialog: bool,
    pub drag_grid: Option<(usize, i32, i32, bool)>,
    pub hook: HHOOK,
    pub gdiplus_token: usize,
}

impl App {
    pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        APP.with(|cell| cell.borrow_mut().as_mut().map(f))
    }

    pub fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    pub fn to_logical(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (x as f32 / self.scale).round() as i32,
            (y as f32 / self.scale).round() as i32,
        )
    }

    pub fn reload_shortcuts(&mut self) {
        if let Ok(list) = self.db.list_shortcuts() {
            self.ui.set_shortcuts(list);
        }
    }

    pub fn reload_shortcuts_preserving_id(&mut self, selected_id: Option<i64>) {
        if let Ok(list) = self.db.list_shortcuts() {
            self.ui.reload_shortcuts_preserving_id(list, selected_id);
        }
    }

    /// Updates `scale` and rebuilds fonts if the effective DPI scale changed meaningfully.
    pub fn apply_dpi_scale(&mut self, new_scale: f32) -> bool {
        let clamped = new_scale.max(1.0);
        if (self.scale - clamped).abs() < 0.01 {
            return false;
        }
        self.scale = clamped;
        unsafe {
            ui_paint::destroy_fonts(&mut self.fonts);
            self.fonts = ui_paint::create_fonts(clamped);
        }
        true
    }

    pub fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.show_toast_for(msg, 1800);
    }

    /// Toast with a custom lifetime. Updater news uses 3000 ms because its version strings
    /// (yyyy.MMdd.HHmmss tags) are longer than the glanceable one-liners other toasts carry.
    pub fn show_toast_for(&mut self, msg: impl Into<String>, ms: u32) {
        self.ui.status_toast = Some(msg.into());
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST, ms, None);
        }
        self.invalidate();
    }

    pub fn request_icon(&mut self, target: &str, large: bool) {
        if target.starts_with("ms-settings:")
            || target.starts_with("calc:")
            || target.starts_with("cmd:")
        {
            return;
        }
        let lower = target.to_ascii_lowercase();
        let is_http = lower.starts_with("http://") || lower.starts_with("https://");
        if is_http {
            let Some(key) = launcher::favicon::favicon_cache_target(target) else {
                return;
            };
            let cache = if large { &mut self.icons_large } else { &mut self.icons_small };
            if cache.contains_key(&key) {
                return;
            }
            // Fast-path: embedded real PNG favicons for Google / Baidu / Translate / GitHub.
            if let Some(bytes) = launcher::favicon::builtin_favicon_bytes(target) {
                if let Some(hicon) = launcher::favicon::decode_bytes_to_hicon(bytes) {
                    cache.insert(key, hicon);
                    return;
                }
            }
            if self.pending_icons.contains_key(&(key.clone(), large)) {
                return;
            }
            self.icon_gen = self.icon_gen.wrapping_add(1);
            let icon_gen = self.icon_gen;
            self.pending_icons.insert((key.clone(), large), icon_gen);
            if let Some(evicted) = enqueue_icon_job(IconJob {
                hwnd: self.hwnd as isize,
                cache_dir: icon_cache::default_cache_dir(),
                target: target.to_string(),
                key,
                large,
                is_http: true,
                icon_gen,
            }) {
                clear_evicted_pending_icon(&mut self.pending_icons, &evicted);
            }
            return;
        }
        let key = launcher::model::normalize_target_key(target);
        let cache = if large { &mut self.icons_large } else { &mut self.icons_small };
        if cache.contains_key(&key) {
            return;
        }
        if self.pending_icons.contains_key(&(key.clone(), large)) {
            return;
        }
        self.icon_gen = self.icon_gen.wrapping_add(1);
        let icon_gen = self.icon_gen;
        self.pending_icons.insert((key.clone(), large), icon_gen);
        if let Some(evicted) = enqueue_icon_job(IconJob {
            hwnd: self.hwnd as isize,
            cache_dir: icon_cache::default_cache_dir(),
            target: target.to_string(),
            key,
            large,
            is_http: false,
            icon_gen,
        }) {
            clear_evicted_pending_icon(&mut self.pending_icons, &evicted);
        }
    }

    pub fn ensure_visible_icons(&mut self) {
        let targets: Vec<(String, bool)> = match self.ui.view {
            ViewMode::Grid => self
                .ui
                .shortcuts
                .iter()
                .map(|s| {
                    (
                        s.icon_path
                            .as_deref()
                            .filter(|p| !p.trim().is_empty())
                            .unwrap_or(&s.target)
                            .to_string(),
                        true,
                    )
                })
                .collect(),
            ViewMode::SearchList => self
                .ui
                .results
                .iter()
                .skip(self.ui.list_scroll)
                .take(self.ui.list_visible_rows())
                .map(|r| (r.target.clone(), false))
                .collect(),
            ViewMode::ActionPanel => self
                .ui
                .action_target
                .iter()
                .map(|r| {
                    let src = self
                        .ui
                        .shortcuts
                        .iter()
                        .find(|s| {
                            launcher::model::normalize_target_key(&s.target)
                                == launcher::model::normalize_target_key(&r.target)
                        })
                        .and_then(|s| s.icon_path.as_deref())
                        .filter(|p| !p.trim().is_empty())
                        .unwrap_or(&r.target);
                    (src.to_string(), true)
                })
                .collect(),
            ViewMode::AddView(AddTab::Software) => self
                .ui
                .installed_apps
                .iter()
                .skip(self.ui.add_sw_scroll_row * self.ui.grid_cols())
                .take(self.ui.add_sw_visible_rows() * self.ui.grid_cols())
                .map(|a| (a.target.clone(), true))
                .collect(),
            _ => Vec::new(),
        };
        for (target, large) in targets {
            self.request_icon(&target, large);
        }
    }

    fn cleanup_resources(&mut self) {
        unsafe {
            app::tray_menu::remove_tray_icon(self.hwnd);
            UnregisterHotKey(self.hwnd, HOTKEY_ALT_SPACE_ID);
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
            }
            ui_paint::destroy_fonts(&mut self.fonts);
            for (_, h) in self.icons_large.drain().chain(self.icons_small.drain()) {
                if h != 0 {
                    win_shell::destroy_hicon(h);
                }
            }
            if self.gdiplus_token != 0 {
                GdiplusShutdown(self.gdiplus_token);
                self.gdiplus_token = 0;
            }
        }
    }
}

// ── Entry point ──────────────────────────────────────────────────────────────────────────────────

fn main() {
    unsafe {
        let cls_name = win_shell::to_wide("rs_launcher_wnd");
        let wnd_title = win_shell::to_wide("rs-launcher");
        let mutex_name = win_shell::to_wide("Local\\rs-launcher-single-instance");
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            let existing = FindWindowW(cls_name.as_ptr(), wnd_title.as_ptr());
            if !existing.is_null() {
                PostMessageW(existing, WM_SHOW_EXISTING, 0, 0);
            }
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        // PerMonitorV2 DPI awareness is declared in app.manifest.
        let scale = app::win_util::cursor_monitor_scale();

        let mut gdiplus_token: usize = 0;
        let mut gdiplus_input: GdiplusStartupInput = zeroed();
        gdiplus_input.GdiplusVersion = 1;
        GdiplusStartup(&mut gdiplus_token, &gdiplus_input, null_mut());

        db::migrate_legacy_data_dir_if_needed();
        let db = match Database::open(db::default_db_path()) {
            Ok(d) => d,
            Err(_) => match Database::open_in_memory() {
                Ok(d) => d,
                Err(_) => {
                    GdiplusShutdown(gdiplus_token);
                    CloseHandle(mutex);
                    return;
                }
            },
        };
        let mut settings = db.load_settings().unwrap_or_default();
        settings.autostart = win_shell::is_autostart_enabled(APP_NAME);

        let mut ui = UiState::new(settings);
        ui.everything_status = if search::is_everything_running() {
            launcher::everything_mgr::EverythingStatus::Running
        } else {
            launcher::everything_mgr::EverythingStatus::Starting(std::path::PathBuf::new())
        };
        ui.is_admin = launcher::everything_mgr::is_process_elevated();
        if let Ok(list) = db.list_shortcuts() {
            ui.set_shortcuts(list);
        }
        ui.set_recent_searches(db.recent_searches(ui_state::RECENT_MAX).unwrap_or_default());

        let hi = GetModuleHandleW(null());
        let cls = cls_name;
        let app_icon = app::win_util::load_app_icon();
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hi,
            hIcon: app_icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        });

        let (lw, lh) = ui.window_size();
        let win_w = (lw as f32 * scale).round() as i32;
        let win_h = (lh as f32 * scale).round() as i32;
        let (sx, sy, win_w, win_h) = app::win_util::center_window_pos_clamped(win_w, win_h);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            cls.as_ptr(),
            win_shell::to_wide("rs-launcher").as_ptr(),
            WS_POPUP,
            sx,
            sy,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hi,
            null(),
        );
        if hwnd.is_null() {
            GdiplusShutdown(gdiplus_token);
            CloseHandle(mutex);
            return;
        }

        app::win_util::apply_rounded_window(
            hwnd,
            win_w,
            win_h,
            (ui_state::WIN_RADIUS as f32 * scale).round() as i32,
        );
        DragAcceptFiles(hwnd, 1);
        app::tray_menu::add_tray_icon(hwnd);

        let fonts = ui_paint::create_fonts(scale);

        APP.with(|cell| {
            *cell.borrow_mut() = Some(App {
                hwnd,
                db,
                ui,
                scale,
                fonts,
                icons_large: HashMap::new(),
                icons_small: HashMap::new(),
                pending_icons: HashMap::new(),
                icon_gen: 0,
                ime_composing: false,
                pending_surrogate: None,
                visible: false,
                shown_at: None,
                busy_dialog: false,
                drag_grid: None,
                hook: null_mut(),
                gdiplus_token,
            });
        });

        show_window_at_grid(hwnd);
        // Apply hotkey after show_window_at_grid so any RegisterHotKey conflict toast is not
        // cleared by ui.reset_for_show().
        app::hotkey::apply_hotkey_setting(hwnd);
        app::commands::spawn_everything_bootstrap(hwnd);
        // Pre-scan installed apps once at startup so keystroke searches never block on disk walks.
        app::commands::spawn_apps_scan(hwnd);
        app::commands::spawn_update_check(hwnd, false);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        App::with(|app| app.cleanup_resources());
        CloseHandle(mutex);
    }
}

// ── Window visibility helpers ────────────────────────────────────────────────────────────────────

pub(crate) unsafe fn sync_window_size(hwnd: HWND) {
    let mon_scale = app::win_util::window_monitor_scale(hwnd);
    let Some((w, h, r)) = App::with(|app| {
        app.apply_dpi_scale(mon_scale);
        let (lw, lh) = app.ui.window_size();
        (app.px(lw), app.px(lh), app.px(ui_state::WIN_RADIUS))
    }) else {
        return;
    };
    let (sx, sy, cw, ch) = app::win_util::center_window_pos_clamped(w, h);
    let mut rc: RECT = zeroed();
    if GetWindowRect(hwnd, &mut rc) != 0 && (rc.right - rc.left) == cw && (rc.bottom - rc.top) == ch
    {
        return;
    }
    SetWindowPos(hwnd, HWND_TOPMOST, sx, sy, cw, ch, SWP_NOACTIVATE);
    app::win_util::apply_rounded_window(hwnd, cw, ch, r);
}

pub(crate) unsafe fn show_window_at_grid(hwnd: HWND) {
    let mon_scale = app::win_util::cursor_monitor_scale();
    let (w, h, r) = App::with(|app| {
        app.apply_dpi_scale(mon_scale);
        app.ui.reset_for_show();
        app.ui.sync_everything_running(search::is_everything_running());
        app.reload_shortcuts();
        app.ui.set_recent_searches(
            app.db
                .recent_searches(ui_state::RECENT_MAX)
                .unwrap_or_default(),
        );
        app.ensure_visible_icons();
        app.visible = true;
        app.shown_at = Some(Instant::now());
        let (lw, lh) = app.ui.window_size();
        (app.px(lw), app.px(lh), app.px(ui_state::WIN_RADIUS))
    })
    .unwrap_or((ui_state::WIN_W, ui_state::WIN_H, ui_state::WIN_RADIUS));
    // Reopening starts a fresh query session: drop any pending debounce and invalidate
    // in-flight search jobs so their replies cannot land on the reset Grid view.
    SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
    KillTimer(hwnd, TIMER_SEARCH);
    let (sx, sy, cw, ch) = app::win_util::center_window_pos_clamped(w, h);
    SetWindowPos(hwnd, HWND_TOPMOST, sx, sy, cw, ch, SWP_SHOWWINDOW);
    app::win_util::apply_rounded_window(hwnd, cw, ch, r);
    ShowWindow(hwnd, SW_SHOW);
    BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
    SetTimer(hwnd, TIMER_CARET, 530, None);
    InvalidateRect(hwnd, null(), 0);
}

pub(crate) unsafe fn hide_window(hwnd: HWND) {
    App::with(|app| {
        app.visible = false;
        app.shown_at = None;
    });
    KillTimer(hwnd, TIMER_CARET);
    ShowWindow(hwnd, SW_HIDE);
}

pub(crate) unsafe fn toggle_window(hwnd: HWND) {
    if App::with(|app| app.visible).unwrap_or(false) {
        hide_window(hwnd);
    } else {
        show_window_at_grid(hwnd);
    }
}

// ── Message handlers ─────────────────────────────────────────────────────────────────────────────

fn active_input_edit_mut(
    ui: &mut UiState,
) -> Option<(&mut String, &mut ui_state::TextEdit, bool, usize)> {
    match ui.view {
        ViewMode::Grid | ViewMode::SearchList => {
            Some((&mut ui.query, &mut ui.query_edit, true, 120))
        }
        ViewMode::AddView(AddTab::Url) => match ui.url_focus {
            ui_state::UrlField::Title => {
                Some((&mut ui.url_title, &mut ui.url_title_edit, false, 80))
            }
            ui_state::UrlField::Url => {
                ui.url_error = None;
                Some((&mut ui.url_value, &mut ui.url_value_edit, false, 300))
            }
        },
        _ => None,
    }
}

fn sync_search_after_edit(ui: &mut UiState, is_search: bool) -> UiCommand {
    if !is_search {
        return UiCommand::None;
    }
    let q = ui.query.clone();
    if q.is_empty() {
        ui.view = ViewMode::Grid;
        ui.results.clear();
        ui.list_sel = 0;
        ui.list_scroll = 0;
    } else {
        ui.view = ViewMode::SearchList;
    }
    UiCommand::QueryChanged(q)
}

unsafe fn on_key_down(hwnd: HWND, vk: u16) {
    // Guard against IME mistouch: while composing (or when Windows reports VK_PROCESSKEY),
    // do not dispatch Enter/Esc/Backspace/arrows or Ctrl shortcuts to UiState.
    if vk == VK_PROCESSKEY || App::with(|app| app.ime_composing).unwrap_or(false) {
        return;
    }
    let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
    let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;

    if ctrl {
        match vk {
            x if x == b'A' as u16 => {
                App::with(|app| {
                    if let Some((s, edit, _, _)) = active_input_edit_mut(&mut app.ui) {
                        edit.select_all(s.chars().count());
                        app.ui.caret_visible = true;
                        app.invalidate();
                    }
                });
                return;
            }
            x if x == b'C' as u16 => {
                let text = App::with(|app| {
                    let (s, edit, _, _) = active_input_edit_mut(&mut app.ui)?;
                    let picked = edit.selected_text(s).unwrap_or(s.as_str());
                    (!picked.is_empty()).then(|| picked.to_string())
                })
                .flatten();
                if let Some(t) = text {
                    if !win_shell::copy_text_to_clipboard(hwnd as isize, &t) {
                        App::with(|app| app.show_toast("复制到剪贴板失败"));
                    }
                }
                return;
            }
            x if x == b'X' as u16 => {
                let picked = App::with(|app| {
                    let (s, edit, _, _) = active_input_edit_mut(&mut app.ui)?;
                    if s.is_empty() {
                        return None;
                    }
                    let text = edit.selected_text(s).unwrap_or(s.as_str());
                    (!text.is_empty()).then(|| text.to_string())
                })
                .flatten();
                if let Some(t) = picked {
                    if !win_shell::copy_text_to_clipboard(hwnd as isize, &t) {
                        App::with(|app| app.show_toast("剪切到剪贴板失败"));
                        return;
                    }
                    let cmd = App::with(|app| {
                        let (s, edit, is_search, _) = active_input_edit_mut(&mut app.ui)?;
                        if edit.selected_text(s).is_some() {
                            edit.delete_selection(s);
                        } else {
                            s.clear();
                            *edit = ui_state::TextEdit::new();
                        }
                        let cmd = sync_search_after_edit(&mut app.ui, is_search);
                        app.ui.caret_visible = true;
                        app.invalidate();
                        Some(cmd)
                    })
                    .flatten();
                    if let Some(cmd) = cmd {
                        app::commands::handle_command(hwnd, cmd);
                        sync_window_size(hwnd);
                    }
                }
                return;
            }
            x if x == b'V' as u16 => {
                if let Some(text) = win_shell::read_text_from_clipboard(hwnd as isize) {
                    if let Some(cmd) = App::with(|app| {
                        let Some((s, edit, is_search, max_chars)) =
                            active_input_edit_mut(&mut app.ui)
                        else {
                            return UiCommand::None;
                        };
                        edit.insert_str(s, &text, max_chars);
                        let c = sync_search_after_edit(&mut app.ui, is_search);
                        app.ui.caret_visible = true;
                        app.ensure_visible_icons();
                        app.invalidate();
                        c
                    }) {
                        if cmd != UiCommand::None {
                            app::commands::handle_command(hwnd, cmd);
                            sync_window_size(hwnd);
                        }
                    }
                }
                return;
            }
            VK_LEFT | VK_RIGHT => {
                App::with(|app| {
                    if let Some((s, edit, _, _)) = active_input_edit_mut(&mut app.ui) {
                        if vk == VK_LEFT {
                            edit.move_word_left(s, shift);
                        } else {
                            edit.move_word_right(s, shift);
                        }
                        app.ui.caret_visible = true;
                        app.invalidate();
                    }
                });
                return;
            }
            VK_BACK => {
                if let Some(cmd) = App::with(|app| {
                    let Some((s, edit, is_search, _)) = active_input_edit_mut(&mut app.ui) else {
                        return UiCommand::None;
                    };
                    if edit.delete_prev_word(s) {
                        let c = sync_search_after_edit(&mut app.ui, is_search);
                        app.ui.caret_visible = true;
                        app.invalidate();
                        c
                    } else {
                        UiCommand::None
                    }
                }) {
                    if cmd != UiCommand::None {
                        app::commands::handle_command(hwnd, cmd);
                        sync_window_size(hwnd);
                    }
                }
                return;
            }
            _ => {}
        }
    }

    // Caret / selection navigation inside AddView(Url) and SearchList.
    // In SearchList:
    // - VK_LEFT always edits the caret / selection.
    // - VK_RIGHT edits when Shift is held OR caret is before the end of the query;
    //   at the end without Shift it is a no-op (Tab is the only ActionPanel trigger).
    // - Shift+Home/End extend selection; bare Home/End fall through to jump list start/end.
    if matches!(vk, VK_LEFT | VK_RIGHT | VK_HOME | VK_END)
        && App::with(|app| match app.ui.view {
            ViewMode::AddView(AddTab::Url) => true,
            ViewMode::SearchList => match vk {
                VK_LEFT => true,
                VK_RIGHT => shift || app.ui.query_edit.cursor < app.ui.query.chars().count(),
                VK_HOME | VK_END => shift,
                _ => false,
            },
            _ => false,
        })
        .unwrap_or(false)
    {
        App::with(|app| {
            if let Some((s, edit, _, _)) = active_input_edit_mut(&mut app.ui) {
                match vk {
                    VK_LEFT => edit.move_left(s, shift),
                    VK_RIGHT => edit.move_right(s, shift),
                    VK_HOME => edit.move_home(shift),
                    VK_END => edit.move_end(s, shift),
                    _ => {}
                }
                app.ui.caret_visible = true;
                app.invalidate();
            }
        });
        app::win_util::update_ime_position(hwnd);
        return;
    }

    // Delete forward (or delete active selection).
    if vk == VK_DELETE {
        if let Some(cmd) = App::with(|app| {
            let Some((s, edit, is_search, _)) = active_input_edit_mut(&mut app.ui) else {
                return UiCommand::None;
            };
            if edit.delete_forward(s) {
                let c = sync_search_after_edit(&mut app.ui, is_search);
                app.ui.caret_visible = true;
                app.invalidate();
                c
            } else {
                UiCommand::None
            }
        }) {
            if cmd != UiCommand::None {
                app::commands::handle_command(hwnd, cmd);
                sync_window_size(hwnd);
            }
        }
        return;
    }
    let key = match vk {
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_RETURN => Key::Enter,
        VK_TAB => Key::Tab,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        _ => return,
    };
    if ctrl && vk == VK_RETURN {
        // Ctrl+Enter reveals the selected result in Explorer. Only real filesystem targets can be
        // revealed; for virtual/URL rows the shortcut is swallowed instead of launching.
        if App::with(|app| app.ui.view == ViewMode::SearchList).unwrap_or(false) {
            let target = App::with(|app| {
                app.ui
                    .results
                    .get(app.ui.list_sel)
                    .filter(|r| ui_state::result_can_reveal(r))
                    .map(|r| r.target.clone())
            })
            .flatten();
            if let Some(target) = target {
                app::commands::spawn_reveal_target(hwnd, target);
            }
            return;
        }
    }
    if let Some(cmd) = App::with(|app| {
        let c = app.ui.handle_key(key);
        app.ensure_visible_icons();
        app.invalidate();
        c
    }) {
        app::commands::handle_command(hwnd, cmd);
        sync_window_size(hwnd);
    }
    app::win_util::update_ime_position(hwnd);
}

fn decode_wm_char(pending_surrogate: &mut Option<u16>, unit: u16) -> Option<char> {
    if (0xD800..0xDC00).contains(&unit) {
        *pending_surrogate = Some(unit);
        return None;
    }
    let hi = pending_surrogate.take();
    let decoded = if (0xDC00..0xE000).contains(&unit) {
        let hi = hi?;
        char::decode_utf16([hi, unit]).next()?.ok()
    } else {
        char::from_u32(unit as u32)
    };
    decoded.filter(|c| !c.is_control())
}

#[derive(Debug, PartialEq, Eq)]
struct GridDropPlan {
    updates: Vec<(i64, i64, i64)>,
    swapped: bool,
}

/// Computes the position updates when dragging shortcut index `src` onto `(dst_r, dst_c)`.
/// Returns `None` if `src` is missing or dropped onto its own cell.
/// Each entry in `updates` is `(shortcut_id, new_col, new_row)`.
fn compute_grid_drop_updates(
    shortcuts: &[launcher::model::Shortcut],
    positions: &[(usize, usize, usize)],
    src: usize,
    dst: (usize, usize),
) -> Option<GridDropPlan> {
    let (dst_r, dst_c) = dst;
    let &(_, src_r, src_c) = positions.iter().find(|&&(i, _, _)| i == src)?;
    if (dst_r, dst_c) == (src_r, src_c) {
        return None;
    }
    let occupant = positions
        .iter()
        .find(|&&(i, r, c)| i != src && r == dst_r && c == dst_c)
        .map(|&(i, _, _)| i);
    let updates: Vec<(i64, i64, i64)> = positions
        .iter()
        .map(|&(i, r, c)| {
            let (nr, nc) = if i == src {
                (dst_r, dst_c)
            } else if Some(i) == occupant {
                (src_r, src_c)
            } else {
                (r, c)
            };
            (shortcuts[i].id, nc as i64, nr as i64)
        })
        .collect();
    Some(GridDropPlan {
        updates,
        swapped: occupant.is_some(),
    })
}

fn classify_dropped_path(path: &str, is_dir: bool) -> ShortcutKind {
    if is_dir {
        ShortcutKind::Folder
    } else {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".exe") || lower.ends_with(".lnk") {
            ShortcutKind::App
        } else {
            ShortcutKind::File
        }
    }
}

/// Applies `WM_UPDATE_STATUS` if `seq == current_seq`.
/// Returns `None` when stale, or `Some(toast)` when applied.
fn apply_update_status(
    ui: &mut UiState,
    seq: u64,
    current_seq: u64,
    status: launcher::updater::UpdateStatus,
    manual: bool,
) -> Option<Option<String>> {
    if seq != current_seq {
        return None;
    }
    // Deliberate policy: automatic checks toast only actionable news
    // (Available/Ready, per 「有更新就给一个显示」); manual checks also confirm
    // UpToDate and surface errors. The persistent 「新版本」 grid footer chip
    // (draw_footer, gated by UiState::update_pending) keeps a pending update
    // visible even when this toast is missed or the window was hidden.
    let toast = match &status {
        launcher::updater::UpdateStatus::Available(info) => Some(format!(
            "发现新版本 v{}，可在设置中更新",
            info.version
        )),
        launcher::updater::UpdateStatus::UpToDate if manual => Some("已是最新版本".to_string()),
        launcher::updater::UpdateStatus::Ready { info, .. } => Some(format!(
            "v{} 已下载校验，可在设置中重启安装",
            info.version
        )),
        launcher::updater::UpdateStatus::Failed(msg) if manual => {
            Some(format!("更新失败：{msg}"))
        }
        _ => None,
    };
    ui.update_status = status;
    Some(toast)
}

/// Applies `WM_SEARCH_DONE` if `seq == current_seq`.
/// Returns `None` when stale, or `Some(toast)` when applied.
fn apply_search_done(
    ui: &mut UiState,
    seq: u64,
    current_seq: u64,
    hits: Vec<SearchResult>,
    ev_running: bool,
    ev_timed_out: bool,
) -> Option<Option<&'static str>> {
    if seq != current_seq {
        return None;
    }
    ui.sync_everything_running(ev_running);
    ui.refresh_results(hits);
    Some(if ev_timed_out {
        Some("Everything 响应超时，仅显示本地结果")
    } else {
        None
    })
}

#[derive(Debug, PartialEq, Eq)]
enum LaunchDoneOutcome {
    HideWindow,
    ShowToast(&'static str),
}

fn apply_launch_done(
    db: &Database,
    query: &str,
    ok: bool,
    shortcut_id: Option<i64>,
    record_search: bool,
    is_reveal: bool,
) -> LaunchDoneOutcome {
    if ok {
        if let Some(id) = shortcut_id {
            let _ = db.increment_usage(id);
        }
        if record_search && !query.trim().is_empty() {
            let _ = db.record_search(query);
        }
        LaunchDoneOutcome::HideWindow
    } else {
        LaunchDoneOutcome::ShowToast(if is_reveal {
            "目标路径不存在，无法打开所在位置"
        } else {
            "无法打开目标，路径可能已失效"
        })
    }
}

fn apply_meta_done(ui: &mut UiState, target: &str, meta: FileMeta) -> bool {
    if ui.action_target.as_ref().is_some_and(|t| t.target == target) {
        ui.action_meta = Some(meta);
        true
    } else {
        false
    }
}

fn apply_icon_done(
    pending_icons: &mut HashMap<(String, bool), u64>,
    icons_large: &mut HashMap<String, isize>,
    icons_small: &mut HashMap<String, isize>,
    key: String,
    large: bool,
    hicon: isize,
    icon_gen: u64,
    mut destroy_icon: impl FnMut(isize),
) -> bool {
    let matches = pending_icons.get(&(key.clone(), large)) == Some(&icon_gen);
    if matches {
        pending_icons.remove(&(key.clone(), large));
        if hicon != 0 {
            let cache = if large { icons_large } else { icons_small };
            if let Some(old) = cache.insert(key, hicon) {
                if old != 0 {
                    destroy_icon(old);
                }
            }
            return true;
        }
    } else if hicon != 0 {
        destroy_icon(hicon);
    }
    false
}

unsafe fn on_char(hwnd: HWND, unit: u16) {
    let ch_opt = App::with(|app| decode_wm_char(&mut app.pending_surrogate, unit)).flatten();
    if let Some(ch) = ch_opt {
        if let Some(cmd) = App::with(|app| {
            let c = app.ui.handle_key(Key::Char(ch));
            app.ui.caret_visible = true;
            app.invalidate();
            c
        }) {
            app::commands::handle_command(hwnd, cmd);
            sync_window_size(hwnd);
        }
        app::win_util::update_ime_position(hwnd);
    }
}

unsafe fn on_lbutton_up(hwnd: HWND) {
    let drag = App::with(|app| {
        let d = app.drag_grid.take();
        let drop_cell = app.ui.drag_drop_cell.take();
        app.ui.drag_src = None;
        (d, drop_cell)
    });
    let Some((Some((src, sx, sy, active)), drop_cell)) = drag else {
        return;
    };
    ReleaseCapture();
    if active {
        if let Some(dst) = drop_cell {
            App::with(|app| {
                let selected_id = app.ui.shortcuts.get(src).map(|s| s.id);
                let positions = app.ui.resolve_grid_positions();
                let Some(plan) =
                    compute_grid_drop_updates(&app.ui.shortcuts, &positions, src, dst)
                else {
                    return;
                };
                let _ = app.db.set_shortcut_positions(&plan.updates);
                app.reload_shortcuts_preserving_id(selected_id);
                app.show_toast(if plan.swapped { "已交换位置" } else { "已移动" });
            });
        }
        App::with(|app| app.invalidate());
    } else if let Some(cmd) = App::with(|app| {
        let c = app.ui.handle_click(sx, sy);
        app.ensure_visible_icons();
        app.invalidate();
        c
    }) {
        app::commands::handle_command(hwnd, cmd);
        sync_window_size(hwnd);
    }
}

unsafe fn on_drop_files(hwnd: HWND, hdrop: HDROP) {
    let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0);
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, null_mut(), 0) as usize;
        let mut buf = vec![0u16; len + 1];
        DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len as u32 + 1);
        let path = win_shell::from_wide(&buf);
        if !path.is_empty() {
            paths.push(path);
        }
    }
    DragFinish(hdrop);
    if paths.is_empty() {
        return;
    }
    let hw = hwnd as isize;
    std::thread::spawn(move || {
        let items: Vec<(String, String, ShortcutKind)> = paths
            .into_iter()
            .map(|path| {
                let kind = classify_dropped_path(&path, Path::new(&path).is_dir());
                let name = win_shell::display_name_from_path(&path);
                (name, path, kind)
            })
            .collect();
        unsafe {
            app::win_util::post_boxed(hw as HWND, WM_DROP_DONE, items);
        }
    });
}

// ── Thin window procedure dispatcher ─────────────────────────────────────────────────────────────

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = zeroed();
            GetClientRect(hwnd, &mut rc);
            App::with(|app| {
                let pal = theme::resolve(app.ui.settings.theme);
                let ctx = PaintCtx {
                    state: &app.ui,
                    pal: &pal,
                    scale: app.scale,
                    fonts: &app.fonts,
                    icons_large: &app.icons_large,
                    icons_small: &app.icons_small,
                };
                ui_paint::paint_window(dc, rc.right, rc.bottom, &ctx);
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_ALT_SPACE_ID {
                toggle_window(hwnd);
            }
            0
        }
        WM_TOGGLE_SHOW => {
            toggle_window(hwnd);
            0
        }
        WM_SHOW_EXISTING => {
            show_window_at_grid(hwnd);
            0
        }
        WM_EV_STATUS => {
            if lparam == 0 {
                return 0;
            }
            let status =
                *Box::from_raw(lparam as *mut launcher::everything_mgr::EverythingStatus);
            App::with(|app| {
                app.ui.everything_status = status;
                app.invalidate();
            });
            0
        }
        WM_UPDATE_STATUS => {
            if lparam == 0 {
                return 0;
            }
            let (seq, status, manual) =
                *Box::from_raw(lparam as *mut (u64, launcher::updater::UpdateStatus, bool));
            let current_seq = app::commands::UPDATE_CHECK_SEQ.load(Ordering::Relaxed);
            App::with(|app| {
                if let Some(toast) =
                    apply_update_status(&mut app.ui, seq, current_seq, status, manual)
                {
                    if let Some(msg) = toast {
                        app.show_toast_for(msg, 3000);
                    } else {
                        app.invalidate();
                    }
                }
            });
            0
        }
        WM_TRAY => {
            let ev = (lparam as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                toggle_window(hwnd);
            } else if ev == WM_RBUTTONUP {
                app::tray_menu::show_tray_menu(hwnd);
            }
            0
        }
        WM_TIMER => {
            match wparam {
                TIMER_SEARCH => {
                    KillTimer(hwnd, TIMER_SEARCH);
                    app::commands::spawn_search(hwnd);
                }
                TIMER_CARET => {
                    App::with(|app| {
                        let has_focused_input = app.visible
                            && matches!(
                                app.ui.view,
                                ViewMode::Grid
                                    | ViewMode::SearchList
                                    | ViewMode::AddView(AddTab::Url)
                            );
                        if has_focused_input {
                            app.ui.caret_visible = !app.ui.caret_visible;
                            app.invalidate();
                        }
                    });
                }
                TIMER_TOAST => {
                    KillTimer(hwnd, TIMER_TOAST);
                    App::with(|app| {
                        app.ui.status_toast = None;
                        app.invalidate();
                    });
                }
                _ => {}
            }
            0
        }
        WM_KEYDOWN => {
            on_key_down(hwnd, wparam as u16);
            0
        }
        WM_IME_STARTCOMPOSITION => {
            App::with(|app| app.ime_composing = true);
            app::win_util::update_ime_position(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_IME_COMPOSITION => {
            app::win_util::update_ime_position(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_IME_ENDCOMPOSITION => {
            App::with(|app| app.ime_composing = false);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let dpi_x = (wparam & 0xFFFF) as u32;
            let new_scale = if dpi_x > 0 {
                (dpi_x as f32 / 96.0).max(1.0)
            } else {
                app::win_util::window_monitor_scale(hwnd)
            };
            let dims = App::with(|app| {
                app.apply_dpi_scale(new_scale);
                let (lw, lh) = app.ui.window_size();
                (app.px(lw), app.px(lh), app.px(ui_state::WIN_RADIUS))
            });
            if let Some((w, h, r)) = dims {
                let (sx, sy, cw, ch) = app::win_util::center_window_pos_clamped(w, h);
                SetWindowPos(hwnd, HWND_TOPMOST, sx, sy, cw, ch, SWP_NOACTIVATE);
                app::win_util::apply_rounded_window(hwnd, cw, ch, r);
            }
            App::with(|app| app.invalidate());
            0
        }
        WM_CHAR => {
            on_char(hwnd, wparam as u16);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = app::win_util::unpack_lparam_xy(lparam);
            App::with(|app| {
                let (lx, ly) = app.to_logical(x, y);
                let mut needs_redraw = app.ui.handle_hover(lx, ly);
                if let Some((src, sx, sy, ref mut active)) = app.drag_grid {
                    let (dx, dy) = (lx - sx, ly - sy);
                    if !*active && (dx * dx + dy * dy) >= 36 {
                        *active = true;
                        app.ui.drag_src = Some(src);
                        needs_redraw = true;
                    }
                    if *active {
                        let next_cell = app.ui.grid_cell_at(lx, ly);
                        if app.ui.drag_drop_cell != next_cell {
                            app.ui.drag_drop_cell = next_cell;
                            needs_redraw = true;
                        }
                    }
                }
                if needs_redraw {
                    app.invalidate();
                }
            });
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = app::win_util::unpack_lparam_xy(lparam);
            let start_drag = App::with(|app| {
                let (lx, ly) = app.to_logical(x, y);
                if app.ui.view == ViewMode::Grid {
                    if let Some(GridHit::Shortcut(idx)) = app.ui.hit_test_grid(lx, ly) {
                        app.ui.grid_sel = idx;
                        app.drag_grid = Some((idx, lx, ly, false));
                        app.ui.drag_src = None;
                        app.ui.drag_drop_cell = None;
                        app.invalidate();
                        return true;
                    }
                }
                false
            })
            .unwrap_or(false);
            if start_drag {
                SetCapture(hwnd);
                return 0;
            }
            if let Some(cmd) = App::with(|app| {
                let (lx, ly) = app.to_logical(x, y);
                let c = app.ui.handle_click(lx, ly);
                app.ensure_visible_icons();
                app.invalidate();
                c
            }) {
                app::commands::handle_command(hwnd, cmd);
                sync_window_size(hwnd);
            }
            0
        }
        WM_LBUTTONUP => {
            on_lbutton_up(hwnd);
            0
        }
        WM_CAPTURECHANGED => {
            App::with(|app| {
                app.drag_grid = None;
                app.ui.drag_src = None;
                app.ui.drag_drop_cell = None;
                app.invalidate();
            });
            0
        }
        WM_RBUTTONUP => {
            let (x, y) = app::win_util::unpack_lparam_xy(lparam);
            let hit = App::with(|app| {
                if app.ui.view != ViewMode::Grid {
                    return None;
                }
                let (lx, ly) = app.to_logical(x, y);
                match app.ui.hit_test_grid(lx, ly) {
                    Some(GridHit::Shortcut(idx)) => {
                        app.ui.grid_sel = idx;
                        app.invalidate();
                        Some(idx)
                    }
                    _ => None,
                }
            })
            .flatten();
            if let Some(idx) = hit {
                app::tray_menu::show_grid_context_menu(hwnd, idx);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            let step = if delta > 0 { -1 } else { 1 };
            App::with(|app| {
                app.ui.scroll(step);
                app.ensure_visible_icons();
                app.invalidate();
            });
            0
        }
        WM_DROPFILES => {
            on_drop_files(hwnd, wparam as HDROP);
            0
        }
        WM_SEARCH_DONE => {
            if lparam == 0 {
                return 0;
            }
            let (seq, hits, ev_running, ev_timed_out) =
                *Box::from_raw(lparam as *mut (u64, Vec<SearchResult>, bool, bool));
            let current_seq = SEARCH_SEQ.load(Ordering::Relaxed);
            App::with(|app| {
                if let Some(toast) =
                    apply_search_done(&mut app.ui, seq, current_seq, hits, ev_running, ev_timed_out)
                {
                    app.ensure_visible_icons();
                    if let Some(msg) = toast {
                        app.show_toast(msg);
                    } else {
                        app.invalidate();
                    }
                }
            });
            0
        }
        WM_LAUNCH_DONE => {
            if lparam == 0 {
                return 0;
            }
            let (ok, shortcut_id, record_search, is_reveal) =
                *Box::from_raw(lparam as *mut (bool, Option<i64>, bool, bool));
            let outcome = App::with(|app| {
                apply_launch_done(
                    &app.db,
                    &app.ui.query,
                    ok,
                    shortcut_id,
                    record_search,
                    is_reveal,
                )
            });
            match outcome {
                Some(LaunchDoneOutcome::HideWindow) => hide_window(hwnd),
                Some(LaunchDoneOutcome::ShowToast(msg)) => {
                    App::with(|app| app.show_toast(msg));
                }
                None => {}
            }
            0
        }
        WM_DROP_DONE => {
            if lparam == 0 {
                return 0;
            }
            let items = *Box::from_raw(lparam as *mut Vec<(String, String, ShortcutKind)>);
            App::with(|app| {
                for (name, path, kind) in items {
                    let _ = app.db.add_shortcut(&name, &path, kind, None);
                }
                app.reload_shortcuts();
                app.ensure_visible_icons();
                app.show_toast("已添加到主面板");
            });
            0
        }
        WM_APPS_DONE => {
            if lparam == 0 {
                return 0;
            }
            let apps = *Box::from_raw(lparam as *mut Vec<SearchResult>);
            App::with(|app| {
                app.ui.installed_apps = apps;
                app.ui.installed_apps_loading = false;
                app.ensure_visible_icons();
                app.invalidate();
            });
            0
        }
        WM_META_DONE => {
            if lparam == 0 {
                return 0;
            }
            let (target, meta) = *Box::from_raw(lparam as *mut (String, FileMeta));
            App::with(|app| {
                if apply_meta_done(&mut app.ui, &target, meta) {
                    app.invalidate();
                }
            });
            0
        }
        WM_ICON_DONE => {
            if lparam == 0 {
                return 0;
            }
            let (key, large, hicon, icon_gen) =
                *Box::from_raw(lparam as *mut (String, bool, isize, u64));
            App::with(|app| {
                if apply_icon_done(
                    &mut app.pending_icons,
                    &mut app.icons_large,
                    &mut app.icons_small,
                    key,
                    large,
                    hicon,
                    icon_gen,
                    win_shell::destroy_hicon,
                ) {
                    app.invalidate();
                }
            });
            0
        }
        WM_ACTIVATE => {
            let active = (wparam & 0xFFFF) as u16;
            if active == WA_INACTIVE as u16 {
                let should_hide = App::with(|app| {
                    app.visible
                        && !app.busy_dialog
                        && app
                            .shown_at
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(350))
                })
                .unwrap_or(false);
                if should_hide {
                    hide_window(hwnd);
                }
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use launcher::model::{AppSettings, ResultSource, Shortcut};
    use launcher::updater::{UpdateInfo, UpdateStatus};

    fn make_icon_job(key: &str, large: bool, icon_gen: u64) -> IconJob {
        IconJob {
            hwnd: 0,
            cache_dir: PathBuf::from(r"C:\cache"),
            target: format!(r"C:\apps\{key}.exe"),
            key: key.to_string(),
            large,
            is_http: false,
            icon_gen,
        }
    }

    fn sample_update_info(ver: &str) -> UpdateInfo {
        UpdateInfo {
            version: ver.to_string(),
            html_url: "https://example.com/rel".to_string(),
            installer_name: "setup.exe".to_string(),
            installer_url: "https://example.com/setup.exe".to_string(),
            installer_sha256: Some("a".repeat(64)),
            notes: String::new(),
        }
    }

    fn make_search_result(name: &str, target: &str) -> SearchResult {
        SearchResult {
            id: None,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::File,
            source: ResultSource::Everything,
            score: 100,
            use_count: 0,
        }
    }

    fn make_shortcut(id: i64, name: &str, col: Option<i64>, row: Option<i64>) -> Shortcut {
        Shortcut {
            id,
            name: name.to_string(),
            target: format!(r"C:\apps\{name}.exe"),
            kind: ShortcutKind::App,
            icon_path: None,
            sort_order: id,
            grid_col: col,
            grid_row: row,
            use_count: 0,
            last_used: None,
            created_at: 0,
        }
    }

    // ── IconJobQueue tests ───────────────────────────────────────────────────────────────────────

    #[test]
    fn icon_job_queue_enqueues_and_pops_in_fifo_order() {
        let mut q = IconJobQueue::new(4);
        assert!(q.is_empty());
        assert_eq!(q.push(make_icon_job("a", true, 1)), EnqueueOutcome::Enqueued);
        assert_eq!(q.push(make_icon_job("b", false, 2)), EnqueueOutcome::Enqueued);
        assert_eq!(q.push(make_icon_job("c", true, 3)), EnqueueOutcome::Enqueued);
        assert_eq!(q.len(), 3);

        assert_eq!(q.pop().unwrap().key, "a");
        assert_eq!(q.pop().unwrap().key, "b");
        assert_eq!(q.pop().unwrap().key, "c");
        assert!(q.pop().is_none());
    }

    #[test]
    fn icon_job_queue_deduplicates_by_key_and_size() {
        let mut q = IconJobQueue::new(3);
        assert_eq!(q.push(make_icon_job("app", true, 1)), EnqueueOutcome::Enqueued);
        // Same key, different `large` flag is distinct.
        assert_eq!(q.push(make_icon_job("app", false, 2)), EnqueueOutcome::Enqueued);
        // Same `(key, large)` updates in place without growing or evicting.
        assert_eq!(
            q.push(make_icon_job("app", true, 9)),
            EnqueueOutcome::Deduplicated
        );
        assert_eq!(q.len(), 2);

        let first = q.pop().unwrap();
        assert_eq!((first.key.as_str(), first.large, first.icon_gen), ("app", true, 9));
        let second = q.pop().unwrap();
        assert_eq!((second.key.as_str(), second.large, second.icon_gen), ("app", false, 2));
    }

    #[test]
    fn icon_job_queue_evicts_oldest_at_capacity_and_clears_pending_entry() {
        let mut q = IconJobQueue::new(2);
        let mut pending = HashMap::new();

        let j1 = make_icon_job("first", true, 1);
        pending.insert((j1.key.clone(), j1.large), j1.icon_gen);
        assert_eq!(q.push(j1), EnqueueOutcome::Enqueued);

        let j2 = make_icon_job("second", true, 2);
        pending.insert((j2.key.clone(), j2.large), j2.icon_gen);
        assert_eq!(q.push(j2), EnqueueOutcome::Enqueued);

        let j3 = make_icon_job("third", true, 3);
        pending.insert((j3.key.clone(), j3.large), j3.icon_gen);
        let outcome = q.push(j3);
        let EnqueueOutcome::EvictedOldest(evicted) = outcome else {
            panic!("expected EvictedOldest, got {outcome:?}");
        };
        assert_eq!(evicted.key, "first");
        assert_eq!(q.len(), 2);

        clear_evicted_pending_icon(&mut pending, &evicted);
        assert!(!pending.contains_key(&("first".to_string(), true)));
        assert_eq!(pending.get(&("second".to_string(), true)), Some(&2));
        assert_eq!(pending.get(&("third".to_string(), true)), Some(&3));

        assert_eq!(q.pop().unwrap().key, "second");
        assert_eq!(q.pop().unwrap().key, "third");
        assert!(q.is_empty());
    }

    // ── WM_APP message handler tests ─────────────────────────────────────────────────────────────

    #[test]
    fn apply_update_status_drops_stale_seq_and_enforces_auto_vs_manual_toast_policy() {
        let mut ui = UiState::new(AppSettings::default());
        let info = sample_update_info("2026.1224.120000");

        // Stale seq is dropped without mutating ui.update_status.
        assert_eq!(
            apply_update_status(&mut ui, 1, 2, UpdateStatus::UpToDate, true),
            None
        );
        assert_eq!(ui.update_status, UpdateStatus::Idle);

        // Auto UpToDate / Failed do not toast, but still backfill update_status.
        assert_eq!(
            apply_update_status(&mut ui, 2, 2, UpdateStatus::UpToDate, false),
            Some(None)
        );
        assert_eq!(ui.update_status, UpdateStatus::UpToDate);
        assert_eq!(
            apply_update_status(&mut ui, 2, 2, UpdateStatus::Failed("err".into()), false),
            Some(None)
        );

        // Manual UpToDate / Failed emit toasts.
        assert_eq!(
            apply_update_status(&mut ui, 2, 2, UpdateStatus::UpToDate, true),
            Some(Some("已是最新版本".to_string()))
        );
        assert_eq!(
            apply_update_status(&mut ui, 2, 2, UpdateStatus::Failed("timeout".into()), true),
            Some(Some("更新失败：timeout".to_string()))
        );

        // Available and Ready toast even on automatic checks (`manual = false`).
        let avail = apply_update_status(
            &mut ui,
            3,
            3,
            UpdateStatus::Available(info.clone()),
            false,
        );
        assert_eq!(
            avail,
            Some(Some("发现新版本 v2026.1224.120000，可在设置中更新".to_string()))
        );
        let ready = apply_update_status(
            &mut ui,
            3,
            3,
            UpdateStatus::Ready {
                info,
                installer_path: PathBuf::from(r"C:\setup.exe"),
            },
            false,
        );
        assert_eq!(
            ready,
            Some(Some(
                "v2026.1224.120000 已下载校验，可在设置中重启安装".to_string()
            ))
        );
    }

    #[test]
    fn apply_search_done_drops_stale_seq_and_toasts_on_timeout() {
        let mut ui = UiState::new(AppSettings::default());
        let hit = make_search_result("notes.txt", r"C:\notes.txt");

        // Stale seq is dropped.
        assert_eq!(
            apply_search_done(&mut ui, 1, 2, vec![hit.clone()], true, true),
            None
        );
        assert!(ui.results.is_empty());

        // Matching seq updates results and reports timeout toast.
        let timed_out = apply_search_done(&mut ui, 2, 2, vec![hit.clone()], true, true);
        assert_eq!(
            timed_out,
            Some(Some("Everything 响应超时，仅显示本地结果"))
        );
        assert!(ui.everything_running());
        assert_eq!(ui.results.len(), 1);

        // Normal completion produces no toast and transitions Running -> StartFailed when offline.
        let normal = apply_search_done(&mut ui, 3, 3, vec![hit.clone()], false, false);
        assert_eq!(normal, Some(None));
        assert!(!ui.everything_running());

        // Offline search does not clobber NotInstalled or StartFailed details.
        ui.everything_status = launcher::everything_mgr::EverythingStatus::NotInstalled;
        apply_search_done(&mut ui, 4, 4, vec![hit.clone()], false, false);
        assert_eq!(
            ui.everything_status,
            launcher::everything_mgr::EverythingStatus::NotInstalled
        );

        let failed = launcher::everything_mgr::EverythingStatus::StartFailed {
            path: std::path::PathBuf::from(r"C:\Everything.exe"),
            error: "timeout".into(),
        };
        ui.everything_status = failed.clone();
        apply_search_done(&mut ui, 5, 5, vec![hit.clone()], false, false);
        assert_eq!(ui.everything_status, failed);

        // Live search confirming Everything is running upgrades NotInstalled/StartFailed to Running.
        apply_search_done(&mut ui, 6, 6, vec![hit], true, false);
        assert_eq!(
            ui.everything_status,
            launcher::everything_mgr::EverythingStatus::Running
        );
    }

    #[test]
    fn apply_launch_done_records_usage_and_history_on_ok_and_toasts_on_failure() {
        let db = Database::open_in_memory().unwrap();
        let id = db
            .add_shortcut("App", r"C:\app.exe", ShortcutKind::App, None)
            .unwrap()
            .id;

        let ok = apply_launch_done(&db, "  app  ", true, Some(id), true, false);
        assert_eq!(ok, LaunchDoneOutcome::HideWindow);
        let shortcuts = db.list_shortcuts().unwrap();
        assert_eq!(shortcuts[0].use_count, 1);
        assert_eq!(db.recent_searches(5).unwrap(), vec!["app".to_string()]);

        // Blank query is not recorded even when record_search is true.
        let ok_blank = apply_launch_done(&db, "   ", true, None, true, false);
        assert_eq!(ok_blank, LaunchDoneOutcome::HideWindow);
        assert_eq!(db.recent_searches(5).unwrap().len(), 1);

        // Failure distinguishes reveal vs open toast.
        assert_eq!(
            apply_launch_done(&db, "app", false, Some(id), true, false),
            LaunchDoneOutcome::ShowToast("无法打开目标，路径可能已失效")
        );
        assert_eq!(
            apply_launch_done(&db, "app", false, None, false, true),
            LaunchDoneOutcome::ShowToast("目标路径不存在，无法打开所在位置")
        );
    }

    #[test]
    fn apply_icon_done_destroys_stale_and_replaced_handles() {
        let mut pending = HashMap::new();
        let mut large_cache = HashMap::new();
        let mut small_cache = HashMap::new();
        let mut destroyed = Vec::new();

        // Stale icon_gen destroys incoming HICON without storing.
        pending.insert(("app".to_string(), true), 5);
        let updated = apply_icon_done(
            &mut pending,
            &mut large_cache,
            &mut small_cache,
            "app".to_string(),
            true,
            101,
            4,
            |h| destroyed.push(h),
        );
        assert!(!updated);
        assert_eq!(destroyed, vec![101]);
        assert!(large_cache.is_empty());
        assert_eq!(pending.get(&("app".to_string(), true)), Some(&5));

        // Matching icon_gen inserts HICON and removes pending entry.
        large_cache.insert("app".to_string(), 77);
        let updated = apply_icon_done(
            &mut pending,
            &mut large_cache,
            &mut small_cache,
            "app".to_string(),
            true,
            202,
            5,
            |h| destroyed.push(h),
        );
        assert!(updated);
        assert_eq!(large_cache.get("app"), Some(&202));
        assert!(!pending.contains_key(&("app".to_string(), true)));
        assert_eq!(destroyed, vec![101, 77]);
    }

    #[test]
    fn apply_meta_done_requires_matching_action_target() {
        let mut ui = UiState::new(AppSettings::default());
        ui.action_target = Some(make_search_result("doc.txt", r"C:\doc.txt"));
        let meta = FileMeta {
            name: "doc.txt".to_string(),
            size_bytes: 128,
            ..FileMeta::default()
        };

        assert!(!apply_meta_done(&mut ui, r"C:\other.txt", meta.clone()));
        assert!(ui.action_meta.is_none());

        assert!(apply_meta_done(&mut ui, r"C:\doc.txt", meta.clone()));
        assert_eq!(ui.action_meta, Some(meta));
    }

    // ── on_char, grid drop, and dropped-file classification tests ────────────────────────────────

    #[test]
    fn decode_wm_char_handles_bmp_surrogate_pairs_and_control_filtering() {
        let mut pending = None;

        // ASCII and CJK BMP characters.
        assert_eq!(decode_wm_char(&mut pending, b'A' as u16), Some('A'));
        assert_eq!(decode_wm_char(&mut pending, '中' as u16), Some('中'));

        // Control characters are filtered out.
        assert_eq!(decode_wm_char(&mut pending, 0x08), None); // Backspace
        assert_eq!(decode_wm_char(&mut pending, 0x0D), None); // CR
        assert_eq!(decode_wm_char(&mut pending, 0x1B), None); // ESC

        // Valid UTF-16 surrogate pair for '😀' (U+1F600 -> 0xD83D, 0xDE00).
        assert_eq!(decode_wm_char(&mut pending, 0xD83D), None);
        assert_eq!(pending, Some(0xD83D));
        assert_eq!(decode_wm_char(&mut pending, 0xDE00), Some('😀'));
        assert_eq!(pending, None);

        // Lone low surrogate without a buffered high surrogate yields None.
        assert_eq!(decode_wm_char(&mut pending, 0xDE00), None);

        // Stale high surrogate followed by BMP char discards surrogate and emits BMP char.
        assert_eq!(decode_wm_char(&mut pending, 0xD83D), None);
        assert_eq!(decode_wm_char(&mut pending, b'x' as u16), Some('x'));
        assert_eq!(pending, None);
    }

    #[test]
    fn compute_grid_drop_updates_handles_swap_move_and_noop() {
        let shortcuts = vec![
            make_shortcut(10, "A", Some(0), Some(0)),
            make_shortcut(20, "B", Some(1), Some(0)),
            make_shortcut(30, "C", Some(2), Some(0)),
        ];
        // positions: (shortcut_index, row, col)
        let positions = vec![(0, 0, 0), (1, 0, 1), (2, 0, 2)];

        // No-op when dropped onto the same cell.
        assert_eq!(
            compute_grid_drop_updates(&shortcuts, &positions, 0, (0, 0)),
            None
        );

        // Swap with occupant at (0, 1).
        let swap_plan = compute_grid_drop_updates(&shortcuts, &positions, 0, (0, 1)).unwrap();
        assert!(swap_plan.swapped);
        assert_eq!(swap_plan.updates, vec![(10, 1, 0), (20, 0, 0), (30, 2, 0)]);

        // Move to empty cell (1, 2).
        let move_plan = compute_grid_drop_updates(&shortcuts, &positions, 0, (1, 2)).unwrap();
        assert!(!move_plan.swapped);
        assert_eq!(move_plan.updates, vec![(10, 2, 1), (20, 1, 0), (30, 2, 0)]);
    }

    #[test]
    fn classify_dropped_path_classifies_dirs_apps_and_files() {
        assert_eq!(classify_dropped_path(r"C:\Users\Docs", true), ShortcutKind::Folder);
        // Directory wins even if the folder name ends with ".exe".
        assert_eq!(classify_dropped_path(r"C:\weird.exe", true), ShortcutKind::Folder);
        assert_eq!(classify_dropped_path(r"C:\App\tool.exe", false), ShortcutKind::App);
        assert_eq!(classify_dropped_path(r"C:\App\TOOL.EXE", false), ShortcutKind::App);
        assert_eq!(classify_dropped_path(r"C:\Desktop\App.lnk", false), ShortcutKind::App);
        assert_eq!(classify_dropped_path(r"C:\Docs\readme.txt", false), ShortcutKind::File);
        assert_eq!(classify_dropped_path(r"C:\Docs\Makefile", false), ShortcutKind::File);
    }
}
