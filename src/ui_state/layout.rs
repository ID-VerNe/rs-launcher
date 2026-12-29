//! Layout geometry constants, `Rect` primitive, and dynamic-size rectangle helpers.
//!
//! All dimensions are in logical pixels (at 100% DPI).

use crate::model::{CommandShell, HotkeyMode, ThemeMode};
use crate::ui_state::types::{AddTab, AppSourceAction, WebEngineAction, WebEngineField};

pub const WIN_W: i32 = 720;
pub const WIN_H: i32 = 440;
pub const WIN_RADIUS: i32 = 14;
pub const RADIUS_PANEL: i32 = 10;
pub const RADIUS_ITEM: i32 = 8;
pub const RADIUS_BADGE: i32 = 6;
pub const SEARCH_RADIUS: i32 = RADIUS_PANEL;
pub const OUTER_PAD: i32 = 16;

/// Computes an optically concentric inner corner radius given an outer radius and padding.
pub const fn concentric_radius(outer: i32, pad: i32) -> i32 {
    let r = outer - pad;
    if r < 4 { 4 } else { r }
}

// Search header
pub const SEARCH_Y: i32 = OUTER_PAD;
pub const SEARCH_H: i32 = 48;

// Main content area (below search bar, above footer)
pub const CONTENT_Y: i32 = SEARCH_Y + SEARCH_H + 12; // 76
pub const FOOTER_H: i32 = 38;

// Grid (default 7 columns)
pub const GRID_COLS: usize = 7;
pub const GRID_CELL_W: i32 = (WIN_W - OUTER_PAD * 2) / GRID_COLS as i32; // 98
pub const GRID_CELL_H: i32 = 78;
pub const GRID_ORIGIN_X: i32 = (WIN_W - GRID_CELL_W * GRID_COLS as i32) / 2; // 17
pub const GRID_ORIGIN_Y: i32 = CONTENT_Y + 4; // 80
pub const GRID_PAD: i32 = 4;

// Search list
pub const LIST_ROW_H: i32 = 52;
pub const LIST_ORIGIN_X: i32 = OUTER_PAD;
pub const LIST_ORIGIN_Y: i32 = CONTENT_Y;
pub const QUICK_BTN_SIZE: i32 = 28;
pub const QUICK_BTN_GAP: i32 = 6;
pub const QUICK_BTN_MARGIN_R: i32 = 12;

// Recent-search chips shown in the SearchList empty state (blank query → open the search box
// from the grid, or after a query that matched nothing).
pub const RECENT_MAX: usize = 4;
pub const RECENT_CHIP_W: i32 = 148;
pub const RECENT_CHIP_MIN_W: i32 = 80;
pub const RECENT_CHIP_H: i32 = 26;
pub const RECENT_CHIP_GAP: i32 = 8;
pub const RECENT_FOOTER_MARGIN: i32 = 10;
pub const RECENT_LABEL_Y: i32 = CONTENT_Y + 124;
pub const RECENT_CHIPS_Y: i32 = CONTENT_Y + 150;

// Action panel (dual-pane)
pub const ACTION_LEFT_W: i32 = 280;
pub const ACTION_LEFT_X: i32 = OUTER_PAD;
pub const ACTION_LEFT_Y: i32 = CONTENT_Y;
pub const ACTION_ROW_H: i32 = 38;
pub const ACTION_PREVIEW_X: i32 = ACTION_LEFT_X + ACTION_LEFT_W + 14;

// Header used by AddView and Settings
pub const SUB_HEADER_Y: i32 = 16;
pub const SUB_HEADER_H: i32 = 38;
pub const BACK_BTN_RECT: Rect = Rect::new(
    OUTER_PAD,
    SUB_HEADER_Y + 2,
    OUTER_PAD + 76,
    SUB_HEADER_Y + SUB_HEADER_H - 2,
);

// AddView tabs (width fits the longest label 「添加文件/文件夹」 with ~10px side padding)
pub const ADD_TAB_START_X: i32 = OUTER_PAD + 92;
pub const ADD_TAB_W: i32 = 128;
pub const ADD_TAB_H: i32 = 34;
pub const ADD_TAB_GAP: i32 = 10;

// AddView -> Software filter + grid
pub const ADD_SW_FILTER_Y: i32 = 68;
pub const ADD_SW_FILTER_H: i32 = 34;
pub const ADD_SW_VISIBLE_ROWS: usize = 3;
pub const ADD_SW_ORIGIN_Y: i32 = 108;
pub const ADD_SW_CELL_H: i32 = 82;
pub const ADD_PORTABLE_BTN: Rect = Rect::new(
    OUTER_PAD,
    WIN_H - FOOTER_H - 40,
    OUTER_PAD + 244,
    WIN_H - FOOTER_H - 8,
);

// AddView -> Url form (right edge = win_w - 32, mirroring the 32px label column on the left)
pub const URL_FORM_PAD_R: i32 = 32;
pub const URL_SUBMIT_BTN: Rect = Rect::new(112, 268, 248, 308);
pub const EDIT_CANCEL_BTN: Rect = Rect::new(260, 268, 360, 308);

// AddView -> Files picker buttons
pub const PICK_FILE_BTN: Rect = Rect::new(112, 130, 312, 180);
pub const PICK_FOLDER_BTN: Rect = Rect::new(340, 130, 540, 180);

// Settings rows (12 rows: hotkey, theme, autostart, grid size, sys confirm, everything status, admin, updater, web engines, command shell, keep shell open, app sources)
pub const SETTINGS_ROW_COUNT: usize = 12;
pub const SETTINGS_ROW_Y0: i32 = 52;
pub const SETTINGS_ROW_H: i32 = 36;
pub const SETTINGS_ROW_GAP: i32 = 3;

// WebEngines subview
pub const WEB_ENGINE_LIST_Y0: i32 = 64;
pub const WEB_ENGINE_ROW_H: i32 = 48;
pub const WEB_ENGINE_ROW_GAP: i32 = 6;
pub const WEB_ENGINE_ACTION_BAR_H: i32 = 34;

// AppSources subview (mirrors WebEngines density and spacing)
pub const APP_SOURCE_LIST_Y0: i32 = 64;
pub const APP_SOURCE_ROW_H: i32 = 48;
pub const APP_SOURCE_ROW_GAP: i32 = 6;
pub const APP_SOURCE_ACTION_BAR_H: i32 = 34;

// 「新版本」 chip in the grid footer, left of the gear button. Shown only while an update
// awaits user action (see `UiState::update_pending`), so a pending update is persistently
// visible instead of only during the transient toast.
pub const UPDATE_CHIP_W: i32 = 76;
pub const UPDATE_CHIP_H: i32 = 22;
pub const UPDATE_CHIP_GAP: i32 = 8;

// Persistent warning badge in the footer when running on in-memory fallback storage.
pub const TEMP_STORAGE_BADGE_W: i32 = 76;

// ── Dynamic grid window size helpers ─────────────────────────────────────────────────────────────

pub const fn grid_win_w(cols: usize) -> i32 {
    OUTER_PAD * 2 + cols as i32 * GRID_CELL_W
}

pub const fn grid_win_h(rows: usize) -> i32 {
    GRID_ORIGIN_Y + rows as i32 * GRID_CELL_H + 6 + FOOTER_H
}

pub const fn gear_btn_rect_for_size(win_w: i32, win_h: i32) -> Rect {
    Rect::new(win_w - 44, win_h - 35, win_w - 12, win_h - 3)
}

pub const fn update_chip_rect_for_size(win_w: i32, win_h: i32) -> Rect {
    let gear = gear_btn_rect_for_size(win_w, win_h);
    let right = gear.left - UPDATE_CHIP_GAP;
    let top = gear.top + (gear.height() - UPDATE_CHIP_H) / 2;
    Rect::new(right - UPDATE_CHIP_W, top, right, top + UPDATE_CHIP_H)
}

pub const fn temp_storage_badge_rect_for_size(
    win_w: i32,
    win_h: i32,
    show_gear: bool,
    has_update_chip: bool,
) -> Rect {
    let gear = gear_btn_rect_for_size(win_w, win_h);
    let right = if has_update_chip {
        update_chip_rect_for_size(win_w, win_h).left - UPDATE_CHIP_GAP
    } else if show_gear {
        gear.left - UPDATE_CHIP_GAP
    } else {
        win_w - OUTER_PAD
    };
    let top = gear.top + (gear.height() - UPDATE_CHIP_H) / 2;
    Rect::new(
        right - TEMP_STORAGE_BADGE_W,
        top,
        right,
        top + UPDATE_CHIP_H,
    )
}

/// Right edge of the footer hint text rect after reserving space for right-side controls/badges.
pub const fn footer_hint_right_for_size(
    win_w: i32,
    win_h: i32,
    show_gear: bool,
    has_update_chip: bool,
    has_temp_badge: bool,
) -> i32 {
    if has_temp_badge {
        temp_storage_badge_rect_for_size(win_w, win_h, show_gear, has_update_chip).left - 8
    } else if has_update_chip {
        update_chip_rect_for_size(win_w, win_h).left - 8
    } else if show_gear {
        gear_btn_rect_for_size(win_w, win_h).left - 12
    } else {
        win_w - OUTER_PAD
    }
}

// ── Geometry primitive ───────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub const fn inset(&self, dx: i32, dy: i32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right - dx,
            bottom: self.bottom - dy,
        }
    }
}

pub const fn search_bar_rect_w(win_w: i32) -> Rect {
    Rect::new(OUTER_PAD, SEARCH_Y, win_w - OUTER_PAD, SEARCH_Y + SEARCH_H)
}

/// In-search-bar clear (×) button, shown while the SearchList has a non-empty query.
pub const fn search_clear_btn_rect_for(win_w: i32) -> Rect {
    Rect::new(
        win_w - OUTER_PAD - 40,
        SEARCH_Y + 6,
        win_w - OUTER_PAD - 6,
        SEARCH_Y + SEARCH_H - 6,
    )
}

/// Vertical positions of the `SearchList` empty-state title, subtitle, recent label, and chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchEmptyLayout {
    pub title_y: i32,
    pub subtitle_y: i32,
    pub recent_label_y: i32,
    pub recent_chips_y: i32,
}

/// Computes vertical positions for the `SearchList` empty state so recent chips stay at least
/// [`RECENT_FOOTER_MARGIN`] above the footer on compact heights (e.g. `4×2` = `280px`) while
/// preserving the existing offsets at `WIN_H` (`440px`) and larger.
pub const fn search_empty_layout(win_h: i32) -> SearchEmptyLayout {
    let content_bottom = win_h - FOOTER_H;
    let max_chips_y = content_bottom - RECENT_FOOTER_MARGIN - RECENT_CHIP_H;
    if RECENT_CHIPS_Y <= max_chips_y {
        return SearchEmptyLayout {
            title_y: CONTENT_Y + 40,
            subtitle_y: CONTENT_Y + 68,
            recent_label_y: RECENT_LABEL_Y,
            recent_chips_y: RECENT_CHIPS_Y,
        };
    }

    let recent_chips_y = max_chips_y;
    let recent_label_y = recent_chips_y - (RECENT_CHIPS_Y - RECENT_LABEL_Y);
    let shift = RECENT_CHIPS_Y - recent_chips_y;
    let raw_title_y = CONTENT_Y + 40 - shift;
    let max_title_y = recent_label_y - 68;
    let title_y = if raw_title_y > max_title_y {
        max_title_y
    } else {
        raw_title_y
    };
    let title_y = if title_y < CONTENT_Y + 8 {
        CONTENT_Y + 8
    } else {
        title_y
    };
    SearchEmptyLayout {
        title_y,
        subtitle_y: title_y + 28,
        recent_label_y,
        recent_chips_y,
    }
}

/// Rect of the `index`-th recent-search chip, viewport-aware for `(win_w, win_h)`.
///
/// Chip width scales down to fit `win_w - OUTER_PAD * 2` (clamped between [`RECENT_CHIP_MIN_W`]
/// and [`RECENT_CHIP_W`]) and vertical placement stays above the footer via [`search_empty_layout`].
pub const fn recent_chip_rect(index: usize, count: usize, win_w: i32, win_h: i32) -> Rect {
    let count = if count == 0 {
        1
    } else if count > RECENT_MAX {
        RECENT_MAX
    } else {
        count
    };
    let avail_w = win_w - OUTER_PAD * 2;
    let gaps = (count as i32 - 1) * RECENT_CHIP_GAP;
    let max_chip_w = (avail_w - gaps) / count as i32;
    let chip_w = if max_chip_w > RECENT_CHIP_W {
        RECENT_CHIP_W
    } else if max_chip_w < RECENT_CHIP_MIN_W {
        RECENT_CHIP_MIN_W
    } else {
        max_chip_w
    };
    let total = count as i32 * chip_w + gaps;
    let x0 = (win_w - total) / 2;
    let x = x0 + index as i32 * (chip_w + RECENT_CHIP_GAP);
    let y = search_empty_layout(win_h).recent_chips_y;
    Rect::new(x, y, x + chip_w, y + RECENT_CHIP_H)
}

pub const fn grid_cell_rect(visible_row: usize, col: usize) -> Rect {
    let x = GRID_ORIGIN_X + col as i32 * GRID_CELL_W;
    let y = GRID_ORIGIN_Y + visible_row as i32 * GRID_CELL_H;
    Rect::new(x, y, x + GRID_CELL_W, y + GRID_CELL_H)
}

pub const fn add_sw_cell_rect(visible_row: usize, col: usize) -> Rect {
    let x = GRID_ORIGIN_X + col as i32 * GRID_CELL_W;
    let y = ADD_SW_ORIGIN_Y + visible_row as i32 * ADD_SW_CELL_H;
    Rect::new(x, y, x + GRID_CELL_W, y + ADD_SW_CELL_H)
}

pub const fn list_row_rect_w(visible_row: usize, win_w: i32) -> Rect {
    let y = LIST_ORIGIN_Y + visible_row as i32 * LIST_ROW_H;
    Rect::new(LIST_ORIGIN_X, y, win_w - OUTER_PAD, y + LIST_ROW_H)
}

/// Returns `(pin_rect, reveal_rect)` for a visible row in `SearchList`.
pub const fn list_quick_btn_rects_w(visible_row: usize, win_w: i32) -> (Rect, Rect) {
    let row = list_row_rect_w(visible_row, win_w);
    let cy = row.top + (row.height() - QUICK_BTN_SIZE) / 2;
    let reveal_right = row.right - QUICK_BTN_MARGIN_R;
    let reveal = Rect::new(
        reveal_right - QUICK_BTN_SIZE,
        cy,
        reveal_right,
        cy + QUICK_BTN_SIZE,
    );
    let pin_right = reveal.left - QUICK_BTN_GAP;
    let pin = Rect::new(
        pin_right - QUICK_BTN_SIZE,
        cy,
        pin_right,
        cy + QUICK_BTN_SIZE,
    );
    (pin, reveal)
}

pub const fn action_row_rect(index: usize) -> Rect {
    let y = ACTION_LEFT_Y + index as i32 * ACTION_ROW_H;
    Rect::new(
        ACTION_LEFT_X,
        y,
        ACTION_LEFT_X + ACTION_LEFT_W,
        y + ACTION_ROW_H,
    )
}

pub const fn action_preview_rect_sz(win_w: i32, win_h: i32) -> Rect {
    Rect::new(
        ACTION_PREVIEW_X,
        ACTION_LEFT_Y,
        win_w - OUTER_PAD,
        win_h - FOOTER_H - 8,
    )
}

pub const fn add_sw_filter_rect_w(win_w: i32) -> Rect {
    Rect::new(
        OUTER_PAD,
        ADD_SW_FILTER_Y,
        win_w - OUTER_PAD,
        ADD_SW_FILTER_Y + ADD_SW_FILTER_H,
    )
}

pub const fn add_portable_btn_h(win_h: i32) -> Rect {
    Rect::new(
        OUTER_PAD,
        win_h - FOOTER_H - 40,
        OUTER_PAD + 244,
        win_h - FOOTER_H - 8,
    )
}

pub const fn url_title_input_w(win_w: i32) -> Rect {
    Rect::new(112, 114, win_w - URL_FORM_PAD_R, 154)
}

pub const fn url_value_input_w(win_w: i32) -> Rect {
    Rect::new(112, 182, win_w - URL_FORM_PAD_R, 222)
}

pub const fn add_tab_rect(tab: AddTab) -> Rect {
    let idx = match tab {
        AddTab::Software => 0,
        AddTab::Url => 1,
        AddTab::Files => 2,
    };
    let x = ADD_TAB_START_X + idx * (ADD_TAB_W + ADD_TAB_GAP);
    let y = SUB_HEADER_Y + (SUB_HEADER_H - ADD_TAB_H) / 2;
    Rect::new(x, y, x + ADD_TAB_W, y + ADD_TAB_H)
}

pub const fn settings_row_rect_w(row: usize, win_w: i32) -> Rect {
    let y = SETTINGS_ROW_Y0 + row as i32 * (SETTINGS_ROW_H + SETTINGS_ROW_GAP);
    Rect::new(OUTER_PAD, y, win_w - OUTER_PAD, y + SETTINGS_ROW_H)
}

pub const fn settings_hotkey_custom_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(0, win_w);
    let cy = row.top + (row.height() - 32) / 2;
    let right = row.right - 16;
    let custom_w = 136;
    Rect::new(right - custom_w, cy, right, cy + 32)
}

pub const fn settings_hotkey_btn_rect_w(mode: HotkeyMode, win_w: i32) -> Rect {
    let row = settings_row_rect_w(0, win_w);
    let cy = row.top + (row.height() - 32) / 2;
    let gap = 8;
    let custom = settings_hotkey_custom_btn_rect_w(win_w);
    let double_ctrl_w = 88;
    let alt_space_w = 96;
    let dc_right = custom.left - gap;
    let dc_left = dc_right - double_ctrl_w;
    let as_right = dc_left - gap;
    let as_left = as_right - alt_space_w;
    match mode {
        HotkeyMode::Custom { .. } => custom,
        HotkeyMode::DoubleCtrl => Rect::new(dc_left, cy, dc_right, cy + 32),
        HotkeyMode::AltSpace => Rect::new(as_left, cy, as_right, cy + 32),
    }
}

pub const fn settings_theme_btn_rect_w(mode: ThemeMode, win_w: i32) -> Rect {
    let row = settings_row_rect_w(1, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    let w = 84;
    let right = row.right - 16;
    let gap = 8;
    match mode {
        ThemeMode::System => Rect::new(right - w, cy, right, cy + 32),
        ThemeMode::Dark => Rect::new(right - w * 2 - gap, cy, right - w - gap, cy + 32),
        ThemeMode::Light => Rect::new(
            right - w * 3 - gap * 2,
            cy,
            right - w * 2 - gap * 2,
            cy + 32,
        ),
    }
}

pub const fn settings_autostart_toggle_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(2, win_w);
    let cy = row.top + (row.height() - 26) / 2;
    let right = row.right - 18;
    Rect::new(right - 50, cy, right, cy + 26)
}

pub const fn settings_confirm_sys_toggle_rect() -> Rect {
    settings_confirm_sys_toggle_rect_w(WIN_W)
}

pub const fn settings_confirm_sys_toggle_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(4, win_w);
    let cy = row.top + (row.height() - 26) / 2;
    let right = row.right - 18;
    Rect::new(right - 50, cy, right, cy + 26)
}

/// Horizontal gap between the cols stepper group and the rows group (including its 「行」 label).
/// 32px keeps the label visibly attached to its own minus button (4px) rather than to the
/// previous group's plus button (previously 9px ink gap at 24px spacing, which read ambiguous).
pub const SETTINGS_STEPPER_GROUP_GAP: i32 = 32;

/// Returns `(minus_rect, value_rect, plus_rect)` for grid cols (left group) or rows (right group).
pub const fn settings_grid_stepper_rects_w(is_rows: bool, win_w: i32) -> (Rect, Rect, Rect) {
    let row = settings_row_rect_w(3, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    let right = row.right - 16;
    let btn_w = 28;
    let val_w = 38;
    let group_end = if is_rows {
        right
    } else {
        right - (btn_w * 2 + val_w) - SETTINGS_STEPPER_GROUP_GAP
    };
    let plus = Rect::new(group_end - btn_w, cy, group_end, cy + 28);
    let val = Rect::new(plus.left - val_w, cy, plus.left, cy + 28);
    let minus = Rect::new(val.left - btn_w, cy, val.left, cy + 28);
    (minus, val, plus)
}

pub const fn settings_status_badge_rect_w(row: usize, win_w: i32) -> Rect {
    let r = settings_row_rect_w(row, win_w);
    Rect::new(r.right - 98, r.top + 6, r.right - 16, r.bottom - 6)
}

pub const fn settings_everything_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(5, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    Rect::new(row.right - 120, cy, row.right - 16, cy + 28)
}

pub const fn settings_admin_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(6, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    Rect::new(row.right - 148, cy, row.right - 16, cy + 28)
}

pub const fn settings_update_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(7, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    Rect::new(row.right - 120, cy, row.right - 16, cy + 28)
}

pub const fn settings_web_engines_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(8, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    Rect::new(row.right - 96, cy, row.right - 16, cy + 28)
}

pub const fn settings_web_engine_default_btn_rect_w(win_w: i32) -> Rect {
    let manage = settings_web_engines_btn_rect_w(win_w);
    let right = manage.left - 8;
    Rect::new(right - 120, manage.top, right, manage.bottom)
}

pub const fn settings_command_shell_btn_rect_w(shell: CommandShell, win_w: i32) -> Rect {
    let row = settings_row_rect_w(9, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    let right = row.right - 16;
    let gap = 8;
    let wt_w = 136;
    let ps_w = 96;
    let cmd_w = 60;
    let wt_left = right - wt_w;
    let ps_right = wt_left - gap;
    let ps_left = ps_right - ps_w;
    let cmd_right = ps_left - gap;
    let cmd_left = cmd_right - cmd_w;
    match shell {
        CommandShell::WindowsTerminal => Rect::new(wt_left, cy, right, cy + 28),
        CommandShell::PowerShell => Rect::new(ps_left, cy, ps_right, cy + 28),
        CommandShell::Cmd => Rect::new(cmd_left, cy, cmd_right, cy + 28),
    }
}

pub const fn settings_keep_cmd_shell_open_toggle_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(10, win_w);
    let cy = row.top + (row.height() - 26) / 2;
    let right = row.right - 18;
    Rect::new(right - 50, cy, right, cy + 26)
}

pub const fn settings_app_sources_btn_rect_w(win_w: i32) -> Rect {
    let row = settings_row_rect_w(11, win_w);
    let cy = row.top + (row.height() - 28) / 2;
    Rect::new(row.right - 96, cy, row.right - 16, cy + 28)
}

/// Shifts a rect vertically by `dy` logical pixels (used for scrolled Settings rows).
pub const fn offset_rect_y(r: Rect, dy: i32) -> Rect {
    Rect::new(r.left, r.top + dy, r.right, r.bottom + dy)
}

// ── WebEngines subview geometry ──────────────────────────────────────────────────────────────────

pub const fn web_engine_add_btn_rect_w(win_w: i32) -> Rect {
    Rect::new(
        win_w - OUTER_PAD - 84,
        SUB_HEADER_Y + 2,
        win_w - OUTER_PAD,
        SUB_HEADER_Y + SUB_HEADER_H - 2,
    )
}

pub const fn web_engine_reset_btn_rect_w(win_w: i32) -> Rect {
    let add = web_engine_add_btn_rect_w(win_w);
    Rect::new(add.left - 24 - 96, add.top, add.left - 24, add.bottom)
}

pub const fn web_engine_row_rect_w(visible_row: usize, win_w: i32) -> Rect {
    let y = WEB_ENGINE_LIST_Y0 + visible_row as i32 * (WEB_ENGINE_ROW_H + WEB_ENGINE_ROW_GAP);
    Rect::new(OUTER_PAD, y, win_w - OUTER_PAD, y + WEB_ENGINE_ROW_H)
}

pub const fn web_engine_row_toggle_rect_w(visible_row: usize, win_w: i32) -> Rect {
    let row = web_engine_row_rect_w(visible_row, win_w);
    let cy = row.top + (row.height() - 24) / 2;
    Rect::new(row.right - 64, cy, row.right - 12, cy + 24)
}

pub const fn web_engine_action_btn_rect_w(action: WebEngineAction, win_w: i32, win_h: i32) -> Rect {
    let top = win_h - FOOTER_H - WEB_ENGINE_ACTION_BAR_H - 6;
    let bottom = top + WEB_ENGINE_ACTION_BAR_H;
    let gap = 8;
    let x0 = OUTER_PAD;
    let w_default = 84;
    let w_toggle = 68;
    let w_edit = 64;
    let w_up = 64;
    let w_down = 64;
    let w_delete = 84;
    match action {
        WebEngineAction::SetDefault => Rect::new(x0, top, x0 + w_default, bottom),
        WebEngineAction::ToggleEnabled => {
            let l = x0 + w_default + gap;
            Rect::new(l, top, l + w_toggle, bottom)
        }
        WebEngineAction::Edit => {
            let l = x0 + w_default + gap + w_toggle + gap;
            Rect::new(l, top, l + w_edit, bottom)
        }
        WebEngineAction::MoveUp => {
            let l = x0 + w_default + gap + w_toggle + gap + w_edit + gap;
            Rect::new(l, top, l + w_up, bottom)
        }
        WebEngineAction::MoveDown => {
            let l = x0 + w_default + gap + w_toggle + gap + w_edit + gap + w_up + gap;
            Rect::new(l, top, l + w_down, bottom)
        }
        WebEngineAction::Delete => {
            Rect::new(win_w - OUTER_PAD - w_delete, top, win_w - OUTER_PAD, bottom)
        }
    }
}

pub const fn web_engine_field_rect_w(field: WebEngineField, win_w: i32) -> Rect {
    let idx = match field {
        WebEngineField::Label => 0,
        WebEngineField::Keyword => 1,
        WebEngineField::UrlTemplate => 2,
        WebEngineField::HomeUrl => 3,
    };
    let top = 76 + idx * 54;
    Rect::new(112, top, win_w - URL_FORM_PAD_R, top + 38)
}

pub const fn web_engine_save_btn_rect() -> Rect {
    Rect::new(112, 316, 232, 354)
}

pub const fn web_engine_cancel_btn_rect() -> Rect {
    Rect::new(244, 316, 344, 354)
}

// ── AppSources subview geometry ──────────────────────────────────────────────────────────────────

pub const fn app_sources_add_btn_rect_w(win_w: i32) -> Rect {
    Rect::new(
        win_w - OUTER_PAD - 112,
        SUB_HEADER_Y + 2,
        win_w - OUTER_PAD,
        SUB_HEADER_Y + SUB_HEADER_H - 2,
    )
}

pub const fn app_sources_rescan_btn_rect_w(win_w: i32) -> Rect {
    let add = app_sources_add_btn_rect_w(win_w);
    Rect::new(add.left - 12 - 96, add.top, add.left - 12, add.bottom)
}

pub const fn app_source_row_rect_w(visible_row: usize, win_w: i32) -> Rect {
    let y = APP_SOURCE_LIST_Y0 + visible_row as i32 * (APP_SOURCE_ROW_H + APP_SOURCE_ROW_GAP);
    Rect::new(OUTER_PAD, y, win_w - OUTER_PAD, y + APP_SOURCE_ROW_H)
}

pub const fn app_source_row_toggle_rect_w(visible_row: usize, win_w: i32) -> Rect {
    let row = app_source_row_rect_w(visible_row, win_w);
    let cy = row.top + (row.height() - 24) / 2;
    Rect::new(row.right - 64, cy, row.right - 12, cy + 24)
}

pub const fn app_source_action_btn_rect_w(action: AppSourceAction, win_w: i32, win_h: i32) -> Rect {
    let top = win_h - FOOTER_H - APP_SOURCE_ACTION_BAR_H - 6;
    let bottom = top + APP_SOURCE_ACTION_BAR_H;
    let x0 = OUTER_PAD;
    let w_toggle = 84;
    let w_remove = 96;
    match action {
        AppSourceAction::ToggleEnabled => Rect::new(x0, top, x0 + w_toggle, bottom),
        AppSourceAction::Remove => {
            Rect::new(win_w - OUTER_PAD - w_remove, top, win_w - OUTER_PAD, bottom)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_chips_fit_inside_4x2_viewport_without_clipping_or_footer_overlap() {
        let win_w = grid_win_w(4);
        let win_h = grid_win_h(2);
        assert_eq!((win_w, win_h), (424, 280));

        let footer_top = win_h - FOOTER_H;
        let empty = search_empty_layout(win_h);
        assert!(empty.title_y >= CONTENT_Y);
        assert!(empty.title_y + 28 <= empty.subtitle_y);
        assert!(empty.subtitle_y + 24 <= empty.recent_label_y);
        assert!(empty.recent_label_y + 22 <= empty.recent_chips_y);
        assert!(
            empty.recent_chips_y + RECENT_CHIP_H <= footer_top - RECENT_FOOTER_MARGIN,
            "chips bottom {} must stay at least {}px above footer {}",
            empty.recent_chips_y + RECENT_CHIP_H,
            RECENT_FOOTER_MARGIN,
            footer_top
        );

        for count in 1..=RECENT_MAX {
            let mut prev_right: Option<i32> = None;
            for i in 0..count {
                let r = recent_chip_rect(i, count, win_w, win_h);
                assert!(
                    r.width() >= RECENT_CHIP_MIN_W && r.width() <= RECENT_CHIP_W,
                    "count={count} chip={i} width={} out of [{RECENT_CHIP_MIN_W}, {RECENT_CHIP_W}]",
                    r.width()
                );
                assert!(
                    r.left >= OUTER_PAD,
                    "count={count} chip={i} left={} clipped past OUTER_PAD={OUTER_PAD}",
                    r.left
                );
                assert!(
                    r.right <= win_w - OUTER_PAD,
                    "count={count} chip={i} right={} clipped past {}",
                    r.right,
                    win_w - OUTER_PAD
                );
                assert!(
                    r.bottom <= footer_top - RECENT_FOOTER_MARGIN,
                    "count={count} chip={i} bottom={} overlaps footer margin {}",
                    r.bottom,
                    footer_top - RECENT_FOOTER_MARGIN
                );
                if let Some(pr) = prev_right {
                    assert_eq!(r.left - pr, RECENT_CHIP_GAP);
                }
                prev_right = Some(r.right);
            }
        }

        // At 4x2 with 4 chips, each chip narrows cleanly to 92px.
        assert_eq!(recent_chip_rect(0, 4, win_w, win_h).width(), 92);
    }

    #[test]
    fn recent_chips_preserve_default_geometry_at_7x4() {
        for (win_w, win_h) in [(grid_win_w(7), grid_win_h(4)), (WIN_W, WIN_H)] {
            let empty = search_empty_layout(win_h);
            assert_eq!(empty.title_y, CONTENT_Y + 40);
            assert_eq!(empty.subtitle_y, CONTENT_Y + 68);
            assert_eq!(empty.recent_label_y, RECENT_LABEL_Y);
            assert_eq!(empty.recent_chips_y, RECENT_CHIPS_Y);

            for count in 1..=RECENT_MAX {
                for i in 0..count {
                    let r = recent_chip_rect(i, count, win_w, win_h);
                    assert_eq!(r.width(), RECENT_CHIP_W);
                    assert_eq!(r.top, RECENT_CHIPS_Y);
                    assert_eq!(r.bottom, RECENT_CHIPS_Y + RECENT_CHIP_H);
                }
            }
        }
    }
}
