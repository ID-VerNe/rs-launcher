//! Pure headless UI state machine, layout geometry, hit-testing, and keyboard navigation.
//!
//! Zero Win32 window dependencies so all behavior is deterministically unit-testable.

mod grid;
mod input;
pub mod layout;
mod presentation;
pub mod text_edit;
pub mod types;

pub use layout::*;
pub use presentation::*;
pub use text_edit::TextEdit;
pub use types::*;

use crate::everything_mgr::EverythingStatus;
use crate::model::{
    AppScanSource, AppSettings, FileMeta, OpenWindow, SearchResult, Shortcut, WebEngine,
    parse_win_target, win_target,
};
use grid::clamp_scroll_window;

#[derive(Debug, Clone)]
pub struct UiState {
    pub view: ViewMode,
    pub prev_view_before_action: ViewMode,
    pub query: String,
    pub query_edit: TextEdit,
    pub shortcuts: Vec<Shortcut>,
    pub grid_sel: usize,
    pub grid_scroll_row: usize,
    pub results: Vec<SearchResult>,
    /// Most recent successful search queries (newest first), shown as clickable chips in the
    /// SearchList empty state so users can rerun a past search instead of retyping it.
    pub recent_searches: Vec<String>,
    pub list_sel: usize,
    pub list_scroll: usize,
    /// Target of a destructive `sys:` command awaiting a second Enter/click confirmation.
    pub pending_confirm_target: Option<String>,
    pub action_sel: usize,
    pub action_target: Option<SearchResult>,
    pub action_meta: Option<FileMeta>,
    pub installed_apps: Vec<SearchResult>,
    pub installed_apps_loading: bool,
    /// Snapshot of visible top-level desktop windows captured on launcher show so keystroke
    /// searches stay pure and in-memory without calling `EnumWindows` on every keystroke.
    pub open_windows: Vec<OpenWindow>,
    pub add_sw_filter: String,
    pub add_sw_filter_edit: TextEdit,
    pub add_sw_sel: usize,
    pub add_sw_scroll_row: usize,
    pub url_title: String,
    pub url_title_edit: TextEdit,
    pub url_value: String,
    pub url_value_edit: TextEdit,
    pub url_focus: UrlField,
    pub url_error: Option<String>,
    pub files_focus: FilesBtn,
    pub settings: AppSettings,
    pub everything_status: EverythingStatus,
    /// `true` while Settings row 0 is actively listening for a custom hotkey combination.
    pub hotkey_recording: bool,
    /// Keyboard anchor row in Settings (`None` until keyboard navigation or a pointer click
    /// picks a row). The accent focus ring is drawn only while `settings_focus_visible` is true.
    pub settings_focus: Option<usize>,
    /// `true` while Settings is in keyboard-navigation mode (`:focus-visible` semantics): the
    /// accent ring marks the focused row; pointer clicks hide the ring and only anchor
    /// `settings_focus` at the clicked row so arrow keys continue from there.
    pub settings_focus_visible: bool,
    /// `true` when Settings row 0's Custom hotkey button is keyboard-focused.
    pub settings_hotkey_custom_focused: bool,
    pub settings_grid_axis_rows: bool,
    pub settings_scroll: usize,
    /// View-scoped keyboard focus region cycled via `F6` / `Shift+F6`.
    pub focus_region: FocusRegion,
    /// Global `:focus-visible` modality: `true` during keyboard navigation, `false` after
    /// pointer clicks or window reopen so mouse interactions never leave persistent accent rings.
    pub keyboard_focus_visible: bool,
    pub edit_shortcut_id: Option<i64>,
    pub edit_shortcut_kind: crate::model::ShortcutKind,
    pub edit_shortcut_icon: Option<String>,
    pub edit_name: String,
    pub edit_name_edit: TextEdit,
    pub edit_target: String,
    pub edit_target_edit: TextEdit,
    pub edit_focus: EditField,
    pub edit_error: Option<String>,
    pub web_engines: Vec<WebEngine>,
    pub web_engine_sel: usize,
    pub web_engine_scroll: usize,
    pub web_engine_form: Option<WebEngineForm>,
    pub web_engine_error: Option<String>,
    /// Destructive WebEngines action (`Delete(id)` or `Reset`) awaiting a second trigger.
    pub pending_web_engine_confirm: Option<WebEngineConfirm>,
    pub app_scan_sources: Vec<AppScanSource>,
    pub app_source_sel: usize,
    pub app_source_scroll: usize,
    pub app_sources_error: Option<String>,
    /// `true` while phase 2 (Everything IPC) for the current query is still in flight, i.e. the
    /// rendered `results` are the fast local phase-1 batch and a merged refresh will follow.
    pub search_pending: bool,
    pub is_admin: bool,
    /// `true` when startup failed to open the on-disk SQLite database and fell back to an
    /// in-memory database (changes will not persist after exit).
    pub storage_temporary: bool,
    pub update_status: crate::updater::UpdateStatus,
    pub hover_pos: Option<(i32, i32)>,
    pub drag_src: Option<usize>,
    pub drag_drop_cell: Option<(usize, usize)>,
    pub status_toast: Option<String>,
    pub caret_visible: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self::new(AppSettings::default())
    }
}

impl UiState {
    pub fn new(settings: AppSettings) -> Self {
        Self {
            view: ViewMode::Grid,
            prev_view_before_action: ViewMode::SearchList,
            query: String::new(),
            query_edit: TextEdit::new(),
            shortcuts: Vec::new(),
            grid_sel: 0,
            grid_scroll_row: 0,
            results: Vec::new(),
            recent_searches: Vec::new(),
            list_sel: 0,
            list_scroll: 0,
            pending_confirm_target: None,
            action_sel: 0,
            action_target: None,
            action_meta: None,
            installed_apps: Vec::new(),
            installed_apps_loading: false,
            open_windows: Vec::new(),
            add_sw_filter: String::new(),
            add_sw_filter_edit: TextEdit::new(),
            add_sw_sel: 0,
            add_sw_scroll_row: 0,
            url_title: String::new(),
            url_title_edit: TextEdit::new(),
            url_value: String::new(),
            url_value_edit: TextEdit::new(),
            url_focus: UrlField::Title,
            url_error: None,
            files_focus: FilesBtn::File,
            settings,
            everything_status: EverythingStatus::NotInstalled,
            hotkey_recording: false,
            settings_focus: None,
            settings_focus_visible: false,
            settings_hotkey_custom_focused: false,
            settings_grid_axis_rows: false,
            settings_scroll: 0,
            focus_region: FocusRegion::Primary,
            keyboard_focus_visible: false,
            edit_shortcut_id: None,
            edit_shortcut_kind: crate::model::ShortcutKind::App,
            edit_shortcut_icon: None,
            edit_name: String::new(),
            edit_name_edit: TextEdit::new(),
            edit_target: String::new(),
            edit_target_edit: TextEdit::new(),
            edit_focus: EditField::Name,
            edit_error: None,
            web_engines: crate::search::web::default_web_engines(),
            web_engine_sel: 0,
            web_engine_scroll: 0,
            web_engine_form: None,
            web_engine_error: None,
            pending_web_engine_confirm: None,
            app_scan_sources: Vec::new(),
            app_source_sel: 0,
            app_source_scroll: 0,
            app_sources_error: None,
            search_pending: false,
            is_admin: false,
            storage_temporary: false,
            update_status: crate::updater::UpdateStatus::Idle,
            hover_pos: None,
            drag_src: None,
            drag_drop_cell: None,
            status_toast: None,
            caret_visible: true,
        }
    }

    /// Total items in the Grid view including the trailing `+ 添加` tile.
    pub fn grid_total_items(&self) -> usize {
        self.shortcuts.len() + 1
    }

    /// Returns `true` when Everything IPC is confirmed active.
    pub fn everything_running(&self) -> bool {
        matches!(self.everything_status, EverythingStatus::Running)
    }

    /// Synchronizes `everything_status` with a live IPC probe without clobbering detailed
    /// offline states (`NotInstalled`, `StartFailed`, or `Starting`).
    pub fn sync_everything_running(&mut self, running: bool) {
        if running {
            self.everything_status = EverythingStatus::Running;
        } else if matches!(self.everything_status, EverythingStatus::Running) {
            self.everything_status = EverythingStatus::StartFailed {
                path: std::path::PathBuf::new(),
                error: String::new(),
            };
        }
    }

    pub fn grid_cols(&self) -> usize {
        self.settings
            .grid_cols
            .clamp(crate::model::MIN_GRID_COLS, crate::model::MAX_GRID_COLS)
    }

    pub fn grid_rows(&self) -> usize {
        self.settings
            .grid_rows
            .clamp(crate::model::MIN_GRID_ROWS, crate::model::MAX_GRID_ROWS)
    }

    /// Logical `(width, height)` for the current view. Grid/SearchList follow `grid_cols × grid_rows`
    /// exactly; fixed-density subviews (Settings, ActionPanel, AddView) enforce a minimum of
    /// `(WIN_W, WIN_H)` so controls, tabs, and rows never clip at small grid sizes (e.g. `4×2`).
    pub fn window_size(&self) -> (i32, i32) {
        let (w, h) = (grid_win_w(self.grid_cols()), grid_win_h(self.grid_rows()));
        match self.view {
            ViewMode::Settings
            | ViewMode::ActionPanel
            | ViewMode::AddView(_)
            | ViewMode::EditShortcut
            | ViewMode::WebEngines
            | ViewMode::AppSources => (w.max(WIN_W), h.max(WIN_H)),
            ViewMode::Grid | ViewMode::SearchList => (w, h),
        }
    }

    /// Dynamic visible row capacity for `SearchList` based on current window height.
    pub fn list_visible_rows(&self) -> usize {
        let (_, win_h) = self.window_size();
        ((win_h - FOOTER_H - LIST_ORIGIN_Y) / LIST_ROW_H).max(1) as usize
    }

    /// Maximum number of `Alt+1..9` quick-launch slots currently visible in `SearchList`.
    pub fn quick_launch_limit(&self) -> usize {
        self.list_visible_rows().min(9)
    }

    /// Dynamic visible row capacity for `AddView(Software)` based on current window height.
    pub fn add_sw_visible_rows(&self) -> usize {
        let (_, win_h) = self.window_size();
        let grid_bottom = add_portable_btn_h(win_h).top - 6;
        ((grid_bottom - ADD_SW_ORIGIN_Y) / ADD_SW_CELL_H).max(1) as usize
    }

    /// Installed apps matching `add_sw_filter` (case-insensitive substring on `name`).
    pub fn filtered_installed_apps(&self) -> Vec<&SearchResult> {
        let needle = self.add_sw_filter.trim().to_lowercase();
        if needle.is_empty() {
            self.installed_apps.iter().collect()
        } else {
            self.installed_apps
                .iter()
                .filter(|app| app.name.to_lowercase().contains(&needle))
                .collect()
        }
    }

    pub fn reset_add_sw_filter_selection(&mut self) {
        self.add_sw_sel = 0;
        self.add_sw_scroll_row = 0;
    }

    /// Dynamic visible row capacity for `Settings` based on current window height.
    pub fn settings_visible_rows(&self) -> usize {
        let (_, win_h) = self.window_size();
        ((win_h - FOOTER_H - SETTINGS_ROW_Y0 + SETTINGS_ROW_GAP)
            / (SETTINGS_ROW_H + SETTINGS_ROW_GAP))
            .max(1) as usize
    }

    /// Scrolls `settings_scroll` so the focused Settings row stays within the visible viewport.
    pub fn ensure_settings_visible(&mut self) {
        if let Some(focus) = self.settings_focus {
            let vis = self.settings_visible_rows();
            clamp_scroll_window(focus, &mut self.settings_scroll, vis, SETTINGS_ROW_COUNT);
        }
    }

    /// Dynamic visible row capacity for `ViewMode::WebEngines` list based on current window height.
    pub fn web_engine_visible_rows(&self) -> usize {
        let (_, win_h) = self.window_size();
        let avail = win_h - FOOTER_H - WEB_ENGINE_ACTION_BAR_H - 12 - WEB_ENGINE_LIST_Y0;
        ((avail + WEB_ENGINE_ROW_GAP) / (WEB_ENGINE_ROW_H + WEB_ENGINE_ROW_GAP)).max(1) as usize
    }

    pub fn set_web_engines(&mut self, engines: Vec<WebEngine>) {
        self.web_engines = engines;
        self.pending_web_engine_confirm = None;
        if self.web_engines.is_empty() {
            self.web_engine_sel = 0;
            self.web_engine_scroll = 0;
        } else {
            self.web_engine_sel = self.web_engine_sel.min(self.web_engines.len() - 1);
            self.ensure_web_engine_visible();
        }
    }

    pub fn is_confirming_web_engine_reset(&self) -> bool {
        self.pending_web_engine_confirm == Some(WebEngineConfirm::Reset)
    }

    pub fn is_selected_web_engine_confirming_delete(&self) -> bool {
        self.web_engines.get(self.web_engine_sel).is_some_and(|e| {
            self.pending_web_engine_confirm == Some(WebEngineConfirm::Delete(e.id))
        })
    }

    pub fn ensure_web_engine_visible(&mut self) {
        let vis = self.web_engine_visible_rows();
        clamp_scroll_window(
            self.web_engine_sel,
            &mut self.web_engine_scroll,
            vis,
            self.web_engines.len(),
        );
    }

    pub fn open_web_engines(&mut self) {
        self.hover_pos = None;
        self.web_engine_form = None;
        self.web_engine_error = None;
        self.pending_web_engine_confirm = None;
        self.focus_region = FocusRegion::Primary;
        if !self.web_engines.is_empty() {
            self.web_engine_sel = self.web_engine_sel.min(self.web_engines.len() - 1);
        } else {
            self.web_engine_sel = 0;
        }
        self.ensure_web_engine_visible();
        self.view = ViewMode::WebEngines;
    }

    /// Total rows in `ViewMode::AppSources` (4 built-in/PATH sources + custom folders).
    pub fn app_source_row_count(&self) -> usize {
        BuiltinAppSource::COUNT + self.app_scan_sources.len()
    }

    /// Dynamic visible row capacity for `ViewMode::AppSources` based on current window height.
    pub fn app_source_visible_rows(&self) -> usize {
        let (_, win_h) = self.window_size();
        let avail = win_h - FOOTER_H - APP_SOURCE_ACTION_BAR_H - 12 - APP_SOURCE_LIST_Y0;
        ((avail + APP_SOURCE_ROW_GAP) / (APP_SOURCE_ROW_H + APP_SOURCE_ROW_GAP)).max(1) as usize
    }

    pub fn set_app_scan_sources(&mut self, sources: Vec<AppScanSource>) {
        self.app_scan_sources = sources;
        let total = self.app_source_row_count();
        self.app_source_sel = self.app_source_sel.min(total.saturating_sub(1));
        self.ensure_app_source_visible();
    }

    pub fn builtin_app_source_enabled(&self, src: BuiltinAppSource) -> bool {
        match src {
            BuiltinAppSource::StartMenu => self.settings.scan_start_menu,
            BuiltinAppSource::Desktop => self.settings.scan_desktop,
            BuiltinAppSource::UwpApps => self.settings.scan_uwp_apps,
            BuiltinAppSource::PathEnv => self.settings.scan_path_env,
        }
    }

    pub fn app_source_row_enabled(&self, row: usize) -> bool {
        if let Some(builtin) = BuiltinAppSource::from_row(row) {
            self.builtin_app_source_enabled(builtin)
        } else {
            self.app_scan_sources
                .get(row - BuiltinAppSource::COUNT)
                .is_some_and(|s| s.enabled)
        }
    }

    pub fn ensure_app_source_visible(&mut self) {
        let vis = self.app_source_visible_rows();
        let total = self.app_source_row_count();
        clamp_scroll_window(self.app_source_sel, &mut self.app_source_scroll, vis, total);
    }

    pub fn open_app_sources(&mut self) {
        self.hover_pos = None;
        self.app_sources_error = None;
        self.focus_region = FocusRegion::Primary;
        let total = self.app_source_row_count();
        self.app_source_sel = self.app_source_sel.min(total.saturating_sub(1));
        self.ensure_app_source_visible();
        self.view = ViewMode::AppSources;
    }

    pub fn is_target_pinned(&self, target: &str) -> bool {
        let needle = crate::model::normalize_target_key(target);
        self.shortcuts
            .iter()
            .any(|s| crate::model::normalize_target_key(&s.target) == needle)
    }

    /// Reset transient navigation state when reopening the launcher window.
    pub fn reset_for_show(&mut self) {
        self.view = ViewMode::Grid;
        self.query.clear();
        self.query_edit = TextEdit::new();
        self.results.clear();
        self.list_sel = 0;
        self.list_scroll = 0;
        self.pending_confirm_target = None;
        self.search_pending = false;
        self.action_sel = 0;
        self.action_target = None;
        self.action_meta = None;
        self.add_sw_filter.clear();
        self.add_sw_filter_edit = TextEdit::new();
        self.add_sw_sel = 0;
        self.add_sw_scroll_row = 0;
        self.url_error = None;
        self.hotkey_recording = false;
        self.files_focus = FilesBtn::File;
        self.settings_focus = None;
        self.settings_focus_visible = false;
        self.settings_hotkey_custom_focused = false;
        self.settings_grid_axis_rows = false;
        self.settings_scroll = 0;
        self.focus_region = FocusRegion::Primary;
        self.keyboard_focus_visible = false;
        self.clear_edit_shortcut();
        self.web_engine_form = None;
        self.web_engine_error = None;
        self.pending_web_engine_confirm = None;
        self.app_sources_error = None;
        self.hover_pos = None;
        self.drag_src = None;
        self.drag_drop_cell = None;
        self.status_toast = None;
        self.caret_visible = true;
        if self.grid_sel >= self.grid_total_items() {
            self.grid_sel = 0;
        }
        self.ensure_grid_visible();
    }

    pub fn set_shortcuts(&mut self, shortcuts: Vec<Shortcut>) {
        self.shortcuts = shortcuts;
        let total = self.grid_total_items();
        if self.grid_sel >= total {
            self.grid_sel = total.saturating_sub(1);
        }
        self.ensure_grid_visible();
    }

    /// Replaces shortcuts and restores `grid_sel` to the item matching `selected_id` when present.
    pub fn reload_shortcuts_preserving_id(
        &mut self,
        shortcuts: Vec<Shortcut>,
        selected_id: Option<i64>,
    ) {
        self.shortcuts = shortcuts;
        if let Some(id) = selected_id
            && let Some(idx) = self.shortcuts.iter().position(|s| s.id == id)
        {
            self.grid_sel = idx;
            self.ensure_grid_visible();
            return;
        }
        let total = self.grid_total_items();
        if self.grid_sel >= total {
            self.grid_sel = total.saturating_sub(1);
        }
        self.ensure_grid_visible();
    }

    pub fn set_results(&mut self, results: Vec<SearchResult>) {
        self.results = results;
        self.list_sel = 0;
        self.list_scroll = 0;
        self.pending_confirm_target = None;
    }

    /// Replaces the cached open-window snapshot captured on launcher show.
    pub fn set_open_windows(&mut self, windows: Vec<OpenWindow>) {
        self.open_windows = windows;
    }

    /// Looks up the cached [`OpenWindow`] corresponding to a virtual `win:<hwnd>` target.
    pub fn open_window_for_target(&self, target: &str) -> Option<&OpenWindow> {
        let hwnd = parse_win_target(target)?;
        self.open_windows.iter().find(|w| w.hwnd == hwnd)
    }

    /// Resolves the icon lookup target for a search result: open-window rows preserve their
    /// executable path for `icon_pool`/`icon_cache`, falling back to `r.target` when unavailable.
    pub fn result_icon_target<'a>(&'a self, r: &'a SearchResult) -> &'a str {
        if let Some(win) = self.open_window_for_target(&r.target)
            && !win.exe_path.trim().is_empty()
        {
            return &win.exe_path;
        }
        &r.target
    }

    /// Removes `hwnd` from both the active open-window snapshot and current search results,
    /// clamping `list_sel` and `list_scroll` so selection remains in bounds.
    pub fn remove_open_window(&mut self, hwnd: isize) -> bool {
        let before_snap = self.open_windows.len();
        self.open_windows.retain(|w| w.hwnd != hwnd);
        let target = win_target(hwnd);
        let before_res = self.results.len();
        self.results.retain(|r| r.target != target);
        if self.results.is_empty() {
            self.list_sel = 0;
            self.list_scroll = 0;
        } else {
            self.list_sel = self.list_sel.min(self.results.len() - 1);
            self.ensure_list_visible();
        }
        self.open_windows.len() != before_snap || self.results.len() != before_res
    }

    pub fn clear_pending_confirm(&mut self) {
        self.pending_confirm_target = None;
    }

    pub fn is_confirming_target(&self, target: &str) -> bool {
        self.pending_confirm_target.as_deref() == Some(target)
    }

    pub fn is_selected_confirming(&self) -> bool {
        self.results
            .get(self.list_sel)
            .is_some_and(|r| self.is_confirming_target(&r.target))
    }

    /// Stores recent search history (newest first); blanks are ignored and the list is capped
    /// at [`RECENT_MAX`].
    pub fn set_recent_searches(&mut self, recent: Vec<String>) {
        self.recent_searches = recent
            .into_iter()
            .filter(|q| !q.trim().is_empty())
            .take(RECENT_MAX)
            .collect();
    }

    /// Recent searches currently shown as chips (never more than [`RECENT_MAX`]).
    pub fn visible_recent_searches(&self) -> &[String] {
        &self.recent_searches[..self.visible_recent_count()]
    }

    /// Rect of the search-box clear (×) button for the current window size.
    pub fn search_clear_btn_rect(&self) -> Rect {
        search_clear_btn_rect_for(self.window_size().0)
    }

    /// Fills the search box with `q` (e.g. a recent-search chip), moves the caret to the end and
    /// enters the SearchList view. The caller forwards the returned `QueryChanged`.
    pub fn apply_query(&mut self, q: String) -> UiCommand {
        self.query_edit = TextEdit {
            cursor: q.chars().count(),
            anchor: None,
        };
        self.query = q;
        self.view = ViewMode::SearchList;
        self.focus_region = FocusRegion::Primary;
        self.results.clear();
        self.list_sel = 0;
        self.list_scroll = 0;
        self.pending_confirm_target = None;
        UiCommand::QueryChanged(self.query.clone())
    }

    /// Clears the query and returns to the Grid (Escape in SearchList, or the × button).
    pub fn clear_search_to_grid(&mut self) -> UiCommand {
        self.query.clear();
        self.query_edit = TextEdit::new();
        self.results.clear();
        self.list_sel = 0;
        self.list_scroll = 0;
        self.pending_confirm_target = None;
        self.focus_region = FocusRegion::Primary;
        self.view = ViewMode::Grid;
        UiCommand::QueryChanged(String::new())
    }

    /// Replaces the list with a late-arriving phase-2 (Everything) batch without losing the
    /// user's cursor: when the previously selected target is still listed, selection follows it;
    /// otherwise selection is clamped to the new length. Always clears [`Self::search_pending`].
    pub fn refresh_results(&mut self, results: Vec<SearchResult>) {
        let selected_target = self.results.get(self.list_sel).map(|r| r.target.clone());
        self.results = results;
        self.search_pending = false;
        if self.results.is_empty() {
            self.list_sel = 0;
            self.list_scroll = 0;
            self.pending_confirm_target = None;
            return;
        }
        if let Some(target) = selected_target
            && let Some(idx) = self.results.iter().position(|r| r.target == target)
        {
            self.list_sel = idx;
            self.ensure_list_visible();
            return;
        }
        self.list_sel = self.list_sel.min(self.results.len() - 1);
        self.pending_confirm_target = None;
        self.ensure_list_visible();
    }

    pub fn ensure_grid_visible(&mut self) {
        let row = self
            .grid_item_pos(self.grid_sel)
            .map(|(r, _)| r)
            .unwrap_or(0);
        let vis_rows = self.grid_rows();
        let total_rows = self.grid_total_rows();
        clamp_scroll_window(row, &mut self.grid_scroll_row, vis_rows, total_rows);
    }

    pub fn ensure_list_visible(&mut self) {
        let vis = self.list_visible_rows();
        clamp_scroll_window(
            self.list_sel,
            &mut self.list_scroll,
            vis,
            self.results.len(),
        );
    }

    pub fn ensure_add_sw_visible(&mut self) {
        let cols = self.grid_cols();
        let vis_rows = self.add_sw_visible_rows();
        let total_rows = self.filtered_installed_apps().len().div_ceil(cols);
        clamp_scroll_window(
            self.add_sw_sel / cols,
            &mut self.add_sw_scroll_row,
            vis_rows,
            total_rows,
        );
    }

    pub fn open_add_view(&mut self, tab: AddTab) -> UiCommand {
        self.view = ViewMode::AddView(tab);
        self.focus_region = FocusRegion::Primary;
        self.hover_pos = None;
        self.url_error = None;
        self.pending_confirm_target = None;
        match tab {
            AddTab::Software => {
                self.add_sw_filter.clear();
                self.add_sw_filter_edit = TextEdit::new();
                self.add_sw_sel = 0;
                self.add_sw_scroll_row = 0;
                self.installed_apps_loading = self.installed_apps.is_empty();
                UiCommand::ScanInstalledApps
            }
            AddTab::Files => {
                self.files_focus = FilesBtn::File;
                UiCommand::None
            }
            AddTab::Url => UiCommand::None,
        }
    }

    pub fn open_settings(&mut self) {
        self.hover_pos = None;
        self.hotkey_recording = false;
        self.settings_focus = None;
        self.settings_focus_visible = false;
        self.settings_hotkey_custom_focused = false;
        self.settings_grid_axis_rows = false;
        self.settings_scroll = 0;
        self.focus_region = FocusRegion::Primary;
        self.pending_confirm_target = None;
        self.pending_web_engine_confirm = None;
        self.view = ViewMode::Settings;
    }

    /// True when the Settings keyboard focus ring (accent card outline) is drawn on `row`.
    /// The ring is keyboard-only: pointer clicks anchor `settings_focus` without showing it.
    pub fn settings_row_focused(&self, row: usize) -> bool {
        self.settings_focus_visible && self.settings_focus == Some(row)
    }

    /// True when keyboard focus rings are visible and `focus_region` matches `region`.
    pub fn focus_visible_on(&self, region: FocusRegion) -> bool {
        self.keyboard_focus_visible && self.focus_region == region
    }

    /// True when the Grid `+ 添加` tile is actively focused in keyboard-navigation mode.
    pub fn is_grid_add_tile_focused(&self) -> bool {
        self.keyboard_focus_visible
            && self.focus_region == FocusRegion::Primary
            && self.grid_sel == self.shortcuts.len()
    }

    /// True when Grid shortcut `idx` is actively focused in keyboard-navigation mode.
    pub fn is_grid_shortcut_focused(&self, idx: usize) -> bool {
        self.keyboard_focus_visible
            && self.focus_region == FocusRegion::Primary
            && self.grid_sel == idx
    }

    pub fn open_edit_shortcut(&mut self, shortcut: &Shortcut) {
        self.hover_pos = None;
        self.edit_shortcut_id = Some(shortcut.id);
        self.edit_shortcut_kind = shortcut.kind;
        self.edit_shortcut_icon = shortcut.icon_path.clone();
        self.edit_name = shortcut.name.clone();
        self.edit_name_edit = TextEdit {
            cursor: shortcut.name.chars().count(),
            anchor: None,
        };
        self.edit_target = shortcut.target.clone();
        self.edit_target_edit = TextEdit {
            cursor: shortcut.target.chars().count(),
            anchor: None,
        };
        self.edit_focus = EditField::Name;
        self.edit_error = None;
        self.focus_region = FocusRegion::Primary;
        self.view = ViewMode::EditShortcut;
    }

    pub fn clear_edit_shortcut(&mut self) {
        self.edit_shortcut_id = None;
        self.edit_shortcut_icon = None;
        self.edit_name.clear();
        self.edit_name_edit = TextEdit::new();
        self.edit_target.clear();
        self.edit_target_edit = TextEdit::new();
        self.edit_focus = EditField::Name;
        self.edit_error = None;
    }

    /// True when the updater has news awaiting a user action: an update is available for
    /// download, or a verified installer is ready to install. Drives the persistent 「新版本」
    /// chip on the Grid footer so a pending update stays visible between toasts and across
    /// window hide/show cycles.
    pub fn update_pending(&self) -> bool {
        matches!(
            self.update_status,
            crate::updater::UpdateStatus::Available(_) | crate::updater::UpdateStatus::Ready { .. }
        )
    }

    /// Grid footer chip rect. Meaningful only when `update_pending()` is true.
    pub fn update_chip_rect(&self) -> Rect {
        let (win_w, win_h) = self.window_size();
        update_chip_rect_for_size(win_w, win_h)
    }

    pub fn open_action_panel_for(&mut self, target: SearchResult) -> UiCommand {
        self.prev_view_before_action = if self.view == ViewMode::ActionPanel {
            self.prev_view_before_action
        } else {
            self.view
        };
        self.hover_pos = None;
        self.pending_confirm_target = None;
        let req_target = target.target.clone();
        let req_kind = target.kind;
        self.action_target = Some(target);
        self.action_meta = None;
        self.action_sel = 0;
        self.focus_region = FocusRegion::Primary;
        self.view = ViewMode::ActionPanel;
        UiCommand::RequestFileMeta {
            target: req_target,
            kind: req_kind,
        }
    }

    /// Scroll the active scrollable view by `row_delta` (negative = up, positive = down).
    pub fn scroll(&mut self, row_delta: isize) {
        match self.view {
            ViewMode::Grid => {
                let max_scroll = self.grid_total_rows().saturating_sub(self.grid_rows()) as isize;
                self.grid_scroll_row =
                    (self.grid_scroll_row as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            ViewMode::SearchList => {
                let max_scroll =
                    self.results.len().saturating_sub(self.list_visible_rows()) as isize;
                self.list_scroll =
                    (self.list_scroll as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            ViewMode::AddView(AddTab::Software) => {
                let cols = self.grid_cols();
                let total_rows = self.filtered_installed_apps().len().div_ceil(cols);
                let max_scroll = total_rows.saturating_sub(self.add_sw_visible_rows()) as isize;
                self.add_sw_scroll_row =
                    (self.add_sw_scroll_row as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            ViewMode::Settings => {
                let max_scroll =
                    SETTINGS_ROW_COUNT.saturating_sub(self.settings_visible_rows()) as isize;
                self.settings_scroll =
                    (self.settings_scroll as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            ViewMode::WebEngines if self.web_engine_form.is_none() => {
                let max_scroll = self
                    .web_engines
                    .len()
                    .saturating_sub(self.web_engine_visible_rows())
                    as isize;
                self.web_engine_scroll =
                    (self.web_engine_scroll as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            ViewMode::AppSources => {
                let max_scroll = self
                    .app_source_row_count()
                    .saturating_sub(self.app_source_visible_rows())
                    as isize;
                self.app_source_scroll =
                    (self.app_source_scroll as isize + row_delta).clamp(0, max_scroll) as usize;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{HotkeyMode, ResultSource, ShortcutKind, ThemeMode};

    fn mk_shortcut(id: i64, name: &str, target: &str) -> Shortcut {
        Shortcut {
            id,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::App,
            icon_path: None,
            sort_order: id,
            grid_col: None,
            grid_row: None,
            use_count: 0,
            last_used: None,
            created_at: 0,
        }
    }

    fn mk_result(name: &str, target: &str, source: ResultSource) -> SearchResult {
        SearchResult {
            id: None,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::File,
            source,
            score: 100,
            use_count: 0,
        }
    }

    fn mk_update_info(version: &str) -> crate::updater::UpdateInfo {
        crate::updater::UpdateInfo {
            version: version.to_string(),
            html_url: "https://github.com/x/y/releases/latest".to_string(),
            installer_name: "rs-launcher-setup.exe".to_string(),
            installer_url: "https://example.com/rs-launcher-setup.exe".to_string(),
            installer_sha256: None,
            notes: String::new(),
        }
    }

    #[test]
    fn update_chip_pends_only_on_available_or_ready_and_opens_settings() {
        let mut s = UiState::default();
        assert!(!s.update_pending());

        s.update_status = crate::updater::UpdateStatus::Checking;
        assert!(!s.update_pending());
        s.update_status = crate::updater::UpdateStatus::UpToDate;
        assert!(!s.update_pending());
        s.update_status = crate::updater::UpdateStatus::Downloading(mk_update_info("9.9.9"));
        assert!(!s.update_pending());
        s.update_status = crate::updater::UpdateStatus::Failed("boom".into());
        assert!(!s.update_pending());

        s.update_status = crate::updater::UpdateStatus::Available(mk_update_info("9.9.9"));
        assert!(s.update_pending());
        let chip = s.update_chip_rect();
        let (w, h) = s.window_size();
        let gear = gear_btn_rect_for_size(w, h);
        assert_eq!(chip.right, gear.left - UPDATE_CHIP_GAP);
        assert!(chip.left >= OUTER_PAD);
        assert!(chip.top >= h - FOOTER_H);
        assert!(chip.bottom <= h);

        s.handle_click(chip.left + 4, chip.top + 4);
        assert_eq!(s.view, ViewMode::Settings);

        s.update_status = crate::updater::UpdateStatus::Ready {
            info: mk_update_info("9.9.9"),
            installer_path: std::path::PathBuf::from(r"C:\updates\rs-launcher-setup.exe"),
        };
        assert!(s.update_pending());

        // Without a pending update the same spot is inert and stays on the grid.
        let mut s2 = UiState::default();
        s2.handle_click(chip.left + 4, chip.top + 4);
        assert_eq!(s2.view, ViewMode::Grid);
    }

    #[test]
    fn exact_eight_action_items_match_spec() {
        let labels: Vec<&str> = ActionItem::ALL.iter().map(|a| a.label()).collect();
        assert_eq!(
            labels,
            vec![
                "打开",
                "打开方式",
                "以管理员身份运行",
                "打开文件所在位置",
                "复制完整文件路径",
                "复制",
                "剪切",
                "属性",
            ]
        );
    }

    #[test]
    fn grid_navigation_and_scrolling() {
        let mut s = UiState::default();
        let shortcuts: Vec<Shortcut> = (0..35)
            .map(|i| mk_shortcut(i + 1, &format!("App{i}"), &format!(r"C:\app{i}.exe")))
            .collect();
        s.set_shortcuts(shortcuts);
        assert_eq!(s.grid_total_items(), 36); // 35 + AddTile
        assert_eq!(s.grid_scroll_row, 0);

        s.handle_key(Key::Right);
        assert_eq!(s.grid_sel, 1);
        s.handle_key(Key::Left);
        assert_eq!(s.grid_sel, 0);

        for _ in 0..4 {
            s.handle_key(Key::Down);
        }
        // Row 3 col 6 is reserved for AddTile, so index 27 sits at row 4 col 0.
        assert_eq!(s.grid_sel, 27);
        assert_eq!(s.grid_scroll_row, 1);

        s.handle_key(Key::End);
        assert_eq!(s.grid_sel, 34);
        assert_eq!(s.grid_scroll_row, 2);

        // Jumping to the fixed AddTile and pressing Enter opens AddView.
        s.grid_sel = s.shortcuts.len();
        s.ensure_grid_visible();
        let cmd = s.handle_key(Key::Enter);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Software));
        assert_eq!(cmd, UiCommand::ScanInstalledApps);

        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);

        assert_eq!(s.handle_key(Key::Escape), UiCommand::HideWindow);
    }

    #[test]
    fn sparse_grid_navigation_follows_coordinates_and_scroll_keeps_add_tile_fixed() {
        let mut s = UiState::default();
        let mut a = mk_shortcut(1, "A", r"C:\a.exe");
        a.grid_row = Some(0);
        a.grid_col = Some(0);
        let mut b = mk_shortcut(2, "B", r"C:\b.exe");
        b.grid_row = Some(0);
        b.grid_col = Some(5);
        let mut c = mk_shortcut(3, "C", r"C:\c.exe");
        c.grid_row = Some(2);
        c.grid_col = Some(4);
        let mut d = mk_shortcut(4, "D", r"C:\d.exe");
        d.grid_row = Some(4);
        d.grid_col = Some(6);
        s.set_shortcuts(vec![a, b, c, d]);

        assert_eq!(s.grid_item_pos(0), Some((0, 0)));
        assert_eq!(s.grid_item_pos(1), Some((0, 5)));
        assert_eq!(s.grid_item_pos(2), Some((2, 4)));
        assert_eq!(s.grid_item_pos(3), Some((4, 6)));

        // Right jumps across empty cells in reading order: A -> B -> C -> AddTile -> D.
        s.handle_key(Key::Right);
        assert_eq!(s.grid_sel, 1);
        s.handle_key(Key::Down);
        assert_eq!(s.grid_sel, 2); // C at (2, 4) is closest col to B at (0, 5)
        s.handle_key(Key::Up);
        assert_eq!(s.grid_sel, 1);
        s.handle_key(Key::End);
        assert_eq!(s.grid_sel, 3); // D at (4, 6)
        assert_eq!(s.grid_scroll_row, 1);
        // Scrolling must not displace D or move the fixed AddTile coordinate.
        assert_eq!(s.grid_item_pos(3), Some((4, 6)));
        assert_eq!(s.add_tile_pos(), (3, 6));
        s.handle_key(Key::Home);
        assert_eq!(s.grid_sel, 0);
        assert_eq!(s.grid_scroll_row, 0);
    }

    #[test]
    fn small_grid_keeps_full_subview_window_size() {
        let mut s = UiState::default();
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2;
        assert_eq!(s.window_size(), (424, 280));
        s.open_settings();
        assert_eq!(s.window_size(), (WIN_W, WIN_H));
        s.view = ViewMode::ActionPanel;
        assert_eq!(s.window_size(), (WIN_W, WIN_H));
        s.view = ViewMode::AddView(AddTab::Files);
        assert_eq!(s.window_size(), (WIN_W, WIN_H));
    }

    #[test]
    fn typing_from_grid_transitions_to_search_list_and_back() {
        let mut s = UiState::default();
        let cmd = s.handle_key(Key::Char('n'));
        assert_eq!(s.view, ViewMode::SearchList);
        assert_eq!(s.query, "n");
        assert_eq!(cmd, UiCommand::QueryChanged("n".into()));

        let cmd2 = s.handle_key(Key::Char('o'));
        assert_eq!(s.query, "no");
        assert_eq!(cmd2, UiCommand::QueryChanged("no".into()));

        s.handle_key(Key::Backspace);
        assert_eq!(s.view, ViewMode::SearchList);
        let cmd3 = s.handle_key(Key::Backspace);
        assert_eq!(s.view, ViewMode::Grid);
        assert_eq!(cmd3, UiCommand::QueryChanged(String::new()));
    }

    #[test]
    fn refresh_results_keeps_selection_on_same_target_and_clears_pending() {
        let mut s = UiState::default();
        s.handle_key(Key::Char('r'));
        s.set_results(vec![
            mk_result("Alpha.txt", r"C:\Alpha.txt", ResultSource::Shortcut),
            mk_result("Beta.txt", r"C:\Beta.txt", ResultSource::InstalledApp),
            mk_result("Gamma.txt", r"C:\Gamma.txt", ResultSource::Everything),
        ]);
        s.search_pending = true;
        s.handle_key(Key::Down);
        s.handle_key(Key::Down);
        assert_eq!(s.list_sel, 2);

        // Phase-2 batch shifts the selected target to a new index: selection follows it.
        s.refresh_results(vec![
            mk_result("New0.txt", r"C:\New0.txt", ResultSource::Everything),
            mk_result("Alpha.txt", r"C:\Alpha.txt", ResultSource::Shortcut),
            mk_result("Gamma.txt", r"C:\Gamma.txt", ResultSource::Everything),
            mk_result("Beta.txt", r"C:\Beta.txt", ResultSource::InstalledApp),
        ]);
        assert!(!s.search_pending);
        assert_eq!(s.list_sel, 2);
        assert_eq!(s.results[s.list_sel].target, r"C:\Gamma.txt");

        // Target disappears and the list shrinks: selection clamps into the new range.
        s.refresh_results(vec![
            mk_result("Alpha.txt", r"C:\Alpha.txt", ResultSource::Shortcut),
            mk_result("Beta.txt", r"C:\Beta.txt", ResultSource::InstalledApp),
        ]);
        assert_eq!(s.list_sel, 1);
        assert_eq!(s.results[s.list_sel].target, r"C:\Beta.txt");

        // Empty phase-2 batch resets cursor and scroll.
        s.list_scroll = 1;
        s.refresh_results(Vec::new());
        assert_eq!(s.list_sel, 0);
        assert_eq!(s.list_scroll, 0);
        assert!(!s.search_pending);
    }

    #[test]
    fn reset_for_show_clears_search_pending() {
        let mut s = UiState::default();
        s.handle_key(Key::Char('r'));
        s.search_pending = true;
        s.reset_for_show();
        assert!(!s.search_pending);
        assert_eq!(s.view, ViewMode::Grid);
    }

    #[test]
    fn search_list_action_panel_roundtrip() {
        let mut s = UiState::default();
        s.handle_key(Key::Char('a'));
        s.set_results(vec![
            mk_result("Alpha.txt", r"C:\Alpha.txt", ResultSource::Everything),
            mk_result("Beta.txt", r"C:\Beta.txt", ResultSource::Everything),
        ]);

        s.handle_key(Key::Down);
        assert_eq!(s.list_sel, 1);

        // → is a plain caret key in SearchList now: it must not open the ActionPanel.
        let right = s.handle_key(Key::Right);
        assert_eq!(right, UiCommand::None);
        assert_eq!(s.view, ViewMode::SearchList);

        let cmd = s.handle_key(Key::Tab);
        assert_eq!(s.view, ViewMode::ActionPanel);
        assert_eq!(
            cmd,
            UiCommand::RequestFileMeta {
                target: r"C:\Beta.txt".into(),
                kind: ShortcutKind::File,
            }
        );

        for _ in 0..3 {
            s.handle_key(Key::Down);
        }
        assert_eq!(ActionItem::ALL[s.action_sel], ActionItem::Reveal);
        let exec = s.handle_key(Key::Enter);
        assert_eq!(
            exec,
            UiCommand::ExecuteAction {
                action: ActionItem::Reveal,
                target: r"C:\Beta.txt".into(),
                kind: ShortcutKind::File,
            }
        );
        assert_eq!(s.view, ViewMode::SearchList);
    }

    #[test]
    fn hit_tests_cover_grid_list_quick_btns_action_tabs_and_settings() {
        let mut s = UiState::default();
        s.set_shortcuts(vec![mk_shortcut(1, "VS Code", r"C:\Code.exe")]);

        let c0 = grid_cell_rect(0, 0);
        assert_eq!(
            s.hit_test_grid(c0.left + 10, c0.top + 10),
            Some(GridHit::Shortcut(0))
        );
        let c1 = grid_cell_rect(s.grid_rows() - 1, s.grid_cols() - 1);
        assert_eq!(
            s.hit_test_grid(c1.left + 10, c1.top + 10),
            Some(GridHit::AddTile)
        );
        let gear = gear_btn_rect_for_size(WIN_W, WIN_H);
        s.handle_click(gear.left + 5, gear.top + 5);
        assert_eq!(s.view, ViewMode::Settings);

        let dk = settings_theme_btn_rect_w(ThemeMode::Dark, WIN_W);
        let cmd = s.handle_click(dk.left + 10, dk.top + 10);
        assert_eq!(s.settings.theme, ThemeMode::Dark);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));

        let dc = settings_hotkey_btn_rect_w(HotkeyMode::DoubleCtrl, WIN_W);
        s.handle_click(dc.left + 10, dc.top + 10);
        assert_eq!(s.settings.hotkey, HotkeyMode::DoubleCtrl);

        let tg = settings_autostart_toggle_rect_w(WIN_W);
        let cmd = s.handle_click(tg.left + 10, tg.top + 10);
        assert!(s.settings.autostart);
        assert!(matches!(
            cmd,
            UiCommand::UpdateSettings {
                prev_autostart: false,
                ..
            }
        ));

        s.handle_click(BACK_BTN_RECT.left + 5, BACK_BTN_RECT.top + 5);
        assert_eq!(s.view, ViewMode::Grid);

        s.view = ViewMode::SearchList;
        s.set_results(vec![mk_result(
            "Notes",
            r"C:\Notes.txt",
            ResultSource::Everything,
        )]);
        let (pin, reveal) = list_quick_btn_rects_w(0, WIN_W);
        assert_eq!(
            s.hit_test_list_quick_btn(pin.left + 5, pin.top + 5),
            Some((0, ListQuickBtn::Pin))
        );
        assert_eq!(
            s.hit_test_list_quick_btn(reveal.left + 5, reveal.top + 5),
            Some((0, ListQuickBtn::Reveal))
        );

        let ar = action_row_rect(4);
        assert_eq!(
            s.hit_test_action(ar.left + 10, ar.top + 10),
            Some(ActionItem::CopyPath)
        );

        let tr = add_tab_rect(AddTab::Url);
        assert_eq!(
            s.hit_test_add_tab(tr.left + 10, tr.top + 10),
            Some(AddTab::Url)
        );
    }

    #[test]
    fn add_url_validation_and_keyboard_input() {
        let mut s = UiState::default();
        s.open_add_view(AddTab::Url);

        let cmd = s.handle_key(Key::Enter);
        assert_eq!(cmd, UiCommand::None);
        assert!(s.url_error.is_some());

        for c in "GitHub".chars() {
            s.handle_key(Key::Char(c));
        }
        s.handle_key(Key::Tab);
        for c in "github.com".chars() {
            s.handle_key(Key::Char(c));
        }
        let cmd = s.handle_key(Key::Enter);
        assert_eq!(
            cmd,
            UiCommand::AddShortcut {
                name: "GitHub".into(),
                target: "https://github.com".into(),
                kind: ShortcutKind::Url,
            }
        );
        assert_eq!(s.view, ViewMode::Grid);
        assert!(s.url_title.is_empty() && s.url_value.is_empty());

        s.open_add_view(AddTab::Url);
        s.url_value = "https://bad url.com".into();
        assert!(s.validate_url_form().is_err());

        s.url_value = "notadomain".into();
        assert!(s.validate_url_form().is_err());
        s.url_value = "localhost".into();
        assert_eq!(
            s.validate_url_form().unwrap(),
            ("localhost".into(), "https://localhost".into())
        );

        s.url_title.clear();
        s.url_value = "https://docs.rs/rusqlite".into();
        let (title, url) = s.validate_url_form().unwrap();
        assert_eq!(title, "docs.rs");
        assert_eq!(url, "https://docs.rs/rusqlite");
    }

    #[test]
    fn list_scrolling_clamps_properly() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            ..Default::default()
        };
        s.set_results(
            (0..15)
                .map(|i| {
                    mk_result(
                        &format!("F{i}"),
                        &format!(r"C:\f{i}"),
                        ResultSource::Everything,
                    )
                })
                .collect(),
        );
        for _ in 0..8 {
            s.handle_key(Key::Down);
        }
        assert_eq!(s.list_sel, 8);
        assert_eq!(s.list_scroll, 3);
        s.scroll(100);
        assert_eq!(s.list_scroll, 9);
        s.scroll(-100);
        assert_eq!(s.list_scroll, 0);
    }

    #[test]
    fn custom_grid_size_anchors_top_left_and_updates_window() {
        let mut s = UiState::default();
        s.set_shortcuts(vec![
            mk_shortcut(1, "A", r"C:\a.exe"),
            mk_shortcut(2, "B", r"C:\b.exe"),
        ]);
        let (w0, h0) = s.window_size();
        let top_left_before = grid_cell_rect(0, 0);

        s.open_settings();
        let (_, _, cols_plus) = settings_grid_stepper_rects_w(false, s.window_size().0);
        assert_eq!(
            s.hit_test_settings(cols_plus.left + 5, cols_plus.top + 5),
            Some(SettingsHit::GridCols(1))
        );
        s.handle_click(cols_plus.left + 5, cols_plus.top + 5);
        assert_eq!(s.grid_cols(), 8);

        let (_, _, rows_plus) = settings_grid_stepper_rects_w(true, s.window_size().0);
        assert_eq!(
            s.hit_test_settings(rows_plus.left + 5, rows_plus.top + 5),
            Some(SettingsHit::GridRows(1))
        );
        s.handle_click(rows_plus.left + 5, rows_plus.top + 5);
        assert_eq!(s.grid_rows(), 5);

        s.view = ViewMode::Grid;
        let (w1, h1) = s.window_size();
        assert!(w1 > w0 && h1 > h0);
        assert_eq!(grid_cell_rect(0, 0), top_left_before);
        assert_eq!(
            s.hit_test_grid(top_left_before.left + 10, top_left_before.top + 10),
            Some(GridHit::Shortcut(0))
        );
        let gear = gear_btn_rect_for_size(w1, h1);
        s.handle_click(gear.left + 5, gear.top + 5);
        assert_eq!(s.view, ViewMode::Settings);
    }

    #[test]
    fn leading_whitespace_on_grid_does_not_open_a_blank_search() {
        let mut s = UiState::default();
        let cmd = s.handle_key(Key::Char(' '));
        assert_eq!(cmd, UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);
        assert!(s.query.is_empty());

        // Whitespace after a real character is still accepted.
        s.handle_key(Key::Char('a'));
        s.handle_key(Key::Char(' '));
        assert_eq!(s.query, "a ");
        assert_eq!(s.view, ViewMode::SearchList);
    }

    #[test]
    fn clicking_search_bar_on_grid_browses_blank_search_and_esc_returns() {
        let mut s = UiState::default();
        let bar = search_bar_rect_w(WIN_W);
        let cmd = s.handle_click(bar.left + 30, bar.top + 20);
        assert_eq!(cmd, UiCommand::None);
        assert_eq!(s.view, ViewMode::SearchList);
        assert!(s.query.is_empty());
        // Clicking the bar must not be mistaken for a shortcut launch.
        assert!(!matches!(cmd, UiCommand::Launch { .. }));

        s.handle_key(Key::Char('r'));
        assert_eq!(s.query, "r");
        let esc = s.handle_key(Key::Escape);
        assert_eq!(esc, UiCommand::QueryChanged(String::new()));
        assert_eq!(s.view, ViewMode::Grid);
        assert!(s.query.is_empty());
    }

    #[test]
    fn clear_button_clears_query_and_returns_to_grid() {
        let mut s = UiState::default();
        s.handle_key(Key::Char('r'));
        s.handle_key(Key::Char('e'));
        s.set_results(vec![mk_result(
            "readme",
            r"C:\readme.txt",
            ResultSource::Everything,
        )]);
        let clear = s.search_clear_btn_rect();
        assert!(clear.right <= s.window_size().0 - OUTER_PAD);
        let cmd = s.handle_click(clear.left + 4, clear.top + 4);
        assert_eq!(cmd, UiCommand::QueryChanged(String::new()));
        assert_eq!(s.view, ViewMode::Grid);
        assert!(s.query.is_empty());
        assert!(s.results.is_empty());
        assert_eq!(s.query_edit, TextEdit::new());
    }

    #[test]
    fn recent_searches_render_as_chips_only_when_empty_and_click_backfills() {
        let mut s = UiState::default();
        s.set_recent_searches(vec![
            "readme".into(),
            "  ".into(),
            "?gg rust".into(),
            "notepad".into(),
            "a".into(),
            "b".into(),
        ]);
        assert_eq!(
            s.visible_recent_searches(),
            &[
                "readme".to_string(),
                "?gg rust".to_string(),
                "notepad".to_string(),
                "a".to_string()
            ]
        );
        assert_eq!(s.visible_recent_count(), 4);
        assert!(s.recent_chips_visible());

        // Pending searches and non-empty result lists hide the chips.
        s.search_pending = true;
        assert!(!s.recent_chips_visible());
        s.search_pending = false;
        s.results = vec![mk_result(
            "readme",
            r"C:\readme.txt",
            ResultSource::Everything,
        )];
        assert!(!s.recent_chips_visible());
        s.results.clear();
        assert!(s.recent_chips_visible());

        s.view = ViewMode::SearchList;
        s.query = "qqzzxxjj".into();
        let (win_w, win_h) = s.window_size();
        let chip1 = recent_chip_rect(1, 4, win_w, win_h);
        let cmd = s.handle_click(chip1.left + 10, chip1.top + 10);
        assert_eq!(cmd, UiCommand::QueryChanged("?gg rust".into()));
        assert_eq!(s.query, "?gg rust");
        assert_eq!(s.view, ViewMode::SearchList);
        assert_eq!(s.query_edit.cursor, "?gg rust".chars().count());
        // Clicking the empty area around the chips does nothing.
        let empty = s.handle_click(4, 300);
        assert_eq!(empty, UiCommand::None);
        assert_eq!(s.query, "?gg rust");
    }

    #[test]
    fn narrow_4x2_recent_chips_match_hover_and_click_hit_tests_above_footer() {
        let mut s = UiState::default();
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2;
        s.view = ViewMode::SearchList;
        s.set_recent_searches(vec![
            "alpha".into(),
            "beta".into(),
            "gamma".into(),
            "delta".into(),
        ]);

        let (win_w, win_h) = s.window_size();
        assert_eq!((win_w, win_h), (424, 280));
        let footer_top = win_h - FOOTER_H;

        for (i, expected) in ["alpha", "beta", "gamma", "delta"].iter().enumerate() {
            s.results.clear();
            s.query.clear();
            let chip = recent_chip_rect(i, 4, win_w, win_h);
            assert!(chip.left >= OUTER_PAD);
            assert!(chip.right <= win_w - OUTER_PAD);
            assert!(chip.bottom <= footer_top - RECENT_FOOTER_MARGIN);

            let cx = chip.left + chip.width() / 2;
            let cy = chip.top + chip.height() / 2;
            s.hover_pos = None;
            assert!(s.handle_hover(cx, cy));
            let cmd = s.handle_click(cx, cy);
            assert_eq!(cmd, UiCommand::QueryChanged((*expected).to_string()));
        }
    }

    #[test]
    fn blank_query_empty_state_offers_help_and_recent_chips() {
        let mut s = UiState::default();
        let bar = search_bar_rect_w(WIN_W);
        s.handle_click(bar.left + 20, bar.top + 20);
        assert_eq!(s.view, ViewMode::SearchList);
        let copy = search_empty_copy(&s);
        assert_eq!(copy.title, "输入关键词开始搜索");
        assert!(!s.recent_chips_visible());

        s.set_recent_searches(vec!["readme".into()]);
        assert!(s.recent_chips_visible());
        let n = s.visible_recent_count();
        let (win_w, win_h) = s.window_size();
        let chip = recent_chip_rect(0, n, win_w, win_h);
        // Typing into a blank search box continues normally.
        s.handle_key(Key::Char('n'));
        assert_eq!(s.query, "n");
        let _ = chip;
    }

    #[test]
    fn storage_temporary_persists_across_reset_and_badge_avoids_footer_controls() {
        let mut s = UiState::default();
        assert!(!s.storage_temporary);
        s.storage_temporary = true;
        s.reset_for_show();
        assert!(
            s.storage_temporary,
            "temporary-storage warning must persist across window reopen"
        );

        let (w, h) = s.window_size();
        let gear = gear_btn_rect_for_size(w, h);
        let chip = update_chip_rect_for_size(w, h);

        let badge_with_chip = temp_storage_badge_rect_for_size(w, h, true, true);
        assert!(badge_with_chip.right <= chip.left - UPDATE_CHIP_GAP);
        assert_eq!(badge_with_chip.width(), TEMP_STORAGE_BADGE_W);

        let badge_with_gear = temp_storage_badge_rect_for_size(w, h, true, false);
        assert!(badge_with_gear.right <= gear.left - UPDATE_CHIP_GAP);

        let badge_no_gear = temp_storage_badge_rect_for_size(w, h, false, false);
        assert_eq!(badge_no_gear.right, w - OUTER_PAD);
    }
}
