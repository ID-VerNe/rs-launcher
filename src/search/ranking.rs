use std::collections::HashSet;

use crate::model::{ResultSource, SearchResult, Shortcut, normalize_target_key};

/// Junk directory fragments filtered out of Everything search hits.
const JUNK_PATTERNS: [&str; 7] = [
    "\\winsxs\\",
    "\\windowsapps\\",
    "\\windows\\recent\\",
    "\\windows\\prefetch\\",
    "\\crashdumps\\",
    "\\wer\\reportarchive\\",
    "\\$recycle.bin\\",
];

/// Returns `true` if `path` falls inside a noisy/system junk directory.
pub fn is_junk_path(path: &str) -> bool {
    let lower = path.replace('/', "\\").to_lowercase();
    JUNK_PATTERNS.iter().any(|pattern| lower.contains(pattern))
}

/// Returns `true` if `name` has a launchable Windows extension.
pub fn is_launchable_ext(name: &str) -> bool {
    name.as_bytes().last_chunk::<4>().is_some_and(|e| {
        e.eq_ignore_ascii_case(b".lnk")
            || e.eq_ignore_ascii_case(b".url")
            || e.eq_ignore_ascii_case(b".exe")
            || e.eq_ignore_ascii_case(b".bat")
            || e.eq_ignore_ascii_case(b".cmd")
    })
}

/// Strips launchable extensions (including `.exe.lnk` as one suffix) for display and matching.
pub fn strip_app_ext(file: &str) -> &str {
    if file.len() <= 4 || !is_launchable_ext(file) {
        return file;
    }
    let stem = &file[..file.len() - 4];
    if file
        .as_bytes()
        .last_chunk::<4>()
        .is_some_and(|e| e.eq_ignore_ascii_case(b".lnk"))
        && stem.len() > 4
        && stem
            .as_bytes()
            .last_chunk::<4>()
            .is_some_and(|e| e.eq_ignore_ascii_case(b".exe"))
    {
        &stem[..stem.len() - 4]
    } else {
        stem
    }
}

pub(crate) fn file_name_part(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn has_word_start(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(idx, _)| {
        haystack[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    })
}

fn single_term_score(term: &str, stem: &str, name_lower: &str, path_lower: &str) -> Option<i32> {
    if stem == term || name_lower == term {
        Some(1000)
    } else if stem.starts_with(term) || name_lower.starts_with(term) {
        Some(800)
    } else if has_word_start(stem, term) || has_word_start(name_lower, term) {
        Some(600)
    } else if name_lower.contains(term) {
        Some(400)
    } else if has_word_start(path_lower, term) {
        Some(250)
    } else if path_lower.contains(term) {
        Some(200)
    } else {
        None
    }
}

/// Computes a case-insensitive relevance score for `query` against `name` and `path`.
///
/// Higher scores indicate better matches: exact > prefix > word-start > substring > path match.
/// Returns `None` if any query term fails to match.
pub fn match_score(query: &str, name: &str, path: &str) -> Option<i32> {
    let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
    if terms.is_empty() {
        return Some(0);
    }

    let name_lower = name.trim().to_lowercase();
    let stem = strip_app_ext(&name_lower);
    let path_lower = path.replace('/', "\\").to_lowercase();

    let full_query = terms.join(" ");
    if let Some(full_score) = single_term_score(&full_query, stem, &name_lower, &path_lower) {
        if terms.len() == 1 || full_score >= 400 {
            return Some(full_score);
        }
    }

    let mut total = 0i32;
    for term in &terms {
        let s = single_term_score(term, stem, &name_lower, &path_lower)?;
        total += s;
    }
    Some(total / terms.len() as i32)
}

fn push_scored(out: &mut Vec<SearchResult>, query: &str, item: SearchResult, filter_junk: bool) {
    if filter_junk && is_junk_path(&item.target) {
        return;
    }
    let Some(score) = match_score(query, &item.name, &item.target) else {
        return;
    };
    out.push(SearchResult { score, ..item });
}

/// Ranks and merges shortcuts, installed apps, and Everything hits with strict tier ordering:
/// `Shortcut` > `InstalledApp` > `Everything`.
///
/// Filters junk paths from Everything hits, deduplicates targets preferring the higher tier,
/// breaks shortcut ties using `use_count`, and truncates to `max_results`.
pub fn rank_results(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    everything_hits: &[SearchResult],
    max_results: usize,
) -> Vec<SearchResult> {
    if max_results == 0 {
        return Vec::new();
    }

    let trimmed = query.trim();
    let mut ranked = Vec::with_capacity(
        shortcuts.len() + installed_apps.len() + everything_hits.len(),
    );

    for sc in shortcuts {
        push_scored(
            &mut ranked,
            trimmed,
            SearchResult {
                id: Some(sc.id),
                name: sc.name.clone(),
                target: sc.target.clone(),
                kind: sc.kind,
                source: ResultSource::Shortcut,
                score: 0,
                use_count: sc.use_count,
            },
            false,
        );
    }

    for app in installed_apps {
        push_scored(
            &mut ranked,
            trimmed,
            SearchResult {
                source: ResultSource::InstalledApp,
                ..app.clone()
            },
            false,
        );
    }

    for hit in everything_hits {
        push_scored(
            &mut ranked,
            trimmed,
            SearchResult {
                source: ResultSource::Everything,
                ..hit.clone()
            },
            true,
        );
    }

    ranked.sort_by_cached_key(|r| {
        let name_lower = r.name.to_lowercase();
        let usage_weight = if r.source == ResultSource::Shortcut {
            r.use_count.clamp(0, 100) as i32
        } else {
            0
        };
        (
            r.source,
            std::cmp::Reverse(r.score + usage_weight),
            std::cmp::Reverse(r.use_count),
            name_lower.len(),
            name_lower,
        )
    });

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(max_results.min(ranked.len()));
    for item in ranked {
        let key = normalize_target_key(&item.target);
        if seen.insert(key) {
            out.push(item);
            if out.len() >= max_results {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ShortcutKind;

    fn make_shortcut(id: i64, name: &str, target: &str, use_count: i64) -> Shortcut {
        Shortcut {
            id,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::App,
            icon_path: None,
            sort_order: id,
            grid_col: None,
            grid_row: None,
            use_count,
            last_used: None,
            created_at: 0,
        }
    }

    fn make_result(name: &str, target: &str, source: ResultSource) -> SearchResult {
        SearchResult {
            id: None,
            name: name.to_string(),
            target: target.to_string(),
            kind: ShortcutKind::App,
            source,
            score: 0,
            use_count: 0,
        }
    }

    #[test]
    fn junk_paths_are_filtered() {
        assert!(is_junk_path(r"C:\Windows\WinSxS\amd64_foo\notepad.exe"));
        assert!(is_junk_path(r"C:\Program Files\WindowsApps\App\app.exe"));
        assert!(is_junk_path(r"C:\Users\A\AppData\Roaming\Microsoft\Windows\Recent\doc.lnk"));
        assert!(is_junk_path(r"C:\Windows\Prefetch\CODE.EXE-1234.pf"));
        assert!(is_junk_path(r"C:\Users\A\AppData\Local\CrashDumps\app.dmp"));
        assert!(is_junk_path(r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\foo"));
        assert!(is_junk_path(r"D:\$RECYCLE.BIN\S-1-5-21\file.txt"));
        assert!(is_junk_path("c:/windows/winsxs/x/y.dll"));

        assert!(!is_junk_path(r"C:\Windows\System32\notepad.exe"));
        assert!(!is_junk_path(r"D:\projects\launcher\src\search.rs"));
        assert!(!is_junk_path(r"C:\Program Files\Everything\Everything.exe"));
    }

    #[test]
    fn match_score_orders_exact_prefix_word_substring_and_path() {
        let exact = match_score("code", "Code", r"C:\Apps\Code.exe").unwrap();
        let exact_ext = match_score("steam", "steam.exe.lnk", r"C:\Desktop\steam.exe.lnk").unwrap();
        let prefix = match_score("code", "Code Helper", r"C:\Apps\Code Helper.exe").unwrap();
        let word = match_score("code", "Visual Studio Code", r"C:\Apps\vscode.exe").unwrap();
        let sub = match_score("code", "Unicode Tools", r"C:\Apps\uni.exe").unwrap();
        let path_only = match_score("code", "readme.txt", r"D:\code\readme.txt").unwrap();

        assert!(exact > prefix);
        assert_eq!(exact, exact_ext);
        assert!(prefix > word);
        assert!(word > sub);
        assert!(sub > path_only);
        assert_eq!(match_score("CODE", "code", r"C:\code.exe"), Some(exact));
        assert_eq!(match_score("missing", "Code", r"C:\Apps\Code.exe"), None);
        assert_eq!(match_score("   ", "Anything", r"C:\a.exe"), Some(0));
    }

    #[test]
    fn rank_results_enforces_strict_tier_ordering_and_filters_junk() {
        let shortcuts = vec![make_shortcut(1, "Visual Studio Code", r"C:\Apps\vscode.exe", 1)];
        let apps = vec![make_result("Code", r"C:\StartMenu\Code.lnk", ResultSource::InstalledApp)];
        let everything = vec![
            make_result("code.exe", r"C:\Windows\WinSxS\x\code.exe", ResultSource::Everything),
            make_result("code.exe", r"D:\Tools\code.exe", ResultSource::Everything),
        ];

        let ranked = rank_results("code", &shortcuts, &apps, &everything, 10);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].source, ResultSource::Shortcut);
        assert_eq!(ranked[1].source, ResultSource::InstalledApp);
        assert_eq!(ranked[2].source, ResultSource::Everything);
        assert_eq!(ranked[2].target, r"D:\Tools\code.exe");
    }

    #[test]
    fn rank_results_deduplicates_preferring_higher_tier() {
        let target = r"C:\Program Files\App\app.exe";
        let shortcuts = vec![make_shortcut(7, "App", target, 5)];
        let apps = vec![make_result("App", r"c:/program files/app/app.exe", ResultSource::InstalledApp)];
        let everything = vec![make_result("app.exe", target, ResultSource::Everything)];

        let ranked = rank_results("app", &shortcuts, &apps, &everything, 10);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].source, ResultSource::Shortcut);
        assert_eq!(ranked[0].id, Some(7));
    }

    #[test]
    fn rank_results_breaks_ties_by_use_count_and_truncates() {
        let shortcuts = vec![
            make_shortcut(1, "Terminal", r"C:\a\terminal.exe", 2),
            make_shortcut(2, "Terminal", r"C:\b\terminal.exe", 15),
            make_shortcut(3, "Terminal", r"C:\c\terminal.exe", 8),
        ];

        let ranked = rank_results("terminal", &shortcuts, &[], &[], 2);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].id, Some(2));
        assert_eq!(ranked[1].id, Some(3));
        assert!(rank_results("terminal", &shortcuts, &[], &[], 0).is_empty());
    }
}
