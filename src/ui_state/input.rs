//! Hit-testing, URL form validation, mouse click handling, and keyboard navigation for `UiState`.

use crate::everything_mgr::EverythingStatus;
use crate::model::{CommandShell, HotkeyMode, ResultSource, SearchResult, ShortcutKind, ThemeMode};

use super::UiState;
use super::layout::{
    BACK_BTN_RECT, EDIT_CANCEL_BTN, PICK_FILE_BTN, PICK_FOLDER_BTN, SETTINGS_ROW_COUNT,
    SETTINGS_ROW_GAP, SETTINGS_ROW_H, URL_SUBMIT_BTN, action_row_rect, add_portable_btn_h,
    add_sw_cell_rect, add_tab_rect, app_source_action_btn_rect_w, app_source_row_rect_w,
    app_source_row_toggle_rect_w, app_sources_add_btn_rect_w, app_sources_rescan_btn_rect_w,
    gear_btn_rect_for_size, list_quick_btn_rects_w, list_row_rect_w, offset_rect_y,
    recent_chip_rect, search_bar_rect_w, settings_admin_btn_rect_w,
    settings_app_sources_btn_rect_w, settings_autostart_toggle_rect_w,
    settings_command_shell_btn_rect_w, settings_confirm_sys_toggle_rect_w,
    settings_everything_btn_rect_w, settings_grid_stepper_rects_w, settings_hotkey_btn_rect_w,
    settings_hotkey_custom_btn_rect_w, settings_keep_cmd_shell_open_toggle_rect_w,
    settings_row_rect_w, settings_theme_btn_rect_w, settings_update_btn_rect_w,
    settings_web_engine_default_btn_rect_w, settings_web_engines_btn_rect_w, url_title_input_w,
    url_value_input_w, web_engine_action_btn_rect_w, web_engine_add_btn_rect_w,
    web_engine_cancel_btn_rect, web_engine_field_rect_w, web_engine_reset_btn_rect_w,
    web_engine_row_rect_w, web_engine_row_toggle_rect_w, web_engine_save_btn_rect,
};
use super::presentation::{
    result_can_close_window, result_can_pin, result_can_reveal, result_supports_action_panel,
    shortcut_supports_action_panel,
};
use super::types::{
    ActionItem, AddTab, AppSourceAction, AppSourceHit, BuiltinAppSource, EditField, FilesBtn,
    FocusRegion, GridHit, Key, ListQuickBtn, SettingsHit, UiCommand, UrlField, ViewMode,
    WebEngineAction, WebEngineConfirm, WebEngineField, WebEngineForm, WebEngineHit,
};

impl UiState {
    // ── Hit-testing ──────────────────────────────────────────────────────────────────────────────

    pub fn hit_test_list(&self, x: i32, y: i32) -> Option<usize> {
        let (win_w, _) = self.window_size();
        for vr in 0..self.list_visible_rows() {
            let idx = self.list_scroll + vr;
            if idx >= self.results.len() {
                return None;
            }
            if list_row_rect_w(vr, win_w).contains(x, y) {
                return Some(idx);
            }
        }
        None
    }

    pub fn hit_test_list_quick_btn(&self, x: i32, y: i32) -> Option<(usize, ListQuickBtn)> {
        let vis = self.list_visible_rows();
        if self.list_sel < self.list_scroll || self.list_sel >= self.list_scroll + vis {
            return None;
        }
        if self.list_sel >= self.results.len() {
            return None;
        }
        let (win_w, _) = self.window_size();
        let vr = self.list_sel - self.list_scroll;
        let r = &self.results[self.list_sel];
        let (pin, reveal) = list_quick_btn_rects_w(vr, win_w);
        if pin.contains(x, y) && result_can_pin(r) {
            Some((self.list_sel, ListQuickBtn::Pin))
        } else if reveal.contains(x, y) && result_can_reveal(r) {
            Some((self.list_sel, ListQuickBtn::Reveal))
        } else if reveal.contains(x, y) && result_can_close_window(r) {
            Some((self.list_sel, ListQuickBtn::CloseWindow))
        } else {
            None
        }
    }

    pub fn hit_test_action(&self, x: i32, y: i32) -> Option<ActionItem> {
        for (i, &item) in ActionItem::ALL.iter().enumerate() {
            if action_row_rect(i).contains(x, y) {
                return Some(item);
            }
        }
        None
    }

    pub fn hit_test_add_tab(&self, x: i32, y: i32) -> Option<AddTab> {
        AddTab::ALL
            .into_iter()
            .find(|&tab| add_tab_rect(tab).contains(x, y))
    }

    pub fn hit_test_add_software(&self, x: i32, y: i32) -> Option<usize> {
        let cols = self.grid_cols();
        let vis_rows = self.add_sw_visible_rows();
        let total = self.filtered_installed_apps().len();
        for vr in 0..vis_rows {
            for col in 0..cols {
                let idx = (self.add_sw_scroll_row + vr) * cols + col;
                if idx >= total {
                    return None;
                }
                if add_sw_cell_rect(vr, col).contains(x, y) {
                    return Some(idx);
                }
            }
        }
        None
    }

    /// Visual row index whose card contains `(x, y)` (accounting for `settings_scroll`), or
    /// `None` outside all visible rows. Pointer clicks anchor the keyboard focus to this row,
    /// so the index always matches what is on screen no matter how rows are ordered.
    pub fn settings_row_at(&self, x: i32, y: i32) -> Option<usize> {
        let (win_w, _) = self.window_size();
        let scroll = self.settings_scroll;
        let vis = self.settings_visible_rows();
        let dy = -(scroll as i32) * (SETTINGS_ROW_H + SETTINGS_ROW_GAP);
        (scroll..(scroll + vis).min(SETTINGS_ROW_COUNT))
            .find(|&row| offset_rect_y(settings_row_rect_w(row, win_w), dy).contains(x, y))
    }

    pub fn hit_test_settings(&self, x: i32, y: i32) -> Option<SettingsHit> {
        let (win_w, _) = self.window_size();
        let scroll = self.settings_scroll;
        let vis = self.settings_visible_rows();
        let dy = -(scroll as i32) * (SETTINGS_ROW_H + SETTINGS_ROW_GAP);
        let row_vis = |r: usize| r >= scroll && r < scroll + vis;

        if row_vis(0) {
            for mode in [HotkeyMode::AltSpace, HotkeyMode::DoubleCtrl] {
                if offset_rect_y(settings_hotkey_btn_rect_w(mode, win_w), dy).contains(x, y) {
                    return Some(SettingsHit::Hotkey(mode));
                }
            }
            if offset_rect_y(settings_hotkey_custom_btn_rect_w(win_w), dy).contains(x, y) {
                return Some(SettingsHit::HotkeyCustom);
            }
        }
        if row_vis(1) {
            for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
                if offset_rect_y(settings_theme_btn_rect_w(mode, win_w), dy).contains(x, y) {
                    return Some(SettingsHit::Theme(mode));
                }
            }
        }
        if row_vis(2) && offset_rect_y(settings_autostart_toggle_rect_w(win_w), dy).contains(x, y) {
            return Some(SettingsHit::AutostartToggle);
        }
        if row_vis(4) && offset_rect_y(settings_confirm_sys_toggle_rect_w(win_w), dy).contains(x, y)
        {
            return Some(SettingsHit::ConfirmSysCommandsToggle);
        }
        // Disabled steppers (already at min/max) are not hit-testable so clicking them is a
        // no-op and never emits a redundant `UpdateSettings` command.
        if row_vis(3) {
            let cols = self.grid_cols();
            let (cm, _, cp) = settings_grid_stepper_rects_w(false, win_w);
            if offset_rect_y(cm, dy).contains(x, y) && cols > crate::model::MIN_GRID_COLS {
                return Some(SettingsHit::GridCols(-1));
            }
            if offset_rect_y(cp, dy).contains(x, y) && cols < crate::model::MAX_GRID_COLS {
                return Some(SettingsHit::GridCols(1));
            }
            let rows = self.grid_rows();
            let (rm, _, rp) = settings_grid_stepper_rects_w(true, win_w);
            if offset_rect_y(rm, dy).contains(x, y) && rows > crate::model::MIN_GRID_ROWS {
                return Some(SettingsHit::GridRows(-1));
            }
            if offset_rect_y(rp, dy).contains(x, y) && rows < crate::model::MAX_GRID_ROWS {
                return Some(SettingsHit::GridRows(1));
            }
        }
        if row_vis(5)
            && matches!(
                self.everything_status,
                EverythingStatus::StartFailed { .. } | EverythingStatus::NotInstalled
            )
            && offset_rect_y(settings_everything_btn_rect_w(win_w), dy).contains(x, y)
        {
            return Some(SettingsHit::EverythingAction);
        }
        if row_vis(6)
            && !self.is_admin
            && offset_rect_y(settings_admin_btn_rect_w(win_w), dy).contains(x, y)
        {
            return Some(SettingsHit::RestartAsAdmin);
        }
        if row_vis(7)
            && !self.update_status.is_busy()
            && offset_rect_y(settings_update_btn_rect_w(win_w), dy).contains(x, y)
        {
            return Some(SettingsHit::UpdateAction);
        }
        if row_vis(8) {
            if self.web_engines.iter().filter(|e| e.enabled).count() > 1
                && offset_rect_y(settings_web_engine_default_btn_rect_w(win_w), dy).contains(x, y)
            {
                return Some(SettingsHit::CycleDefaultWebEngine);
            }
            if offset_rect_y(settings_web_engines_btn_rect_w(win_w), dy).contains(x, y) {
                return Some(SettingsHit::OpenWebEngines);
            }
        }
        if row_vis(9) {
            for shell in [
                CommandShell::Cmd,
                CommandShell::PowerShell,
                CommandShell::WindowsTerminal,
            ] {
                if offset_rect_y(settings_command_shell_btn_rect_w(shell, win_w), dy).contains(x, y)
                {
                    return Some(SettingsHit::CommandShell(shell));
                }
            }
        }
        if row_vis(10)
            && offset_rect_y(settings_keep_cmd_shell_open_toggle_rect_w(win_w), dy).contains(x, y)
        {
            return Some(SettingsHit::KeepCmdShellOpenToggle);
        }
        if row_vis(11) && offset_rect_y(settings_app_sources_btn_rect_w(win_w), dy).contains(x, y) {
            return Some(SettingsHit::OpenAppSources);
        }
        None
    }

    pub fn app_source_action_enabled(&self, action: AppSourceAction) -> bool {
        let total = self.app_source_row_count();
        if self.app_source_sel >= total {
            return false;
        }
        match action {
            AppSourceAction::ToggleEnabled => true,
            AppSourceAction::Remove => self.app_source_sel >= BuiltinAppSource::COUNT,
        }
    }

    pub fn hit_test_app_sources(&self, x: i32, y: i32) -> Option<AppSourceHit> {
        let (win_w, win_h) = self.window_size();
        if app_sources_add_btn_rect_w(win_w).contains(x, y) {
            return Some(AppSourceHit::AddBtn);
        }
        if !self.installed_apps_loading && app_sources_rescan_btn_rect_w(win_w).contains(x, y) {
            return Some(AppSourceHit::RescanBtn);
        }
        let vis = self.app_source_visible_rows();
        let total = self.app_source_row_count();
        for vr in 0..vis {
            let idx = self.app_source_scroll + vr;
            if idx >= total {
                break;
            }
            if app_source_row_toggle_rect_w(vr, win_w).contains(x, y) {
                return Some(AppSourceHit::RowToggle(idx));
            }
            if app_source_row_rect_w(vr, win_w).contains(x, y) {
                return Some(AppSourceHit::Row(idx));
            }
        }
        for action in AppSourceAction::ALL {
            if self.app_source_action_enabled(action)
                && app_source_action_btn_rect_w(action, win_w, win_h).contains(x, y)
            {
                return Some(AppSourceHit::Action(action));
            }
        }
        None
    }

    pub fn web_engine_action_enabled(&self, action: WebEngineAction) -> bool {
        let Some(eng) = self.web_engines.get(self.web_engine_sel) else {
            return false;
        };
        match action {
            WebEngineAction::SetDefault => !eng.is_default,
            WebEngineAction::ToggleEnabled => !eng.is_default,
            WebEngineAction::Edit => true,
            WebEngineAction::MoveUp => self.web_engine_sel > 0,
            WebEngineAction::MoveDown => self.web_engine_sel + 1 < self.web_engines.len(),
            WebEngineAction::Delete => !eng.is_default,
        }
    }

    pub fn hit_test_web_engines(&self, x: i32, y: i32) -> Option<WebEngineHit> {
        let (win_w, win_h) = self.window_size();
        if self.web_engine_form.is_some() {
            for field in WebEngineField::ALL {
                if web_engine_field_rect_w(field, win_w).contains(x, y) {
                    return Some(WebEngineHit::FormField(field));
                }
            }
            if web_engine_save_btn_rect().contains(x, y) {
                return Some(WebEngineHit::FormSave);
            }
            if web_engine_cancel_btn_rect().contains(x, y) {
                return Some(WebEngineHit::FormCancel);
            }
            return None;
        }
        if web_engine_add_btn_rect_w(win_w).contains(x, y) {
            return Some(WebEngineHit::AddBtn);
        }
        if web_engine_reset_btn_rect_w(win_w).contains(x, y) {
            return Some(WebEngineHit::ResetBtn);
        }
        let vis = self.web_engine_visible_rows();
        for vr in 0..vis {
            let idx = self.web_engine_scroll + vr;
            if idx >= self.web_engines.len() {
                break;
            }
            if !self.web_engines[idx].is_default
                && web_engine_row_toggle_rect_w(vr, win_w).contains(x, y)
            {
                return Some(WebEngineHit::RowToggle(idx));
            }
            if web_engine_row_rect_w(vr, win_w).contains(x, y) {
                return Some(WebEngineHit::Row(idx));
            }
        }
        for action in WebEngineAction::ALL {
            if self.web_engine_action_enabled(action)
                && web_engine_action_btn_rect_w(action, win_w, win_h).contains(x, y)
            {
                return Some(WebEngineHit::Action(action));
            }
        }
        None
    }

    /// Validates the active WebEngine add/edit form fields.
    /// Returns `Ok((editing_id, keyword, label, url_template, home_url))` or `Err(message)`.
    pub fn validate_web_engine_form(
        &self,
    ) -> Result<(Option<i64>, String, String, String, String), String> {
        let Some(form) = &self.web_engine_form else {
            return Err("未打开编辑表单".to_string());
        };
        let label = form.label.trim();
        if label.is_empty() {
            return Err("请输入搜索引擎名称".to_string());
        }
        let kw = form.keyword.trim().to_ascii_lowercase();
        if kw.chars().any(char::is_whitespace) {
            return Err("关键词不能包含空格".to_string());
        }
        if !kw.is_empty()
            && self
                .web_engines
                .iter()
                .any(|e| Some(e.id) != form.editing_id && e.keyword.eq_ignore_ascii_case(&kw))
        {
            return Err(format!("关键词 \"{kw}\" 已存在"));
        }
        let tpl = form.url_template.trim();
        if !crate::search::web::is_valid_http_url(tpl) {
            return Err("搜索 URL 必须以 http:// 或 https:// 开头".to_string());
        }
        let home_raw = form.home_url.trim();
        let home = if home_raw.is_empty() {
            crate::search::web::derive_home_url(tpl)
                .ok_or_else(|| "无法从搜索 URL 提取主页地址".to_string())?
        } else if !crate::search::web::is_valid_http_url(home_raw) {
            return Err("主页 URL 必须以 http:// 或 https:// 开头".to_string());
        } else {
            home_raw.to_string()
        };
        Ok((
            form.editing_id,
            kw,
            label.to_string(),
            tpl.to_string(),
            home,
        ))
    }

    // ── URL validation ───────────────────────────────────────────────────────────────────────────

    /// Validates and normalizes the Add-URL form fields.
    /// Returns `Ok((title, normalized_url))` or `Err(message)`.
    pub fn validate_url_form(&self) -> Result<(String, String), String> {
        let raw_url = self.url_value.trim();
        if raw_url.is_empty() {
            return Err("请输入网址".to_string());
        }
        if raw_url.chars().any(|c| c.is_whitespace()) {
            return Err("网址不能包含空格".to_string());
        }
        let Some(normalized) = crate::win_shell::normalize_url(raw_url) else {
            return Err("请输入有效的网址（例如 https://github.com）".to_string());
        };
        let host = normalized
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("");
        let title = self.url_title.trim();
        let final_title = if title.is_empty() {
            host.to_string()
        } else {
            title.to_string()
        };
        Ok((final_title, normalized))
    }

    /// Validates the in-app EditShortcut form fields.
    /// Returns `Ok((id, name, target, kind, icon_path))` or `Err(message)`.
    pub fn validate_edit_shortcut_form(
        &self,
    ) -> Result<(i64, String, String, ShortcutKind, Option<String>), String> {
        let Some(id) = self.edit_shortcut_id else {
            return Err("未选择要编辑的快捷方式".to_string());
        };
        let raw_name = self.edit_name.trim();
        if raw_name.is_empty() {
            return Err("请输入名称".to_string());
        }
        let raw_target = self.edit_target.trim();
        if raw_target.is_empty() {
            return Err("请输入目标路径或网址".to_string());
        }
        let lower = raw_target.to_ascii_lowercase();
        let is_url = self.edit_shortcut_kind == ShortcutKind::Url
            || lower.starts_with("http://")
            || lower.starts_with("https://");
        let (kind, final_target) = if is_url {
            if raw_target.chars().any(|c| c.is_whitespace()) {
                return Err("网址不能包含空格".to_string());
            }
            let Some(normalized) = crate::win_shell::normalize_url(raw_target) else {
                return Err("请输入有效的网址（例如 https://github.com）".to_string());
            };
            (ShortcutKind::Url, normalized)
        } else {
            (self.edit_shortcut_kind, raw_target.to_string())
        };
        let needle = crate::model::normalize_target_key(&final_target);
        if self
            .shortcuts
            .iter()
            .any(|s| s.id != id && crate::model::normalize_target_key(&s.target) == needle)
        {
            return Err("该目标已存在，请勿重复添加".to_string());
        }
        Ok((
            id,
            raw_name.to_string(),
            final_target,
            kind,
            self.edit_shortcut_icon.clone(),
        ))
    }

    // ── Hover handling ───────────────────────────────────────────────────────────────────────────

    fn hover_target_at(&self, x: i32, y: i32) -> Option<HoverTarget> {
        let (w, h) = self.window_size();
        match self.view {
            ViewMode::Grid => {
                if gear_btn_rect_for_size(w, h).contains(x, y) {
                    Some(HoverTarget::Gear)
                } else if self.update_pending() && self.update_chip_rect().contains(x, y) {
                    Some(HoverTarget::UpdateChip)
                } else {
                    self.hit_test_grid(x, y).map(HoverTarget::Grid)
                }
            }
            ViewMode::SearchList => {
                if gear_btn_rect_for_size(w, h).contains(x, y) {
                    return Some(HoverTarget::Gear);
                }
                if !self.query.is_empty() && self.search_clear_btn_rect().contains(x, y) {
                    return Some(HoverTarget::SearchClear);
                }
                if self.recent_chips_visible() {
                    let n = self.visible_recent_count();
                    for i in 0..n {
                        if recent_chip_rect(i, n, w, h).contains(x, y) {
                            return Some(HoverTarget::RecentChip(i));
                        }
                    }
                }
                if let Some((idx, btn)) = self.hit_test_list_quick_btn(x, y) {
                    return Some(HoverTarget::ListQuick(idx, btn));
                }
                self.hit_test_list(x, y).map(HoverTarget::ListRow)
            }
            ViewMode::ActionPanel => self.hit_test_action(x, y).map(HoverTarget::Action),
            ViewMode::AddView(tab) => {
                if BACK_BTN_RECT.contains(x, y) {
                    return Some(HoverTarget::Back);
                }
                if let Some(t) = self.hit_test_add_tab(x, y) {
                    return Some(HoverTarget::AddTab(t));
                }
                match tab {
                    AddTab::Software => {
                        if add_portable_btn_h(h).contains(x, y) {
                            Some(HoverTarget::AddPortable)
                        } else {
                            self.hit_test_add_software(x, y).map(HoverTarget::AddSwCell)
                        }
                    }
                    AddTab::Url => URL_SUBMIT_BTN
                        .contains(x, y)
                        .then_some(HoverTarget::UrlSubmit),
                    AddTab::Files => {
                        if PICK_FILE_BTN.contains(x, y) {
                            Some(HoverTarget::PickFile)
                        } else if PICK_FOLDER_BTN.contains(x, y) {
                            Some(HoverTarget::PickFolder)
                        } else {
                            None
                        }
                    }
                }
            }
            ViewMode::Settings => {
                if BACK_BTN_RECT.contains(x, y) {
                    Some(HoverTarget::Back)
                } else {
                    self.hit_test_settings(x, y).map(HoverTarget::Settings)
                }
            }
            ViewMode::EditShortcut => {
                if BACK_BTN_RECT.contains(x, y) {
                    Some(HoverTarget::Back)
                } else if URL_SUBMIT_BTN.contains(x, y) {
                    Some(HoverTarget::EditSave)
                } else if EDIT_CANCEL_BTN.contains(x, y) {
                    Some(HoverTarget::EditCancel)
                } else {
                    None
                }
            }
            ViewMode::WebEngines => {
                if BACK_BTN_RECT.contains(x, y) {
                    Some(HoverTarget::Back)
                } else {
                    self.hit_test_web_engines(x, y).map(HoverTarget::WebEngine)
                }
            }
            ViewMode::AppSources => {
                if BACK_BTN_RECT.contains(x, y) {
                    Some(HoverTarget::Back)
                } else {
                    self.hit_test_app_sources(x, y).map(HoverTarget::AppSource)
                }
            }
        }
    }

    /// Updates hover position; in `SearchList`, moving over a row promotes it to `list_sel` so
    /// the blue selection bar and quick action buttons (pin / reveal) follow the pointer.
    /// Returns `true` when the hovered visual control or selection actually changed (and a repaint
    /// is needed).
    pub fn handle_hover(&mut self, x: i32, y: i32) -> bool {
        let prev_target = self
            .hover_pos
            .and_then(|(px, py)| self.hover_target_at(px, py));
        let prev_list_sel = self.list_sel;
        self.hover_pos = Some((x, y));
        if self.view == ViewMode::SearchList
            && let Some(idx) = self.hit_test_list(x, y)
        {
            if idx != self.list_sel {
                self.pending_confirm_target = None;
            }
            self.list_sel = idx;
        }
        let next_target = self.hover_target_at(x, y);
        prev_target != next_target || prev_list_sel != self.list_sel
    }

    // ── Click handling ───────────────────────────────────────────────────────────────────────────

    pub fn handle_click(&mut self, x: i32, y: i32) -> UiCommand {
        // Pointer clicks suppress keyboard focus rings (`:focus-visible` semantics) and
        // return region focus to the primary surface.
        self.keyboard_focus_visible = false;
        self.focus_region = FocusRegion::Primary;
        match self.view {
            ViewMode::Grid => self.handle_click_grid(x, y),
            ViewMode::SearchList => self.handle_click_list(x, y),
            ViewMode::ActionPanel => self.handle_click_action(x, y),
            ViewMode::AddView(tab) => self.handle_click_add(tab, x, y),
            ViewMode::Settings => self.handle_click_settings(x, y),
            ViewMode::EditShortcut => self.handle_click_edit_shortcut(x, y),
            ViewMode::WebEngines => self.handle_click_web_engines(x, y),
            ViewMode::AppSources => self.handle_click_app_sources(x, y),
        }
    }

    fn handle_click_grid(&mut self, x: i32, y: i32) -> UiCommand {
        let (w, h) = self.window_size();
        if gear_btn_rect_for_size(w, h).contains(x, y) {
            self.open_settings();
            return UiCommand::None;
        }
        if self.update_pending() && self.update_chip_rect().contains(x, y) {
            self.open_settings();
            return UiCommand::None;
        }
        // Clicking the (empty) search bar opens the search view with an empty query, which
        // shows a short trigger cheatsheet plus clickable recent searches.
        if search_bar_rect_w(w).contains(x, y) {
            self.view = ViewMode::SearchList;
            self.hover_pos = None;
            return UiCommand::None;
        }
        match self.hit_test_grid(x, y) {
            Some(GridHit::Shortcut(idx)) => {
                self.grid_sel = idx;
                let s = &self.shortcuts[idx];
                UiCommand::Launch {
                    target: s.target.clone(),
                    kind: s.kind,
                    shortcut_id: Some(s.id),
                }
            }
            Some(GridHit::AddTile) => self.open_add_view(AddTab::Software),
            None => UiCommand::None,
        }
    }

    fn handle_click_list(&mut self, x: i32, y: i32) -> UiCommand {
        // Footer gear opens Settings, mirroring handle_click_grid's gear hit test.
        let (w, h) = self.window_size();
        if gear_btn_rect_for_size(w, h).contains(x, y) {
            self.open_settings();
            return UiCommand::None;
        }
        if !self.query.is_empty() && self.search_clear_btn_rect().contains(x, y) {
            return self.clear_search_to_grid();
        }
        if self.recent_chips_visible() {
            // `recent_chips_visible` implies `results.is_empty()`; clicking a chip reruns it.
            let n = self.visible_recent_count();
            for i in 0..n {
                if recent_chip_rect(i, n, w, h).contains(x, y) {
                    let q = self.recent_searches[i].clone();
                    return self.apply_query(q);
                }
            }
        }
        if let Some((idx, btn)) = self.hit_test_list_quick_btn(x, y) {
            let r = &self.results[idx];
            return match btn {
                ListQuickBtn::Pin => UiCommand::TogglePinResult {
                    name: r.name.clone(),
                    target: r.target.clone(),
                    kind: r.kind,
                },
                ListQuickBtn::Reveal => UiCommand::RevealTarget(r.target.clone()),
                ListQuickBtn::CloseWindow => crate::model::parse_win_target(&r.target)
                    .map_or(UiCommand::None, UiCommand::CloseWindow),
            };
        }
        if let Some(idx) = self.hit_test_list(x, y) {
            if idx != self.list_sel {
                self.pending_confirm_target = None;
            }
            self.list_sel = idx;
            self.activate_list_item(idx)
        } else {
            UiCommand::None
        }
    }

    fn handle_click_action(&mut self, x: i32, y: i32) -> UiCommand {
        if let Some(action) = self.hit_test_action(x, y)
            && let Some(target) = &self.action_target
        {
            let cmd = UiCommand::ExecuteAction {
                action,
                target: target.target.clone(),
                kind: target.kind,
            };
            self.view = self.prev_view_before_action;
            return cmd;
        }
        UiCommand::None
    }

    fn handle_click_add(&mut self, tab: AddTab, x: i32, y: i32) -> UiCommand {
        if BACK_BTN_RECT.contains(x, y) {
            self.view = ViewMode::Grid;
            self.url_error = None;
            return UiCommand::None;
        }
        if let Some(next_tab) = self.hit_test_add_tab(x, y) {
            return self.open_add_view(next_tab);
        }
        match tab {
            AddTab::Software => {
                let (_, win_h) = self.window_size();
                if add_portable_btn_h(win_h).contains(x, y) {
                    return UiCommand::OpenPortableFilePicker;
                }
                if let Some(idx) = self.hit_test_add_software(x, y) {
                    self.add_sw_sel = idx;
                    return self.toggle_installed_app_pin(idx);
                }
                UiCommand::None
            }
            AddTab::Url => {
                let (win_w, _) = self.window_size();
                if url_title_input_w(win_w).contains(x, y) {
                    self.url_focus = UrlField::Title;
                    UiCommand::None
                } else if url_value_input_w(win_w).contains(x, y) {
                    self.url_focus = UrlField::Url;
                    UiCommand::None
                } else if URL_SUBMIT_BTN.contains(x, y) {
                    self.submit_url_form()
                } else {
                    UiCommand::None
                }
            }
            AddTab::Files => {
                if PICK_FILE_BTN.contains(x, y) {
                    self.files_focus = FilesBtn::File;
                    UiCommand::OpenFilePicker
                } else if PICK_FOLDER_BTN.contains(x, y) {
                    self.files_focus = FilesBtn::Folder;
                    UiCommand::OpenFolderPicker
                } else {
                    UiCommand::None
                }
            }
        }
    }

    fn handle_click_edit_shortcut(&mut self, x: i32, y: i32) -> UiCommand {
        if BACK_BTN_RECT.contains(x, y) || EDIT_CANCEL_BTN.contains(x, y) {
            self.view = ViewMode::Grid;
            self.edit_error = None;
            return UiCommand::None;
        }
        let (win_w, _) = self.window_size();
        if url_title_input_w(win_w).contains(x, y) {
            self.edit_focus = EditField::Name;
            UiCommand::None
        } else if url_value_input_w(win_w).contains(x, y) {
            self.edit_focus = EditField::Target;
            UiCommand::None
        } else if URL_SUBMIT_BTN.contains(x, y) {
            self.submit_edit_shortcut_form()
        } else {
            UiCommand::None
        }
    }

    fn handle_click_settings(&mut self, x: i32, y: i32) -> UiCommand {
        if BACK_BTN_RECT.contains(x, y) {
            let was_recording = self.hotkey_recording;
            self.hotkey_recording = false;
            self.view = ViewMode::Grid;
            return if was_recording {
                UiCommand::SetHotkeyRecording(false)
            } else {
                UiCommand::None
            };
        }
        let prev_autostart = self.settings.autostart;
        let was_recording = self.hotkey_recording;
        let hit = self.hit_test_settings(x, y);
        // Pointer interaction is not keyboard navigation (`:focus-visible` semantics): hide the
        // focus ring, and anchor subsequent keyboard navigation at the row actually clicked.
        // The row index comes from layout geometry, never from hand-written indices, so it can
        // not drift when rows are inserted or reordered.
        self.settings_focus_visible = false;
        self.settings_hotkey_custom_focused = matches!(hit, Some(SettingsHit::HotkeyCustom));
        if hit.is_some()
            && let Some(row) = self.settings_row_at(x, y)
        {
            self.settings_focus = Some(row);
        }
        if matches!(hit, Some(SettingsHit::HotkeyCustom)) {
            self.hotkey_recording = !self.hotkey_recording;
            return UiCommand::SetHotkeyRecording(self.hotkey_recording);
        }
        self.hotkey_recording = false;
        let changed = match hit {
            Some(SettingsHit::Hotkey(mode)) => {
                self.settings.hotkey = mode;
                true
            }
            Some(SettingsHit::HotkeyCustom) => unreachable!(),
            Some(SettingsHit::Theme(mode)) => {
                self.settings.theme = mode;
                true
            }
            Some(SettingsHit::AutostartToggle) => {
                self.settings.autostart = !self.settings.autostart;
                true
            }
            Some(SettingsHit::ConfirmSysCommandsToggle) => {
                self.settings.confirm_sys_commands = !self.settings.confirm_sys_commands;
                true
            }
            Some(SettingsHit::GridCols(delta)) => {
                self.settings_grid_axis_rows = false;
                self.settings.grid_cols = (self.grid_cols() as isize + delta as isize).clamp(
                    crate::model::MIN_GRID_COLS as isize,
                    crate::model::MAX_GRID_COLS as isize,
                ) as usize;
                self.ensure_grid_visible();
                true
            }
            Some(SettingsHit::GridRows(delta)) => {
                self.settings_grid_axis_rows = true;
                self.settings.grid_rows = (self.grid_rows() as isize + delta as isize).clamp(
                    crate::model::MIN_GRID_ROWS as isize,
                    crate::model::MAX_GRID_ROWS as isize,
                ) as usize;
                self.ensure_grid_visible();
                true
            }
            Some(SettingsHit::EverythingAction) => {
                return UiCommand::EverythingAction;
            }
            Some(SettingsHit::RestartAsAdmin) => {
                return UiCommand::RestartAsAdmin;
            }
            Some(SettingsHit::UpdateAction) => {
                return UiCommand::UpdateAction;
            }
            Some(SettingsHit::CycleDefaultWebEngine) => {
                if let Some(next_id) =
                    crate::search::web::next_default_web_engine_id(&self.web_engines, 1)
                {
                    return UiCommand::SetDefaultWebEngine(next_id);
                }
                false
            }
            Some(SettingsHit::OpenWebEngines) => {
                self.open_web_engines();
                return UiCommand::None;
            }
            Some(SettingsHit::CommandShell(shell)) => {
                self.settings.command_shell = shell;
                true
            }
            Some(SettingsHit::KeepCmdShellOpenToggle) => {
                self.settings.keep_cmd_shell_open = !self.settings.keep_cmd_shell_open;
                true
            }
            Some(SettingsHit::OpenAppSources) => {
                self.open_app_sources();
                return UiCommand::None;
            }
            None => false,
        };
        if changed {
            UiCommand::UpdateSettings {
                settings: self.settings.clone(),
                prev_autostart,
            }
        } else if was_recording {
            UiCommand::SetHotkeyRecording(false)
        } else {
            UiCommand::None
        }
    }

    fn handle_click_web_engines(&mut self, x: i32, y: i32) -> UiCommand {
        // Pointer activity inside the sub-view also leaves Settings' keyboard-navigation mode,
        // so returning with Esc/Back never resurrects the focus ring.
        self.settings_focus_visible = false;
        if BACK_BTN_RECT.contains(x, y) {
            self.pending_web_engine_confirm = None;
            if self.web_engine_form.is_some() {
                self.web_engine_form = None;
            } else {
                self.web_engine_error = None;
                self.view = ViewMode::Settings;
            }
            return UiCommand::None;
        }
        let Some(hit) = self.hit_test_web_engines(x, y) else {
            return UiCommand::None;
        };
        match hit {
            WebEngineHit::AddBtn => {
                self.pending_web_engine_confirm = None;
                self.web_engine_error = None;
                self.web_engine_form = Some(WebEngineForm::new_empty());
                UiCommand::None
            }
            WebEngineHit::ResetBtn => self.trigger_web_engine_reset(),
            WebEngineHit::Row(idx) => {
                self.pending_web_engine_confirm = None;
                self.web_engine_sel = idx;
                self.web_engine_error = None;
                UiCommand::None
            }
            WebEngineHit::RowToggle(idx) => {
                self.pending_web_engine_confirm = None;
                self.web_engine_sel = idx;
                self.web_engine_error = None;
                if let Some(eng) = self.web_engines.get(idx)
                    && !eng.is_default
                {
                    return UiCommand::ToggleWebEngineEnabled {
                        id: eng.id,
                        enabled: !eng.enabled,
                    };
                }
                UiCommand::None
            }
            WebEngineHit::Action(action) => self.trigger_web_engine_action(action),
            WebEngineHit::FormField(field) => {
                if let Some(form) = &mut self.web_engine_form {
                    form.focus = field;
                }
                UiCommand::None
            }
            WebEngineHit::FormSave => self.submit_web_engine_form(),
            WebEngineHit::FormCancel => {
                self.pending_web_engine_confirm = None;
                self.web_engine_form = None;
                UiCommand::None
            }
        }
    }

    fn handle_click_app_sources(&mut self, x: i32, y: i32) -> UiCommand {
        self.settings_focus_visible = false;
        if BACK_BTN_RECT.contains(x, y) {
            self.app_sources_error = None;
            self.view = ViewMode::Settings;
            return UiCommand::None;
        }
        let Some(hit) = self.hit_test_app_sources(x, y) else {
            return UiCommand::None;
        };
        match hit {
            AppSourceHit::AddBtn => {
                self.app_sources_error = None;
                UiCommand::PickAppScanSourceFolder
            }
            AppSourceHit::RescanBtn => {
                self.app_sources_error = None;
                if self.installed_apps_loading {
                    UiCommand::None
                } else {
                    UiCommand::ScanInstalledApps
                }
            }
            AppSourceHit::Row(idx) => {
                self.app_source_sel = idx;
                self.app_sources_error = None;
                UiCommand::None
            }
            AppSourceHit::RowToggle(idx) => {
                self.app_source_sel = idx;
                self.app_sources_error = None;
                self.toggle_app_source_row(idx)
            }
            AppSourceHit::Action(action) => self.trigger_app_source_action(action),
        }
    }

    fn toggle_app_source_row(&mut self, row: usize) -> UiCommand {
        if let Some(builtin) = BuiltinAppSource::from_row(row) {
            return UiCommand::ToggleBuiltinAppSource(builtin);
        }
        if let Some(src) = self
            .app_scan_sources
            .get(row.saturating_sub(BuiltinAppSource::COUNT))
        {
            return UiCommand::ToggleAppScanSource {
                id: src.id,
                enabled: !src.enabled,
            };
        }
        UiCommand::None
    }

    fn trigger_app_source_action(&mut self, action: AppSourceAction) -> UiCommand {
        self.app_sources_error = None;
        match action {
            AppSourceAction::ToggleEnabled => self.toggle_app_source_row(self.app_source_sel),
            AppSourceAction::Remove => {
                if self.app_source_sel < BuiltinAppSource::COUNT {
                    return UiCommand::None;
                }
                if let Some(src) = self
                    .app_scan_sources
                    .get(self.app_source_sel - BuiltinAppSource::COUNT)
                {
                    UiCommand::RemoveAppScanSource(src.id)
                } else {
                    UiCommand::None
                }
            }
        }
    }

    fn trigger_web_engine_reset(&mut self) -> UiCommand {
        self.web_engine_error = None;
        if self.pending_web_engine_confirm == Some(WebEngineConfirm::Reset) {
            self.pending_web_engine_confirm = None;
            UiCommand::ResetWebEngines
        } else {
            self.pending_web_engine_confirm = Some(WebEngineConfirm::Reset);
            UiCommand::None
        }
    }

    fn trigger_web_engine_action(&mut self, action: WebEngineAction) -> UiCommand {
        self.web_engine_error = None;
        let Some(eng) = self.web_engines.get(self.web_engine_sel).cloned() else {
            self.pending_web_engine_confirm = None;
            return UiCommand::None;
        };
        if action != WebEngineAction::Delete {
            self.pending_web_engine_confirm = None;
        }
        match action {
            WebEngineAction::SetDefault => {
                if eng.is_default {
                    UiCommand::None
                } else {
                    UiCommand::SetDefaultWebEngine(eng.id)
                }
            }
            WebEngineAction::ToggleEnabled => {
                if eng.is_default {
                    self.web_engine_error = Some("不能停用当前默认搜索引擎".to_string());
                    UiCommand::None
                } else {
                    UiCommand::ToggleWebEngineEnabled {
                        id: eng.id,
                        enabled: !eng.enabled,
                    }
                }
            }
            WebEngineAction::Edit => {
                self.web_engine_form = Some(WebEngineForm::from_engine(&eng));
                UiCommand::None
            }
            WebEngineAction::MoveUp => {
                if self.web_engine_sel == 0 {
                    return UiCommand::None;
                }
                let mut ids: Vec<i64> = self.web_engines.iter().map(|e| e.id).collect();
                ids.swap(self.web_engine_sel - 1, self.web_engine_sel);
                self.web_engine_sel -= 1;
                self.ensure_web_engine_visible();
                UiCommand::ReorderWebEngines(ids)
            }
            WebEngineAction::MoveDown => {
                if self.web_engine_sel + 1 >= self.web_engines.len() {
                    return UiCommand::None;
                }
                let mut ids: Vec<i64> = self.web_engines.iter().map(|e| e.id).collect();
                ids.swap(self.web_engine_sel, self.web_engine_sel + 1);
                self.web_engine_sel += 1;
                self.ensure_web_engine_visible();
                UiCommand::ReorderWebEngines(ids)
            }
            WebEngineAction::Delete => {
                if eng.is_default {
                    self.pending_web_engine_confirm = None;
                    self.web_engine_error = Some("不能删除当前默认搜索引擎".to_string());
                    UiCommand::None
                } else if self.pending_web_engine_confirm == Some(WebEngineConfirm::Delete(eng.id))
                {
                    self.pending_web_engine_confirm = None;
                    UiCommand::DeleteWebEngine(eng.id)
                } else {
                    self.pending_web_engine_confirm = Some(WebEngineConfirm::Delete(eng.id));
                    UiCommand::None
                }
            }
        }
    }

    fn submit_web_engine_form(&mut self) -> UiCommand {
        match self.validate_web_engine_form() {
            Ok((id, keyword, label, url_template, home_url)) => {
                self.web_engine_form = None;
                self.web_engine_error = None;
                UiCommand::SaveWebEngine {
                    id,
                    keyword,
                    label,
                    url_template,
                    home_url,
                }
            }
            Err(msg) => {
                if let Some(form) = &mut self.web_engine_form {
                    form.error = Some(msg);
                }
                UiCommand::None
            }
        }
    }

    fn toggle_installed_app_pin(&self, idx: usize) -> UiCommand {
        let filtered = self.filtered_installed_apps();
        let Some(app) = filtered.get(idx) else {
            return UiCommand::None;
        };
        if self.is_target_pinned(&app.target) {
            UiCommand::RemoveShortcutByTarget(app.target.clone())
        } else {
            UiCommand::AddShortcut {
                name: app.name.clone(),
                target: app.target.clone(),
                kind: ShortcutKind::App,
            }
        }
    }

    fn submit_edit_shortcut_form(&mut self) -> UiCommand {
        match self.validate_edit_shortcut_form() {
            Ok((id, name, target, kind, icon_path)) => {
                self.edit_error = None;
                UiCommand::UpdateShortcut {
                    id,
                    name,
                    target,
                    kind,
                    icon_path,
                }
            }
            Err(msg) => {
                self.edit_error = Some(msg);
                UiCommand::None
            }
        }
    }

    fn submit_url_form(&mut self) -> UiCommand {
        match self.validate_url_form() {
            Ok((name, url)) => {
                self.url_error = None;
                self.url_title.clear();
                self.url_title_edit = super::TextEdit::new();
                self.url_value.clear();
                self.url_value_edit = super::TextEdit::new();
                self.view = ViewMode::Grid;
                UiCommand::AddShortcut {
                    name,
                    target: url,
                    kind: ShortcutKind::Url,
                }
            }
            Err(msg) => {
                self.url_error = Some(msg);
                UiCommand::None
            }
        }
    }

    // ── Keyboard handling ────────────────────────────────────────────────────────────────────────

    fn cycle_focus_region(&mut self, regions: &[FocusRegion], forward: bool) {
        if regions.is_empty() {
            self.focus_region = FocusRegion::Primary;
            return;
        }
        let cur_idx = regions.iter().position(|&r| {
            r == self.focus_region
                || matches!(
                    (r, self.focus_region),
                    (
                        FocusRegion::SearchListRecentChip(_),
                        FocusRegion::SearchListRecentChip(_)
                    ) | (
                        FocusRegion::WebEnginesAction(_),
                        FocusRegion::WebEnginesAction(_)
                    ) | (
                        FocusRegion::AppSourcesAction(_),
                        FocusRegion::AppSourcesAction(_)
                    )
                )
        });
        let next_idx = match cur_idx {
            Some(i) if forward => (i + 1) % regions.len(),
            Some(i) => (i + regions.len() - 1) % regions.len(),
            None if forward => 0,
            None => regions.len() - 1,
        };
        self.focus_region = regions[next_idx];
    }

    fn grid_focus_regions(&self) -> Vec<FocusRegion> {
        let mut regions = Vec::with_capacity(3);
        regions.push(FocusRegion::Primary);
        if self.update_pending() {
            regions.push(FocusRegion::GridUpdateChip);
        }
        regions.push(FocusRegion::GridGear);
        regions
    }

    fn search_list_focus_regions(&self) -> Vec<FocusRegion> {
        let mut regions = Vec::with_capacity(3);
        regions.push(FocusRegion::Primary);
        if self.results.is_empty() {
            if self.recent_chips_visible() {
                regions.push(FocusRegion::SearchListRecentChip(0));
            }
        } else if self.results.get(self.list_sel).is_some_and(result_can_pin) {
            regions.push(FocusRegion::SearchListPinBtn);
        }
        regions.push(FocusRegion::SearchListGear);
        regions
    }

    fn web_engines_focus_regions(&self) -> Vec<FocusRegion> {
        let mut regions = Vec::with_capacity(4);
        regions.push(FocusRegion::Primary);
        if let Some(first_action) = WebEngineAction::ALL
            .into_iter()
            .find(|&a| self.web_engine_action_enabled(a))
        {
            regions.push(FocusRegion::WebEnginesAction(first_action));
        }
        regions.push(FocusRegion::WebEnginesResetBtn);
        regions.push(FocusRegion::WebEnginesAddBtn);
        regions
    }

    fn app_sources_focus_regions(&self) -> Vec<FocusRegion> {
        let mut regions = Vec::with_capacity(4);
        regions.push(FocusRegion::Primary);
        if let Some(first_action) = AppSourceAction::ALL
            .into_iter()
            .find(|&a| self.app_source_action_enabled(a))
        {
            regions.push(FocusRegion::AppSourcesAction(first_action));
        }
        if !self.installed_apps_loading {
            regions.push(FocusRegion::AppSourcesRescanBtn);
        }
        regions.push(FocusRegion::AppSourcesAddBtn);
        regions
    }

    pub fn handle_key(&mut self, key: Key) -> UiCommand {
        if self.view != ViewMode::Settings {
            self.keyboard_focus_visible = true;
        }
        match self.view {
            ViewMode::Grid => self.handle_key_grid(key),
            ViewMode::SearchList => self.handle_key_list(key),
            ViewMode::ActionPanel => self.handle_key_action(key),
            ViewMode::AddView(tab) => self.handle_key_add(tab, key),
            ViewMode::Settings => self.handle_key_settings(key),
            ViewMode::EditShortcut => self.handle_key_edit_shortcut(key),
            ViewMode::WebEngines => self.handle_key_web_engines(key),
            ViewMode::AppSources => self.handle_key_app_sources(key),
        }
    }

    fn handle_key_grid(&mut self, key: Key) -> UiCommand {
        if key == Key::OpenSettings {
            self.open_settings();
            return UiCommand::None;
        }
        if matches!(key, Key::FocusNextRegion | Key::FocusPrevRegion) {
            let regions = self.grid_focus_regions();
            self.cycle_focus_region(&regions, key == Key::FocusNextRegion);
            return UiCommand::None;
        }
        if self.focus_region == FocusRegion::GridUpdateChip && !self.update_pending() {
            self.focus_region = FocusRegion::Primary;
        }
        if matches!(
            self.focus_region,
            FocusRegion::GridUpdateChip | FocusRegion::GridGear
        ) {
            match key {
                Key::Enter | Key::Char(' ') => {
                    let from_update_chip = self.focus_region == FocusRegion::GridUpdateChip;
                    self.open_settings();
                    if from_update_chip {
                        self.settings_focus = Some(7);
                        self.ensure_settings_visible();
                    }
                    return UiCommand::None;
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Left | Key::Right if self.update_pending() => {
                    self.focus_region = match self.focus_region {
                        FocusRegion::GridUpdateChip => FocusRegion::GridGear,
                        _ => FocusRegion::GridUpdateChip,
                    };
                    return UiCommand::None;
                }
                Key::Up | Key::Down | Key::Home | Key::End => {
                    self.focus_region = FocusRegion::Primary;
                }
                Key::Char(c) if !c.is_control() => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => return UiCommand::None,
            }
        }
        let items = self.grid_item_positions();
        let cur_pos_idx = items.iter().position(|&(i, _, _)| i == self.grid_sel);
        match key {
            Key::Escape => UiCommand::HideWindow,
            Key::MoveUp | Key::MoveDown | Key::MoveLeft | Key::MoveRight => {
                let (dr, dc) = match key {
                    Key::MoveUp => (-1, 0),
                    Key::MoveDown => (1, 0),
                    Key::MoveLeft => (0, -1),
                    Key::MoveRight => (0, 1),
                    _ => unreachable!(),
                };
                if let Some((src, (dst_row, dst_col))) = self.grid_reorder_target(dr, dc) {
                    UiCommand::MoveGridTile {
                        src,
                        dst_row,
                        dst_col,
                    }
                } else {
                    UiCommand::None
                }
            }
            Key::Left => {
                if let Some(pos) = cur_pos_idx
                    && pos > 0
                {
                    self.grid_sel = items[pos - 1].0;
                    self.ensure_grid_visible();
                }
                UiCommand::None
            }
            Key::Right => {
                if let Some(pos) = cur_pos_idx
                    && pos + 1 < items.len()
                {
                    self.grid_sel = items[pos + 1].0;
                    self.ensure_grid_visible();
                }
                UiCommand::None
            }
            Key::Up => {
                if let Some(pos) = cur_pos_idx {
                    let (_, cur_r, cur_c) = items[pos];
                    if let Some(&(next_idx, _, _)) = items
                        .iter()
                        .filter(|&&(_, r, _)| r < cur_r)
                        .max_by_key(|&&(_, r, c)| {
                            (
                                r,
                                std::cmp::Reverse(c.abs_diff(cur_c)),
                                std::cmp::Reverse(c),
                            )
                        })
                    {
                        self.grid_sel = next_idx;
                        self.ensure_grid_visible();
                    }
                }
                UiCommand::None
            }
            Key::Down => {
                if let Some(pos) = cur_pos_idx {
                    let (_, cur_r, cur_c) = items[pos];
                    if let Some(&(next_idx, _, _)) = items
                        .iter()
                        .filter(|&&(_, r, _)| r > cur_r)
                        .min_by_key(|&&(_, r, c)| (r, c.abs_diff(cur_c), c))
                    {
                        self.grid_sel = next_idx;
                        self.ensure_grid_visible();
                    }
                }
                UiCommand::None
            }
            Key::Home => {
                if let Some(&(first_idx, _, _)) = items.first() {
                    self.grid_sel = first_idx;
                    self.ensure_grid_visible();
                }
                UiCommand::None
            }
            Key::End => {
                if let Some(&(last_idx, _, _)) = items.last() {
                    self.grid_sel = last_idx;
                    self.ensure_grid_visible();
                }
                UiCommand::None
            }
            Key::Enter => {
                if self.grid_sel < self.shortcuts.len() {
                    let s = &self.shortcuts[self.grid_sel];
                    UiCommand::Launch {
                        target: s.target.clone(),
                        kind: s.kind,
                        shortcut_id: Some(s.id),
                    }
                } else {
                    self.open_add_view(AddTab::Software)
                }
            }
            Key::Tab => {
                if let Some(s) = self.shortcuts.get(self.grid_sel)
                    && shortcut_supports_action_panel(s)
                {
                    let target = SearchResult {
                        id: Some(s.id),
                        name: s.name.clone(),
                        target: s.target.clone(),
                        kind: s.kind,
                        source: ResultSource::Shortcut,
                        score: 0,
                        use_count: s.use_count,
                    };
                    self.open_action_panel_for(target)
                } else {
                    UiCommand::None
                }
            }
            Key::Char(c) if !c.is_control() => {
                // Leading whitespace on an empty grid is ignored instead of opening SearchList
                // with a blank query (which would otherwise look like a "no results" state).
                if c.is_whitespace() && self.query.is_empty() {
                    return UiCommand::None;
                }
                let mut buf = [0u8; 4];
                self.query_edit
                    .insert_str(&mut self.query, c.encode_utf8(&mut buf), 120);
                self.view = ViewMode::SearchList;
                self.list_sel = 0;
                self.list_scroll = 0;
                UiCommand::QueryChanged(self.query.clone())
            }
            _ => UiCommand::None,
        }
    }

    fn activate_list_item(&mut self, idx: usize) -> UiCommand {
        let Some(r) = self.results.get(idx) else {
            self.pending_confirm_target = None;
            return UiCommand::None;
        };
        if self.settings.confirm_sys_commands && crate::search::is_destructive_sys_target(&r.target)
        {
            if self.pending_confirm_target.as_deref() == Some(r.target.as_str()) {
                self.pending_confirm_target = None;
                return UiCommand::Launch {
                    target: r.target.clone(),
                    kind: r.kind,
                    shortcut_id: r.id,
                };
            }
            self.pending_confirm_target = Some(r.target.clone());
            self.ensure_list_visible();
            return UiCommand::None;
        }
        self.pending_confirm_target = None;
        UiCommand::Launch {
            target: r.target.clone(),
            kind: r.kind,
            shortcut_id: r.id,
        }
    }

    fn handle_key_list(&mut self, key: Key) -> UiCommand {
        if key == Key::OpenSettings {
            self.open_settings();
            return UiCommand::None;
        }
        if key == Key::TogglePin {
            if let Some(r) = self.results.get(self.list_sel)
                && result_can_pin(r)
            {
                return UiCommand::TogglePinResult {
                    name: r.name.clone(),
                    target: r.target.clone(),
                    kind: r.kind,
                };
            }
            return UiCommand::None;
        }
        if matches!(key, Key::FocusNextRegion | Key::FocusPrevRegion) {
            let regions = self.search_list_focus_regions();
            self.cycle_focus_region(&regions, key == Key::FocusNextRegion);
            return UiCommand::None;
        }
        // Normalize stale sub-region focus when results/chips changed underneath.
        match self.focus_region {
            FocusRegion::SearchListPinBtn
                if !self.results.get(self.list_sel).is_some_and(result_can_pin) =>
            {
                self.focus_region = FocusRegion::Primary;
            }
            FocusRegion::SearchListRecentChip(idx)
                if !self.recent_chips_visible() || idx >= self.visible_recent_count() =>
            {
                self.focus_region = FocusRegion::Primary;
            }
            _ => {}
        }
        match self.focus_region {
            FocusRegion::SearchListGear => match key {
                Key::Enter | Key::Char(' ') => {
                    self.open_settings();
                    return UiCommand::None;
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Backspace | Key::Char(_) => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => return UiCommand::None,
            },
            FocusRegion::SearchListPinBtn => match key {
                Key::Enter | Key::Char(' ') => {
                    if let Some(r) = self.results.get(self.list_sel)
                        && result_can_pin(r)
                    {
                        return UiCommand::TogglePinResult {
                            name: r.name.clone(),
                            target: r.target.clone(),
                            kind: r.kind,
                        };
                    }
                    return UiCommand::None;
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Up | Key::Down | Key::Home | Key::End | Key::Backspace | Key::Char(_) => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => return UiCommand::None,
            },
            FocusRegion::SearchListRecentChip(idx) => match key {
                Key::Left => {
                    if idx > 0 {
                        self.focus_region = FocusRegion::SearchListRecentChip(idx - 1);
                    }
                    return UiCommand::None;
                }
                Key::Right => {
                    if idx + 1 < self.visible_recent_count() {
                        self.focus_region = FocusRegion::SearchListRecentChip(idx + 1);
                    }
                    return UiCommand::None;
                }
                Key::Enter | Key::Char(' ') => {
                    if let Some(q) = self.recent_searches.get(idx).cloned() {
                        return self.apply_query(q);
                    }
                    return UiCommand::None;
                }
                Key::Up | Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Backspace | Key::Char(_) => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => return UiCommand::None,
            },
            _ => {}
        }
        match key {
            Key::Escape => {
                if self.pending_confirm_target.is_some() {
                    self.pending_confirm_target = None;
                    UiCommand::None
                } else {
                    self.clear_search_to_grid()
                }
            }
            Key::Up => {
                self.pending_confirm_target = None;
                if self.list_sel > 0 {
                    self.list_sel -= 1;
                    self.ensure_list_visible();
                }
                UiCommand::None
            }
            Key::Down => {
                self.pending_confirm_target = None;
                if self.results.is_empty() && self.recent_chips_visible() {
                    self.focus_region = FocusRegion::SearchListRecentChip(0);
                    return UiCommand::None;
                }
                if self.list_sel + 1 < self.results.len() {
                    self.list_sel += 1;
                    self.ensure_list_visible();
                }
                UiCommand::None
            }
            Key::Home => {
                self.pending_confirm_target = None;
                self.list_sel = 0;
                self.ensure_list_visible();
                UiCommand::None
            }
            Key::End => {
                self.pending_confirm_target = None;
                self.list_sel = self.results.len().saturating_sub(1);
                self.ensure_list_visible();
                UiCommand::None
            }
            Key::Enter => self.activate_list_item(self.list_sel),
            Key::QuickLaunch(offset) => {
                if offset >= self.quick_launch_limit() {
                    return UiCommand::None;
                }
                let idx = self.list_scroll.saturating_add(offset);
                if idx >= self.results.len() {
                    return UiCommand::None;
                }
                if idx != self.list_sel {
                    self.pending_confirm_target = None;
                    self.list_sel = idx;
                }
                self.activate_list_item(idx)
            }
            Key::RunAsAdmin => {
                if let Some(r) = self.results.get(self.list_sel)
                    && result_supports_action_panel(r)
                {
                    self.pending_confirm_target = None;
                    UiCommand::ExecuteAction {
                        action: ActionItem::RunAsAdmin,
                        target: r.target.clone(),
                        kind: r.kind,
                    }
                } else {
                    UiCommand::None
                }
            }
            Key::CopyPath => {
                if let Some(r) = self.results.get(self.list_sel)
                    && result_supports_action_panel(r)
                {
                    UiCommand::ExecuteAction {
                        action: ActionItem::CopyPath,
                        target: r.target.clone(),
                        kind: r.kind,
                    }
                } else {
                    UiCommand::None
                }
            }
            // Tab and Shift+Enter open ActionPanel; → stays a plain caret key (see `on_key_down`).
            // Virtual rows (calc/cmd/settings/URL) have no meaningful file actions, so both are inert.
            Key::Tab | Key::OpenActions => {
                if let Some(r) = self.results.get(self.list_sel).cloned() {
                    if result_supports_action_panel(&r) {
                        self.open_action_panel_for(r)
                    } else {
                        UiCommand::None
                    }
                } else {
                    UiCommand::None
                }
            }
            Key::Backspace => {
                self.pending_confirm_target = None;
                self.query_edit.backspace(&mut self.query);
                if self.query.is_empty() {
                    self.results.clear();
                    self.list_sel = 0;
                    self.list_scroll = 0;
                    self.view = ViewMode::Grid;
                }
                UiCommand::QueryChanged(self.query.clone())
            }
            Key::Char(c) if !c.is_control() => {
                let before = self.query.clone();
                let mut buf = [0u8; 4];
                self.query_edit
                    .insert_str(&mut self.query, c.encode_utf8(&mut buf), 120);
                if self.query != before {
                    self.pending_confirm_target = None;
                    UiCommand::QueryChanged(self.query.clone())
                } else {
                    UiCommand::None
                }
            }
            _ => UiCommand::None,
        }
    }

    fn handle_key_action(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Escape | Key::Left => {
                self.view = self.prev_view_before_action;
                self.action_meta = None;
                UiCommand::None
            }
            Key::Up => {
                if self.action_sel > 0 {
                    self.action_sel -= 1;
                } else {
                    self.action_sel = ActionItem::ALL.len() - 1;
                }
                UiCommand::None
            }
            Key::Down => {
                self.action_sel = (self.action_sel + 1) % ActionItem::ALL.len();
                UiCommand::None
            }
            Key::Enter => {
                if let Some(target) = &self.action_target {
                    let action = ActionItem::ALL[self.action_sel];
                    let cmd = UiCommand::ExecuteAction {
                        action,
                        target: target.target.clone(),
                        kind: target.kind,
                    };
                    self.view = self.prev_view_before_action;
                    cmd
                } else {
                    UiCommand::None
                }
            }
            _ => UiCommand::None,
        }
    }

    fn cycle_add_tab(&mut self, current: AddTab, delta: isize) -> UiCommand {
        let len = AddTab::ALL.len() as isize;
        let idx = AddTab::ALL.iter().position(|&t| t == current).unwrap_or(0) as isize;
        let next = AddTab::ALL[(idx + delta).rem_euclid(len) as usize];
        self.open_add_view(next)
    }

    fn handle_key_add(&mut self, tab: AddTab, key: Key) -> UiCommand {
        match key {
            Key::Escape => {
                if tab == AddTab::Software && !self.add_sw_filter.is_empty() {
                    self.add_sw_filter.clear();
                    self.add_sw_filter_edit = super::TextEdit::new();
                    self.reset_add_sw_filter_selection();
                    return UiCommand::None;
                }
                self.view = ViewMode::Grid;
                self.url_error = None;
                return UiCommand::None;
            }
            Key::NextTab => return self.cycle_add_tab(tab, 1),
            Key::PrevTab => return self.cycle_add_tab(tab, -1),
            _ => {}
        }
        match tab {
            AddTab::Url => self.handle_key_add_url(key),
            AddTab::Software => self.handle_key_add_software(key),
            AddTab::Files => self.handle_key_add_files(key),
        }
    }

    fn handle_key_add_files(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Tab => self.cycle_add_tab(AddTab::Files, 1),
            Key::Left | Key::Right | Key::Up | Key::Down => {
                self.files_focus = match self.files_focus {
                    FilesBtn::File => FilesBtn::Folder,
                    FilesBtn::Folder => FilesBtn::File,
                };
                UiCommand::None
            }
            Key::Enter => match self.files_focus {
                FilesBtn::File => UiCommand::OpenFilePicker,
                FilesBtn::Folder => UiCommand::OpenFolderPicker,
            },
            _ => UiCommand::None,
        }
    }

    fn handle_key_add_url(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Tab | Key::Down | Key::Up => {
                self.url_focus = match self.url_focus {
                    UrlField::Title => UrlField::Url,
                    UrlField::Url => UrlField::Title,
                };
                UiCommand::None
            }
            Key::Backspace => {
                match self.url_focus {
                    UrlField::Title => {
                        self.url_title_edit.backspace(&mut self.url_title);
                    }
                    UrlField::Url => {
                        self.url_value_edit.backspace(&mut self.url_value);
                        self.url_error = None;
                    }
                }
                UiCommand::None
            }
            Key::Enter => self.submit_url_form(),
            Key::Char(c) if !c.is_control() => {
                let mut buf = [0u8; 4];
                let ch_s = c.encode_utf8(&mut buf);
                match self.url_focus {
                    UrlField::Title => {
                        self.url_title_edit
                            .insert_str(&mut self.url_title, ch_s, 80);
                    }
                    UrlField::Url => {
                        self.url_value_edit
                            .insert_str(&mut self.url_value, ch_s, 300);
                        self.url_error = None;
                    }
                }
                UiCommand::None
            }
            _ => UiCommand::None,
        }
    }

    fn handle_key_add_software(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Tab => return self.cycle_add_tab(AddTab::Software, 1),
            Key::Backspace => {
                self.add_sw_filter_edit.backspace(&mut self.add_sw_filter);
                self.reset_add_sw_filter_selection();
                return UiCommand::None;
            }
            Key::Char(c) if !c.is_control() => {
                let mut buf = [0u8; 4];
                let ch_s = c.encode_utf8(&mut buf);
                self.add_sw_filter_edit
                    .insert_str(&mut self.add_sw_filter, ch_s, 60);
                self.reset_add_sw_filter_selection();
                return UiCommand::None;
            }
            _ => {}
        }

        let total = self.filtered_installed_apps().len();
        if total == 0 {
            return UiCommand::None;
        }
        let cols = self.grid_cols();
        match key {
            Key::Left => {
                if self.add_sw_sel > 0 {
                    self.add_sw_sel -= 1;
                    self.ensure_add_sw_visible();
                }
                UiCommand::None
            }
            Key::Right => {
                if self.add_sw_sel + 1 < total {
                    self.add_sw_sel += 1;
                    self.ensure_add_sw_visible();
                }
                UiCommand::None
            }
            Key::Up => {
                if self.add_sw_sel >= cols {
                    self.add_sw_sel -= cols;
                    self.ensure_add_sw_visible();
                }
                UiCommand::None
            }
            Key::Down => {
                if self.add_sw_sel + cols < total {
                    self.add_sw_sel += cols;
                } else if self.add_sw_sel / cols < (total - 1) / cols {
                    self.add_sw_sel = total - 1;
                }
                self.ensure_add_sw_visible();
                UiCommand::None
            }
            Key::Home => {
                self.add_sw_sel = 0;
                self.ensure_add_sw_visible();
                UiCommand::None
            }
            Key::End => {
                self.add_sw_sel = total - 1;
                self.ensure_add_sw_visible();
                UiCommand::None
            }
            Key::Enter => self.toggle_installed_app_pin(self.add_sw_sel),
            _ => UiCommand::None,
        }
    }

    fn handle_key_settings(&mut self, key: Key) -> UiCommand {
        if key == Key::Escape {
            if self.hotkey_recording {
                self.hotkey_recording = false;
                return UiCommand::SetHotkeyRecording(false);
            }
            self.view = ViewMode::Grid;
            return UiCommand::None;
        }
        // Arrow/Home/End navigation always engages keyboard mode and shows the focus ring.
        // With no anchor yet (fresh mouse-opened Settings) ↓ picks the first row and ↑ the last;
        // after a pointer click the first arrow continues from the clicked row.
        let last_row = SETTINGS_ROW_COUNT - 1;
        let nav = match key {
            Key::Up => Some(match self.settings_focus {
                Some(row) => row.saturating_sub(1),
                None => last_row,
            }),
            Key::Down => Some(match self.settings_focus {
                Some(row) => (row + 1).min(last_row),
                None => 0,
            }),
            Key::Home => Some(0),
            Key::End => Some(last_row),
            _ => None,
        };
        if let Some(row) = nav {
            self.settings_focus = Some(row);
            self.settings_focus_visible = true;
            self.keyboard_focus_visible = true;
            self.ensure_settings_visible();
            return UiCommand::None;
        }

        // Row-targeted keys (← → Enter Tab) only act on a focused/anchored row; without either
        // they must not silently mutate a row the user cannot see.
        let Some(focus) = self.settings_focus else {
            return UiCommand::None;
        };
        // Touching the anchored row with the keyboard reveals the ring on that row too.
        self.settings_focus_visible = true;
        self.keyboard_focus_visible = true;
        self.ensure_settings_visible();

        let prev_autostart = self.settings.autostart;
        let changed = match focus {
            0 => match key {
                Key::Right => {
                    if self.settings_hotkey_custom_focused
                        || matches!(self.settings.hotkey, HotkeyMode::Custom { .. })
                    {
                        self.settings_hotkey_custom_focused = false;
                        self.settings.hotkey = HotkeyMode::AltSpace;
                        true
                    } else if self.settings.hotkey == HotkeyMode::AltSpace {
                        self.settings.hotkey = HotkeyMode::DoubleCtrl;
                        true
                    } else {
                        self.settings_hotkey_custom_focused = true;
                        false
                    }
                }
                Key::Left => {
                    if self.settings_hotkey_custom_focused
                        || matches!(self.settings.hotkey, HotkeyMode::Custom { .. })
                    {
                        self.settings_hotkey_custom_focused = false;
                        self.settings.hotkey = HotkeyMode::DoubleCtrl;
                        true
                    } else if self.settings.hotkey == HotkeyMode::DoubleCtrl {
                        self.settings.hotkey = HotkeyMode::AltSpace;
                        true
                    } else {
                        self.settings_hotkey_custom_focused = true;
                        false
                    }
                }
                Key::Tab => {
                    self.settings_hotkey_custom_focused = !self.settings_hotkey_custom_focused;
                    false
                }
                Key::Enter => {
                    if self.settings_hotkey_custom_focused
                        || matches!(self.settings.hotkey, HotkeyMode::Custom { .. })
                    {
                        self.hotkey_recording = !self.hotkey_recording;
                        return UiCommand::SetHotkeyRecording(self.hotkey_recording);
                    }
                    self.settings.hotkey = match self.settings.hotkey {
                        HotkeyMode::AltSpace => HotkeyMode::DoubleCtrl,
                        HotkeyMode::DoubleCtrl | HotkeyMode::Custom { .. } => HotkeyMode::AltSpace,
                    };
                    true
                }
                _ => false,
            },
            1 => match key {
                Key::Left => {
                    self.settings.theme = match self.settings.theme {
                        ThemeMode::Light => ThemeMode::System,
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::System => ThemeMode::Dark,
                    };
                    true
                }
                Key::Right | Key::Enter => {
                    self.settings.theme = match self.settings.theme {
                        ThemeMode::Light => ThemeMode::Dark,
                        ThemeMode::Dark => ThemeMode::System,
                        ThemeMode::System => ThemeMode::Light,
                    };
                    true
                }
                _ => false,
            },
            2 => match key {
                Key::Left | Key::Right | Key::Enter => {
                    self.settings.autostart = !self.settings.autostart;
                    true
                }
                _ => false,
            },
            3 => match key {
                Key::Tab | Key::Enter => {
                    self.settings_grid_axis_rows = !self.settings_grid_axis_rows;
                    false
                }
                Key::Left | Key::Right => {
                    let delta: isize = if key == Key::Left { -1 } else { 1 };
                    if self.settings_grid_axis_rows {
                        let cur = self.grid_rows();
                        let next = (cur as isize + delta).clamp(
                            crate::model::MIN_GRID_ROWS as isize,
                            crate::model::MAX_GRID_ROWS as isize,
                        ) as usize;
                        if next != cur {
                            self.settings.grid_rows = next;
                            self.ensure_grid_visible();
                            true
                        } else {
                            false
                        }
                    } else {
                        let cur = self.grid_cols();
                        let next = (cur as isize + delta).clamp(
                            crate::model::MIN_GRID_COLS as isize,
                            crate::model::MAX_GRID_COLS as isize,
                        ) as usize;
                        if next != cur {
                            self.settings.grid_cols = next;
                            self.ensure_grid_visible();
                            true
                        } else {
                            false
                        }
                    }
                }
                _ => false,
            },
            4 => match key {
                Key::Left | Key::Right | Key::Enter => {
                    self.settings.confirm_sys_commands = !self.settings.confirm_sys_commands;
                    true
                }
                _ => false,
            },
            5 => {
                if key == Key::Enter
                    && matches!(
                        self.everything_status,
                        EverythingStatus::StartFailed { .. } | EverythingStatus::NotInstalled
                    )
                {
                    return UiCommand::EverythingAction;
                }
                false
            }
            6 => {
                if key == Key::Enter && !self.is_admin {
                    return UiCommand::RestartAsAdmin;
                }
                false
            }
            7 => {
                if key == Key::Enter && !self.update_status.is_busy() {
                    return UiCommand::UpdateAction;
                }
                false
            }
            8 => match key {
                Key::Left | Key::Right => {
                    let delta = if key == Key::Left { -1 } else { 1 };
                    if let Some(next_id) =
                        crate::search::web::next_default_web_engine_id(&self.web_engines, delta)
                    {
                        return UiCommand::SetDefaultWebEngine(next_id);
                    }
                    false
                }
                Key::Enter => {
                    self.open_web_engines();
                    return UiCommand::None;
                }
                _ => false,
            },
            9 => match key {
                Key::Left => {
                    self.settings.command_shell = match self.settings.command_shell {
                        CommandShell::Cmd => CommandShell::WindowsTerminal,
                        CommandShell::PowerShell => CommandShell::Cmd,
                        CommandShell::WindowsTerminal => CommandShell::PowerShell,
                    };
                    true
                }
                Key::Right | Key::Enter => {
                    self.settings.command_shell = match self.settings.command_shell {
                        CommandShell::Cmd => CommandShell::PowerShell,
                        CommandShell::PowerShell => CommandShell::WindowsTerminal,
                        CommandShell::WindowsTerminal => CommandShell::Cmd,
                    };
                    true
                }
                _ => false,
            },
            10 => match key {
                Key::Left | Key::Right | Key::Enter => {
                    self.settings.keep_cmd_shell_open = !self.settings.keep_cmd_shell_open;
                    true
                }
                _ => false,
            },
            11 => {
                if key == Key::Enter {
                    self.open_app_sources();
                    return UiCommand::None;
                }
                false
            }
            _ => false,
        };

        if changed {
            UiCommand::UpdateSettings {
                settings: self.settings.clone(),
                prev_autostart,
            }
        } else {
            UiCommand::None
        }
    }

    fn handle_key_edit_shortcut(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Escape => {
                self.view = ViewMode::Grid;
                self.edit_error = None;
                UiCommand::None
            }
            Key::Tab | Key::Down | Key::Up => {
                self.edit_focus = match self.edit_focus {
                    EditField::Name => EditField::Target,
                    EditField::Target => EditField::Name,
                };
                UiCommand::None
            }
            Key::Backspace => {
                match self.edit_focus {
                    EditField::Name => {
                        self.edit_name_edit.backspace(&mut self.edit_name);
                    }
                    EditField::Target => {
                        self.edit_target_edit.backspace(&mut self.edit_target);
                    }
                }
                self.edit_error = None;
                UiCommand::None
            }
            Key::Enter => self.submit_edit_shortcut_form(),
            Key::Char(c) if !c.is_control() => {
                let mut buf = [0u8; 4];
                let ch_s = c.encode_utf8(&mut buf);
                match self.edit_focus {
                    EditField::Name => {
                        self.edit_name_edit
                            .insert_str(&mut self.edit_name, ch_s, 80);
                    }
                    EditField::Target => {
                        self.edit_target_edit
                            .insert_str(&mut self.edit_target, ch_s, 300);
                    }
                }
                self.edit_error = None;
                UiCommand::None
            }
            _ => UiCommand::None,
        }
    }

    /// Processes a raw key press `(modifiers, vk)` while custom hotkey capture is active in Settings.
    ///
    /// - `Escape` (`0x1B`) cancels recording without leaving Settings and emits
    ///   [`UiCommand::SetHotkeyRecording`]`(false)`.
    /// - Modifier-only keys and invalid combinations (e.g. missing modifiers) keep recording active
    ///   and return [`UiCommand::None`].
    /// - Valid combinations stop recording, update `self.settings.hotkey`, and emit
    ///   [`UiCommand::UpdateSettings`].
    pub fn handle_hotkey_capture(&mut self, modifiers: u32, vk: u32) -> UiCommand {
        if self.view != ViewMode::Settings || !self.hotkey_recording {
            return UiCommand::None;
        }
        if vk == 0x1B {
            self.hotkey_recording = false;
            return UiCommand::SetHotkeyRecording(false);
        }
        if HotkeyMode::is_modifier_vk(vk) {
            return UiCommand::None;
        }
        let Some(mode) = HotkeyMode::from_combo(modifiers, vk) else {
            return UiCommand::None;
        };
        self.hotkey_recording = false;
        let prev_autostart = self.settings.autostart;
        self.settings.hotkey = mode;
        UiCommand::UpdateSettings {
            settings: self.settings.clone(),
            prev_autostart,
        }
    }

    fn handle_key_web_engines(&mut self, key: Key) -> UiCommand {
        if self.web_engine_form.is_some() {
            return self.handle_key_web_engine_form(key);
        }
        if matches!(
            key,
            Key::FocusNextRegion | Key::FocusPrevRegion | Key::Tab | Key::PrevTab
        ) {
            let regions = self.web_engines_focus_regions();
            let forward = matches!(key, Key::FocusNextRegion | Key::Tab);
            self.cycle_focus_region(&regions, forward);
            return UiCommand::None;
        }
        // Normalize stale action focus if the selected engine changed capabilities.
        if let FocusRegion::WebEnginesAction(a) = self.focus_region
            && !self.web_engine_action_enabled(a)
        {
            self.focus_region = WebEngineAction::ALL
                .into_iter()
                .find(|&act| self.web_engine_action_enabled(act))
                .map_or(FocusRegion::Primary, FocusRegion::WebEnginesAction);
        }
        match self.focus_region {
            FocusRegion::WebEnginesResetBtn => match key {
                Key::Enter | Key::Char(' ') => return self.trigger_web_engine_reset(),
                Key::Escape => {
                    if self.pending_web_engine_confirm.is_some() {
                        self.pending_web_engine_confirm = None;
                    } else {
                        self.focus_region = FocusRegion::Primary;
                    }
                    return UiCommand::None;
                }
                Key::Left | Key::Right => {
                    self.focus_region = FocusRegion::WebEnginesAddBtn;
                    return UiCommand::None;
                }
                _ => {}
            },
            FocusRegion::WebEnginesAddBtn => match key {
                Key::Enter | Key::Char(' ') => {
                    self.pending_web_engine_confirm = None;
                    self.web_engine_error = None;
                    self.focus_region = FocusRegion::Primary;
                    self.web_engine_form = Some(WebEngineForm::new_empty());
                    return UiCommand::None;
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Left | Key::Right => {
                    self.focus_region = FocusRegion::WebEnginesResetBtn;
                    return UiCommand::None;
                }
                _ => {}
            },
            FocusRegion::WebEnginesAction(cur_action) => match key {
                Key::Left | Key::Right => {
                    let enabled: Vec<WebEngineAction> = WebEngineAction::ALL
                        .into_iter()
                        .filter(|&a| self.web_engine_action_enabled(a))
                        .collect();
                    if let Some(pos) = enabled.iter().position(|&a| a == cur_action) {
                        let next = if key == Key::Right {
                            (pos + 1) % enabled.len()
                        } else {
                            (pos + enabled.len() - 1) % enabled.len()
                        };
                        self.focus_region = FocusRegion::WebEnginesAction(enabled[next]);
                    }
                    return UiCommand::None;
                }
                Key::Enter | Key::Char(' ') => {
                    return self.trigger_web_engine_action(cur_action);
                }
                Key::Escape => {
                    if self.pending_web_engine_confirm.is_some() {
                        self.pending_web_engine_confirm = None;
                    } else {
                        self.focus_region = FocusRegion::Primary;
                    }
                    return UiCommand::None;
                }
                Key::Up | Key::Down => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => {}
            },
            _ => {}
        }
        match key {
            Key::Escape => {
                if self.pending_web_engine_confirm.is_some() {
                    self.pending_web_engine_confirm = None;
                    return UiCommand::None;
                }
                self.web_engine_error = None;
                self.focus_region = FocusRegion::Primary;
                self.view = ViewMode::Settings;
                UiCommand::None
            }
            Key::Up => {
                self.pending_web_engine_confirm = None;
                if self.web_engine_sel > 0 {
                    self.web_engine_sel -= 1;
                    self.ensure_web_engine_visible();
                }
                UiCommand::None
            }
            Key::Down => {
                self.pending_web_engine_confirm = None;
                if self.web_engine_sel + 1 < self.web_engines.len() {
                    self.web_engine_sel += 1;
                    self.ensure_web_engine_visible();
                }
                UiCommand::None
            }
            Key::Home => {
                self.pending_web_engine_confirm = None;
                self.web_engine_sel = 0;
                self.ensure_web_engine_visible();
                UiCommand::None
            }
            Key::End => {
                self.pending_web_engine_confirm = None;
                self.web_engine_sel = self.web_engines.len().saturating_sub(1);
                self.ensure_web_engine_visible();
                UiCommand::None
            }
            Key::MoveUp => self.trigger_web_engine_action(WebEngineAction::MoveUp),
            Key::MoveDown => self.trigger_web_engine_action(WebEngineAction::MoveDown),
            Key::Delete => self.trigger_web_engine_action(WebEngineAction::Delete),
            Key::WebEngineAdd => {
                self.pending_web_engine_confirm = None;
                self.web_engine_error = None;
                self.focus_region = FocusRegion::Primary;
                self.web_engine_form = Some(WebEngineForm::new_empty());
                UiCommand::None
            }
            Key::Char(' ') => self.trigger_web_engine_action(WebEngineAction::ToggleEnabled),
            Key::WebEngineSetDefault => self.trigger_web_engine_action(WebEngineAction::SetDefault),
            Key::WebEngineReset => self.trigger_web_engine_reset(),
            Key::Enter => match self.pending_web_engine_confirm {
                Some(WebEngineConfirm::Reset) => {
                    self.pending_web_engine_confirm = None;
                    self.web_engine_error = None;
                    UiCommand::ResetWebEngines
                }
                Some(WebEngineConfirm::Delete(id)) => {
                    self.pending_web_engine_confirm = None;
                    if self
                        .web_engines
                        .get(self.web_engine_sel)
                        .is_some_and(|e| e.id == id && !e.is_default)
                    {
                        self.web_engine_error = None;
                        UiCommand::DeleteWebEngine(id)
                    } else {
                        UiCommand::None
                    }
                }
                None => self.trigger_web_engine_action(WebEngineAction::Edit),
            },
            _ => UiCommand::None,
        }
    }

    fn handle_key_web_engine_form(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Escape => {
                self.web_engine_form = None;
                UiCommand::None
            }
            Key::Tab | Key::Down => {
                if let Some(form) = &mut self.web_engine_form {
                    form.focus = form.focus.next();
                }
                UiCommand::None
            }
            Key::Up => {
                if let Some(form) = &mut self.web_engine_form {
                    form.focus = form.focus.prev();
                }
                UiCommand::None
            }
            Key::Enter => self.submit_web_engine_form(),
            Key::Backspace => {
                if let Some(form) = &mut self.web_engine_form {
                    form.error = None;
                    match form.focus {
                        WebEngineField::Label => {
                            form.label_edit.backspace(&mut form.label);
                        }
                        WebEngineField::Keyword => {
                            form.keyword_edit.backspace(&mut form.keyword);
                        }
                        WebEngineField::UrlTemplate => {
                            form.url_template_edit.backspace(&mut form.url_template);
                        }
                        WebEngineField::HomeUrl => {
                            form.home_url_edit.backspace(&mut form.home_url);
                        }
                    }
                }
                UiCommand::None
            }
            Key::Char(c) if !c.is_control() => {
                let mut buf = [0u8; 4];
                let ch_s = c.encode_utf8(&mut buf);
                if let Some(form) = &mut self.web_engine_form {
                    form.error = None;
                    match form.focus {
                        WebEngineField::Label => {
                            form.label_edit.insert_str(&mut form.label, ch_s, 60);
                        }
                        WebEngineField::Keyword => {
                            form.keyword_edit.insert_str(&mut form.keyword, ch_s, 32);
                        }
                        WebEngineField::UrlTemplate => {
                            form.url_template_edit
                                .insert_str(&mut form.url_template, ch_s, 400);
                        }
                        WebEngineField::HomeUrl => {
                            form.home_url_edit.insert_str(&mut form.home_url, ch_s, 300);
                        }
                    }
                }
                UiCommand::None
            }
            _ => UiCommand::None,
        }
    }

    fn handle_key_app_sources(&mut self, key: Key) -> UiCommand {
        if matches!(
            key,
            Key::FocusNextRegion | Key::FocusPrevRegion | Key::Tab | Key::PrevTab
        ) {
            let regions = self.app_sources_focus_regions();
            let forward = matches!(key, Key::FocusNextRegion | Key::Tab);
            self.cycle_focus_region(&regions, forward);
            return UiCommand::None;
        }
        // Normalize stale action or disabled-button focus if selection/loading state changed.
        if let FocusRegion::AppSourcesAction(a) = self.focus_region
            && !self.app_source_action_enabled(a)
        {
            self.focus_region = AppSourceAction::ALL
                .into_iter()
                .find(|&act| self.app_source_action_enabled(act))
                .map_or(FocusRegion::Primary, FocusRegion::AppSourcesAction);
        }
        if self.focus_region == FocusRegion::AppSourcesRescanBtn && self.installed_apps_loading {
            self.focus_region = FocusRegion::Primary;
        }
        match self.focus_region {
            FocusRegion::AppSourcesRescanBtn => match key {
                Key::Enter | Key::Char(' ') => {
                    self.app_sources_error = None;
                    return if self.installed_apps_loading {
                        UiCommand::None
                    } else {
                        UiCommand::ScanInstalledApps
                    };
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Left | Key::Right => {
                    self.focus_region = FocusRegion::AppSourcesAddBtn;
                    return UiCommand::None;
                }
                _ => {}
            },
            FocusRegion::AppSourcesAddBtn => match key {
                Key::Enter | Key::Char(' ') => {
                    self.app_sources_error = None;
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::PickAppScanSourceFolder;
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Left | Key::Right => {
                    if !self.installed_apps_loading {
                        self.focus_region = FocusRegion::AppSourcesRescanBtn;
                    }
                    return UiCommand::None;
                }
                _ => {}
            },
            FocusRegion::AppSourcesAction(cur_action) => match key {
                Key::Left | Key::Right => {
                    let enabled: Vec<AppSourceAction> = AppSourceAction::ALL
                        .into_iter()
                        .filter(|&a| self.app_source_action_enabled(a))
                        .collect();
                    if let Some(pos) = enabled.iter().position(|&a| a == cur_action) {
                        let next = if key == Key::Right {
                            (pos + 1) % enabled.len()
                        } else {
                            (pos + enabled.len() - 1) % enabled.len()
                        };
                        self.focus_region = FocusRegion::AppSourcesAction(enabled[next]);
                    }
                    return UiCommand::None;
                }
                Key::Enter | Key::Char(' ') => {
                    return self.trigger_app_source_action(cur_action);
                }
                Key::Escape => {
                    self.focus_region = FocusRegion::Primary;
                    return UiCommand::None;
                }
                Key::Up | Key::Down => {
                    self.focus_region = FocusRegion::Primary;
                }
                _ => {}
            },
            _ => {}
        }
        let total = self.app_source_row_count();
        match key {
            Key::Escape => {
                self.app_sources_error = None;
                self.focus_region = FocusRegion::Primary;
                self.view = ViewMode::Settings;
                UiCommand::None
            }
            Key::Up => {
                if self.app_source_sel > 0 {
                    self.app_source_sel -= 1;
                    self.ensure_app_source_visible();
                }
                UiCommand::None
            }
            Key::Down => {
                if self.app_source_sel + 1 < total {
                    self.app_source_sel += 1;
                    self.ensure_app_source_visible();
                }
                UiCommand::None
            }
            Key::Home => {
                self.app_source_sel = 0;
                self.ensure_app_source_visible();
                UiCommand::None
            }
            Key::End => {
                self.app_source_sel = total.saturating_sub(1);
                self.ensure_app_source_visible();
                UiCommand::None
            }
            Key::Enter | Key::Char(' ') => {
                self.trigger_app_source_action(AppSourceAction::ToggleEnabled)
            }
            Key::Delete => self.trigger_app_source_action(AppSourceAction::Remove),
            Key::AppSourcesAdd => {
                self.app_sources_error = None;
                self.focus_region = FocusRegion::Primary;
                UiCommand::PickAppScanSourceFolder
            }
            Key::AppSourcesRescan => {
                self.app_sources_error = None;
                if self.installed_apps_loading {
                    UiCommand::None
                } else {
                    UiCommand::ScanInstalledApps
                }
            }
            _ => UiCommand::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    Gear,
    UpdateChip,
    SearchClear,
    RecentChip(usize),
    Grid(GridHit),
    ListRow(usize),
    ListQuick(usize, ListQuickBtn),
    Action(ActionItem),
    Back,
    AddTab(AddTab),
    AddPortable,
    AddSwCell(usize),
    UrlSubmit,
    PickFile,
    PickFolder,
    Settings(SettingsHit),
    EditSave,
    EditCancel,
    WebEngine(WebEngineHit),
    AppSource(AppSourceHit),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_state::web_engine_footer_hint;

    fn mk_notes_result() -> SearchResult {
        SearchResult {
            id: None,
            name: "Notes".to_string(),
            target: r"C:\Notes.txt".to_string(),
            kind: ShortcutKind::File,
            source: ResultSource::Everything,
            score: 100,
            use_count: 0,
        }
    }

    #[test]
    fn search_list_gear_click_opens_settings() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![mk_notes_result()],
            ..Default::default()
        };
        let (w, h) = s.window_size();
        let gear = gear_btn_rect_for_size(w, h);
        let cmd = s.handle_click(gear.left + 5, gear.top + 5);
        assert_eq!(cmd, UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
    }

    #[test]
    fn search_list_row_click_still_launches_with_gear_wired() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![mk_notes_result()],
            ..Default::default()
        };
        let row = list_row_rect_w(0, s.window_size().0);
        let cmd = s.handle_click(row.left + 10, row.top + 10);
        assert!(matches!(cmd, UiCommand::Launch { .. }));
        assert_eq!(s.view, ViewMode::SearchList);
    }

    fn mk_file_result(name: &str, target: &str) -> SearchResult {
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

    #[test]
    fn quick_launch_respects_list_scroll_and_bounds() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_file_result("Row0", r"C:\row0.txt"),
                mk_file_result("Row1", r"C:\row1.txt"),
                mk_file_result("Row2", r"C:\row2.txt"),
                mk_file_result("Row3", r"C:\row3.txt"),
            ],
            list_scroll: 2,
            list_sel: 2,
            ..Default::default()
        };

        // Offset 1 with list_scroll=2 launches results[3].
        assert_eq!(
            s.handle_key(Key::QuickLaunch(1)),
            UiCommand::Launch {
                target: r"C:\row3.txt".to_string(),
                kind: ShortcutKind::File,
                shortcut_id: None,
            }
        );
        assert_eq!(s.list_sel, 3);

        // Out-of-bounds offset (2 + 2 >= 4) is ignored without changing selection.
        assert_eq!(s.handle_key(Key::QuickLaunch(2)), UiCommand::None);
        assert_eq!(s.list_sel, 3);

        // Offset >= 9 is always ignored.
        assert_eq!(s.handle_key(Key::QuickLaunch(9)), UiCommand::None);
        assert_eq!(s.list_sel, 3);
    }

    #[test]
    fn quick_launch_requires_confirmation_for_destructive_sys_command() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_file_result("Notes", r"C:\Notes.txt"),
                SearchResult {
                    id: None,
                    name: "关机".to_string(),
                    target: "sys:shutdown".to_string(),
                    kind: ShortcutKind::App,
                    source: ResultSource::Everything,
                    score: 100,
                    use_count: 0,
                },
            ],
            list_sel: 0,
            ..Default::default()
        };
        s.settings.confirm_sys_commands = true;

        // First Alt+2 arms confirmation and selects the destructive row.
        assert_eq!(s.handle_key(Key::QuickLaunch(1)), UiCommand::None);
        assert_eq!(s.list_sel, 1);
        assert!(s.is_confirming_target("sys:shutdown"));

        // Second Alt+2 confirms and emits Launch.
        assert_eq!(
            s.handle_key(Key::QuickLaunch(1)),
            UiCommand::Launch {
                target: "sys:shutdown".to_string(),
                kind: ShortcutKind::App,
                shortcut_id: None,
            }
        );
        assert!(!s.is_confirming_target("sys:shutdown"));
    }

    #[test]
    fn quick_launch_is_restricted_to_visible_rows_across_grid_heights() {
        let mk_results = |n: usize| -> Vec<SearchResult> {
            (0..n)
                .map(|i| mk_file_result(&format!("Row{i}"), &format!(r"C:\row{i}.txt")))
                .collect()
        };

        // Compact 4x2 -> 3 visible rows: Alt+1..3 active, Alt+4..9 ignored.
        let mut compact = UiState {
            view: ViewMode::SearchList,
            results: mk_results(10),
            list_sel: 0,
            list_scroll: 0,
            ..Default::default()
        };
        compact.settings.grid_cols = 4;
        compact.settings.grid_rows = 2;
        assert_eq!(compact.list_visible_rows(), 3);
        assert_eq!(compact.quick_launch_limit(), 3);
        assert_eq!(
            compact.handle_key(Key::QuickLaunch(2)),
            UiCommand::Launch {
                target: r"C:\row2.txt".to_string(),
                kind: ShortcutKind::File,
                shortcut_id: None,
            }
        );
        assert_eq!(compact.list_sel, 2);
        for off in 3..=9 {
            assert_eq!(compact.handle_key(Key::QuickLaunch(off)), UiCommand::None);
            assert_eq!(compact.list_sel, 2);
            assert_eq!(compact.list_scroll, 0);
            assert_eq!(compact.pending_confirm_target, None);
        }

        // Default 7x4 -> 6 visible rows: Alt+1..6 active, Alt+7..9 ignored.
        let mut default_grid = UiState {
            view: ViewMode::SearchList,
            results: mk_results(10),
            list_sel: 0,
            list_scroll: 0,
            ..Default::default()
        };
        assert_eq!(default_grid.list_visible_rows(), 6);
        assert_eq!(default_grid.quick_launch_limit(), 6);
        assert_eq!(
            default_grid.handle_key(Key::QuickLaunch(5)),
            UiCommand::Launch {
                target: r"C:\row5.txt".to_string(),
                kind: ShortcutKind::File,
                shortcut_id: None,
            }
        );
        assert_eq!(default_grid.list_sel, 5);
        for off in 6..=9 {
            assert_eq!(
                default_grid.handle_key(Key::QuickLaunch(off)),
                UiCommand::None
            );
            assert_eq!(default_grid.list_sel, 5);
            assert_eq!(default_grid.list_scroll, 0);
            assert_eq!(default_grid.pending_confirm_target, None);
        }

        // Tall 7x6 -> 9 visible rows: Alt+1..9 all active, offset 9 ignored.
        let mut tall = UiState {
            view: ViewMode::SearchList,
            results: mk_results(12),
            list_sel: 0,
            list_scroll: 0,
            ..Default::default()
        };
        tall.settings.grid_cols = 7;
        tall.settings.grid_rows = 6;
        assert_eq!(tall.list_visible_rows(), 9);
        assert_eq!(tall.quick_launch_limit(), 9);
        assert_eq!(
            tall.handle_key(Key::QuickLaunch(8)),
            UiCommand::Launch {
                target: r"C:\row8.txt".to_string(),
                kind: ShortcutKind::File,
                shortcut_id: None,
            }
        );
        assert_eq!(tall.list_sel, 8);
        assert_eq!(tall.handle_key(Key::QuickLaunch(9)), UiCommand::None);
        assert_eq!(tall.list_sel, 8);
    }

    #[test]
    fn offscreen_destructive_sys_command_is_not_armed_by_quick_launch_and_enter_scrolls_into_view()
    {
        let shutdown = SearchResult {
            id: None,
            name: "关机".to_string(),
            target: "sys:shutdown".to_string(),
            kind: ShortcutKind::App,
            source: ResultSource::Everything,
            score: 100,
            use_count: 0,
        };
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_file_result("Row0", r"C:\row0.txt"),
                mk_file_result("Row1", r"C:\row1.txt"),
                mk_file_result("Row2", r"C:\row2.txt"),
                shutdown,
            ],
            list_sel: 0,
            list_scroll: 0,
            ..Default::default()
        };
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2; // 3 visible rows (indices 0..=2)
        s.settings.confirm_sys_commands = true;

        // Alt+4 targets offscreen row 3 (sys:shutdown): must be ignored without arming confirmation.
        assert_eq!(s.handle_key(Key::QuickLaunch(3)), UiCommand::None);
        assert_eq!(s.list_sel, 0);
        assert_eq!(s.list_scroll, 0);
        assert_eq!(s.pending_confirm_target, None);

        // Once scrolled into view (list_scroll = 1 -> visible rows 1..=3), Alt+3 arms confirmation.
        s.list_scroll = 1;
        assert_eq!(s.handle_key(Key::QuickLaunch(2)), UiCommand::None);
        assert_eq!(s.list_sel, 3);
        assert!(s.is_confirming_target("sys:shutdown"));
        assert!(s.selected_visible_row().is_some());

        // If selection is offscreen when Enter arms confirmation, ensure_list_visible brings it back.
        s.pending_confirm_target = None;
        s.list_sel = 3;
        s.list_scroll = 0;
        assert_eq!(s.selected_visible_row(), None);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.is_confirming_target("sys:shutdown"));
        assert!(s.selected_visible_row().is_some());
    }

    #[test]
    fn grid_tab_opens_action_panel_only_for_file_shortcuts() {
        let mk_shortcut =
            |id: i64, name: &str, target: &str, kind: ShortcutKind| crate::model::Shortcut {
                id,
                name: name.to_string(),
                target: target.to_string(),
                kind,
                icon_path: None,
                sort_order: id,
                use_count: 0,
                last_used: None,
                created_at: 0,
                grid_col: None,
                grid_row: None,
            };

        let mut s = UiState {
            view: ViewMode::Grid,
            shortcuts: vec![
                mk_shortcut(1, "Notes", r"C:\Notes.txt", ShortcutKind::File),
                mk_shortcut(2, "GitHub", "https://github.com", ShortcutKind::Url),
                mk_shortcut(
                    3,
                    "计算器",
                    r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                    ShortcutKind::App,
                ),
            ],
            ..Default::default()
        };

        // URL shortcut: Tab is inert.
        s.grid_sel = 1;
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);

        // UWP shortcut: Tab is inert.
        s.grid_sel = 2;
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);

        // Add tile: Tab is inert.
        s.grid_sel = 3;
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);

        // Local file shortcut: Tab opens ActionPanel and requests file metadata.
        s.grid_sel = 0;
        assert_eq!(
            s.handle_key(Key::Tab),
            UiCommand::RequestFileMeta {
                target: r"C:\Notes.txt".to_string(),
                kind: ShortcutKind::File,
            }
        );
        assert_eq!(s.view, ViewMode::ActionPanel);
    }

    #[test]
    fn run_as_admin_and_copy_path_work_on_file_rows_and_ignore_virtual_and_url_rows() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_file_result("App", r"C:\Tools\app.exe"),
                SearchResult {
                    id: None,
                    name: "= 42".to_string(),
                    target: "calc:42".to_string(),
                    kind: ShortcutKind::App,
                    source: ResultSource::Everything,
                    score: 100,
                    use_count: 0,
                },
                SearchResult {
                    id: None,
                    name: "GitHub".to_string(),
                    target: "https://github.com".to_string(),
                    kind: ShortcutKind::Url,
                    source: ResultSource::Shortcut,
                    score: 90,
                    use_count: 0,
                },
            ],
            list_sel: 0,
            ..Default::default()
        };

        // File row supports both RunAsAdmin and CopyPath.
        assert_eq!(
            s.handle_key(Key::RunAsAdmin),
            UiCommand::ExecuteAction {
                action: ActionItem::RunAsAdmin,
                target: r"C:\Tools\app.exe".to_string(),
                kind: ShortcutKind::File,
            }
        );
        assert_eq!(
            s.handle_key(Key::CopyPath),
            UiCommand::ExecuteAction {
                action: ActionItem::CopyPath,
                target: r"C:\Tools\app.exe".to_string(),
                kind: ShortcutKind::File,
            }
        );

        // Virtual calc row swallows both shortcuts instead of launching.
        s.list_sel = 1;
        assert_eq!(s.handle_key(Key::RunAsAdmin), UiCommand::None);
        assert_eq!(s.handle_key(Key::CopyPath), UiCommand::None);

        // URL row swallows both shortcuts instead of launching.
        s.list_sel = 2;
        assert_eq!(s.handle_key(Key::RunAsAdmin), UiCommand::None);
        assert_eq!(s.handle_key(Key::CopyPath), UiCommand::None);
    }

    #[test]
    fn open_actions_opens_action_panel_for_files_and_ignores_virtual_rows() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_file_result("Notes", r"C:\Notes.txt"),
                SearchResult {
                    id: None,
                    name: "Settings".to_string(),
                    target: "ms-settings:display".to_string(),
                    kind: ShortcutKind::App,
                    source: ResultSource::Everything,
                    score: 90,
                    use_count: 0,
                },
            ],
            list_sel: 1,
            ..Default::default()
        };

        // Virtual row: Shift+Enter (Key::OpenActions) is swallowed and view stays SearchList.
        assert_eq!(s.handle_key(Key::OpenActions), UiCommand::None);
        assert_eq!(s.view, ViewMode::SearchList);

        // File row: Shift+Enter opens ActionPanel and requests file metadata.
        s.list_sel = 0;
        assert_eq!(
            s.handle_key(Key::OpenActions),
            UiCommand::RequestFileMeta {
                target: r"C:\Notes.txt".to_string(),
                kind: ShortcutKind::File,
            }
        );
        assert_eq!(s.view, ViewMode::ActionPanel);
    }

    #[test]
    fn search_list_hover_updates_selection_and_enables_quick_btns() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            results: vec![
                mk_notes_result(),
                SearchResult {
                    id: None,
                    name: "FSCapture".to_string(),
                    target: r"C:\FSCapture\FSCapture.exe".to_string(),
                    kind: ShortcutKind::App,
                    source: ResultSource::Everything,
                    score: 90,
                    use_count: 0,
                },
            ],
            ..Default::default()
        };
        assert_eq!(s.list_sel, 0);

        let win_w = s.window_size().0;
        let row1 = list_row_rect_w(1, win_w);
        s.handle_hover(row1.left + 20, row1.top + 10);
        assert_eq!(s.list_sel, 1);

        let (pin, reveal) = list_quick_btn_rects_w(1, win_w);
        assert_eq!(
            s.hit_test_list_quick_btn(pin.left + 4, pin.top + 4),
            Some((1, ListQuickBtn::Pin))
        );
        assert_eq!(
            s.hit_test_list_quick_btn(reveal.left + 4, reveal.top + 4),
            Some((1, ListQuickBtn::Reveal))
        );

        // Hovering outside rows (e.g. search bar) keeps the last selection.
        s.handle_hover(20, 10);
        assert_eq!(s.list_sel, 1);
    }

    #[test]
    fn stepper_buttons_are_inert_at_grid_limits() {
        let mut s = UiState::default();
        s.open_settings();

        // Cols: click minus until MIN_GRID_COLS, then verify minus is disabled (not hit-testable,
        // click yields no command so no redundant UpdateSettings is emitted).
        while s.grid_cols() > crate::model::MIN_GRID_COLS {
            let win_w = s.window_size().0;
            let (cols_minus, _, _) = settings_grid_stepper_rects_w(false, win_w);
            let cmd = s.handle_click(cols_minus.left + 5, cols_minus.top + 5);
            assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        }
        let win_w = s.window_size().0;
        let (cols_minus, _, cols_plus) = settings_grid_stepper_rects_w(false, win_w);
        assert_eq!(
            s.hit_test_settings(cols_minus.left + 5, cols_minus.top + 5),
            None
        );
        assert_eq!(
            s.handle_click(cols_minus.left + 5, cols_minus.top + 5),
            UiCommand::None
        );
        // Plus stays active at the lower bound.
        assert_eq!(
            s.hit_test_settings(cols_plus.left + 5, cols_plus.top + 5),
            Some(SettingsHit::GridCols(1))
        );

        while s.grid_cols() < crate::model::MAX_GRID_COLS {
            let win_w = s.window_size().0;
            let (_, _, cols_plus) = settings_grid_stepper_rects_w(false, win_w);
            let cmd = s.handle_click(cols_plus.left + 5, cols_plus.top + 5);
            assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        }
        let win_w = s.window_size().0;
        let (_, _, cols_plus) = settings_grid_stepper_rects_w(false, win_w);
        assert_eq!(
            s.hit_test_settings(cols_plus.left + 5, cols_plus.top + 5),
            None
        );
        assert_eq!(
            s.handle_click(cols_plus.left + 5, cols_plus.top + 5),
            UiCommand::None
        );

        // Rows: same guards for minus at MIN_GRID_ROWS and plus at MAX_GRID_ROWS.
        while s.grid_rows() > crate::model::MIN_GRID_ROWS {
            let win_w = s.window_size().0;
            let (rows_minus, _, _) = settings_grid_stepper_rects_w(true, win_w);
            let cmd = s.handle_click(rows_minus.left + 5, rows_minus.top + 5);
            assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        }
        let win_w = s.window_size().0;
        let (rows_minus, _, _) = settings_grid_stepper_rects_w(true, win_w);
        assert_eq!(
            s.hit_test_settings(rows_minus.left + 5, rows_minus.top + 5),
            None
        );
        assert_eq!(
            s.handle_click(rows_minus.left + 5, rows_minus.top + 5),
            UiCommand::None
        );

        while s.grid_rows() < crate::model::MAX_GRID_ROWS {
            let win_w = s.window_size().0;
            let (_, _, rows_plus) = settings_grid_stepper_rects_w(true, win_w);
            let cmd = s.handle_click(rows_plus.left + 5, rows_plus.top + 5);
            assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        }
        let win_w = s.window_size().0;
        let (_, _, rows_plus) = settings_grid_stepper_rects_w(true, win_w);
        assert_eq!(
            s.hit_test_settings(rows_plus.left + 5, rows_plus.top + 5),
            None
        );
        assert_eq!(
            s.handle_click(rows_plus.left + 5, rows_plus.top + 5),
            UiCommand::None
        );
    }

    #[test]
    fn add_tabs_and_url_form_geometry_stays_inside_window() {
        use crate::ui_state::layout::{
            ADD_TAB_W, OUTER_PAD, WIN_W, add_tab_rect, url_title_input_w, url_value_input_w,
        };
        // Widest tab label 「添加文件/文件夹」 must keep comfortable horizontal padding.
        const { assert!(ADD_TAB_W >= 124) };
        let last = add_tab_rect(AddTab::Files);
        assert!(last.right <= WIN_W - OUTER_PAD);

        // URL inputs mirror the 32px label column on the right edge for any window width.
        for w in [WIN_W, 816, 1208] {
            assert_eq!(url_title_input_w(w).right, w - 32);
            assert_eq!(url_value_input_w(w).right, w - 32);
            assert_eq!(url_title_input_w(w).left, 112);
        }
    }

    #[test]
    fn dynamic_search_bar_hit_test_works_on_wide_grids() {
        use crate::ui_state::layout::{OUTER_PAD, Rect, SEARCH_H, SEARCH_Y, WIN_W};

        assert_eq!(
            search_bar_rect_w(WIN_W),
            Rect::new(OUTER_PAD, SEARCH_Y, WIN_W - OUTER_PAD, SEARCH_Y + SEARCH_H)
        );

        for cols in [8, 10, 12] {
            let mut s = UiState::default();
            s.settings.grid_cols = cols;
            s.view = ViewMode::Grid;
            let (win_w, _) = s.window_size();
            assert!(win_w > WIN_W);
            let bar = search_bar_rect_w(win_w);
            assert_eq!(bar.left, OUTER_PAD);
            assert_eq!(bar.right, win_w - OUTER_PAD);

            // Click near the right edge of the widened search bar (past the default 720px width).
            let right_click_x = bar.right - 20;
            assert!(right_click_x > WIN_W);
            let cmd = s.handle_click(right_click_x, SEARCH_Y + SEARCH_H / 2);
            assert_eq!(cmd, UiCommand::None);
            assert_eq!(s.view, ViewMode::SearchList);
        }
    }

    #[test]
    fn handle_hover_reports_change_only_when_target_or_selection_changes() {
        let mut s = UiState {
            view: ViewMode::Grid,
            ..Default::default()
        };
        let (w, h) = s.window_size();
        let gear = gear_btn_rect_for_size(w, h);

        // Moving inside empty background does not request redraw.
        assert!(!s.handle_hover(2, 2));
        assert!(!s.handle_hover(3, 3));

        // Entering the gear button requests redraw, moving within it does not, leaving does.
        assert!(s.handle_hover(gear.left + 4, gear.top + 4));
        assert!(!s.handle_hover(gear.left + 8, gear.top + 8));
        assert!(s.handle_hover(2, 2));
    }

    #[test]
    fn settings_everything_action_hit_test_and_command_for_all_four_states() {
        use std::path::PathBuf;

        let mut s = UiState::default();
        s.open_settings();
        let win_w = s.window_size().0;
        let btn = settings_everything_btn_rect_w(win_w);
        let cx = btn.left + btn.width() / 2;
        let cy = btn.top + btn.height() / 2;

        // Running: inert (green connected badge, no hover or click command).
        s.everything_status = EverythingStatus::Running;
        assert_eq!(s.hit_test_settings(cx, cy), None);
        assert_eq!(s.handle_click(cx, cy), UiCommand::None);
        assert!(!s.handle_hover(cx, cy));

        // Starting: disabled button ignores clicks and hover to prevent duplicate bootstrap.
        s.hover_pos = None;
        s.everything_status = EverythingStatus::Starting(PathBuf::from(r"C:\Everything.exe"));
        assert_eq!(s.hit_test_settings(cx, cy), None);
        assert_eq!(s.handle_click(cx, cy), UiCommand::None);
        assert!(!s.handle_hover(cx, cy));

        // StartFailed: interactive retry button emits EverythingAction.
        s.hover_pos = None;
        s.everything_status = EverythingStatus::StartFailed {
            path: PathBuf::from(r"C:\Everything.exe"),
            error: "timeout".into(),
        };
        assert_eq!(
            s.hit_test_settings(cx, cy),
            Some(SettingsHit::EverythingAction)
        );
        assert!(s.handle_hover(cx, cy));
        assert_eq!(s.handle_click(cx, cy), UiCommand::EverythingAction);

        // NotInstalled: interactive setup button emits EverythingAction (click & keyboard Enter).
        s.hover_pos = None;
        s.everything_status = EverythingStatus::NotInstalled;
        assert_eq!(
            s.hit_test_settings(cx, cy),
            Some(SettingsHit::EverythingAction)
        );
        assert!(s.handle_hover(cx, cy));
        assert_eq!(s.handle_click(cx, cy), UiCommand::EverythingAction);
        assert_eq!(s.settings_focus, Some(5));
        assert_eq!(s.handle_key(Key::Enter), UiCommand::EverythingAction);

        // Starting ignores keyboard Enter as well.
        s.everything_status = EverythingStatus::Starting(PathBuf::from(r"C:\Everything.exe"));
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
    }

    #[test]
    fn settings_update_action_hit_test_and_command_for_busy_vs_idle_states() {
        use crate::updater::{UpdateInfo, UpdateStatus};
        use std::path::PathBuf;

        let info = UpdateInfo {
            version: "2026.1224.000000".into(),
            html_url: "https://example.com/release".into(),
            installer_name: "rs-launcher-setup.exe".into(),
            installer_url: "https://example.com/setup.exe".into(),
            installer_sha256: Some("a".repeat(64)),
            notes: String::new(),
        };

        let mut s = UiState::default();
        s.open_settings();
        let win_w = s.window_size().0;
        let btn = settings_update_btn_rect_w(win_w);
        let cx = btn.left + btn.width() / 2;
        let cy = btn.top + btn.height() / 2;

        // Busy states block hover and click.
        for busy in [
            UpdateStatus::Checking,
            UpdateStatus::Downloading(info.clone()),
        ] {
            assert!(busy.is_busy());
            s.hover_pos = None;
            s.update_status = busy;
            assert_eq!(s.hit_test_settings(cx, cy), None);
            assert!(!s.handle_hover(cx, cy));
            assert_eq!(s.handle_click(cx, cy), UiCommand::None);
        }

        // Idle / actionable states accept hover and emit UpdateAction.
        for idle in [
            UpdateStatus::Idle,
            UpdateStatus::UpToDate,
            UpdateStatus::Available(info.clone()),
            UpdateStatus::Ready {
                info: info.clone(),
                installer_path: PathBuf::from(r"C:\Temp\setup.exe"),
            },
            UpdateStatus::Failed("network error".into()),
        ] {
            assert!(!idle.is_busy());
            s.hover_pos = None;
            s.update_status = idle;
            assert_eq!(s.hit_test_settings(cx, cy), Some(SettingsHit::UpdateAction));
            assert!(s.handle_hover(cx, cy));
            assert_eq!(s.handle_click(cx, cy), UiCommand::UpdateAction);
        }
    }

    fn mk_app(name: &str, target: &str) -> SearchResult {
        SearchResult {
            id: None,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::App,
            source: ResultSource::InstalledApp,
            score: 0,
            use_count: 0,
        }
    }

    #[test]
    fn settings_hotkey_capture_state_transitions_and_geometry() {
        use crate::model::{HOTKEY_MOD_ALT, HOTKEY_MOD_CONTROL, HOTKEY_MOD_SHIFT};
        use crate::ui_state::layout::{
            WIN_W, settings_hotkey_btn_rect_w, settings_hotkey_custom_btn_rect_w,
            settings_row_rect_w,
        };

        // Geometry: all 3 hotkey buttons stay inside row 0 without overlap.
        let row = settings_row_rect_w(0, WIN_W);
        let alt_r = settings_hotkey_btn_rect_w(HotkeyMode::AltSpace, WIN_W);
        let dc_r = settings_hotkey_btn_rect_w(HotkeyMode::DoubleCtrl, WIN_W);
        let custom_r = settings_hotkey_custom_btn_rect_w(WIN_W);
        assert!(alt_r.left > row.left + 160);
        assert!(alt_r.right < dc_r.left);
        assert!(dc_r.right < custom_r.left);
        assert!(custom_r.right <= row.right - 16);

        let mut s = UiState::default();
        s.open_settings();
        assert!(!s.hotkey_recording);

        // Clicking Custom enters recording and pauses active hotkey.
        assert_eq!(
            s.hit_test_settings(custom_r.left + 5, custom_r.top + 5),
            Some(SettingsHit::HotkeyCustom)
        );
        assert_eq!(
            s.handle_click(custom_r.left + 5, custom_r.top + 5),
            UiCommand::SetHotkeyRecording(true)
        );
        assert!(s.hotkey_recording);

        // Modifier-only key press keeps recording active.
        assert_eq!(
            s.handle_hotkey_capture(HOTKEY_MOD_CONTROL, 0x11),
            UiCommand::None
        );
        assert!(s.hotkey_recording);

        // Key press without any modifier is rejected and keeps recording active.
        assert_eq!(s.handle_hotkey_capture(0, b'K' as u32), UiCommand::None);
        assert!(s.hotkey_recording);
        assert_eq!(s.settings.hotkey, HotkeyMode::AltSpace);

        // Escape cancels recording without leaving Settings.
        assert_eq!(
            s.handle_hotkey_capture(0, 0x1B),
            UiCommand::SetHotkeyRecording(false)
        );
        assert!(!s.hotkey_recording);
        assert_eq!(s.view, ViewMode::Settings);

        // Re-enter recording and capture Ctrl+Shift+K.
        assert_eq!(
            s.handle_click(custom_r.left + 5, custom_r.top + 5),
            UiCommand::SetHotkeyRecording(true)
        );
        let cmd = s.handle_hotkey_capture(HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT, b'K' as u32);
        let expected = HotkeyMode::Custom {
            modifiers: HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
            vk: b'K' as u32,
        };
        assert!(!s.hotkey_recording);
        assert_eq!(s.settings.hotkey, expected);
        assert!(matches!(
            cmd,
            UiCommand::UpdateSettings { ref settings, .. } if settings.hotkey == expected
        ));

        // Capturing Alt+Space normalizes to HotkeyMode::AltSpace.
        assert_eq!(
            s.handle_click(custom_r.left + 5, custom_r.top + 5),
            UiCommand::SetHotkeyRecording(true)
        );
        let cmd2 = s.handle_hotkey_capture(HOTKEY_MOD_ALT, 0x20);
        assert!(!s.hotkey_recording);
        assert_eq!(s.settings.hotkey, HotkeyMode::AltSpace);
        assert!(matches!(
            cmd2,
            UiCommand::UpdateSettings { ref settings, .. } if settings.hotkey == HotkeyMode::AltSpace
        ));

        // Clicking Back while recording cancels recording and resumes hotkey.
        assert_eq!(
            s.handle_click(custom_r.left + 5, custom_r.top + 5),
            UiCommand::SetHotkeyRecording(true)
        );
        assert_eq!(
            s.handle_click(BACK_BTN_RECT.left + 5, BACK_BTN_RECT.top + 5),
            UiCommand::SetHotkeyRecording(false)
        );
        assert!(!s.hotkey_recording);
        assert_eq!(s.view, ViewMode::Grid);
    }

    #[test]
    fn add_software_inline_filter_navigation_pin_and_escape() {
        let mut s = UiState {
            installed_apps: (0..25)
                .map(|i| mk_app(&format!("Tool {i:02}"), &format!(r"C:\Apps\tool{i:02}.exe")))
                .chain([
                    mk_app("Visual Studio Code", r"C:\Apps\Code.exe"),
                    mk_app("Chrome Browser", r"C:\Apps\chrome.exe"),
                    mk_app("CodeBlocks", r"C:\Apps\codeblocks.exe"),
                ])
                .collect(),
            ..Default::default()
        };

        s.open_add_view(AddTab::Software);
        // Move selection and scroll down before typing a filter.
        s.handle_key(Key::End);
        assert!(s.add_sw_sel > 0);
        assert!(s.add_sw_scroll_row > 0);

        // Typing filters case-insensitively and resets selection & scroll.
        for c in "CODE".chars() {
            assert_eq!(s.handle_key(Key::Char(c)), UiCommand::None);
        }
        assert_eq!(s.add_sw_filter, "CODE");
        assert_eq!(s.add_sw_sel, 0);
        assert_eq!(s.add_sw_scroll_row, 0);
        let filtered: Vec<&str> = s
            .filtered_installed_apps()
            .into_iter()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(filtered, vec!["Visual Studio Code", "CodeBlocks"]);

        // Navigate filtered results and pin the second match via Enter.
        s.handle_key(Key::Right);
        assert_eq!(s.add_sw_sel, 1);
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::AddShortcut {
                name: "CodeBlocks".into(),
                target: r"C:\Apps\codeblocks.exe".into(),
                kind: ShortcutKind::App,
            }
        );

        // Typing into an empty-match filter still allows Backspace recovery.
        for c in "zzz".chars() {
            s.handle_key(Key::Char(c));
        }
        assert!(s.filtered_installed_apps().is_empty());
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        for _ in 0..3 {
            s.handle_key(Key::Backspace);
        }
        assert_eq!(s.add_sw_filter, "CODE");
        assert_eq!(s.filtered_installed_apps().len(), 2);

        // First Escape clears the active filter; second Escape returns to Grid.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Software));
        assert!(s.add_sw_filter.is_empty());
        assert_eq!(s.filtered_installed_apps().len(), 28);

        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);
    }

    #[test]
    fn add_software_layout_never_overlaps_filter_portable_btn_or_footer_at_min_size() {
        use crate::ui_state::layout::{
            FOOTER_H, SUB_HEADER_H, SUB_HEADER_Y, WIN_H, WIN_W, add_sw_filter_rect_w,
        };

        let mut s = UiState::default();
        s.settings.grid_cols = crate::model::MIN_GRID_COLS;
        s.settings.grid_rows = crate::model::MIN_GRID_ROWS;
        s.open_add_view(AddTab::Software);

        let (win_w, win_h) = s.window_size();
        assert_eq!((win_w, win_h), (WIN_W, WIN_H));

        let divider_y = SUB_HEADER_Y + SUB_HEADER_H + 6;
        let filter_r = add_sw_filter_rect_w(win_w);
        let vis_rows = s.add_sw_visible_rows();
        let first_cell = add_sw_cell_rect(0, 0);
        let last_cell = add_sw_cell_rect(vis_rows - 1, 0);
        let portable_btn = add_portable_btn_h(win_h);
        let footer_top = win_h - FOOTER_H;

        assert!(vis_rows >= 3);
        assert!(filter_r.top > divider_y);
        assert!(first_cell.top > filter_r.bottom);
        assert!(last_cell.bottom < portable_btn.top);
        assert!(portable_btn.bottom < footer_top);
    }

    #[test]
    fn add_view_keyboard_tab_switching_and_files_tab_navigation() {
        let mut s = UiState::default();
        s.open_add_view(AddTab::Software);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Software));
        assert!(!super::super::add_view_footer_hint(AddTab::Software, false).is_empty());
        assert!(!super::super::add_view_footer_hint(AddTab::Software, true).is_empty());
        assert!(!super::super::add_view_footer_hint(AddTab::Url, false).is_empty());
        assert!(!super::super::add_view_footer_hint(AddTab::Files, false).is_empty());

        // Tab in Software switches to Url.
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Url));

        // Tab in Url still switches between Title and Url fields; NextTab switches to Files.
        assert_eq!(s.url_focus, UrlField::Title);
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Url));
        assert_eq!(s.url_focus, UrlField::Url);

        assert_eq!(s.handle_key(Key::NextTab), UiCommand::None);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Files));
        assert_eq!(s.files_focus, FilesBtn::File);

        // Enter activates Pick File; Right moves focus to Pick Folder; Enter activates Pick Folder.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::OpenFilePicker);
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert_eq!(s.files_focus, FilesBtn::Folder);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::OpenFolderPicker);
        assert_eq!(s.handle_key(Key::Left), UiCommand::None);
        assert_eq!(s.files_focus, FilesBtn::File);

        // PrevTab cycles back to Url; Tab in Files cycles to Software.
        assert_eq!(s.handle_key(Key::PrevTab), UiCommand::None);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Url));
        s.open_add_view(AddTab::Files);
        assert_eq!(s.handle_key(Key::Tab), UiCommand::ScanInstalledApps);
        assert_eq!(s.view, ViewMode::AddView(AddTab::Software));
    }

    #[test]
    fn settings_keyboard_navigation_controls_all_rows() {
        let mut s = UiState::default();
        s.open_settings();
        // Opened via pointer: no row anchor and no focus ring, and row keys must not mutate a
        // row the user cannot see.
        assert_eq!(s.settings_focus, None);
        assert!(!s.settings_focus_visible);
        assert!(!s.settings_row_focused(0));
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert_eq!(s.settings.hotkey, HotkeyMode::AltSpace);

        // First ↓ engages keyboard mode on the first row and shows the ring.
        assert_eq!(s.handle_key(Key::Down), UiCommand::None);
        assert_eq!(s.settings_focus, Some(0));
        assert!(s.settings_focus_visible);
        assert!(s.settings_row_focused(0));

        // Row 0: Hotkey toggle
        let cmd = s.handle_key(Key::Right);
        assert_eq!(s.settings.hotkey, HotkeyMode::DoubleCtrl);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));

        // Row 1: Theme cycle forward & backward
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(1));
        assert!(s.settings_row_focused(1));
        assert!(!s.settings_row_focused(0));
        let cmd = s.handle_key(Key::Right);
        assert_eq!(s.settings.theme, ThemeMode::Dark);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        let cmd = s.handle_key(Key::Left);
        assert_eq!(s.settings.theme, ThemeMode::Light);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));

        // Row 2: Autostart toggle
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(2));
        let cmd = s.handle_key(Key::Enter);
        assert!(s.settings.autostart);
        assert!(matches!(
            cmd,
            UiCommand::UpdateSettings {
                prev_autostart: false,
                ..
            }
        ));

        // Row 3: Grid cols & rows steppers (Enter toggles axis)
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(3));
        let orig_cols = s.grid_cols();
        let orig_rows = s.grid_rows();
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.grid_cols(), orig_cols + 1);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.settings_grid_axis_rows);
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.grid_rows(), orig_rows + 1);

        // Row 4: Confirm system commands toggle
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(4));
        let before_confirm = s.settings.confirm_sys_commands;
        let cmd = s.handle_key(Key::Enter);
        assert_ne!(s.settings.confirm_sys_commands, before_confirm);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
        s.handle_key(Key::Enter);
        assert_eq!(s.settings.confirm_sys_commands, before_confirm);

        // Row 5: Everything action when offline, no-op when running
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(5));
        assert_eq!(s.handle_key(Key::Enter), UiCommand::EverythingAction);
        s.everything_status = EverythingStatus::Running;
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);

        // Row 6: Admin restart when not elevated, no-op when elevated
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(6));
        s.is_admin = false;
        assert_eq!(s.handle_key(Key::Enter), UiCommand::RestartAsAdmin);
        s.is_admin = true;
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);

        // Row 7: Update action when idle, no-op when busy
        s.handle_key(Key::Down);
        assert_eq!(s.settings_focus, Some(7));
        assert!(s.settings_row_focused(7));
        assert_eq!(s.handle_key(Key::Enter), UiCommand::UpdateAction);
        s.update_status = crate::updater::UpdateStatus::Checking;
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);

        // Home/End/Escape
        s.handle_key(Key::Home);
        assert_eq!(s.settings_focus, Some(0));
        s.handle_key(Key::End);
        assert_eq!(s.settings_focus, Some(SETTINGS_ROW_COUNT - 1));
        assert!(s.settings_row_focused(SETTINGS_ROW_COUNT - 1));
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);

        // Reopening resets to pointer mode (no anchor, no ring); ↑ selects the last row.
        s.open_settings();
        assert_eq!(s.settings_focus, None);
        assert!(!s.settings_focus_visible);
        assert_eq!(s.handle_key(Key::Up), UiCommand::None);
        assert_eq!(s.settings_focus, Some(SETTINGS_ROW_COUNT - 1));
        assert!(s.settings_row_focused(SETTINGS_ROW_COUNT - 1));
    }

    #[test]
    fn settings_pointer_clicks_anchor_correct_row_without_showing_keyboard_ring() {
        use crate::ui_state::layout::{
            Rect, WIN_W, settings_admin_btn_rect_w, settings_autostart_toggle_rect_w,
            settings_confirm_sys_toggle_rect_w, settings_everything_btn_rect_w,
            settings_grid_stepper_rects_w, settings_hotkey_btn_rect_w, settings_theme_btn_rect_w,
            settings_update_btn_rect_w, settings_web_engines_btn_rect_w,
        };

        let mut s = UiState::default();
        s.open_settings();
        assert_eq!(s.settings_focus, None);
        assert!(!s.settings_focus_visible);

        // Clicking the update row's 「检查更新」 button anchors row 7 (never the row above)
        // and does not show the keyboard focus ring.
        s.update_status = crate::updater::UpdateStatus::Idle;
        let upd_btn = settings_update_btn_rect_w(WIN_W);
        assert_eq!(
            s.hit_test_settings(upd_btn.left + 5, upd_btn.top + 5),
            Some(SettingsHit::UpdateAction)
        );
        assert_eq!(
            s.handle_click(upd_btn.left + 5, upd_btn.top + 5),
            UiCommand::UpdateAction
        );
        assert_eq!(s.settings_focus, Some(7));
        assert!(!s.settings_focus_visible);
        for row in 0..SETTINGS_ROW_COUNT {
            assert!(
                !s.settings_row_focused(row),
                "row {row} ring must stay hidden after a pointer click"
            );
        }

        // Arrow keys resume from the clicked row; only then does the ring appear.
        assert_eq!(s.handle_key(Key::Up), UiCommand::None);
        assert_eq!(s.settings_focus, Some(6));
        assert!(s.settings_row_focused(6));
        assert!(!s.settings_row_focused(5));

        // A row-targeted key on the pointer-anchored row reveals the ring there and acts on it.
        let theme_btn = settings_theme_btn_rect_w(ThemeMode::Dark, WIN_W);
        s.handle_click(theme_btn.left + 5, theme_btn.top + 5);
        assert_eq!(s.settings_focus, Some(1));
        assert!(!s.settings_focus_visible);
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert!(s.settings_row_focused(1));
        assert_eq!(s.settings.theme, ThemeMode::System);

        // Every clickable settings control anchors its own visual row (derived from layout
        // geometry, so it cannot drift when rows are inserted or reordered).
        let cases: [(Rect, usize); 8] = [
            (settings_hotkey_btn_rect_w(HotkeyMode::DoubleCtrl, WIN_W), 0),
            (settings_autostart_toggle_rect_w(WIN_W), 2),
            (settings_grid_stepper_rects_w(false, WIN_W).2, 3),
            (settings_confirm_sys_toggle_rect_w(WIN_W), 4),
            (settings_everything_btn_rect_w(WIN_W), 5),
            (settings_admin_btn_rect_w(WIN_W), 6),
            (settings_update_btn_rect_w(WIN_W), 7),
            (settings_web_engines_btn_rect_w(WIN_W), 8),
        ];
        for (rect, want_row) in cases {
            s.view = ViewMode::Settings;
            // Pin the grid to its minimum so `window_size()` stays `(WIN_W, WIN_H)` and every
            // WIN_W-based rect above matches what `hit_test_settings` sees.
            s.settings.grid_cols = crate::model::MIN_GRID_COLS;
            s.settings.grid_rows = crate::model::MIN_GRID_ROWS;
            s.is_admin = false;
            s.everything_status = EverythingStatus::NotInstalled;
            s.update_status = crate::updater::UpdateStatus::Idle;
            s.settings_focus_visible = true; // force-visible to prove clicks clear it
            let x = rect.left + 5;
            let y = rect.top + 5;
            assert!(s.hit_test_settings(x, y).is_some(), "control at {rect:?}");
            s.handle_click(x, y);
            assert_eq!(s.settings_focus, Some(want_row), "rect {rect:?}");
            assert!(!s.settings_focus_visible, "pointer click must hide ring");
            assert!(!s.settings_row_focused(want_row));
        }

        // Returning from the WebEngines sub-view after pointer interaction stays ring-free.
        s.view = ViewMode::WebEngines;
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
        assert_eq!(s.settings_focus, Some(8));
        assert!(!s.settings_focus_visible);
    }

    #[test]
    fn edit_shortcut_form_validation_keyboard_editing_and_submission() {
        let mut s = UiState::default();
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2;
        let sc1 = crate::model::Shortcut {
            id: 10,
            name: "GitHub".into(),
            target: "https://github.com".into(),
            kind: ShortcutKind::Url,
            icon_path: Some(r"C:\icons\gh.ico".into()),
            sort_order: 0,
            grid_col: Some(2),
            grid_row: Some(1),
            use_count: 15,
            last_used: Some(1000),
            created_at: 500,
        };
        let sc2 = crate::model::Shortcut {
            id: 20,
            name: "Docs".into(),
            target: "https://docs.rs".into(),
            kind: ShortcutKind::Url,
            icon_path: None,
            sort_order: 1,
            grid_col: Some(3),
            grid_row: Some(1),
            use_count: 3,
            last_used: None,
            created_at: 501,
        };
        s.set_shortcuts(vec![sc1.clone(), sc2]);

        s.open_edit_shortcut(&sc1);
        assert_eq!(s.view, ViewMode::EditShortcut);
        assert_eq!(s.window_size(), (super::super::WIN_W, super::super::WIN_H));
        assert_eq!(s.edit_name, "GitHub");
        assert_eq!(s.edit_target, "https://github.com");

        // Empty name is rejected inline.
        for _ in 0..6 {
            s.handle_key(Key::Backspace);
        }
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.edit_error.is_some());

        // Type new name, switch to target, test empty & duplicate target errors.
        for c in "GH".chars() {
            s.handle_key(Key::Char(c));
        }
        assert!(s.edit_error.is_none());
        s.handle_key(Key::Tab);
        assert_eq!(s.edit_focus, EditField::Target);

        s.edit_target.clear();
        s.edit_target_edit = super::super::TextEdit::new();
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.edit_error.is_some());

        // Duplicate target belonging to sc2 is rejected inline.
        s.edit_target = "https://docs.rs".into();
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.edit_error.is_some());

        // Valid updated URL emits UiCommand::UpdateShortcut preserving id and icon_path.
        s.edit_target = "github.com/ID-VerNe/rs-launcher".into();
        let cmd = s.handle_key(Key::Enter);
        assert_eq!(
            cmd,
            UiCommand::UpdateShortcut {
                id: 10,
                name: "GH".into(),
                target: "https://github.com/ID-VerNe/rs-launcher".into(),
                kind: ShortcutKind::Url,
                icon_path: Some(r"C:\icons\gh.ico".into()),
            }
        );

        // Escape cancels and returns to Grid.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Grid);
    }

    #[test]
    fn destructive_sys_command_requires_two_enters_and_cancels_on_escape_edit_and_selection() {
        let mut s = UiState::default();
        assert!(s.settings.confirm_sys_commands);
        s.view = ViewMode::SearchList;
        s.query = "shutdown".into();
        s.query_edit.cursor = s.query.chars().count();
        s.set_results(vec![
            SearchResult {
                id: None,
                name: "关机".into(),
                target: "sys:shutdown".into(),
                kind: ShortcutKind::App,
                source: ResultSource::InstalledApp,
                score: 1100,
                use_count: 0,
            },
            SearchResult {
                id: None,
                name: "锁屏".into(),
                target: "sys:lock".into(),
                kind: ShortcutKind::App,
                source: ResultSource::InstalledApp,
                score: 900,
                use_count: 0,
            },
        ]);

        // First Enter arms confirmation instead of launching.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert_eq!(s.pending_confirm_target.as_deref(), Some("sys:shutdown"));

        // Escape cancels confirmation while staying in SearchList.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.pending_confirm_target, None);
        assert_eq!(s.view, ViewMode::SearchList);

        // Re-arm and cancel via selection movement (Down).
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.is_selected_confirming());
        assert_eq!(s.handle_key(Key::Down), UiCommand::None);
        assert_eq!(s.list_sel, 1);
        assert_eq!(s.pending_confirm_target, None);

        // Non-destructive command (`sys:lock`) launches immediately on first Enter.
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::Launch {
                target: "sys:lock".into(),
                kind: ShortcutKind::App,
                shortcut_id: None,
            }
        );

        // Move back to `sys:shutdown`, arm, and cancel via query edit.
        s.handle_key(Key::Up);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.is_selected_confirming());
        assert!(matches!(
            s.handle_key(Key::Char('!')),
            UiCommand::QueryChanged(_)
        ));
        assert_eq!(s.pending_confirm_target, None);

        // Arm and confirm with second Enter -> launches `sys:shutdown`.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.is_selected_confirming());
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::Launch {
                target: "sys:shutdown".into(),
                kind: ShortcutKind::App,
                shortcut_id: None,
            }
        );
        assert_eq!(s.pending_confirm_target, None);
    }

    #[test]
    fn disabling_confirm_toggle_in_settings_launches_destructive_command_on_first_enter() {
        let mut s = UiState::default();
        s.open_settings();
        let tg = settings_confirm_sys_toggle_rect_w(s.window_size().0);
        assert_eq!(
            s.hit_test_settings(tg.left + 4, tg.top + 4),
            Some(SettingsHit::ConfirmSysCommandsToggle)
        );
        let cmd = s.handle_click(tg.left + 4, tg.top + 4);
        assert!(!s.settings.confirm_sys_commands);
        assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));

        // All 9 settings rows stay cleanly above the footer at default WIN_H.
        let last_row =
            crate::ui_state::layout::settings_row_rect_w(8, crate::ui_state::layout::WIN_W);
        assert!(
            last_row.bottom <= crate::ui_state::layout::WIN_H - crate::ui_state::layout::FOOTER_H
        );

        s.view = ViewMode::SearchList;
        s.set_results(vec![SearchResult {
            id: None,
            name: "重启".into(),
            target: "sys:restart".into(),
            kind: ShortcutKind::App,
            source: ResultSource::InstalledApp,
            score: 1100,
            use_count: 0,
        }]);
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::Launch {
                target: "sys:restart".into(),
                kind: ShortcutKind::App,
                shortcut_id: None,
            }
        );
    }

    #[test]
    fn settings_opens_web_engines_row_and_preserves_min_window_size() {
        let mut s = UiState::default();
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2;
        s.open_settings();
        assert_eq!(s.settings_scroll, 0);
        assert_eq!(
            s.window_size(),
            (crate::ui_state::WIN_W, crate::ui_state::WIN_H)
        );
        // Minimum window height fits 9 visible rows; additional rows scroll into view.
        assert_eq!(s.settings_visible_rows(), 9);

        let (win_w, _) = s.window_size();
        let btn = settings_web_engines_btn_rect_w(win_w);
        assert_eq!(
            s.hit_test_settings(btn.left + 5, btn.top + 5),
            Some(SettingsHit::OpenWebEngines)
        );

        let cmd = s.handle_click(btn.left + 5, btn.top + 5);
        assert_eq!(cmd, UiCommand::None);
        assert_eq!(s.view, ViewMode::WebEngines);
        // Preserves minimum subview window size on small 4x2 grid.
        assert_eq!(
            s.window_size(),
            (crate::ui_state::WIN_W, crate::ui_state::WIN_H)
        );

        // Escape returns to Settings.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
    }

    #[test]
    fn web_engines_list_navigation_actions_and_default_guards() {
        let mut s = UiState::default();
        s.open_web_engines();
        assert_eq!(s.web_engine_sel, 0);
        assert!(s.web_engines[0].is_default);

        // Default engine cannot be set as default again, disabled, deleted, or moved up.
        assert!(!s.web_engine_action_enabled(WebEngineAction::SetDefault));
        assert!(!s.web_engine_action_enabled(WebEngineAction::ToggleEnabled));
        assert!(!s.web_engine_action_enabled(WebEngineAction::Delete));
        assert!(!s.web_engine_action_enabled(WebEngineAction::MoveUp));
        assert!(s.web_engine_action_enabled(WebEngineAction::MoveDown));
        assert!(s.web_engine_action_enabled(WebEngineAction::Edit));

        // Move down to Google (`gg`, index 1).
        s.handle_key(Key::Down);
        assert_eq!(s.web_engine_sel, 1);
        assert!(s.web_engine_action_enabled(WebEngineAction::SetDefault));
        assert!(s.web_engine_action_enabled(WebEngineAction::ToggleEnabled));
        assert!(s.web_engine_action_enabled(WebEngineAction::Delete));
        assert!(s.web_engine_action_enabled(WebEngineAction::MoveUp));

        let (win_w, win_h) = s.window_size();

        // Click "Set Default".
        let def_btn = web_engine_action_btn_rect_w(WebEngineAction::SetDefault, win_w, win_h);
        assert_eq!(
            s.handle_click(def_btn.left + 4, def_btn.top + 4),
            UiCommand::SetDefaultWebEngine(s.web_engines[1].id)
        );

        // Click per-row toggle on index 1.
        let toggle_r = web_engine_row_toggle_rect_w(1, win_w);
        assert_eq!(
            s.handle_click(toggle_r.left + 4, toggle_r.top + 4),
            UiCommand::ToggleWebEngineEnabled {
                id: s.web_engines[1].id,
                enabled: false,
            }
        );

        // Click "Move Up" emits ReorderWebEngines with indices 0 and 1 swapped.
        let expected_ids = vec![
            s.web_engines[1].id,
            s.web_engines[0].id,
            s.web_engines[2].id,
            s.web_engines[3].id,
            s.web_engines[4].id,
        ];
        let up_btn = web_engine_action_btn_rect_w(WebEngineAction::MoveUp, win_w, win_h);
        assert_eq!(
            s.handle_click(up_btn.left + 4, up_btn.top + 4),
            UiCommand::ReorderWebEngines(expected_ids)
        );
        assert_eq!(s.web_engine_sel, 0);

        // Select index 2 and click Delete: first click arms confirmation, second emits Delete.
        s.web_engine_sel = 2;
        let del_btn = web_engine_action_btn_rect_w(WebEngineAction::Delete, win_w, win_h);
        assert_eq!(
            s.handle_click(del_btn.left + 4, del_btn.top + 4),
            UiCommand::None
        );
        assert_eq!(
            s.pending_web_engine_confirm,
            Some(WebEngineConfirm::Delete(s.web_engines[2].id))
        );
        assert!(s.is_selected_web_engine_confirming_delete());
        assert_eq!(
            s.handle_click(del_btn.left + 4, del_btn.top + 4),
            UiCommand::DeleteWebEngine(s.web_engines[2].id)
        );
        assert_eq!(s.pending_web_engine_confirm, None);

        // Click Reset to Defaults: first click arms confirmation, second emits Reset.
        let reset_btn = web_engine_reset_btn_rect_w(win_w);
        let add_btn = web_engine_add_btn_rect_w(win_w);
        assert!(
            add_btn.left - reset_btn.right >= 20,
            "Reset and Add buttons must have wide separation"
        );
        assert_eq!(
            s.handle_click(reset_btn.left + 4, reset_btn.top + 4),
            UiCommand::None
        );
        assert_eq!(s.pending_web_engine_confirm, Some(WebEngineConfirm::Reset));
        assert!(s.is_confirming_web_engine_reset());
        assert_eq!(
            s.handle_click(reset_btn.left + 4, reset_btn.top + 4),
            UiCommand::ResetWebEngines
        );
        assert_eq!(s.pending_web_engine_confirm, None);
    }

    #[test]
    fn web_engines_destructive_confirmations_cancel_on_escape_row_change_and_other_actions() {
        let mut s = UiState::default();
        s.open_web_engines();

        // Default engine (index 0) cannot be deleted or disabled and must never arm confirmation.
        assert_eq!(s.handle_key(Key::Delete), UiCommand::None);
        assert_eq!(s.pending_web_engine_confirm, None);
        assert_eq!(
            s.web_engine_error.as_deref(),
            Some("不能删除当前默认搜索引擎")
        );
        assert_eq!(s.handle_key(Key::Char(' ')), UiCommand::None);
        assert_eq!(s.pending_web_engine_confirm, None);
        assert_eq!(
            s.web_engine_error.as_deref(),
            Some("不能停用当前默认搜索引擎")
        );

        // Move to index 1, arm Delete via Key::Delete, and cancel with Escape without leaving view.
        s.handle_key(Key::Down);
        assert_eq!(s.web_engine_sel, 1);
        let id1 = s.web_engines[1].id;
        assert_eq!(s.handle_key(Key::Delete), UiCommand::None);
        assert_eq!(
            s.pending_web_engine_confirm,
            Some(WebEngineConfirm::Delete(id1))
        );
        assert!(web_engine_footer_hint(&s).contains("确认删除"));
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.pending_web_engine_confirm, None);
        assert_eq!(s.view, ViewMode::WebEngines);

        // Second Escape with no confirmation pending leaves WebEngines to Settings.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);

        // Reopen (preserves previous selection at index 1), arm Delete, then cancel by moving selection.
        s.open_web_engines();
        assert_eq!(s.web_engine_sel, 1);
        assert_eq!(s.handle_key(Key::Delete), UiCommand::None);
        assert!(s.pending_web_engine_confirm.is_some());
        assert_eq!(s.handle_key(Key::Down), UiCommand::None);
        assert_eq!(s.web_engine_sel, 2);
        assert_eq!(s.pending_web_engine_confirm, None);

        // Arm Delete on index 2 and confirm with Enter.
        let id2 = s.web_engines[2].id;
        assert_eq!(s.handle_key(Key::Delete), UiCommand::None);
        assert_eq!(
            s.pending_web_engine_confirm,
            Some(WebEngineConfirm::Delete(id2))
        );
        assert_eq!(s.handle_key(Key::Enter), UiCommand::DeleteWebEngine(id2));
        assert_eq!(s.pending_web_engine_confirm, None);
        assert!(s.web_engine_form.is_none());

        // Arm Reset via Ctrl+R, verify footer prompt, then cancel by opening Add form via Ctrl+N.
        assert_eq!(s.handle_key(Key::WebEngineReset), UiCommand::None);
        assert_eq!(s.pending_web_engine_confirm, Some(WebEngineConfirm::Reset));
        assert!(web_engine_footer_hint(&s).contains("确认恢复默认"));
        assert_eq!(s.handle_key(Key::WebEngineAdd), UiCommand::None);
        assert_eq!(s.pending_web_engine_confirm, None);
        assert!(s.web_engine_form.is_some());

        // Close form, arm Reset via Ctrl+R, and confirm with Enter.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert!(s.web_engine_form.is_none());
        assert_eq!(s.handle_key(Key::WebEngineReset), UiCommand::None);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::ResetWebEngines);
        assert_eq!(s.pending_web_engine_confirm, None);

        // Arm Reset via Ctrl+R and confirm with second Ctrl+R.
        assert_eq!(s.handle_key(Key::WebEngineReset), UiCommand::None);
        assert_eq!(
            s.handle_key(Key::WebEngineReset),
            UiCommand::ResetWebEngines
        );
        assert_eq!(s.pending_web_engine_confirm, None);
    }

    #[test]
    fn web_engines_keyboard_shortcuts_cover_all_actions_and_bounds() {
        let mut s = UiState::default();
        s.open_web_engines();

        // Default footer hint lists modifier-gated keyboard shortcuts.
        let hint = web_engine_footer_hint(&s);
        assert!(hint.contains("Ctrl+N 添加"));
        assert!(hint.contains("Space 启停"));
        assert!(hint.contains("Ctrl+D 默认"));
        assert!(hint.contains("Del 删除"));
        assert!(hint.contains("Ctrl+R 重置"));

        // Unguarded single-character shortcuts must be no-ops (WCAG 2.2 SC 2.1.4).
        for ch in ['n', 'N', '+', 'd', 'D', 'r', 'R'] {
            assert_eq!(s.handle_key(Key::Char(ch)), UiCommand::None);
            assert!(s.web_engine_form.is_none());
            assert_eq!(s.pending_web_engine_confirm, None);
        }

        // MoveUp at index 0 is a no-op; MoveDown at last index is a no-op.
        assert_eq!(s.web_engine_sel, 0);
        assert_eq!(s.handle_key(Key::MoveUp), UiCommand::None);
        s.handle_key(Key::End);
        assert_eq!(s.web_engine_sel, s.web_engines.len() - 1);
        assert_eq!(s.handle_key(Key::MoveDown), UiCommand::None);

        // Ctrl+N opens add form, Escape closes it.
        assert_eq!(s.handle_key(Key::WebEngineAdd), UiCommand::None);
        assert!(s.web_engine_form.is_some());
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert!(s.web_engine_form.is_none());

        // Select index 1: Space toggles enabled, Ctrl+D sets default, MoveUp/MoveDown reorder.
        s.handle_key(Key::Home);
        s.handle_key(Key::Down);
        let id1 = s.web_engines[1].id;
        assert_eq!(
            s.handle_key(Key::Char(' ')),
            UiCommand::ToggleWebEngineEnabled {
                id: id1,
                enabled: false,
            }
        );
        assert_eq!(
            s.handle_key(Key::WebEngineSetDefault),
            UiCommand::SetDefaultWebEngine(id1)
        );
        let expected_up = vec![
            s.web_engines[1].id,
            s.web_engines[0].id,
            s.web_engines[2].id,
            s.web_engines[3].id,
            s.web_engines[4].id,
        ];
        assert_eq!(
            s.handle_key(Key::MoveUp),
            UiCommand::ReorderWebEngines(expected_up)
        );
        assert_eq!(s.web_engine_sel, 0);
        let expected_down = vec![
            s.web_engines[1].id,
            s.web_engines[0].id,
            s.web_engines[2].id,
            s.web_engines[3].id,
            s.web_engines[4].id,
        ];
        assert_eq!(
            s.handle_key(Key::MoveDown),
            UiCommand::ReorderWebEngines(expected_down)
        );
        assert_eq!(s.web_engine_sel, 1);

        // Enter with no confirmation pending opens edit form for selected row.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert_eq!(
            s.web_engine_form.as_ref().and_then(|f| f.editing_id),
            Some(s.web_engines[1].id)
        );
    }

    #[test]
    fn web_engines_form_validates_inline_and_submits_custom_engine() {
        let mut s = UiState::default();
        s.open_web_engines();
        let (win_w, _) = s.window_size();

        // Click "+ Add" opens empty form.
        let add_btn = web_engine_add_btn_rect_w(win_w);
        assert_eq!(
            s.handle_click(add_btn.left + 4, add_btn.top + 4),
            UiCommand::None
        );
        assert!(s.web_engine_form.is_some());

        // Submitting empty form sets inline validation error without closing form.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.web_engine_form.as_ref().unwrap().error.is_some());

        // Type label "Stack Overflow".
        for c in "Stack Overflow".chars() {
            s.handle_key(Key::Char(c));
        }
        assert!(s.web_engine_form.as_ref().unwrap().error.is_none());

        // Tab to keyword and enter duplicate "gh" -> inline error.
        s.handle_key(Key::Tab);
        for c in "gh".chars() {
            s.handle_key(Key::Char(c));
        }
        s.handle_key(Key::Tab);
        for c in "https://stackoverflow.com/search?q={q}".chars() {
            s.handle_key(Key::Char(c));
        }
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(
            s.web_engine_form
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("已存在")
        );

        // Fix keyword to "so", test invalid URL scheme first.
        if let Some(form) = &mut s.web_engine_form {
            form.keyword = "so".into();
            form.url_template = "cmd:calc".into();
        }
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(
            s.web_engine_form
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("http://")
        );

        // Fix URL template -> valid submission with auto-derived home_url.
        if let Some(form) = &mut s.web_engine_form {
            form.url_template = "https://stackoverflow.com/search?q={q}".into();
        }
        let cmd = s.handle_key(Key::Enter);
        assert_eq!(
            cmd,
            UiCommand::SaveWebEngine {
                id: None,
                keyword: "so".into(),
                label: "Stack Overflow".into(),
                url_template: "https://stackoverflow.com/search?q={q}".into(),
                home_url: "https://stackoverflow.com/".into(),
            }
        );
        assert!(s.web_engine_form.is_none());
    }

    #[test]
    fn settings_web_search_row_cycles_default_via_sqlite_single_source_without_overlap() {
        let mut db = crate::db::Database::open_in_memory().unwrap();
        let mut s = UiState::default();
        s.set_web_engines(db.list_web_engines().unwrap());
        s.open_settings();
        let (win_w, _) = s.window_size();
        let row = settings_row_rect_w(8, win_w);
        let def_btn = settings_web_engine_default_btn_rect_w(win_w);
        let manage_btn = settings_web_engines_btn_rect_w(win_w);

        // Two buttons sit cleanly left-to-right with ample room for title/subtitle at WIN_W.
        assert!(def_btn.left - (row.left + 16) >= 430);
        assert_eq!(def_btn.right + 8, manage_btn.left);
        assert!(manage_btn.right <= row.right - 16);

        assert_eq!(
            s.hit_test_settings(def_btn.left + 4, def_btn.top + 4),
            Some(SettingsHit::CycleDefaultWebEngine)
        );
        assert_eq!(
            s.hit_test_settings(manage_btn.left + 4, manage_btn.top + 4),
            Some(SettingsHit::OpenWebEngines)
        );

        let gg_id = s.web_engines[1].id;
        let bd_id = s.web_engines[2].id;

        // Clicking default selector anchors row 8 without showing the ring and emits
        // SetDefaultWebEngine with the real SQLite id.
        assert_eq!(
            s.handle_click(def_btn.left + 4, def_btn.top + 4),
            UiCommand::SetDefaultWebEngine(gg_id)
        );
        assert_eq!(s.settings_focus, Some(8));
        assert!(!s.settings_focus_visible);

        // Applying via SQLite updates the single source of truth for search & UI.
        db.set_default_web_engine(gg_id).unwrap();
        s.set_web_engines(db.list_web_engines().unwrap());
        let bare = crate::search::parse_web_search_with_engines("? rust", &s.web_engines).unwrap();
        assert_eq!(bare.label, "Google");
        assert_eq!(bare.url, "https://www.google.com/search?q=rust");

        // Keyboard Right/Left on row 8 reveals the ring and cycles forward/backward using DB ids.
        assert_eq!(
            s.handle_key(Key::Right),
            UiCommand::SetDefaultWebEngine(bd_id)
        );
        assert!(s.settings_row_focused(8));
        db.set_default_web_engine(bd_id).unwrap();
        s.set_web_engines(db.list_web_engines().unwrap());

        assert_eq!(
            s.handle_key(Key::Left),
            UiCommand::SetDefaultWebEngine(gg_id)
        );

        // Reordering/resetting in SQLite stays in sync with Settings cycling.
        let reset = db.reset_web_engines_to_defaults().unwrap();
        s.set_web_engines(reset);
        let next_after_reset = s.web_engines[1].id;
        assert_eq!(
            s.handle_key(Key::Right),
            UiCommand::SetDefaultWebEngine(next_after_reset)
        );

        // When only one engine is enabled, clicking/cycling is disabled and returns None.
        let mut single = s.web_engines.clone();
        for eng in single.iter_mut().skip(1) {
            eng.enabled = false;
        }
        s.set_web_engines(single);
        assert_eq!(s.hit_test_settings(def_btn.left + 4, def_btn.top + 4), None);
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
    }

    #[test]
    fn settings_command_shell_and_keep_open_rows_hit_test_click_scroll_and_keyboard() {
        let mut s = UiState::default();
        s.open_settings();
        let (win_w, _) = s.window_size();

        // Geometry sanity: row 9 buttons sit cleanly left-to-right without overlap.
        let row9 = settings_row_rect_w(9, win_w);
        let cmd_btn = settings_command_shell_btn_rect_w(CommandShell::Cmd, win_w);
        let ps_btn = settings_command_shell_btn_rect_w(CommandShell::PowerShell, win_w);
        let wt_btn = settings_command_shell_btn_rect_w(CommandShell::WindowsTerminal, win_w);
        assert!(cmd_btn.left - (row9.left + 16) >= 320);
        assert_eq!(cmd_btn.right + 8, ps_btn.left);
        assert_eq!(ps_btn.right + 8, wt_btn.left);
        assert!(wt_btn.right <= row9.right - 16);

        // At default scroll=0 (9 visible rows), rows 9 and 10 are scrolled out of view.
        assert_eq!(s.settings_scroll, 0);
        assert_eq!(s.hit_test_settings(cmd_btn.left + 4, cmd_btn.top + 4), None);

        // Scroll down by 2 rows so rows 9 and 10 are visible.
        s.scroll(2);
        assert_eq!(s.settings_scroll, 2);
        let dy = -(s.settings_scroll as i32) * (SETTINGS_ROW_H + SETTINGS_ROW_GAP);

        for (shell, raw_rect) in [
            (CommandShell::PowerShell, ps_btn),
            (CommandShell::WindowsTerminal, wt_btn),
            (CommandShell::Cmd, cmd_btn),
        ] {
            let r = offset_rect_y(raw_rect, dy);
            assert_eq!(
                s.hit_test_settings(r.left + 4, r.top + 4),
                Some(SettingsHit::CommandShell(shell))
            );
            let cmd = s.handle_click(r.left + 4, r.top + 4);
            assert!(matches!(cmd, UiCommand::UpdateSettings { .. }));
            assert_eq!(s.settings.command_shell, shell);
            assert_eq!(s.settings_focus, Some(9));
            assert!(!s.settings_focus_visible);
        }

        // Row 10 toggle click flips keep_cmd_shell_open (default true -> false -> true).
        let keep_tg = offset_rect_y(settings_keep_cmd_shell_open_toggle_rect_w(win_w), dy);
        assert_eq!(
            s.hit_test_settings(keep_tg.left + 4, keep_tg.top + 4),
            Some(SettingsHit::KeepCmdShellOpenToggle)
        );
        assert!(s.settings.keep_cmd_shell_open);
        assert!(matches!(
            s.handle_click(keep_tg.left + 4, keep_tg.top + 4),
            UiCommand::UpdateSettings { .. }
        ));
        assert!(!s.settings.keep_cmd_shell_open);
        assert_eq!(s.settings_focus, Some(10));
        assert!(!s.settings_focus_visible);

        // Keyboard navigation: End jumps to last row (row 11) and scrolls into view;
        // Up lands on row 10 where Left/Right/Enter toggle keep_cmd_shell_open.
        s.open_settings();
        assert_eq!(s.settings_scroll, 0);
        assert_eq!(s.handle_key(Key::End), UiCommand::None);
        assert_eq!(s.settings_focus, Some(SETTINGS_ROW_COUNT - 1));
        assert!(s.settings_row_focused(SETTINGS_ROW_COUNT - 1));
        assert_eq!(s.settings_scroll, 3);

        assert_eq!(s.handle_key(Key::Up), UiCommand::None);
        assert_eq!(s.settings_focus, Some(10));
        assert!(s.settings_row_focused(10));

        assert!(matches!(
            s.handle_key(Key::Enter),
            UiCommand::UpdateSettings { .. }
        ));
        assert!(s.settings.keep_cmd_shell_open);
        assert!(matches!(
            s.handle_key(Key::Left),
            UiCommand::UpdateSettings { .. }
        ));
        assert!(!s.settings.keep_cmd_shell_open);
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert!(s.settings.keep_cmd_shell_open);

        // Up moves to row 9; Right/Enter cycle forward, Left cycles backward.
        assert_eq!(s.handle_key(Key::Up), UiCommand::None);
        assert_eq!(s.settings_focus, Some(9));
        assert!(s.settings_row_focused(9));
        assert_eq!(s.settings.command_shell, CommandShell::Cmd);

        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.settings.command_shell, CommandShell::PowerShell);
        assert!(matches!(
            s.handle_key(Key::Enter),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.settings.command_shell, CommandShell::WindowsTerminal);
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.settings.command_shell, CommandShell::Cmd);
        assert!(matches!(
            s.handle_key(Key::Left),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.settings.command_shell, CommandShell::WindowsTerminal);
    }

    #[test]
    fn settings_row_11_opens_app_sources_and_subview_navigation_works() {
        use crate::model::AppScanSource;

        let mut s = UiState::default();
        s.set_app_scan_sources(vec![
            AppScanSource {
                id: 10,
                path: r"D:\Portable".into(),
                enabled: true,
                sort_order: 0,
            },
            AppScanSource {
                id: 11,
                path: r"D:\Scoop\shims".into(),
                enabled: false,
                sort_order: 1,
            },
        ]);

        // Open Settings and jump to row 11 via End, then press Enter to open AppSources.
        s.open_settings();
        assert_eq!(s.handle_key(Key::End), UiCommand::None);
        assert_eq!(s.settings_focus, Some(11));
        assert_eq!(s.settings_scroll, 3);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert_eq!(s.view, ViewMode::AppSources);
        assert_eq!(s.app_source_row_count(), 6);
        assert_eq!(s.app_source_sel, 0);

        // Built-in row 0 (Start Menu): Space/Enter toggles built-in, Delete is inert.
        assert!(!s.app_source_action_enabled(AppSourceAction::Remove));
        assert_eq!(s.handle_key(Key::Delete), UiCommand::None);
        assert_eq!(
            s.handle_key(Key::Char(' ')),
            UiCommand::ToggleBuiltinAppSource(BuiltinAppSource::StartMenu)
        );

        // Navigate down to row 3 (PATH) and toggle via Enter.
        s.handle_key(Key::Down);
        s.handle_key(Key::Down);
        s.handle_key(Key::Down);
        assert_eq!(s.app_source_sel, 3);
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::ToggleBuiltinAppSource(BuiltinAppSource::PathEnv)
        );

        // Navigate to custom folder row 4 (id=10, enabled=true): toggle & remove work.
        s.handle_key(Key::Down);
        assert_eq!(s.app_source_sel, 4);
        assert!(s.app_source_action_enabled(AppSourceAction::Remove));
        assert_eq!(
            s.handle_key(Key::Char(' ')),
            UiCommand::ToggleAppScanSource {
                id: 10,
                enabled: false,
            }
        );
        assert_eq!(
            s.handle_key(Key::Delete),
            UiCommand::RemoveAppScanSource(10)
        );

        // End jumps to last custom folder (row 5, id=11, enabled=false).
        s.handle_key(Key::End);
        assert_eq!(s.app_source_sel, 5);
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::ToggleAppScanSource {
                id: 11,
                enabled: true,
            }
        );

        // Bare single-character shortcuts are inert (WCAG 2.2 SC 2.1.4).
        for ch in ['a', 'A', 'n', 'N', '+', 'r', 'R'] {
            assert_eq!(s.handle_key(Key::Char(ch)), UiCommand::None);
        }

        // Modifier-gated shortcuts for Add (Ctrl+N) and Rescan (Ctrl+R).
        assert_eq!(
            s.handle_key(Key::AppSourcesAdd),
            UiCommand::PickAppScanSourceFolder
        );
        assert_eq!(
            s.handle_key(Key::AppSourcesRescan),
            UiCommand::ScanInstalledApps
        );
        s.installed_apps_loading = true;
        assert_eq!(s.handle_key(Key::AppSourcesRescan), UiCommand::None);
        s.installed_apps_loading = false;

        // Mouse click on Add, Rescan, RowToggle, Remove, and Back.
        let (win_w, win_h) = s.window_size();
        let add_r = app_sources_add_btn_rect_w(win_w);
        assert_eq!(
            s.handle_click(add_r.left + 4, add_r.top + 4),
            UiCommand::PickAppScanSourceFolder
        );
        let rescan_r = app_sources_rescan_btn_rect_w(win_w);
        assert_eq!(
            s.handle_click(rescan_r.left + 4, rescan_r.top + 4),
            UiCommand::ScanInstalledApps
        );
        let rm_r = app_source_action_btn_rect_w(AppSourceAction::Remove, win_w, win_h);
        assert_eq!(
            s.handle_click(rm_r.left + 4, rm_r.top + 4),
            UiCommand::RemoveAppScanSource(11)
        );
        // Back returns to Settings.
        assert_eq!(
            s.handle_click(BACK_BTN_RECT.left + 4, BACK_BTN_RECT.top + 4),
            UiCommand::None
        );
        assert_eq!(s.view, ViewMode::Settings);

        // Clicking Settings row 11 manage button re-opens AppSources.
        let dy = -(s.settings_scroll as i32) * (SETTINGS_ROW_H + SETTINGS_ROW_GAP);
        let btn = offset_rect_y(settings_app_sources_btn_rect_w(win_w), dy);
        assert_eq!(
            s.hit_test_settings(btn.left + 4, btn.top + 4),
            Some(SettingsHit::OpenAppSources)
        );
        assert_eq!(s.handle_click(btn.left + 4, btn.top + 4), UiCommand::None);
        assert_eq!(s.view, ViewMode::AppSources);

        // Esc also returns to Settings.
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
    }

    fn mk_a11y_state() -> UiState {
        let mut s = UiState::default();
        s.set_shortcuts(vec![
            crate::model::Shortcut {
                id: 1,
                name: "App A".into(),
                target: r"C:\Apps\a.exe".into(),
                kind: ShortcutKind::App,
                icon_path: None,
                sort_order: 0,
                grid_col: Some(0),
                grid_row: Some(0),
                use_count: 0,
                last_used: None,
                created_at: 0,
            },
            crate::model::Shortcut {
                id: 2,
                name: "App B".into(),
                target: r"C:\Apps\b.exe".into(),
                kind: ShortcutKind::App,
                icon_path: None,
                sort_order: 1,
                grid_col: Some(1),
                grid_row: Some(0),
                use_count: 0,
                last_used: None,
                created_at: 0,
            },
        ]);
        s
    }

    #[test]
    fn focus_visible_sets_on_keyboard_and_clears_on_pointer_click() {
        let mut s = mk_a11y_state();
        assert!(!s.keyboard_focus_visible);

        // Keyboard navigation reveals focus-visible rings.
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert!(s.keyboard_focus_visible);
        assert!(s.is_grid_shortcut_focused(1));

        // Pointer click clears keyboard_focus_visible.
        let (win_w, win_h) = s.window_size();
        let gear = gear_btn_rect_for_size(win_w, win_h);
        let _ = s.handle_click((gear.left + gear.right) / 2, (gear.top + gear.bottom) / 2);
        assert_eq!(s.view, ViewMode::Settings);
        assert!(!s.keyboard_focus_visible);
    }

    #[test]
    fn grid_f6_cycles_tiles_gear_and_optional_update_chip() {
        let mut s = mk_a11y_state();
        assert_eq!(s.focus_region, FocusRegion::Primary);

        // Without pending update: Primary -> GridGear -> Primary.
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::GridGear);
        assert!(s.focus_visible_on(FocusRegion::GridGear));
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::Primary);

        // With pending update: Primary -> GridUpdateChip -> GridGear -> Primary.
        s.update_status = crate::updater::UpdateStatus::Available(crate::updater::UpdateInfo {
            version: "9.9.9".into(),
            html_url: "https://example.com/release".into(),
            installer_name: "rs-launcher-setup.exe".into(),
            installer_url: "https://example.com/setup.exe".into(),
            installer_sha256: Some("0".repeat(64)),
            notes: String::new(),
        });
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::GridUpdateChip);
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::GridGear);
        // Shift+F6 reverses back to GridUpdateChip.
        assert_eq!(s.handle_key(Key::FocusPrevRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::GridUpdateChip);
        // Enter on GridUpdateChip opens Settings focused on the update row.
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
        assert_eq!(s.settings_focus, Some(7));
    }

    #[test]
    fn grid_ctrl_comma_opens_settings_and_ctrl_arrow_reorders_tiles() {
        let mut s = mk_a11y_state();
        s.grid_sel = 0;

        // Ctrl+Right moves tile 0 from (0,0) to (0,1).
        assert_eq!(
            s.handle_key(Key::MoveRight),
            UiCommand::MoveGridTile {
                src: 0,
                dst_row: 0,
                dst_col: 1,
            }
        );
        // Ctrl+Left at col 0 is out of bounds -> None.
        assert_eq!(s.handle_key(Key::MoveLeft), UiCommand::None);

        // Ctrl+, opens Settings from Grid.
        assert_eq!(s.handle_key(Key::OpenSettings), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);
    }

    #[test]
    fn search_list_f6_and_ctrl_p_reach_pin_button_and_recent_chips() {
        let mut s = mk_a11y_state();
        s.recent_searches = vec!["alpha".into(), "beta".into()];
        s.query = "hello".into();
        s.view = ViewMode::SearchList;
        s.set_results(vec![mk_app("Notepad", r"C:\Windows\notepad.exe")]);

        // Ctrl+P toggles pin on the selected pinnable result.
        assert_eq!(
            s.handle_key(Key::TogglePin),
            UiCommand::TogglePinResult {
                name: "Notepad".into(),
                target: r"C:\Windows\notepad.exe".into(),
                kind: ShortcutKind::App,
            }
        );

        // F6 cycles Primary -> SearchListPinBtn -> SearchListGear -> Primary.
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::SearchListPinBtn);
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::TogglePinResult {
                name: "Notepad".into(),
                target: r"C:\Windows\notepad.exe".into(),
                kind: ShortcutKind::App,
            }
        );
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::SearchListGear);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert_eq!(s.view, ViewMode::Settings);

        // Empty SearchList with recent chips: F6 reaches RecentChip(0), Right moves to RecentChip(1), Enter fills query.
        s.reset_for_show();
        s.query = "nomatch".into();
        s.view = ViewMode::SearchList;
        s.set_results(vec![]);
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::SearchListRecentChip(0));
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::SearchListRecentChip(1));
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::QueryChanged("beta".into())
        );
        assert_eq!(s.query, "beta");
    }

    #[test]
    fn settings_row0_custom_hotkey_keyboard_recording_and_scroll_sync() {
        let mut s = mk_a11y_state();
        s.open_settings();
        s.settings_focus = Some(0);
        s.settings.hotkey = HotkeyMode::AltSpace;

        // Right moves AltSpace -> DoubleCtrl -> Custom button focus.
        assert!(matches!(
            s.handle_key(Key::Right),
            UiCommand::UpdateSettings { .. }
        ));
        assert_eq!(s.settings.hotkey, HotkeyMode::DoubleCtrl);
        assert!(!s.settings_hotkey_custom_focused);

        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert!(s.settings_hotkey_custom_focused);

        // Enter on Custom starts hotkey recording.
        assert_eq!(
            s.handle_key(Key::Enter),
            UiCommand::SetHotkeyRecording(true)
        );
        assert!(s.hotkey_recording);

        // Escape cancels recording without leaving Settings.
        assert_eq!(
            s.handle_key(Key::Escape),
            UiCommand::SetHotkeyRecording(false)
        );
        assert!(!s.hotkey_recording);
        assert_eq!(s.view, ViewMode::Settings);

        // End jumps to the last row and scrolls settings_scroll into view.
        assert_eq!(s.handle_key(Key::End), UiCommand::None);
        assert_eq!(s.settings_focus, Some(SETTINGS_ROW_COUNT - 1));
        assert!(s.settings_scroll > 0);
        assert_eq!(s.handle_key(Key::Home), UiCommand::None);
        assert_eq!(s.settings_focus, Some(0));
        assert_eq!(s.settings_scroll, 0);
    }

    #[test]
    fn web_engines_f6_reaches_action_bar_reset_and_add_buttons() {
        let mut s = mk_a11y_state();
        s.open_web_engines();
        assert_eq!(s.focus_region, FocusRegion::Primary);

        // F6 moves to the first enabled action button.
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert!(matches!(s.focus_region, FocusRegion::WebEnginesAction(_)));

        // F6 moves to Reset button, then Add button, then back to Primary.
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::WebEnginesResetBtn);
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::WebEnginesAddBtn);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::None);
        assert!(s.web_engine_form.is_some());
    }

    #[test]
    fn app_sources_f6_and_tab_reach_action_bar_rescan_and_add_buttons() {
        use crate::model::AppScanSource;

        let mut s = mk_a11y_state();
        s.set_app_scan_sources(vec![AppScanSource {
            id: 42,
            path: r"D:\Portable".into(),
            enabled: true,
            sort_order: 0,
        }]);
        s.open_app_sources();
        assert_eq!(s.focus_region, FocusRegion::Primary);

        // Select custom folder row 4 so both ToggleEnabled and Remove are enabled.
        s.handle_key(Key::End);
        assert_eq!(s.app_source_sel, 4);

        // F6 moves to the first enabled action bar button (ToggleEnabled).
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(
            s.focus_region,
            FocusRegion::AppSourcesAction(AppSourceAction::ToggleEnabled)
        );
        assert!(s.focus_visible_on(FocusRegion::AppSourcesAction(
            AppSourceAction::ToggleEnabled
        )));

        // Right arrow cycles to Remove, and Enter invokes RemoveAppScanSource(42).
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert_eq!(
            s.focus_region,
            FocusRegion::AppSourcesAction(AppSourceAction::Remove)
        );
        assert_eq!(s.handle_key(Key::Enter), UiCommand::RemoveAppScanSource(42));

        // Tab advances to Rescan button, Enter triggers ScanInstalledApps.
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::AppSourcesRescanBtn);
        assert!(s.focus_visible_on(FocusRegion::AppSourcesRescanBtn));
        assert_eq!(s.handle_key(Key::Enter), UiCommand::ScanInstalledApps);

        // Right arrow moves to Add button; Escape returns to Primary without leaving view.
        assert_eq!(s.handle_key(Key::Right), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::AppSourcesAddBtn);
        assert_eq!(s.handle_key(Key::Escape), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::Primary);
        assert_eq!(s.view, ViewMode::AppSources);

        // Shift+F6 / PrevTab traverses backward directly to Add button, and Enter opens folder picker.
        assert_eq!(s.handle_key(Key::PrevTab), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::AppSourcesAddBtn);
        assert_eq!(s.handle_key(Key::Enter), UiCommand::PickAppScanSourceFolder);
        assert_eq!(s.focus_region, FocusRegion::Primary);

        // While scanning is in flight, F6 skips the disabled Rescan button.
        s.installed_apps_loading = true;
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert!(matches!(s.focus_region, FocusRegion::AppSourcesAction(_)));
        assert_eq!(s.handle_key(Key::FocusNextRegion), UiCommand::None);
        assert_eq!(s.focus_region, FocusRegion::AppSourcesAddBtn);
    }
}
