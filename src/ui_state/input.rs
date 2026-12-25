//! Hit-testing, URL form validation, mouse click handling, and keyboard navigation for `UiState`.

use crate::everything_mgr::EverythingStatus;
use crate::model::{HotkeyMode, ResultSource, SearchResult, ShortcutKind, ThemeMode};

use super::UiState;
use super::layout::{
    BACK_BTN_RECT, PICK_FILE_BTN, PICK_FOLDER_BTN, URL_SUBMIT_BTN, action_row_rect,
    add_portable_btn_h, add_sw_cell_rect, add_tab_rect, gear_btn_rect_for_size,
    list_quick_btn_rects_w, list_row_rect_w, recent_chip_rect, search_bar_rect_w,
    settings_admin_btn_rect_w, settings_autostart_toggle_rect_w, settings_everything_btn_rect_w,
    settings_grid_stepper_rects_w, settings_hotkey_btn_rect_w, settings_hotkey_custom_btn_rect_w,
    settings_theme_btn_rect_w, settings_update_btn_rect_w, url_title_input_w, url_value_input_w,
};
use super::presentation::{result_can_pin, result_can_reveal, result_supports_action_panel};
use super::types::{
    ActionItem, AddTab, GridHit, Key, ListQuickBtn, SettingsHit, UiCommand, UrlField, ViewMode,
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
        for vr in 0..vis_rows {
            for col in 0..cols {
                let idx = (self.add_sw_scroll_row + vr) * cols + col;
                if idx >= self.installed_apps.len() {
                    return None;
                }
                if add_sw_cell_rect(vr, col).contains(x, y) {
                    return Some(idx);
                }
            }
        }
        None
    }

    pub fn hit_test_settings(&self, x: i32, y: i32) -> Option<SettingsHit> {
        let (win_w, _) = self.window_size();
        for mode in [HotkeyMode::AltSpace, HotkeyMode::DoubleCtrl] {
            if settings_hotkey_btn_rect_w(mode, win_w).contains(x, y) {
                return Some(SettingsHit::Hotkey(mode));
            }
        }
        if settings_hotkey_custom_btn_rect_w(win_w).contains(x, y) {
            return Some(SettingsHit::HotkeyCustom);
        }
        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
            if settings_theme_btn_rect_w(mode, win_w).contains(x, y) {
                return Some(SettingsHit::Theme(mode));
            }
        }
        if settings_autostart_toggle_rect_w(win_w).contains(x, y) {
            return Some(SettingsHit::AutostartToggle);
        }
        // Disabled steppers (already at min/max) are not hit-testable so clicking them is a
        // no-op and never emits a redundant `UpdateSettings` command.
        let cols = self.grid_cols();
        let (cm, _, cp) = settings_grid_stepper_rects_w(false, win_w);
        if cm.contains(x, y) && cols > crate::model::MIN_GRID_COLS {
            return Some(SettingsHit::GridCols(-1));
        }
        if cp.contains(x, y) && cols < crate::model::MAX_GRID_COLS {
            return Some(SettingsHit::GridCols(1));
        }
        let rows = self.grid_rows();
        let (rm, _, rp) = settings_grid_stepper_rects_w(true, win_w);
        if rm.contains(x, y) && rows > crate::model::MIN_GRID_ROWS {
            return Some(SettingsHit::GridRows(-1));
        }
        if rp.contains(x, y) && rows < crate::model::MAX_GRID_ROWS {
            return Some(SettingsHit::GridRows(1));
        }
        if matches!(
            self.everything_status,
            EverythingStatus::StartFailed { .. } | EverythingStatus::NotInstalled
        ) && settings_everything_btn_rect_w(win_w).contains(x, y)
        {
            return Some(SettingsHit::EverythingAction);
        }
        if !self.is_admin && settings_admin_btn_rect_w(win_w).contains(x, y) {
            return Some(SettingsHit::RestartAsAdmin);
        }
        if !self.update_status.is_busy() && settings_update_btn_rect_w(win_w).contains(x, y) {
            return Some(SettingsHit::UpdateAction);
        }
        None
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
                        if recent_chip_rect(i, n, w).contains(x, y) {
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
            self.list_sel = idx;
        }
        let next_target = self.hover_target_at(x, y);
        prev_target != next_target || prev_list_sel != self.list_sel
    }

    // ── Click handling ───────────────────────────────────────────────────────────────────────────

    pub fn handle_click(&mut self, x: i32, y: i32) -> UiCommand {
        match self.view {
            ViewMode::Grid => self.handle_click_grid(x, y),
            ViewMode::SearchList => self.handle_click_list(x, y),
            ViewMode::ActionPanel => self.handle_click_action(x, y),
            ViewMode::AddView(tab) => self.handle_click_add(tab, x, y),
            ViewMode::Settings => self.handle_click_settings(x, y),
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
                if recent_chip_rect(i, n, w).contains(x, y) {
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
            };
        }
        if let Some(idx) = self.hit_test_list(x, y) {
            self.list_sel = idx;
            let r = &self.results[idx];
            UiCommand::Launch {
                target: r.target.clone(),
                kind: r.kind,
                shortcut_id: r.id,
            }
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
                    UiCommand::OpenFilePicker
                } else if PICK_FOLDER_BTN.contains(x, y) {
                    UiCommand::OpenFolderPicker
                } else {
                    UiCommand::None
                }
            }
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
            Some(SettingsHit::GridCols(delta)) => {
                self.settings.grid_cols = (self.grid_cols() as isize + delta as isize).clamp(
                    crate::model::MIN_GRID_COLS as isize,
                    crate::model::MAX_GRID_COLS as isize,
                ) as usize;
                self.ensure_grid_visible();
                true
            }
            Some(SettingsHit::GridRows(delta)) => {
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

    fn toggle_installed_app_pin(&self, idx: usize) -> UiCommand {
        let app = &self.installed_apps[idx];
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

    pub fn handle_key(&mut self, key: Key) -> UiCommand {
        match self.view {
            ViewMode::Grid => self.handle_key_grid(key),
            ViewMode::SearchList => self.handle_key_list(key),
            ViewMode::ActionPanel => self.handle_key_action(key),
            ViewMode::AddView(tab) => self.handle_key_add(tab, key),
            ViewMode::Settings => self.handle_key_settings(key),
        }
    }

    fn handle_key_grid(&mut self, key: Key) -> UiCommand {
        let items = self.grid_item_positions();
        let cur_pos_idx = items.iter().position(|&(i, _, _)| i == self.grid_sel);
        match key {
            Key::Escape => UiCommand::HideWindow,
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
                if self.grid_sel < self.shortcuts.len() {
                    let s = &self.shortcuts[self.grid_sel];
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

    fn handle_key_list(&mut self, key: Key) -> UiCommand {
        match key {
            Key::Escape => self.clear_search_to_grid(),
            Key::Up => {
                if self.list_sel > 0 {
                    self.list_sel -= 1;
                    self.ensure_list_visible();
                }
                UiCommand::None
            }
            Key::Down => {
                if self.list_sel + 1 < self.results.len() {
                    self.list_sel += 1;
                    self.ensure_list_visible();
                }
                UiCommand::None
            }
            Key::Home => {
                self.list_sel = 0;
                self.ensure_list_visible();
                UiCommand::None
            }
            Key::End => {
                self.list_sel = self.results.len().saturating_sub(1);
                self.ensure_list_visible();
                UiCommand::None
            }
            Key::Enter => self
                .results
                .get(self.list_sel)
                .map_or(UiCommand::None, |r| UiCommand::Launch {
                    target: r.target.clone(),
                    kind: r.kind,
                    shortcut_id: r.id,
                }),
            // Tab is the only ActionPanel trigger; → stays a plain caret key (see `on_key_down`).
            // Virtual rows (calc/cmd/settings/URL) have no meaningful file actions, so Tab is inert.
            Key::Tab => {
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

    fn handle_key_add(&mut self, tab: AddTab, key: Key) -> UiCommand {
        if key == Key::Escape {
            self.view = ViewMode::Grid;
            self.url_error = None;
            return UiCommand::None;
        }
        match tab {
            AddTab::Url => self.handle_key_add_url(key),
            AddTab::Software => self.handle_key_add_software(key),
            AddTab::Files => UiCommand::None,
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
        let total = self.installed_apps.len();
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
        }
        UiCommand::None
    }

    /// Processes a raw key press `(modifiers, vk)` while custom hotkey capture is active in Settings.
    ///
    /// - `Escape` (`0x1B`) cancels recording without leaving Settings and emits
    ///   [`UiCommand::SetHotkeyRecording(false)`].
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
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // NotInstalled: interactive install button emits EverythingAction.
        s.hover_pos = None;
        s.everything_status = EverythingStatus::NotInstalled;
        assert_eq!(
            s.hit_test_settings(cx, cy),
            Some(SettingsHit::EverythingAction)
        );
        assert!(s.handle_hover(cx, cy));
        assert_eq!(s.handle_click(cx, cy), UiCommand::EverythingAction);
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
}
