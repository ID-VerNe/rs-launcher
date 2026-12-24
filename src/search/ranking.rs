use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use pinyin::ToPinyin;

use crate::model::{ResultSource, SearchResult, Shortcut, normalize_target_key};

/// System junk directory fragments excluded in both Everything IPC queries and post-filtering.
pub(crate) const SYSTEM_JUNK_PATTERNS: [&str; 7] = [
    "\\winsxs\\",
    "\\windowsapps\\",
    "\\windows\\recent\\",
    "\\windows\\prefetch\\",
    "\\crashdumps\\",
    "\\wer\\reportarchive\\",
    "\\$recycle.bin\\",
];

/// Dev/build/cache/runtime environment directories filtered out in `is_junk_path` post-filtering.
/// Kept out of IPC `!` query exclusions because appending dozens of full-path exclusions causes
/// Everything to time out; bundled installs exclude them at index level via `Everything.ini`
/// (`exclude_folders`).
const DEV_JUNK_PATTERNS: [&str; 24] = [
    "\\node_modules\\",
    "\\.pnpm\\",
    "\\.pnpm-store\\",
    "\\.npm\\",
    "\\.yarn\\",
    "\\bower_components\\",
    "\\.venv\\",
    "\\venv\\",
    "\\.virtualenv\\",
    "\\__pycache__\\",
    "\\site-packages\\",
    "\\.conda\\",
    "\\miniconda3\\",
    "\\anaconda3\\",
    "\\.cargo\\",
    "\\.rustup\\",
    "\\target\\debug\\",
    "\\target\\release\\",
    "\\go\\pkg\\",
    "\\.gradle\\",
    "\\.m2\\",
    "\\.nuget\\",
    "\\.git\\",
    "\\.cache\\",
];

/// Returns `true` if `path` falls inside a noisy system or dev/build/cache directory.
pub fn is_junk_path(path: &str) -> bool {
    let lower = path.replace('/', "\\").to_lowercase();
    SYSTEM_JUNK_PATTERNS
        .iter()
        .chain(DEV_JUNK_PATTERNS.iter())
        .any(|pattern| lower.contains(pattern))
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

/// Logarithmic usage frequency bonus (bounded to 0..=120 so exact matches stay above fuzzy hits).
pub fn usage_bonus(use_count: i64) -> i32 {
    if use_count <= 0 {
        return 0;
    }
    let bonus = (use_count as f64).ln_1p() * 18.0;
    bonus.clamp(0.0, 120.0) as i32
}

/// Smooth recency decay bonus based on `last_used` Unix seconds (bounded to 0..=60).
pub fn recency_bonus(last_used: Option<i64>, now: i64) -> i32 {
    let Some(ts) = last_used else {
        return 0;
    };
    let age_secs = now.saturating_sub(ts);
    if age_secs <= 0 {
        return 60;
    }
    let age_days = age_secs as f64 / 86_400.0;
    let bonus = 60.0 / (1.0 + age_days / 14.0);
    bonus.clamp(0.0, 60.0) as i32
}

pub(crate) fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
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

fn pinyin_term_score(term: &str, stem: &str) -> Option<i32> {
    if term.is_empty() || !term.is_ascii() || stem.is_ascii() {
        return None;
    }
    let mut initials = String::with_capacity(stem.len());
    let mut full = String::with_capacity(stem.len() * 3);
    for ch in stem.chars() {
        if let Some(py) = ch.to_pinyin() {
            let s = py.plain();
            if let Some(first) = s.chars().next() {
                initials.push(first);
            }
            full.push_str(s);
        } else if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                initials.push(lc);
                full.push(lc);
            }
        }
    }
    if initials == term || full == term {
        Some(950)
    } else if initials.starts_with(term) || full.starts_with(term) {
        Some(780)
    } else if initials.contains(term) || full.contains(term) {
        Some(580)
    } else {
        None
    }
}

fn single_term_score(term: &str, stem: &str, name_lower: &str, path_lower: &str) -> Option<i32> {
    let ascii = if stem == term || name_lower == term {
        Some(1000)
    } else if stem.starts_with(term) || name_lower.starts_with(term) {
        Some(800)
    } else if has_word_start(stem, term) || has_word_start(name_lower, term) {
        Some(600)
    } else if name_lower.contains(term) {
        Some(400)
    } else {
        None
    };

    let py = pinyin_term_score(term, stem);
    if let Some(best) = ascii.into_iter().chain(py).max() {
        return Some(best);
    }

    if has_word_start(path_lower, term) {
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

fn push_scored(
    out: &mut Vec<(SearchResult, i32)>,
    query: &str,
    item: SearchResult,
    filter_junk: bool,
    bonus: i32,
) {
    if filter_junk && is_junk_path(&item.target) {
        return;
    }
    let Some(score) = match_score(query, &item.name, &item.target) else {
        return;
    };
    let effective = score.saturating_add(bonus);
    out.push((SearchResult { score, ..item }, effective));
}

/// Ranks and merges shortcuts, installed apps, and Everything hits using the current Unix timestamp.
pub fn rank_results(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    everything_hits: &[SearchResult],
    max_results: usize,
) -> Vec<SearchResult> {
    rank_results_at(
        query,
        shortcuts,
        installed_apps,
        everything_hits,
        max_results,
        current_unix_secs(),
    )
}

/// Ranks and merges shortcuts, installed apps, and Everything hits with strict tier ordering:
/// `Shortcut` > `InstalledApp` > `Everything`.
///
/// Uses overflow-safe `usage_bonus` + `recency_bonus` for shortcuts at timestamp `now`,
/// filters junk paths from Everything hits, deduplicates targets preferring the higher tier,
/// and truncates to `max_results`.
pub fn rank_results_at(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    everything_hits: &[SearchResult],
    max_results: usize,
    now: i64,
) -> Vec<SearchResult> {
    rank_results_with_extras_at(
        query,
        shortcuts,
        installed_apps,
        &[],
        everything_hits,
        max_results,
        now,
    )
}

pub(crate) fn rank_results_with_extras_at(
    query: &str,
    shortcuts: &[Shortcut],
    installed_apps: &[SearchResult],
    prescored_apps: &[SearchResult],
    everything_hits: &[SearchResult],
    max_results: usize,
    now: i64,
) -> Vec<SearchResult> {
    if max_results == 0 {
        return Vec::new();
    }

    let trimmed = query.trim();
    let mut ranked = Vec::with_capacity(
        shortcuts.len() + installed_apps.len() + prescored_apps.len() + everything_hits.len(),
    );

    for sc in shortcuts {
        let bonus = usage_bonus(sc.use_count).saturating_add(recency_bonus(sc.last_used, now));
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
            bonus,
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
            0,
        );
    }

    for app in prescored_apps {
        ranked.push((
            SearchResult {
                source: ResultSource::InstalledApp,
                ..app.clone()
            },
            app.score,
        ));
    }

    for hit in everything_hits {
        if is_junk_path(&hit.target) {
            continue;
        }
        // Preserve Everything IPC hits even when ASCII `match_score` returns `None`, because
        // plugins such as IbEverythingExt match Chinese filenames via pinyin/romaji inside
        // Everything before replying over IPC.
        let score = match_score(trimmed, &hit.name, &hit.target).unwrap_or_else(|| {
            if !trimmed.is_empty() && !hit.name.is_ascii() {
                600
            } else {
                150
            }
        });
        ranked.push((
            SearchResult {
                source: ResultSource::Everything,
                score,
                ..hit.clone()
            },
            score,
        ));
    }

    ranked.sort_by_cached_key(|(r, effective)| {
        let name_lower = r.name.to_lowercase();
        (
            r.source,
            std::cmp::Reverse(*effective),
            std::cmp::Reverse(r.use_count),
            name_lower.len(),
            name_lower,
        )
    });

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(max_results.min(ranked.len()));
    for (item, _) in ranked {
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
        make_shortcut_used(id, name, target, use_count, None)
    }

    fn make_shortcut_used(
        id: i64,
        name: &str,
        target: &str,
        use_count: i64,
        last_used: Option<i64>,
    ) -> Shortcut {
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
            last_used,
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
        // Dev/build/cache/runtime environments
        assert!(is_junk_path(r"D:\app\node_modules\.pnpm\@babel+core\index.js"));
        assert!(is_junk_path(r"D:\py\.venv\Lib\site-packages\foo.py"));
        assert!(is_junk_path(r"D:\py\venv\Scripts\python.exe"));
        assert!(is_junk_path(r"D:\py\src\__pycache__\main.cpython-311.pyc"));
        assert!(is_junk_path(r"C:\Users\u\.cargo\registry\src\foo.rs"));
        assert!(is_junk_path(r"C:\Users\u\.rustup\toolchains\stable\bin\rustc.exe"));
        assert!(is_junk_path(r"D:\proj\target\debug\app.exe"));
        assert!(is_junk_path(r"D:\proj\target\release\app.exe"));
        assert!(is_junk_path(r"C:\Users\u\go\pkg\mod\foo.go"));
        assert!(is_junk_path(r"C:\Users\u\.gradle\caches\bar.jar"));
        assert!(is_junk_path(r"C:\Users\u\.m2\repository\a.jar"));
        assert!(is_junk_path(r"C:\Users\u\.nuget\packages\a.nupkg"));
        assert!(is_junk_path(r"D:\repo\.git\objects\ab\cd"));
        assert!(is_junk_path(r"C:\Users\u\.cache\huggingface\hub\model.bin"));

        assert!(!is_junk_path(r"C:\Windows\System32\notepad.exe"));
        assert!(!is_junk_path(r"D:\projects\launcher\src\search.rs"));
        assert!(!is_junk_path(r"C:\Program Files\Everything\Everything.exe"));
        assert!(!is_junk_path(r"C:\Users\u\Downloads\Documents\rea\README.md"));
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
    fn match_score_averages_multi_term_matches() {
        // "code" is word-start (600), "visual" is prefix (800) => avg 700
        let both_name = match_score("code visual", "Visual Studio Code", r"C:\Apps\vsc.exe").unwrap();
        assert_eq!(both_name, (600 + 800) / 2);

        // "readme" is prefix of "readme.txt" (800), "projects" is word-start in path (250) => avg 525
        let mixed = match_score("readme projects", "readme.txt", r"D:\projects\readme.txt").unwrap();
        assert_eq!(mixed, (800 + 250) / 2);

        // Missing any term returns None
        assert_eq!(match_score("visual missing", "Visual Studio Code", r"C:\Apps\vsc.exe"), None);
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

    #[test]
    fn usage_and_recency_decay_without_overflow_or_tier_inversion() {
        let now = 1_700_000_000;
        let old = now - 90 * 86_400;
        let recent = now - 3_600;

        assert!(usage_bonus(100) > usage_bonus(2));
        assert!(recency_bonus(Some(recent), now) > recency_bonus(Some(old), now));
        assert_eq!(usage_bonus(i64::MIN), 0);
        assert_eq!(usage_bonus(i64::MAX), 120);
        assert_eq!(recency_bonus(Some(i64::MIN), i64::MAX), 0);
        assert_eq!(recency_bonus(Some(i64::MAX), i64::MIN), 60);

        let shortcuts = vec![
            make_shortcut_used(1, "Notes", r"C:\a\notes.exe", 5, Some(old)),
            make_shortcut_used(2, "Notes", r"C:\b\notes.exe", 5, Some(recent)),
            make_shortcut_used(3, "My Notes App", r"C:\c\notes_app.exe", 10_000, Some(recent)),
        ];

        let ranked = rank_results_at("notes", &shortcuts, &[], &[], 10, now);
        // Exact matches beat substring match even with huge use_count; recent beats stale.
        assert_eq!(ranked[0].id, Some(2));
        assert_eq!(ranked[1].id, Some(1));
        assert_eq!(ranked[2].id, Some(3));
    }

    #[test]
    fn rank_results_keeps_everything_pinyin_hits() {
        let everything = vec![
            make_result("豆包工作", r"C:\Users\u\Desktop\豆包工作.lnk", ResultSource::Everything),
            make_result("##0C46A2D11E1A1BDB", r"D:\cache\##0C46A2D11E1A1BDB", ResultSource::Everything),
        ];

        let ranked = rank_results("db", &[], &[], &everything, 10);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].name, "豆包工作");
        assert!(ranked[0].score > ranked[1].score);
    }

    #[test]
    fn match_score_supports_chinese_pinyin_initials_and_full_pinyin() {
        // Initials prefix "db" -> "豆包工作" (dbgz) scores 780, beating substring "HandBrake" (400).
        let doubao_db = match_score("db", "豆包工作", r"C:\Apps\豆包工作.lnk").unwrap();
        let handbrake_db = match_score("db", "HandBrake", r"C:\Apps\HandBrake.lnk").unwrap();
        assert_eq!(doubao_db, 780);
        assert!(doubao_db > handbrake_db);

        // Full pinyin prefix "doubao" -> "doubaogongzuo" (780)
        assert_eq!(match_score("doubao", "豆包工作", r"C:\Apps\豆包工作.lnk"), Some(780));
        // Exact initials "wx" -> "微信" (950)
        assert_eq!(match_score("wx", "微信", r"C:\Apps\微信.lnk"), Some(950));
        // Mid-string pinyin "gz" -> "dbgz" (580)
        assert_eq!(match_score("gz", "豆包工作", r"C:\Apps\豆包工作.lnk"), Some(580));

        // Tier ordering: InstalledApp matching "db" via pinyin outranks Everything cache folders.
        let apps = vec![
            make_result("HandBrake", r"C:\StartMenu\HandBrake.lnk", ResultSource::InstalledApp),
            make_result("豆包工作", r"C:\StartMenu\豆包工作.lnk", ResultSource::InstalledApp),
        ];
        let ranked = rank_results("db", &[], &apps, &[], 10);
        assert_eq!(ranked[0].name, "豆包工作");
        assert_eq!(ranked[1].name, "HandBrake");
    }
}
