//! Two-phase search orchestration combining instant in-memory matching (open window switcher,
//! web search, command mode, calculator, system commands, Windows Settings, shortcuts, and
//! installed/UWP apps) with debounced Everything IPC full-disk results.

pub mod calc;
pub mod everything_ipc;
pub mod ranking;
pub mod run_cmd;
pub mod scanner;
pub mod sys_cmd;
pub mod web;
pub mod win_settings;

pub use calc::{eval_expr, format_number, try_calc_result};
#[cfg(test)]
pub use everything_ipc::clear_query_cache;
pub use everything_ipc::{
    DEFAULT_EVERYTHING_TIMEOUT_MS, IpcQueryOutcome, build_everything_query_payload,
    is_everything_running, parse_everything_list_w, query_everything, query_everything_status,
    query_everything_with_timeout,
};
pub use ranking::{
    is_junk_path, is_launchable_ext, match_score, match_score_open_window, rank_results,
    rank_results_at, recency_bonus, strip_app_ext, usage_bonus,
};
pub use run_cmd::try_run_cmd_result;
pub use scanner::{AppScanConfig, default_app_scan_dirs, scan_dirs_for_apps, scan_installed_apps};
pub use sys_cmd::{
    SYS_COMMANDS, SysCommand, find_sys_command, is_destructive_sys_target, is_sys_target,
    matching_sys_commands,
};
pub use web::{
    WebSearchHit, default_web_engines, derive_home_url, encode_query_component, is_omnibox_url,
    is_valid_http_url, next_default_web_engine_id, parse_direct_url, parse_web_search,
    parse_web_search_with_engines, render_url_template,
};
pub use win_settings::{WIN_SETTINGS, WinSettingItem, matching_settings};

use crate::model::{OpenWindow, ResultSource, SearchResult, Shortcut, ShortcutKind, WebEngine};
use ranking::{
    current_unix_secs, file_name_part, filter_open_windows, rank_results_with_extras_at,
};

/// Parses `<` or full-width `＜` window-switcher prefix queries, returning the trimmed filter
/// body (`""` for bare `<` / `＜`).
pub fn parse_window_filter(query: &str) -> Option<&str> {
    let trimmed = query.trim();
    trimmed
        .strip_prefix('<')
        .or_else(|| trimmed.strip_prefix('＜'))
        .map(str::trim)
}

/// Result of `search_all_with_status`, exposing whether Everything IPC succeeded or timed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOutcome {
    pub results: Vec<SearchResult>,
    pub everything_running: bool,
    pub everything_timed_out: bool,
}

/// High-level search combining pinned shortcuts, open windows, scanned installed apps,
/// Windows Settings, calculator instant row, command mode, and Everything IPC.
pub fn search_all(
    query: &str,
    shortcuts: &[Shortcut],
    open_windows: &[OpenWindow],
    installed_apps: &[SearchResult],
    web_engines: &[WebEngine],
    max_results: usize,
) -> Vec<SearchResult> {
    search_all_with_status(
        query,
        shortcuts,
        open_windows,
        installed_apps,
        web_engines,
        max_results,
    )
    .results
}

/// Pure in-memory phase-1 search (window switcher, command mode, calculator, Windows Settings,
/// pinned shortcuts, open windows, and scanned installed apps). Returns `(results, skip_everything)`.
///
/// Designed to run synchronously on the UI thread immediately on each keystroke so instant
/// commands and expressions never block on the `30 ms` debounce or Everything IPC timeout.
pub fn search_instant(
    query: &str,
    shortcuts: &[Shortcut],
    open_windows: &[OpenWindow],
    installed_apps: &[SearchResult],
    web_engines: &[WebEngine],
    max_results: usize,
) -> (Vec<SearchResult>, bool) {
    let trimmed = query.trim();
    if max_results == 0 || trimmed.is_empty() {
        return (Vec::new(), true);
    }

    // Open-window switcher (`<` or `＜` prefix): pure in-memory snapshot, never hits Everything IPC.
    if let Some(filter) = parse_window_filter(trimmed) {
        return (filter_open_windows(filter, open_windows, max_results), true);
    }

    // Quick online web search (`?` or `？` prefix): return immediately without Everything IPC.
    if let Some(web_hit) = web::parse_web_search_with_engines(trimmed, web_engines) {
        return (vec![web::to_search_result(web_hit)], true);
    }

    // Command mode (`>` or `$` prefix): return pinned command row immediately without IPC noise.
    if let Some(cmd_row) = try_run_cmd_result(trimmed) {
        return (vec![cmd_row], true);
    }

    let mut builtin_hits = matching_sys_commands(trimmed);
    builtin_hits.extend(matching_settings(trimmed));
    let now = current_unix_secs();

    let mut results = rank_results_with_extras_at(
        trimmed,
        shortcuts,
        open_windows,
        installed_apps,
        &builtin_hits,
        &[],
        max_results,
        now,
    );

    if let Some(url_hit) = web::parse_direct_url(trimmed) {
        results.insert(0, web::to_search_result(url_hit));
        results.truncate(max_results);
    }

    let is_calc = if let Some(calc_row) = try_calc_result(trimmed) {
        results.insert(0, calc_row);
        results.truncate(max_results);
        true
    } else {
        false
    };

    (results, is_calc)
}

/// Same as `search_all`, but also reports Everything availability and timeout status.
pub fn search_all_with_status(
    query: &str,
    shortcuts: &[Shortcut],
    open_windows: &[OpenWindow],
    installed_apps: &[SearchResult],
    web_engines: &[WebEngine],
    max_results: usize,
) -> SearchOutcome {
    let trimmed = query.trim();
    if max_results == 0 || trimmed.is_empty() {
        return SearchOutcome {
            results: Vec::new(),
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    // Short-circuit open-window switcher (`<` or `＜` prefix) so it never calls Everything IPC.
    if let Some(filter) = parse_window_filter(trimmed) {
        return SearchOutcome {
            results: filter_open_windows(filter, open_windows, max_results),
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    // Short-circuit quick web search (`?` or `？` prefix) so `?` is never sent to Everything IPC.
    if let Some(web_hit) = web::parse_web_search_with_engines(trimmed, web_engines) {
        return SearchOutcome {
            results: vec![web::to_search_result(web_hit)],
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    // Short-circuit explicit command/calc modes so background calls never trigger Everything IPC.
    if let Some(cmd_row) = try_run_cmd_result(trimmed) {
        return SearchOutcome {
            results: vec![cmd_row],
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    let mut builtin_hits = matching_sys_commands(trimmed);
    builtin_hits.extend(matching_settings(trimmed));
    let now = current_unix_secs();

    if let Some(calc_row) = try_calc_result(trimmed) {
        let mut results = rank_results_with_extras_at(
            trimmed,
            shortcuts,
            open_windows,
            installed_apps,
            &builtin_hits,
            &[],
            max_results,
            now,
        );
        results.insert(0, calc_row);
        results.truncate(max_results);
        return SearchOutcome {
            results,
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    // Over-fetch so post-filtering noisy paths (`ranking::is_junk_path`) still leaves enough
    // Everything hits to fill `max_results`. Everything's IPC answer time is practically
    // independent of the requested count (measured 50 vs 800: within noise), and the extra
    // headroom matters when Everything runs from an unmanaged index without `exclude_folders`.
    let (raw_hits, everything_running, everything_timed_out) = match query_everything_status(
        trimmed,
        max_results.saturating_mul(4),
        DEFAULT_EVERYTHING_TIMEOUT_MS,
    ) {
        IpcQueryOutcome::Ok(hits) => (hits, true, false),
        IpcQueryOutcome::NotRunning => (Vec::new(), false, false),
        IpcQueryOutcome::Timeout => (Vec::new(), true, true),
    };

    let everything_hits: Vec<SearchResult> = raw_hits
        .into_iter()
        .map(|(path, is_dir)| {
            let name = file_name_part(&path).to_string();
            SearchResult {
                id: None,
                name,
                target: path,
                kind: if is_dir {
                    ShortcutKind::Folder
                } else {
                    ShortcutKind::File
                },
                source: ResultSource::Everything,
                score: 0,
                use_count: 0,
            }
        })
        .collect();

    let mut results = rank_results_with_extras_at(
        trimmed,
        shortcuts,
        open_windows,
        installed_apps,
        &builtin_hits,
        &everything_hits,
        max_results,
        now,
    );

    if let Some(url_hit) = web::parse_direct_url(trimmed) {
        results.insert(0, web::to_search_result(url_hit));
        results.truncate(max_results);
    }

    SearchOutcome {
        results,
        everything_running,
        everything_timed_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_instant_returns_calc_and_cmd_without_everything() {
        let engines = default_web_engines();
        let (calc_rows, skip_calc) = search_instant("5+19", &[], &[], &[], &engines, 10);
        assert!(skip_calc);
        assert_eq!(calc_rows.len(), 1);
        assert_eq!(calc_rows[0].target, "calc:24");

        let (cmd_rows, skip_cmd) = search_instant(">echo hi", &[], &[], &[], &engines, 10);
        assert!(skip_cmd);
        assert_eq!(cmd_rows.len(), 1);
        assert_eq!(cmd_rows[0].target, "cmd:echo hi");

        let (_, skip_normal) = search_instant("notepad", &[], &[], &[], &engines, 10);
        assert!(!skip_normal);
    }

    #[test]
    fn search_instant_routes_question_marks_to_web_search_without_everything() {
        let engines = default_web_engines();
        let (half, skip_half) = search_instant("? rust launcher", &[], &[], &[], &engines, 10);
        assert!(skip_half);
        assert_eq!(half.len(), 1);
        assert_eq!(
            half[0].target,
            "https://www.google.com/search?udm=50&q=rust%20launcher"
        );

        let (full, skip_full) = search_instant("？你好", &[], &[], &[], &engines, 10);
        assert!(skip_full);
        assert_eq!(full.len(), 1);
        assert!(
            full[0]
                .target
                .starts_with("https://www.google.com/search?udm=50&q=")
        );

        let (url_rows, skip_url) =
            search_instant("github.com/rust-lang/rust", &[], &[], &[], &engines, 10);
        assert!(!skip_url);
        assert_eq!(url_rows[0].target, "https://github.com/rust-lang/rust");
    }

    #[test]
    fn search_instant_and_all_rank_sleep_sys_command_above_power_settings() {
        for query in ["sleep", "睡眠"] {
            let (instant, _) = search_instant(query, &[], &[], &[], &default_web_engines(), 10);
            let sleep_pos = instant
                .iter()
                .position(|r| r.target == "sys:sleep")
                .expect("sys:sleep in search_instant");
            let settings_pos = instant
                .iter()
                .position(|r| r.target == "ms-settings:powersleep")
                .expect("ms-settings:powersleep still present");
            assert!(
                sleep_pos < settings_pos,
                "query `{query}`: sys:sleep ({sleep_pos}) should rank above ms-settings:powersleep ({settings_pos})"
            );

            let outcome = search_all_with_status(query, &[], &[], &[], &default_web_engines(), 10);
            let all_sleep_pos = outcome
                .results
                .iter()
                .position(|r| r.target == "sys:sleep")
                .expect("sys:sleep in search_all_with_status");
            let all_settings_pos = outcome
                .results
                .iter()
                .position(|r| r.target == "ms-settings:powersleep")
                .expect("ms-settings:powersleep in search_all_with_status");
            assert!(all_sleep_pos < all_settings_pos);
        }
    }

    #[test]
    fn search_instant_returns_all_system_commands_bilingually() {
        for (query, expected) in [
            ("lock", "sys:lock"),
            ("锁屏", "sys:lock"),
            ("hibernate", "sys:hibernate"),
            ("xiumian", "sys:hibernate"),
            ("restart", "sys:restart"),
            ("shutdown", "sys:shutdown"),
            ("sign out", "sys:signout"),
            ("recycle", "sys:recycle-open"),
            ("empty recycle", "sys:recycle-empty"),
        ] {
            let (rows, _) = search_instant(query, &[], &[], &[], &default_web_engines(), 10);
            assert!(
                rows.iter().any(|r| r.target == expected),
                "search_instant(`{query}`) missing `{expected}`"
            );
        }
    }

    #[test]
    fn search_instant_uses_custom_web_engines_list() {
        let mut engines = default_web_engines();
        engines[0].is_default = false;
        engines.push(WebEngine {
            id: 99,
            keyword: "so".into(),
            label: "Stack Overflow".into(),
            url_template: "https://stackoverflow.com/search?q={q}".into(),
            home_url: "https://stackoverflow.com/".into(),
            is_default: true,
            enabled: true,
            sort_order: 5,
        });
        let (rows, skip) = search_instant("? rust borrow", &[], &[], &[], &engines, 10);
        assert!(skip);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Stack Overflow 搜索：rust borrow");
        assert_eq!(
            rows[0].target,
            "https://stackoverflow.com/search?q=rust%20borrow"
        );
    }

    #[test]
    fn window_filter_prefix_lists_all_and_filters_without_everything() {
        let windows = vec![
            OpenWindow {
                hwnd: 101,
                title: "Cargo.toml - Visual Studio Code".into(),
                process_name: "Code.exe".into(),
                exe_path: r"C:\Apps\VSCode\Code.exe".into(),
            },
            OpenWindow {
                hwnd: 202,
                title: "项目文档 - 微信".into(),
                process_name: "WeChat.exe".into(),
                exe_path: r"C:\Apps\WeChat\WeChat.exe".into(),
            },
        ];

        assert_eq!(parse_window_filter("<"), Some(""));
        assert_eq!(parse_window_filter("＜"), Some(""));
        assert_eq!(parse_window_filter("  <  code  "), Some("code"));
        assert_eq!(parse_window_filter("＜微信"), Some("微信"));
        assert_eq!(parse_window_filter("code"), None);

        // Bare `<` and `＜` list all open windows and short-circuit Everything IPC.
        for bare in ["<", "＜", "  <  "] {
            let (rows, skip) = search_instant(bare, &[], &windows, &[], &[], 10);
            assert!(skip);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].target, "win:101");
            assert_eq!(rows[0].source, ResultSource::OpenWindow);
            assert_eq!(rows[1].target, "win:202");

            let outcome = search_all_with_status(bare, &[], &windows, &[], &[], 10);
            assert_eq!(outcome.results.len(), 2);
            assert!(!outcome.everything_timed_out);
        }

        // Prefix filter matches by process name, ASCII acronym, and Chinese pinyin.
        let (by_proc, skip) = search_instant("<code", &[], &windows, &[], &[], 10);
        assert!(skip);
        assert_eq!(by_proc.len(), 1);
        assert_eq!(by_proc[0].target, "win:101");

        let (by_pinyin, skip_py) = search_instant("＜xmwd", &[], &windows, &[], &[], 10);
        assert!(skip_py);
        assert_eq!(by_pinyin.len(), 1);
        assert_eq!(by_pinyin[0].target, "win:202");
    }

    #[test]
    fn inline_global_search_ranks_open_window_between_shortcut_and_installed_app() {
        let shortcuts = vec![Shortcut {
            id: 1,
            name: "Chrome".into(),
            target: r"C:\Apps\chrome.exe".into(),
            kind: ShortcutKind::App,
            icon_path: None,
            sort_order: 0,
            grid_col: None,
            grid_row: None,
            use_count: 1,
            last_used: None,
            created_at: 0,
        }];
        let windows = vec![OpenWindow {
            hwnd: 555,
            title: "Rust Docs - Google Chrome".into(),
            process_name: "chrome.exe".into(),
            exe_path: r"C:\Apps\chrome.exe".into(),
        }];
        let installed = vec![SearchResult {
            id: None,
            name: "Google Chrome".into(),
            target: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            kind: ShortcutKind::App,
            source: ResultSource::InstalledApp,
            score: 0,
            use_count: 0,
        }];

        let (rows, skip) = search_instant("chrome", &shortcuts, &windows, &installed, &[], 10);
        assert!(!skip);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].source, ResultSource::Shortcut);
        assert_eq!(rows[1].source, ResultSource::OpenWindow);
        assert_eq!(rows[1].target, "win:555");
        assert_eq!(rows[2].source, ResultSource::InstalledApp);
    }
}
