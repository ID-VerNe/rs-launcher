#![windows_subsystem = "windows"]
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

struct IconJob {
    hwnd: isize,
    cache_dir: PathBuf,
    target: String,
    key: String,
    large: bool,
    is_http: bool,
    icon_gen: u64,
}

fn icon_worker_pool() -> &'static Arc<(Mutex<VecDeque<IconJob>>, Condvar)> {
    static POOL: OnceLock<Arc<(Mutex<VecDeque<IconJob>>, Condvar)>> = OnceLock::new();
    POOL.get_or_init(|| {
        let shared = Arc::new((Mutex::new(VecDeque::<IconJob>::new()), Condvar::new()));
        for _ in 0..ICON_WORKER_THREADS {
            let bg = Arc::clone(&shared);
            std::thread::spawn(move || loop {
                let job = {
                    let (lock, cv) = &*bg;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while guard.is_empty() {
                        guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    guard.pop_front()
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

fn enqueue_icon_job(job: IconJob) {
    let pool = icon_worker_pool();
    let (lock, cv) = &**pool;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.push_back(job);
    cv.notify_one();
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
            enqueue_icon_job(IconJob {
                hwnd: self.hwnd as isize,
                cache_dir: icon_cache::default_cache_dir(),
                target: target.to_string(),
                key,
                large,
                is_http: true,
                icon_gen,
            });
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
        enqueue_icon_job(IconJob {
            hwnd: self.hwnd as isize,
            cache_dir: icon_cache::default_cache_dir(),
            target: target.to_string(),
            key,
            large,
            is_http: false,
            icon_gen,
        });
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
        ui.everything_running = search::is_everything_running();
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
        app.ui.everything_running = search::is_everything_running();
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

unsafe fn on_char(hwnd: HWND, unit: u16) {
    let ch_opt = App::with(|app| {
        if (0xD800..0xDC00).contains(&unit) {
            app.pending_surrogate = Some(unit);
            return None;
        }
        let hi = app.pending_surrogate.take();
        let decoded = if (0xDC00..0xE000).contains(&unit) {
            let hi = hi?;
            char::decode_utf16([hi, unit]).next()?.ok()
        } else {
            char::from_u32(unit as u32)
        };
        decoded.filter(|c| !c.is_control())
    })
    .flatten();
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
        if let Some((dst_r, dst_c)) = drop_cell {
            App::with(|app| {
                let selected_id = app.ui.shortcuts.get(src).map(|s| s.id);
                let positions = app.ui.resolve_grid_positions();
                let Some(&(_, src_r, src_c)) = positions.iter().find(|&&(i, _, _)| i == src) else {
                    return;
                };
                if (dst_r, dst_c) == (src_r, src_c) {
                    return;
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
                        (app.ui.shortcuts[i].id, nc as i64, nr as i64)
                    })
                    .collect();
                let _ = app.db.set_shortcut_positions(&updates);
                app.reload_shortcuts_preserving_id(selected_id);
                app.show_toast(if occupant.is_some() { "已交换位置" } else { "已移动" });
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
                let is_dir = Path::new(&path).is_dir();
                let lower = path.to_ascii_lowercase();
                let kind = if is_dir {
                    ShortcutKind::Folder
                } else if lower.ends_with(".exe") || lower.ends_with(".lnk") {
                    ShortcutKind::App
                } else {
                    ShortcutKind::File
                };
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
            App::with(|app| {
                app.ui.everything_running = wparam != 0;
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
            if seq != app::commands::UPDATE_CHECK_SEQ.load(Ordering::Relaxed) {
                return 0;
            }
            App::with(|app| {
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
                    launcher::updater::UpdateStatus::UpToDate if manual => {
                        Some("已是最新版本".to_string())
                    }
                    launcher::updater::UpdateStatus::Ready { info, .. } => Some(format!(
                        "v{} 已下载校验，可在设置中重启安装",
                        info.version
                    )),
                    launcher::updater::UpdateStatus::Failed(msg) if manual => {
                        Some(format!("更新失败：{msg}"))
                    }
                    _ => None,
                };
                app.ui.update_status = status;
                if let Some(msg) = toast {
                    app.show_toast_for(msg, 3000);
                } else {
                    app.invalidate();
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
            if seq == SEARCH_SEQ.load(Ordering::Relaxed) {
                App::with(|app| {
                    app.ui.everything_running = ev_running;
                    app.ui.refresh_results(hits);
                    app.ensure_visible_icons();
                    if ev_timed_out {
                        app.show_toast("Everything 响应超时，仅显示本地结果");
                    } else {
                        app.invalidate();
                    }
                });
            }
            0
        }
        WM_LAUNCH_DONE => {
            if lparam == 0 {
                return 0;
            }
            let (ok, shortcut_id, record_search, is_reveal) =
                *Box::from_raw(lparam as *mut (bool, Option<i64>, bool, bool));
            if ok {
                App::with(|app| {
                    if let Some(id) = shortcut_id {
                        let _ = app.db.increment_usage(id);
                    }
                    if record_search && !app.ui.query.trim().is_empty() {
                        let _ = app.db.record_search(&app.ui.query);
                    }
                });
                hide_window(hwnd);
            } else {
                App::with(|app| {
                    app.show_toast(if is_reveal {
                        "目标路径不存在，无法打开所在位置"
                    } else {
                        "无法打开目标，路径可能已失效"
                    });
                });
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
                if app.ui.action_target.as_ref().is_some_and(|t| t.target == target) {
                    app.ui.action_meta = Some(meta);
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
                let matches = app.pending_icons.get(&(key.clone(), large)) == Some(&icon_gen);
                if matches {
                    app.pending_icons.remove(&(key.clone(), large));
                    if hicon != 0 {
                        let cache = if large { &mut app.icons_large } else { &mut app.icons_small };
                        if let Some(old) = cache.insert(key, hicon) {
                            if old != 0 {
                                win_shell::destroy_hicon(old);
                            }
                        }
                        app.invalidate();
                    }
                } else if hicon != 0 {
                    win_shell::destroy_hicon(hicon);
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
