pub mod calc;
pub mod everything_ipc;
pub mod ranking;
pub mod run_cmd;
pub mod scanner;
pub mod win_settings;

pub use calc::{eval_expr, format_number, try_calc_result};
pub use everything_ipc::{
    DEFAULT_EVERYTHING_TIMEOUT_MS, IpcQueryOutcome, build_everything_query_payload,
    clear_query_cache, is_everything_running, parse_everything_list_w, query_everything,
    query_everything_status, query_everything_with_timeout,
};
pub use ranking::{
    is_junk_path, is_launchable_ext, match_score, rank_results, rank_results_at, recency_bonus,
    strip_app_ext, usage_bonus,
};
pub use run_cmd::try_run_cmd_result;
pub use scanner::{default_app_scan_dirs, scan_dirs_for_apps, scan_installed_apps};
pub use win_settings::{WIN_SETTINGS, WinSettingItem, matching_settings};

use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{ResultSource, SearchResult, Shortcut, ShortcutKind};
use ranking::{file_name_part, rank_results_with_extras_at};

/// Result of `search_all_with_status`, exposing whether Everything IPC succeeded or timed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOutcome {
    pub results: Vec<SearchResult>,
    pub everything_running: bool,
    pub everything_timed_out: bool,
}

/// High-level search combining pinned shortcuts, scanned installed apps, Windows Settings,
/// calculator instant row, command mode, and Everything IPC.
pub fn search_all(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    max_results: usize,
) -> Vec<SearchResult> {
    search_all_with_status(query, shortcuts, installed_apps, max_results).results
}

/// Same as `search_all`, but also reports Everything availability and timeout status.
pub fn search_all_with_status(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    max_results: usize,
) -> SearchOutcome {
    let trimmed = query.trim();
    if max_results == 0 {
        return SearchOutcome {
            results: Vec::new(),
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    // Command mode (`>` or `$` prefix): return pinned command row immediately without IPC noise.
    if let Some(cmd_row) = try_run_cmd_result(trimmed) {
        return SearchOutcome {
            results: vec![cmd_row],
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    let (raw_hits, everything_running, everything_timed_out) = if trimmed.is_empty() {
        (Vec::new(), is_everything_running(), false)
    } else {
        match query_everything_status(
            trimmed,
            max_results.saturating_mul(2),
            DEFAULT_EVERYTHING_TIMEOUT_MS,
        ) {
            IpcQueryOutcome::Ok(hits) => (hits, true, false),
            IpcQueryOutcome::NotRunning => (Vec::new(), false, false),
            IpcQueryOutcome::Timeout => (Vec::new(), true, true),
        }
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

    let settings_hits = matching_settings(trimmed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0);

    let mut results = rank_results_with_extras_at(
        trimmed,
        shortcuts,
        installed_apps,
        &settings_hits,
        &everything_hits,
        max_results,
        now,
    );

    if let Some(calc_row) = try_calc_result(trimmed) {
        results.insert(0, calc_row);
        results.truncate(max_results);
    }

    SearchOutcome {
        results,
        everything_running,
        everything_timed_out,
    }
}
