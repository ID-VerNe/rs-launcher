//! Pure, headless presentation helpers for the SearchList view.
//!
//! Keeps user-facing copy (row subtitles, empty-state text, footer hints, quick-button
//! availability) out of the GDI renderer so every wording rule is unit-testable.

use std::borrow::Cow;

pub use crate::model::is_uwp_target;
use crate::model::{AppScanSource, AppSettings, SearchResult, Shortcut, ShortcutKind};

use super::UiState;
use super::layout::RECENT_MAX;

/// Targets synthesized by the launcher itself (calculator, command mode, Windows Settings,
/// system commands, open desktop windows). They have no filesystem location and must never leak
/// their internal scheme into the UI.
pub fn is_virtual_target(target: &str) -> bool {
    target.starts_with("calc:")
        || target.starts_with("cmd:")
        || target.starts_with("ms-settings:")
        || target.starts_with("sys:")
        || target.starts_with("win:")
}

/// True for web links (pinned URL shortcuts, omnibox URLs and `?` search rows).
pub fn is_url_target(kind: ShortcutKind, target: &str) -> bool {
    if kind == ShortcutKind::Url {
        return true;
    }
    let lower = target.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Rows produced by the `?` / omnibox prefix parsers: their `name` already states the action
/// ("打开网址：…" / "Google 搜索：…"), so the raw URL adds nothing for a human reader.
pub fn is_web_query_row(r: &SearchResult) -> bool {
    is_url_target(r.kind, &r.target)
        && (r.name.starts_with("打开网址：") || r.name.contains(" 搜索："))
}

/// The pin quick button applies to persisted-able targets (files, apps, folders, URLs).
pub fn result_can_pin(r: &SearchResult) -> bool {
    !is_virtual_target(&r.target)
}

/// Shared target-level eligibility for filesystem-only actions (reveal in Explorer, ActionPanel).
pub fn target_supports_file_actions(kind: ShortcutKind, target: &str) -> bool {
    !is_virtual_target(target) && !is_url_target(kind, target) && !is_uwp_target(target)
}

/// The "reveal in Explorer" quick button only makes sense for real filesystem targets.
pub fn result_can_reveal(r: &SearchResult) -> bool {
    target_supports_file_actions(r.kind, &r.target)
}

/// The "close window" quick button applies only to open-window (`win:<hwnd>`) rows.
pub fn result_can_close_window(r: &SearchResult) -> bool {
    crate::model::is_win_target(&r.target)
}

/// The ActionPanel's 8 actions (open with / run as admin / reveal / copy path / cut / properties)
/// are file-centric and meaningless for calculator, command-mode, settings, URL, and UWP rows.
pub fn result_supports_action_panel(r: &SearchResult) -> bool {
    target_supports_file_actions(r.kind, &r.target)
}

/// Grid context-menu "reveal in Explorer" only makes sense for real filesystem shortcuts.
pub fn shortcut_can_reveal(s: &Shortcut) -> bool {
    target_supports_file_actions(s.kind, &s.target)
}

/// Grid shortcuts support the file-centric ActionPanel under the same rules as SearchList rows.
pub fn shortcut_supports_action_panel(s: &Shortcut) -> bool {
    target_supports_file_actions(s.kind, &s.target)
}

/// Secondary line drawn under a result's title. Virtual rows describe what Enter does instead
/// of exposing `calc:` / `cmd:` / `ms-settings:`; UWP rows show a plain label instead of
/// `shell:AppsFolder\`; filesystem rows keep showing their path.
pub fn result_subtitle(r: &SearchResult) -> String {
    if r.target.starts_with("calc:") {
        return "回车复制计算结果".to_string();
    }
    if r.target == "cmd:" {
        return "输入命令后回车".to_string();
    }
    if r.target.starts_with("cmd:") {
        return "回车运行命令".to_string();
    }
    if r.target.starts_with("ms-settings:") {
        return "Windows 设置".to_string();
    }
    if r.target.starts_with("sys:") {
        return crate::search::find_sys_command(&r.target)
            .map(|cmd| cmd.subtitle)
            .unwrap_or("系统命令")
            .to_string();
    }
    if r.target.starts_with("win:") {
        return "已打开窗口".to_string();
    }
    if is_uwp_target(&r.target) {
        return "Windows 应用".to_string();
    }
    if is_web_query_row(r) {
        return "回车在浏览器中打开".to_string();
    }
    r.target.clone()
}

/// Subtitle for a rendered SearchList row, switching to an inline confirmation prompt while the
/// selected destructive system command is awaiting a second Enter press, and enriching `win:`
/// rows with the process name from the active window snapshot.
pub fn result_row_subtitle(state: &UiState, r: &SearchResult, is_selected: bool) -> String {
    if is_selected && state.is_confirming_target(&r.target) {
        if let Some(cmd) = crate::search::find_sys_command(&r.target) {
            return format!("再次按 Enter 确认{} · Esc 取消", cmd.name);
        }
        return "再次按 Enter 确认执行 · Esc 取消".to_string();
    }
    if r.target.starts_with("win:") {
        if let Some(win) = state.open_window_for_target(&r.target)
            && !win.process_name.trim().is_empty()
        {
            return format!("{} · 已打开窗口", win.process_name.trim());
        }
        return "已打开窗口".to_string();
    }
    result_subtitle(r)
}

/// Title + optional guidance line for the SearchList empty state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchEmptyCopy {
    pub title: String,
    pub subtitle: String,
}

/// Copy for the empty SearchList. `subtitle` is empty while a search is still in flight.
pub fn search_empty_copy(state: &UiState) -> SearchEmptyCopy {
    if state.search_pending {
        return SearchEmptyCopy {
            title: "正在搜索…".to_string(),
            subtitle: String::new(),
        };
    }
    if state.query.trim().is_empty() {
        return SearchEmptyCopy {
            title: "输入关键词开始搜索".to_string(),
            subtitle: "支持算式、> 命令、? 在线搜索".to_string(),
        };
    }
    let q = state.query.trim();
    if let Some(filter) = crate::search::parse_window_filter(q) {
        return if filter.is_empty() {
            SearchEmptyCopy {
                title: "没有找到可切换的打开窗口".to_string(),
                subtitle: "当前没有符合条件的桌面窗口".to_string(),
            }
        } else {
            SearchEmptyCopy {
                title: format!("没有找到匹配「{filter}」的窗口"),
                subtitle: "请检查窗口标题或进程名，或删除 < 进行全局搜索".to_string(),
            }
        };
    }
    let subtitle = if state.everything_running() {
        "在搜索框最前面加 ? 可在线搜索".to_string()
    } else {
        "Everything 未运行，只搜了应用和快捷方式；加 ? 可在线搜索".to_string()
    };
    SearchEmptyCopy {
        title: format!("没有找到「{q}」"),
        subtitle,
    }
}

/// Maps raw OS/launch errors from `EverythingStatus::StartFailed` to concise Simplified Chinese.
fn localize_everything_error(error: &str) -> Cow<'_, str> {
    let trimmed = error.trim();
    if trimmed.is_empty() {
        return Cow::Borrowed("未知原因");
    }
    if !trimmed.is_ascii() {
        return Cow::Borrowed(trimmed);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("uac")
        || lower.contains("elevation")
        || lower.contains("permission")
        || lower.contains("access is denied")
        || lower.contains("access denied")
    {
        Cow::Borrowed("权限不足或管理员提权被取消")
    } else if lower.contains("not found") || lower.contains("cannot find") {
        Cow::Borrowed("未找到可执行文件")
    } else if lower.contains("timeout") || lower.contains("timed out") {
        Cow::Borrowed("启动超时，未检测到响应")
    } else {
        Cow::Borrowed("无法启动程序，请检查路径或权限")
    }
}

/// Plain Chinese subtitle for Settings row 5 describing each `EverythingStatus` state.
pub fn everything_settings_subtitle(
    status: &crate::everything_mgr::EverythingStatus,
) -> Cow<'static, str> {
    use crate::everything_mgr::EverythingStatus;
    match status {
        EverythingStatus::Running => Cow::Borrowed("已就绪，支持全盘文件搜索"),
        EverythingStatus::Starting(_) => Cow::Borrowed("正在启动 Everything，请稍候…"),
        EverythingStatus::StartFailed { error, .. } => {
            if error.trim().is_empty() {
                Cow::Borrowed("启动失败，仅搜索快捷方式与已安装应用")
            } else {
                Cow::Owned(format!("启动失败：{}", localize_everything_error(error)))
            }
        }
        EverythingStatus::NotInstalled => {
            Cow::Borrowed("未找到 Everything，可选择本地 Everything.exe")
        }
    }
}

/// Button label for Settings row 5, or `None` when Everything is `Running` (badge shown instead).
pub fn everything_settings_button_label(
    status: &crate::everything_mgr::EverythingStatus,
) -> Option<&'static str> {
    use crate::everything_mgr::EverythingStatus;
    match status {
        EverythingStatus::Running => None,
        EverythingStatus::Starting(_) => Some("正在启动…"),
        EverythingStatus::StartFailed { .. } => Some("重新启动"),
        EverythingStatus::NotInstalled => Some("选择程序"),
    }
}

/// Footer hint for the SearchList view, contextual to what the user is looking at.
pub fn search_list_footer_hint(state: &UiState) -> String {
    if state.results.is_empty() {
        return "Esc 返回".to_string();
    }
    let (win_w, _) = state.window_size();
    // Hovering a quick button on the selected row explains what it does before the click.
    if let (Some((hx, hy)), Some(vr)) = (state.hover_pos, state.selected_visible_row()) {
        let r = &state.results[state.list_sel];
        let (pin_r, reveal_r) = super::layout::list_quick_btn_rects_w(vr, win_w);
        if result_can_pin(r) && pin_r.contains(hx, hy) {
            return if state.is_target_pinned(&r.target) {
                "点击取消固定".to_string()
            } else {
                "点击固定到主面板".to_string()
            };
        }
        if result_can_reveal(r) && reveal_r.contains(hx, hy) {
            return "点击在资源管理器中显示".to_string();
        }
        if result_can_close_window(r) && reveal_r.contains(hx, hy) {
            return "点击关闭窗口".to_string();
        }
    }
    // While typing a `?` web query, teach the active default engine and enabled keyword prefixes.
    let trimmed = state.query.trim_start();
    if trimmed.starts_with('?') || trimmed.starts_with('？') {
        return format_web_search_footer_hint(&state.web_engines, win_w);
    }
    let Some(r) = state.results.get(state.list_sel) else {
        return "Esc 返回".to_string();
    };
    if state.is_confirming_target(&r.target) {
        return "↵ 确认执行   Esc 取消确认".to_string();
    }
    if r.target.starts_with("calc:") {
        return "↵ 复制计算结果   Esc 返回".to_string();
    }
    if r.target == "cmd:" {
        return "输入命令后回车   Esc 返回".to_string();
    }
    if r.target.starts_with("cmd:") {
        return "↵ 运行命令   Esc 返回".to_string();
    }
    if r.target.starts_with("ms-settings:") {
        return "↑↓ 选择   ↵ 打开设置   Esc 返回".to_string();
    }
    if r.target.starts_with("sys:") {
        return if state.settings.confirm_sys_commands
            && crate::search::is_destructive_sys_target(&r.target)
        {
            "↑↓ 选择   ↵ 二次确认执行   Esc 返回".to_string()
        } else {
            "↑↓ 选择   ↵ 执行系统命令   Esc 返回".to_string()
        };
    }
    if r.target.starts_with("win:") {
        return "↑↓ 选择   ↵ 切换窗口   Esc 返回".to_string();
    }
    if result_supports_action_panel(r) {
        "↑↓ 选择   ↵ 打开   Tab 更多操作   Esc 返回".to_string()
    } else {
        "↑↓ 选择   ↵ 打开   Esc 返回".to_string()
    }
}

/// Tab-specific footer keyboard hints for `AddView`.
pub fn add_view_footer_hint(tab: super::types::AddTab, has_filter: bool) -> &'static str {
    match tab {
        super::types::AddTab::Software if has_filter => {
            "输入筛选   ↑↓←→ 选择   ↵ 固定/移除   Tab 切页   Esc 清空筛选"
        }
        super::types::AddTab::Software => {
            "输入筛选   ↑↓←→ 选择   ↵ 固定/移除   Tab 切页   Esc 返回"
        }
        super::types::AddTab::Url => "Tab 切换输入框   Ctrl+Tab 切页   ↵ 添加   Esc 返回",
        super::types::AddTab::Files => "←→ 选择   ↵ 打开选择框   Tab 切页   Esc 返回",
    }
}

/// Footer keyboard hint for `ViewMode::Settings`.
pub fn settings_footer_hint() -> &'static str {
    "↑↓ 选择设置项   ←→ 调整   ↵ 确认/切换行列   Esc 返回"
}

/// Footer banner or keyboard hint for `ViewMode::WebEngines` list view.
pub fn web_engine_footer_hint(state: &UiState) -> String {
    if let Some(err) = &state.web_engine_error {
        return err.clone();
    }
    match state.pending_web_engine_confirm {
        Some(super::types::WebEngineConfirm::Reset) => {
            "再次点击或按 R / Enter 确认恢复默认 · Esc 取消".to_string()
        }
        Some(super::types::WebEngineConfirm::Delete(id)) => {
            if let Some(eng) = state.web_engines.iter().find(|e| e.id == id) {
                format!(
                    "再次点击或按 Del / Enter 确认删除「{}」 · Esc 取消",
                    eng.label
                )
            } else {
                "再次点击或按 Del / Enter 确认删除 · Esc 取消".to_string()
            }
        }
        None => {
            "↑↓ 选择  ↵ 编辑  N 添加  Space 启停  D 默认  Ctrl+↑↓ 排序  Del 删除  R 重置  Esc 返回"
                .to_string()
        }
    }
}

/// Footer keyboard hint for `ViewMode::EditShortcut`.
pub fn edit_shortcut_footer_hint() -> &'static str {
    "Tab 切换输入框   ↵ 保存   Esc 取消"
}

/// Concise Simplified Chinese summary for Settings row 11 (`应用索引源`).
pub fn app_sources_settings_subtitle(settings: &AppSettings, sources: &[AppScanSource]) -> String {
    let builtin_on = usize::from(settings.scan_start_menu)
        + usize::from(settings.scan_desktop)
        + usize::from(settings.scan_uwp_apps);
    let custom_on = sources.iter().filter(|s| s.enabled).count();
    let path_status = if settings.scan_path_env {
        "已启用"
    } else {
        "未启用"
    };
    format!("内置 {builtin_on}/3 · 自定义 {custom_on} 个 · PATH {path_status}")
}

/// Footer banner or keyboard hint for `ViewMode::AppSources`.
pub fn app_sources_footer_hint(state: &UiState) -> String {
    if let Some(err) = &state.app_sources_error {
        return err.clone();
    }
    "↑↓ 选择   Space/↵ 启停   N 添加文件夹   Del 删除   R 立即扫描   Esc 返回".to_string()
}

/// Estimates logical pixel width of a short footer text segment at `F_SMALL` (11px).
fn estimate_footer_text_width(s: &str) -> i32 {
    s.chars().map(|c| if c.is_ascii() { 7 } else { 12 }).sum()
}

/// Width-aware footer keyboard hint for `ViewMode::Grid`.
///
/// Joins segments in priority order and drops lower-priority trailing segments at segment
/// boundaries when the badge-adjusted footer width is tight (e.g. `4×2` = `424px`), while always
/// keeping at least the core navigation and launch hints (`↑↓←→ 选择` and `↵ 打开`).
pub fn grid_footer_hint(state: &UiState) -> String {
    let (win_w, win_h) = state.window_size();
    let supports_action_panel = state
        .shortcuts
        .get(state.grid_sel)
        .is_some_and(shortcut_supports_action_panel);
    format_grid_footer_hint(
        win_w,
        win_h,
        state.update_pending(),
        state.storage_temporary,
        supports_action_panel,
    )
}

pub fn format_grid_footer_hint(
    win_w: i32,
    win_h: i32,
    has_update_chip: bool,
    has_temp_badge: bool,
    supports_action_panel: bool,
) -> String {
    const SEP: &str = "   ";
    const SEP_W: i32 = 16;
    const SEGMENTS_WITH_ACTION_PANEL: [&str; 5] = [
        "↑↓←→ 选择",
        "↵ 打开",
        "Tab 更多操作",
        "拖动排序",
        "右键管理",
    ];
    const SEGMENTS_WITHOUT_ACTION_PANEL: [&str; 4] =
        ["↑↓←→ 选择", "↵ 打开", "拖动排序", "右键管理"];
    const MIN_SEGMENTS: usize = 2;

    let segments: &[&str] = if supports_action_panel {
        &SEGMENTS_WITH_ACTION_PANEL
    } else {
        &SEGMENTS_WITHOUT_ACTION_PANEL
    };

    let hint_right = super::layout::footer_hint_right_for_size(
        win_w,
        win_h,
        true,
        has_update_chip,
        has_temp_badge,
    );
    let max_w = hint_right - super::layout::OUTER_PAD;

    let mut parts: Vec<&str> = Vec::with_capacity(segments.len());
    let mut used_w = 0;
    for (idx, &seg) in segments.iter().enumerate() {
        let seg_w = estimate_footer_text_width(seg);
        let next_w = if parts.is_empty() {
            seg_w
        } else {
            used_w + SEP_W + seg_w
        };
        if idx >= MIN_SEGMENTS && next_w > max_w {
            break;
        }
        parts.push(seg);
        used_w = next_w;
    }

    parts.join(SEP)
}

/// Formats the `?` web search footer hint dynamically from the cached engine list:
/// shows the active default engine first (`? <label>`), followed by enabled keyword prefixes
/// (`?<kw> <label>`) in priority order that fit within `win_w`, ending with `Esc 返回`.
pub fn format_web_search_footer_hint(engines: &[crate::model::WebEngine], win_w: i32) -> String {
    const SEP: &str = "   ";
    const SEP_W: i32 = 16;
    const TAIL: &str = "Esc 返回";
    let tail_w = estimate_footer_text_width(TAIL);
    // Available horizontal budget inside the footer (left padding + gear button margin on right).
    let max_w = (win_w - super::layout::OUTER_PAD * 2 - 48).max(tail_w + 40);

    let default_eng = engines
        .iter()
        .find(|e| e.enabled && e.is_default)
        .or_else(|| engines.iter().find(|e| e.enabled && e.keyword.is_empty()))
        .or_else(|| engines.iter().find(|e| e.enabled));

    let mut parts: Vec<String> = Vec::new();
    let mut used_w = tail_w;

    if let Some(def) = default_eng {
        let seg = format!("? {}", def.label);
        let w = estimate_footer_text_width(&seg) + SEP_W;
        if used_w + w <= max_w || parts.is_empty() {
            parts.push(seg);
            used_w += w;
        }
    }

    for eng in engines {
        if !eng.enabled || eng.keyword.is_empty() {
            continue;
        }
        if default_eng.is_some_and(|d| d.id == eng.id) {
            continue;
        }
        let seg = format!("?{} {}", eng.keyword, eng.label);
        let w = estimate_footer_text_width(&seg) + SEP_W;
        if used_w + w > max_w {
            break;
        }
        parts.push(seg);
        used_w += w;
    }

    parts.push(TAIL.to_string());
    parts.join(SEP)
}

impl UiState {
    /// Recent-search chips appear in the empty state when history exists and nothing is pending.
    pub fn recent_chips_visible(&self) -> bool {
        self.results.is_empty() && !self.search_pending && !self.recent_searches.is_empty()
    }

    /// Number of recent-search chips currently rendered.
    pub fn visible_recent_count(&self) -> usize {
        self.recent_searches.len().min(RECENT_MAX)
    }

    /// View-row index (0..list_visible_rows) of the selected result, if it is on screen.
    pub fn selected_visible_row(&self) -> Option<usize> {
        if self.list_sel >= self.results.len() || self.list_sel < self.list_scroll {
            return None;
        }
        let vr = self.list_sel - self.list_scroll;
        (vr < self.list_visible_rows()).then_some(vr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ResultSource, ShortcutKind};
    use crate::ui_state::{Key, UiCommand, ViewMode, list_quick_btn_rects_w};

    fn row(name: &str, target: &str, kind: ShortcutKind, source: ResultSource) -> SearchResult {
        SearchResult {
            id: None,
            name: name.to_string(),
            target: target.to_string(),
            kind,
            source,
            score: 100,
            use_count: 0,
        }
    }

    fn calc_row() -> SearchResult {
        row("= 3", "calc:3", ShortcutKind::File, ResultSource::Shortcut)
    }

    fn web_row() -> SearchResult {
        row(
            "Google 搜索：rust",
            "https://www.google.com/search?q=rust",
            ShortcutKind::Url,
            ResultSource::Shortcut,
        )
    }

    fn file_row() -> SearchResult {
        row(
            "notes.txt",
            r"C:\notes.txt",
            ShortcutKind::File,
            ResultSource::Everything,
        )
    }

    #[test]
    fn virtual_rows_describe_enter_action_instead_of_schemes() {
        let calc = calc_row();
        assert_eq!(result_subtitle(&calc), "回车复制计算结果");
        assert!(!result_can_pin(&calc));
        assert!(!result_can_reveal(&calc));
        assert!(!result_supports_action_panel(&calc));
        assert!(!result_subtitle(&calc).contains("calc:"));

        let cmd_empty = row(
            "命令模式：输入命令或路径后回车",
            "cmd:",
            ShortcutKind::App,
            ResultSource::Shortcut,
        );
        assert_eq!(result_subtitle(&cmd_empty), "输入命令后回车");
        assert!(!result_can_pin(&cmd_empty));

        let cmd = row(
            "运行命令：ipconfig /all",
            "cmd:ipconfig /all",
            ShortcutKind::App,
            ResultSource::Shortcut,
        );
        assert_eq!(result_subtitle(&cmd), "回车运行命令");
        assert!(!result_subtitle(&cmd).contains("cmd:"));
        assert!(!result_supports_action_panel(&cmd));

        let settings = row(
            "显示设置",
            "ms-settings:display",
            ShortcutKind::App,
            ResultSource::InstalledApp,
        );
        assert_eq!(result_subtitle(&settings), "Windows 设置");
        assert!(!result_subtitle(&settings).contains("ms-settings:"));
        assert!(!result_can_pin(&settings));
        assert!(!result_supports_action_panel(&settings));

        let web = web_row();
        assert_eq!(result_subtitle(&web), "回车在浏览器中打开");
        assert!(result_can_pin(&web));
        assert!(!result_can_reveal(&web));
        assert!(!result_supports_action_panel(&web));

        let direct = row(
            "打开网址：github.com",
            "https://github.com",
            ShortcutKind::Url,
            ResultSource::Shortcut,
        );
        assert_eq!(result_subtitle(&direct), "回车在浏览器中打开");

        // A user-pinned bookmark keeps its URL visible as the subtitle.
        let bookmark = row(
            "GitHub",
            "https://github.com",
            ShortcutKind::Url,
            ResultSource::Shortcut,
        );
        assert_eq!(result_subtitle(&bookmark), "https://github.com");

        let file = file_row();
        assert_eq!(result_subtitle(&file), r"C:\notes.txt");
        assert!(result_can_pin(&file));
        assert!(result_can_reveal(&file));
        assert!(result_supports_action_panel(&file));
    }

    #[test]
    fn empty_state_copy_covers_blank_pending_no_match_and_offline() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            ..Default::default()
        };

        let blank = search_empty_copy(&s);
        assert_eq!(blank.title, "输入关键词开始搜索");
        assert_eq!(blank.subtitle, "支持算式、> 命令、? 在线搜索");

        s.query = "   ".into();
        assert_eq!(search_empty_copy(&s), blank);

        s.query = "qqzzxxjj".into();
        s.search_pending = true;
        let pending = search_empty_copy(&s);
        assert_eq!(pending.title, "正在搜索…");
        assert!(pending.subtitle.is_empty());

        s.search_pending = false;
        s.everything_status = crate::everything_mgr::EverythingStatus::Running;
        let no_match = search_empty_copy(&s);
        assert_eq!(no_match.title, "没有找到「qqzzxxjj」");
        assert_eq!(no_match.subtitle, "在搜索框最前面加 ? 可在线搜索");

        s.everything_status = crate::everything_mgr::EverythingStatus::NotInstalled;
        let offline = search_empty_copy(&s);
        assert_eq!(offline.title, "没有找到「qqzzxxjj」");
        assert!(offline.subtitle.contains("Everything 未运行"));
        assert!(offline.subtitle.contains('?'));
    }

    #[test]
    fn everything_settings_copy_distinguishes_all_four_states() {
        use crate::everything_mgr::EverythingStatus;
        use std::path::PathBuf;

        let running = EverythingStatus::Running;
        let starting = EverythingStatus::Starting(PathBuf::from(r"C:\Everything.exe"));
        let failed = EverythingStatus::StartFailed {
            path: PathBuf::from(r"C:\Everything.exe"),
            error: "access denied".into(),
        };
        let not_installed = EverythingStatus::NotInstalled;

        let subs = [
            everything_settings_subtitle(&running),
            everything_settings_subtitle(&starting),
            everything_settings_subtitle(&failed),
            everything_settings_subtitle(&not_installed),
        ];
        // All four subtitles must be distinct non-empty plain Chinese strings.
        for i in 0..subs.len() {
            assert!(!subs[i].is_empty());
            for j in (i + 1)..subs.len() {
                assert_ne!(subs[i], subs[j]);
            }
        }
        assert!(subs[0].contains("已就绪"));
        assert!(subs[1].contains("正在启动"));
        assert!(subs[2].contains("启动失败："));
        assert!(subs[2].contains("权限"));
        assert!(subs[3].contains("未找到 Everything"));

        // Preserves already-localized Chinese StartFailed reasons verbatim.
        let zh_failed = EverythingStatus::StartFailed {
            path: PathBuf::from(r"C:\Everything.exe"),
            error: "启动超时，未检测到 Everything 响应".into(),
        };
        assert_eq!(
            everything_settings_subtitle(&zh_failed),
            "启动失败：启动超时，未检测到 Everything 响应"
        );

        // Empty error falls back to concise offline explanation.
        let empty_failed = EverythingStatus::StartFailed {
            path: PathBuf::new(),
            error: String::new(),
        };
        assert_eq!(
            everything_settings_subtitle(&empty_failed),
            "启动失败，仅搜索快捷方式与已安装应用"
        );

        assert_eq!(everything_settings_button_label(&running), None);
        assert_eq!(
            everything_settings_button_label(&starting),
            Some("正在启动…")
        );
        assert_eq!(everything_settings_button_label(&failed), Some("重新启动"));
        assert_eq!(
            everything_settings_button_label(&not_installed),
            Some("选择程序")
        );
    }

    #[test]
    fn sync_everything_running_upgrades_without_clobbering_offline_details() {
        use crate::everything_mgr::EverythingStatus;
        use std::path::PathBuf;

        let mut s = UiState {
            everything_status: EverythingStatus::NotInstalled,
            ..Default::default()
        };
        s.sync_everything_running(false);
        assert_eq!(s.everything_status, EverythingStatus::NotInstalled);

        let failed = EverythingStatus::StartFailed {
            path: PathBuf::from(r"C:\Everything.exe"),
            error: "timeout".into(),
        };
        s.everything_status = failed.clone();
        s.sync_everything_running(false);
        assert_eq!(s.everything_status, failed);

        let starting = EverythingStatus::Starting(PathBuf::from(r"C:\Everything.exe"));
        s.everything_status = starting.clone();
        s.sync_everything_running(false);
        assert_eq!(s.everything_status, starting);

        // Live search confirming Everything is running upgrades any offline state.
        s.sync_everything_running(true);
        assert_eq!(s.everything_status, EverythingStatus::Running);
        assert!(s.everything_running());

        // Dropping from Running transitions to StartFailed so Settings offers retry.
        s.sync_everything_running(false);
        assert!(!s.everything_running());
        assert!(matches!(
            s.everything_status,
            EverythingStatus::StartFailed { .. }
        ));
    }

    #[test]
    fn footer_hint_context_switches_with_selection_hover_and_mode() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "readme".into(),
            results: vec![file_row()],
            ..Default::default()
        };
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 打开   Tab 更多操作   Esc 返回"
        );

        // Hovering the quick buttons explains them before the click.
        let (pin_r, reveal_r) = list_quick_btn_rects_w(0, s.window_size().0);
        s.hover_pos = Some((pin_r.left + 2, pin_r.top + 2));
        assert_eq!(search_list_footer_hint(&s), "点击固定到主面板");
        s.shortcuts.push(crate::model::Shortcut {
            id: 1,
            name: "notes.txt".into(),
            target: r"C:\notes.txt".into(),
            kind: ShortcutKind::File,
            icon_path: None,
            sort_order: 0,
            grid_col: None,
            grid_row: None,
            use_count: 0,
            last_used: None,
            created_at: 0,
        });
        assert_eq!(search_list_footer_hint(&s), "点击取消固定");
        s.hover_pos = Some((reveal_r.left + 2, reveal_r.top + 2));
        assert_eq!(search_list_footer_hint(&s), "点击在资源管理器中显示");
        s.hover_pos = None;

        // Selection-dependent verbs for virtual rows.
        s.query = "1+2".into();
        s.results = vec![calc_row()];
        assert_eq!(search_list_footer_hint(&s), "↵ 复制计算结果   Esc 返回");

        s.query = "> ipconfig".into();
        s.results = vec![row(
            "运行命令：ipconfig",
            "cmd:ipconfig",
            ShortcutKind::App,
            ResultSource::Shortcut,
        )];
        assert_eq!(search_list_footer_hint(&s), "↵ 运行命令   Esc 返回");

        s.query = ">".into();
        s.results = vec![row(
            "命令模式：输入命令或路径后回车",
            "cmd:",
            ShortcutKind::App,
            ResultSource::Shortcut,
        )];
        assert_eq!(search_list_footer_hint(&s), "输入命令后回车   Esc 返回");

        s.query = "display".into();
        s.results = vec![row(
            "显示设置",
            "ms-settings:display",
            ShortcutKind::App,
            ResultSource::InstalledApp,
        )];
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 打开设置   Esc 返回"
        );

        // URL rows have no meaningful Tab action panel, so the hint drops it.
        s.query = "?gg rust".into();
        s.results = vec![web_row()];
        let web_hint = search_list_footer_hint(&s);
        assert!(web_hint.starts_with("? Google AI"));
        for engine in ["?gg Google", "?bd 百度", "?gh GitHub", "?fy 翻译"] {
            assert!(web_hint.contains(engine), "missing {engine} in {web_hint}");
        }
        assert!(web_hint.ends_with("Esc 返回"));
        assert!(!web_hint.contains("Tab"));

        s.query = "github.com".into();
        s.results = vec![row(
            "打开网址：github.com",
            "https://github.com",
            ShortcutKind::Url,
            ResultSource::Shortcut,
        )];
        assert_eq!(search_list_footer_hint(&s), "↑↓ 选择   ↵ 打开   Esc 返回");

        // Empty list always falls back to the exit hint.
        s.results.clear();
        assert_eq!(search_list_footer_hint(&s), "Esc 返回");
    }

    #[test]
    fn dynamic_web_footer_hint_reflects_default_disabled_custom_and_width() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "? rust".into(),
            results: vec![web_row()],
            ..Default::default()
        };

        // Switch default to Google (`gg`) and disable Baidu (`bd`).
        s.web_engines[0].is_default = false;
        s.web_engines[1].is_default = true;
        s.web_engines[2].enabled = false;
        s.web_engines.push(crate::model::WebEngine {
            id: 99,
            keyword: "so".into(),
            label: "StackOverflow".into(),
            url_template: "https://stackoverflow.com/search?q={q}".into(),
            home_url: "https://stackoverflow.com/".into(),
            is_default: false,
            enabled: true,
            sort_order: 5,
        });

        let hint = search_list_footer_hint(&s);
        assert!(hint.starts_with("? Google"));
        assert!(
            !hint.contains("?bd"),
            "disabled engine must be omitted: {hint}"
        );
        assert!(hint.contains("?gh GitHub"));
        assert!(hint.contains("?so StackOverflow"));
        assert!(hint.ends_with("Esc 返回"));

        // Narrow width truncates extra engines while keeping default and `Esc 返回`.
        let narrow = format_web_search_footer_hint(&s.web_engines, 360);
        assert!(narrow.starts_with("? Google"));
        assert!(narrow.ends_with("Esc 返回"));
        assert!(narrow.len() < hint.len());
    }

    #[test]
    fn virtual_and_url_rows_are_inert_for_action_panel_and_reveal() {
        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "1+2".into(),
            results: vec![calc_row()],
            ..Default::default()
        };
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::SearchList);
        let (pin, reveal) = list_quick_btn_rects_w(0, s.window_size().0);
        assert_eq!(s.hit_test_list_quick_btn(pin.left + 2, pin.top + 2), None);
        assert_eq!(
            s.hit_test_list_quick_btn(reveal.left + 2, reveal.top + 2),
            None
        );
        assert_eq!(s.selected_visible_row(), Some(0));

        s.query = "?gg rust".into();
        s.results = vec![web_row()];
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(
            s.hit_test_list_quick_btn(pin.left + 2, pin.top + 2),
            Some((0, crate::ui_state::ListQuickBtn::Pin))
        );
        assert_eq!(
            s.hit_test_list_quick_btn(reveal.left + 2, reveal.top + 2),
            None
        );

        // Off-screen selection has no visible row.
        s.list_scroll = 1;
        assert_eq!(s.selected_visible_row(), None);
    }

    #[test]
    fn sys_rows_are_virtual_never_leak_scheme_and_show_confirmation_copy() {
        let lock = row(
            "锁屏",
            "sys:lock",
            ShortcutKind::App,
            ResultSource::InstalledApp,
        );
        assert!(is_virtual_target(&lock.target));
        assert!(!result_can_pin(&lock));
        assert!(!result_can_reveal(&lock));
        assert!(!result_supports_action_panel(&lock));
        let lock_sub = result_subtitle(&lock);
        assert_eq!(lock_sub, "锁定当前会话");
        assert!(!lock_sub.contains("sys:"));

        let shutdown = row(
            "关机",
            "sys:shutdown",
            ShortcutKind::App,
            ResultSource::InstalledApp,
        );
        assert!(is_virtual_target(&shutdown.target));
        assert!(!result_can_pin(&shutdown));
        assert!(!result_can_reveal(&shutdown));
        assert!(!result_supports_action_panel(&shutdown));
        assert_eq!(result_subtitle(&shutdown), "关闭电脑");
        assert!(!result_subtitle(&shutdown).contains("sys:"));

        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "shutdown".into(),
            results: vec![shutdown.clone(), lock.clone()],
            ..Default::default()
        };

        // Confirmation enabled by default: destructive row hints two-step confirmation.
        assert_eq!(result_row_subtitle(&s, &shutdown, true), "关闭电脑");
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 二次确认执行   Esc 返回"
        );

        // Armed for confirmation: subtitle and footer switch to inline confirmation prompt.
        s.pending_confirm_target = Some("sys:shutdown".into());
        let armed_sub = result_row_subtitle(&s, &shutdown, true);
        assert!(armed_sub.contains("再次按 Enter 确认关机"));
        assert!(!armed_sub.contains("sys:"));
        assert_eq!(result_row_subtitle(&s, &shutdown, false), "关闭电脑");
        assert_eq!(search_list_footer_hint(&s), "↵ 确认执行   Esc 取消确认");

        // Non-destructive row hints immediate execution.
        s.pending_confirm_target = None;
        s.list_sel = 1;
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 执行系统命令   Esc 返回"
        );

        // Confirmation disabled in settings: destructive row also hints immediate execution.
        s.list_sel = 0;
        s.settings.confirm_sys_commands = false;
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 执行系统命令   Esc 返回"
        );
    }

    #[test]
    fn uwp_rows_hide_appsfolder_scheme_allow_pin_and_disable_file_actions() {
        let uwp = row(
            "计算器",
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            ShortcutKind::App,
            ResultSource::InstalledApp,
        );
        assert!(is_uwp_target(&uwp.target));
        assert!(!is_virtual_target(&uwp.target));
        assert!(result_can_pin(&uwp));
        assert!(!result_can_reveal(&uwp));
        assert!(!result_supports_action_panel(&uwp));

        let sub = result_subtitle(&uwp);
        assert_eq!(sub, "Windows 应用");
        assert!(!sub.to_ascii_lowercase().contains("shell:appsfolder"));

        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "计算器".into(),
            results: vec![uwp],
            ..Default::default()
        };
        assert_eq!(search_list_footer_hint(&s), "↑↓ 选择   ↵ 打开   Esc 返回");
        assert_eq!(s.handle_key(Key::Tab), UiCommand::None);
        assert_eq!(s.view, ViewMode::SearchList);

        let (pin, reveal) = list_quick_btn_rects_w(0, s.window_size().0);
        assert_eq!(
            s.hit_test_list_quick_btn(pin.left + 2, pin.top + 2),
            Some((0, crate::ui_state::ListQuickBtn::Pin))
        );
        assert_eq!(
            s.hit_test_list_quick_btn(reveal.left + 2, reveal.top + 2),
            None
        );
    }

    #[test]
    fn grid_footer_hint_adapts_to_narrow_4x2_width_and_badges() {
        let sample_info = || crate::updater::UpdateInfo {
            version: "2026.0501.120000".into(),
            notes: String::new(),
            html_url: "https://example.com/release".into(),
            installer_name: "rs-launcher-setup.exe".into(),
            installer_url: "https://example.com/setup.exe".into(),
            installer_sha256: Some("0".repeat(64)),
        };

        let mut s = UiState {
            shortcuts: vec![Shortcut {
                id: 1,
                name: "Notes".into(),
                target: r"C:\Notes.txt".into(),
                kind: ShortcutKind::File,
                icon_path: None,
                sort_order: 0,
                use_count: 0,
                last_used: None,
                created_at: 0,
                grid_col: None,
                grid_row: None,
            }],
            ..Default::default()
        };
        // Default 7x4 (720x440) keeps the full hint even when both badges are shown.
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   Tab 更多操作   拖动排序   右键管理"
        );
        s.update_status = crate::updater::UpdateStatus::Available(sample_info());
        s.storage_temporary = true;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   Tab 更多操作   拖动排序   右键管理"
        );

        // Shrink to minimum 4x2 (424x280) and verify progressive segment dropping.
        s.settings.grid_cols = 4;
        s.settings.grid_rows = 2;
        s.update_status = crate::updater::UpdateStatus::Idle;
        s.storage_temporary = false;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   Tab 更多操作   拖动排序"
        );

        // With update chip only.
        s.update_status = crate::updater::UpdateStatus::Ready {
            info: sample_info(),
            installer_path: std::path::PathBuf::from(r"C:\setup.exe"),
        };
        assert_eq!(grid_footer_hint(&s), "↑↓←→ 选择   ↵ 打开   Tab 更多操作");

        // With temporary storage badge only.
        s.update_status = crate::updater::UpdateStatus::Idle;
        s.storage_temporary = true;
        assert_eq!(grid_footer_hint(&s), "↑↓←→ 选择   ↵ 打开   Tab 更多操作");

        // With both update chip and temporary storage badge at 424px:
        // always keeps core navigation and launch hints intact.
        s.update_status = crate::updater::UpdateStatus::Available(sample_info());
        assert_eq!(grid_footer_hint(&s), "↑↓←→ 选择   ↵ 打开");
    }

    #[test]
    fn grid_footer_hint_omits_tab_action_for_non_file_tiles() {
        let mk_shortcut = |id: i64, name: &str, target: &str, kind: ShortcutKind| Shortcut {
            id,
            name: name.into(),
            target: target.into(),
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

        // Local file shortcut includes "Tab 更多操作".
        s.grid_sel = 0;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   Tab 更多操作   拖动排序   右键管理"
        );

        // Pinned URL omits "Tab 更多操作".
        s.grid_sel = 1;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   拖动排序   右键管理"
        );

        // Pinned UWP app omits "Tab 更多操作".
        s.grid_sel = 2;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   拖动排序   右键管理"
        );

        // Add tile (grid_sel == shortcuts.len()) omits "Tab 更多操作".
        s.grid_sel = 3;
        assert_eq!(
            grid_footer_hint(&s),
            "↑↓←→ 选择   ↵ 打开   拖动排序   右键管理"
        );
    }

    #[test]
    fn open_window_virtual_presentation_close_button_and_snapshot_removal() {
        let win_row = row(
            "Cargo.toml - Visual Studio Code",
            "win:4242",
            ShortcutKind::App,
            ResultSource::OpenWindow,
        );
        assert!(is_virtual_target(&win_row.target));
        assert!(!result_can_pin(&win_row));
        assert!(!result_can_reveal(&win_row));
        assert!(!result_supports_action_panel(&win_row));
        assert!(result_can_close_window(&win_row));
        assert_eq!(result_subtitle(&win_row), "已打开窗口");
        assert!(!result_subtitle(&win_row).contains("win:"));

        let mut s = UiState {
            view: ViewMode::SearchList,
            query: "<code".into(),
            results: vec![win_row.clone()],
            ..Default::default()
        };
        s.set_open_windows(vec![crate::model::OpenWindow {
            hwnd: 4242,
            title: "Cargo.toml - Visual Studio Code".into(),
            process_name: "Code.exe".into(),
            exe_path: r"C:\Apps\VSCode\Code.exe".into(),
        }]);

        assert_eq!(
            result_row_subtitle(&s, &win_row, true),
            "Code.exe · 已打开窗口"
        );
        assert_eq!(s.result_icon_target(&win_row), r"C:\Apps\VSCode\Code.exe");
        assert_eq!(
            search_list_footer_hint(&s),
            "↑↓ 选择   ↵ 切换窗口   Esc 返回"
        );

        // Hovering and clicking the quick close button on the selected window row.
        let (pin_r, close_r) = list_quick_btn_rects_w(0, s.window_size().0);
        assert_eq!(
            s.hit_test_list_quick_btn(pin_r.left + 2, pin_r.top + 2),
            None
        );
        assert_eq!(
            s.hit_test_list_quick_btn(close_r.left + 2, close_r.top + 2),
            Some((0, crate::ui_state::ListQuickBtn::CloseWindow))
        );
        s.hover_pos = Some((close_r.left + 2, close_r.top + 2));
        assert_eq!(search_list_footer_hint(&s), "点击关闭窗口");

        assert_eq!(
            s.handle_click(close_r.left + 2, close_r.top + 2),
            UiCommand::CloseWindow(4242)
        );

        // Removing the closed window updates both snapshot and active results.
        assert!(s.remove_open_window(4242));
        assert!(s.open_windows.is_empty());
        assert!(s.results.is_empty());
        let empty_filtered = search_empty_copy(&s);
        assert_eq!(empty_filtered.title, "没有找到匹配「code」的窗口");

        s.query = "<".into();
        let empty_bare = search_empty_copy(&s);
        assert_eq!(empty_bare.title, "没有找到可切换的打开窗口");
    }

    #[test]
    fn app_sources_settings_subtitle_and_footer_hint_reflect_state() {
        let mut settings = AppSettings::default();
        let sources = vec![
            AppScanSource {
                id: 1,
                path: r"C:\Portable".into(),
                enabled: true,
                sort_order: 0,
            },
            AppScanSource {
                id: 2,
                path: r"D:\Games".into(),
                enabled: false,
                sort_order: 1,
            },
        ];

        assert_eq!(
            app_sources_settings_subtitle(&settings, &sources),
            "内置 3/4 · 自定义 1 个文件夹"
        );

        settings.scan_path_env = true;
        assert_eq!(
            app_sources_settings_subtitle(&settings, &sources),
            "内置 4/4 · 自定义 1 个文件夹"
        );

        let mut s = UiState::default();
        s.set_app_scan_sources(sources);
        s.open_app_sources();
        assert_eq!(
            app_sources_footer_hint(&s),
            "↑↓ 选择   Space/↵ 切换   A 添加   R 扫描   Esc 返回"
        );

        s.app_source_sel = crate::ui_state::BuiltinAppSource::COUNT;
        assert_eq!(
            app_sources_footer_hint(&s),
            "↑↓ 选择   Space/↵ 切换   Del 删除   A 添加   R 扫描   Esc 返回"
        );

        s.app_sources_error = Some("该文件夹已存在，请勿重复添加".into());
        assert_eq!(app_sources_footer_hint(&s), "该文件夹已存在，请勿重复添加");
    }
}
