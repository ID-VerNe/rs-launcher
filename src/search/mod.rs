pub mod everything_ipc;
pub mod ranking;
pub mod scanner;
pub mod web;

pub use everything_ipc::{
    DEFAULT_EVERYTHING_TIMEOUT_MS, IpcQueryOutcome, build_everything_query_payload,
    clear_query_cache, is_everything_running, parse_everything_list_w, query_everything,
    query_everything_status, query_everything_with_timeout,
};
pub use ranking::{is_junk_path, is_launchable_ext, match_score, rank_results, strip_app_ext};
pub use scanner::{default_app_scan_dirs, scan_dirs_for_apps, scan_installed_apps};
pub use web::{
    WebSearchHit, encode_query_component, is_omnibox_url, parse_direct_url, parse_web_search,
};

use crate::model::{ResultSource, SearchResult, Shortcut, ShortcutKind};
use ranking::file_name_part;

/// Result of `search_all_with_status`, exposing whether Everything IPC succeeded or timed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOutcome {
    pub results: Vec<SearchResult>,
    pub everything_running: bool,
    pub everything_timed_out: bool,
}

/// High-level search combining pinned shortcuts, scanned installed apps, and Everything IPC.
///
/// Everything is only queried when `query` is non-empty.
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
    if let Some(web_hit) = web::parse_web_search(query) {
        return SearchOutcome {
            results: vec![web::to_search_result(web_hit)],
            everything_running: is_everything_running(),
            everything_timed_out: false,
        };
    }

    let (raw_hits, everything_running, everything_timed_out) =
        if query.trim().is_empty() || max_results == 0 {
            (Vec::new(), is_everything_running(), false)
        } else {
            match query_everything_status(
                query,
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

    let mut results =
        rank_results(query, shortcuts, installed_apps, &everything_hits, max_results);
    if let Some(url_hit) = web::parse_direct_url(query) {
        results.insert(0, web::to_search_result(url_hit));
        results.truncate(max_results);
    }
    SearchOutcome {
        results,
        everything_running,
        everything_timed_out,
    }
}
