//! Search result scoring, junk-path filtering, native pinyin & ASCII acronym indexing,
//! fuzzy subsequence matching, usage/recency weighting, and tier-ordered ranking.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use pinyin::ToPinyin;

use crate::model::{
    OpenWindow, ResultSource, SearchResult, Shortcut, ShortcutKind, normalize_target_key,
    win_target,
};

/// Single-segment system and dev/build/cache junk directory names (matched case-insensitively
/// between two path separators, equivalent to `\segment\`).
///
/// Kept out of IPC `!` query exclusions because appending dozens of full-path exclusions causes
/// Everything to time out; bundled installs exclude them at index level via `Everything.ini`
/// (`exclude_folders`).
const SINGLE_JUNK_SEGMENTS: [&str; 25] = [
    "winsxs",
    "windowsapps",
    "crashdumps",
    "$recycle.bin",
    "node_modules",
    ".pnpm",
    ".pnpm-store",
    ".npm",
    ".yarn",
    "bower_components",
    ".venv",
    "venv",
    ".virtualenv",
    "__pycache__",
    "site-packages",
    ".conda",
    "miniconda3",
    "anaconda3",
    ".cargo",
    ".rustup",
    ".gradle",
    ".m2",
    ".nuget",
    ".git",
    ".cache",
];

/// Two-segment junk directory pairs (matched case-insensitively as `\first\second\`).
const DOUBLE_JUNK_SEGMENTS: [(&str, &str); 6] = [
    ("windows", "recent"),
    ("windows", "prefetch"),
    ("wer", "reportarchive"),
    ("target", "debug"),
    ("target", "release"),
    ("go", "pkg"),
];

#[inline]
fn is_single_junk_segment(seg: &str) -> bool {
    SINGLE_JUNK_SEGMENTS
        .iter()
        .any(|p| seg.eq_ignore_ascii_case(p))
}

#[inline]
fn is_double_junk_segment(first: &str, second: &str) -> bool {
    DOUBLE_JUNK_SEGMENTS
        .iter()
        .any(|(a, b)| first.eq_ignore_ascii_case(a) && second.eq_ignore_ascii_case(b))
}

/// Returns `true` if `path` falls inside a noisy system or dev/build/cache directory.
///
/// Scans path segments in a single pass without heap allocations.
pub fn is_junk_path(path: &str) -> bool {
    let mut parts = path.split(['\\', '/']);
    // Skip prefix before the first separator; `\seg\` requires a leading separator.
    parts.next();
    let Some(mut prev1) = parts.next() else {
        return false;
    };
    let mut prev2: Option<&str> = None;
    for next in parts {
        // Having a following segment `next` guarantees `prev1` is strictly between two separators.
        if is_single_junk_segment(prev1) {
            return true;
        }
        if let Some(p2) = prev2
            && is_double_junk_segment(p2, prev1)
        {
            return true;
        }
        prev2 = Some(prev1);
        prev1 = next;
    }
    false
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

const MAX_NAME_INDEX_CACHE_ENTRIES: usize = 4096;

/// Precomputed pinyin initials and full-pinyin strings for a non-ASCII item stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinyinIndex {
    pub initials: String,
    pub full: String,
}

/// Precomputed lowercase name, stripped stem boundary, ASCII acronym, and optional pinyin index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecomputedName {
    name_lower: String,
    stem_len: usize,
    acronym: String,
    pinyin: Option<PinyinIndex>,
}

impl PrecomputedName {
    #[inline]
    pub fn name_lower(&self) -> &str {
        &self.name_lower
    }

    #[inline]
    pub fn stem(&self) -> &str {
        &self.name_lower[..self.stem_len]
    }

    #[inline]
    pub fn acronym(&self) -> &str {
        &self.acronym
    }

    #[inline]
    pub fn pinyin(&self) -> Option<&PinyinIndex> {
        self.pinyin.as_ref()
    }
}

/// Extracts a lowercase ASCII acronym from an original-case stem.
///
/// Collects the first ASCII alphanumeric character, each ASCII alphanumeric character
/// following a non-alphanumeric separator, and each CamelCase uppercase boundary without
/// splitting all-uppercase words such as `README` or `CMD`.
fn extract_ascii_acronym(stem: &str) -> String {
    let mut acronym = String::new();
    let mut chars = stem.chars().peekable();
    let mut prev: Option<char> = None;

    while let Some(ch) = chars.next() {
        if ch.is_ascii_alphanumeric() {
            let after_boundary = prev.is_none_or(|p| !p.is_ascii_alphanumeric());
            let camel_boundary = ch.is_ascii_uppercase()
                && prev.is_some_and(|p| {
                    p.is_ascii_lowercase()
                        || p.is_ascii_digit()
                        || (p.is_ascii_uppercase()
                            && chars.peek().is_some_and(|n| n.is_ascii_lowercase()))
                });
            if after_boundary || camel_boundary {
                acronym.push(ch.to_ascii_lowercase());
            }
        }
        prev = Some(ch);
    }

    acronym
}

/// Computes the normalized lowercase name, stripped stem, ASCII acronym, and pinyin index
/// (for non-ASCII stems).
pub fn precompute_name(name: &str) -> PrecomputedName {
    let trimmed = name.trim();
    let orig_stem = strip_app_ext(trimmed);
    let acronym = extract_ascii_acronym(orig_stem);
    let name_lower = trimmed.to_lowercase();
    let stem_len = strip_app_ext(&name_lower).len();
    let stem = &name_lower[..stem_len];
    let pinyin = if stem.is_ascii() {
        None
    } else {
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
        Some(PinyinIndex { initials, full })
    };
    PrecomputedName {
        name_lower,
        stem_len,
        acronym,
        pinyin,
    }
}

fn name_index_cache() -> &'static RwLock<HashMap<String, Arc<PrecomputedName>>> {
    static CACHE: OnceLock<RwLock<HashMap<String, Arc<PrecomputedName>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn cached_precomputed_name(name: &str) -> Arc<PrecomputedName> {
    let cache = name_index_cache();
    {
        let guard = cache.read().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(name) {
            return Arc::clone(entry);
        }
    }
    let computed = Arc::new(precompute_name(name));
    let mut guard = cache.write().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.get(name) {
        return Arc::clone(existing);
    }
    if guard.len() >= MAX_NAME_INDEX_CACHE_ENTRIES {
        guard.clear();
    }
    guard.insert(name.to_string(), Arc::clone(&computed));
    computed
}

struct ParsedQuery {
    terms: Vec<String>,
    full: String,
}

impl ParsedQuery {
    fn parse(query: &str) -> Self {
        let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
        let full = if terms.len() <= 1 {
            String::new()
        } else {
            terms.join(" ")
        };
        Self { terms, full }
    }

    #[inline]
    fn full_str(&self) -> &str {
        if self.terms.len() == 1 {
            &self.terms[0]
        } else {
            &self.full
        }
    }
}

fn acronym_term_score(term: &str, acronym: &str) -> Option<i32> {
    if term.len() < 2 || !term.is_ascii() || acronym.len() < term.len() {
        return None;
    }
    if acronym == term {
        Some(550)
    } else if acronym.starts_with(term) {
        Some(480)
    } else {
        None
    }
}

#[inline]
fn is_word_boundary_at(text: &str, byte_idx: usize) -> bool {
    text[..byte_idx]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric())
}

/// Scores an already-lowercased ASCII `term` (length >= 3) as a fuzzy subsequence of `stem`.
///
/// Returns a score in `260..=380` rewarding word-boundary hits and contiguous runs, or `None`
/// if no subsequence match exists within tight gap limits.
fn fuzzy_subsequence_score(term: &str, stem: &str) -> Option<i32> {
    const MAX_SINGLE_GAP: usize = 3;

    if term.len() < 3
        || !term.is_ascii()
        || stem.len() < term.len()
        || term.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }

    let pat = term.as_bytes();
    let hay = stem.as_bytes();
    let max_total_gap = pat.len();
    let mut best: Option<i32> = None;

    for start in 0..=hay.len() - pat.len() {
        if hay[start] != pat[0] {
            continue;
        }
        let mut prev = start;
        let mut max_gap = 0usize;
        let mut total_gap = 0usize;
        let mut contiguous = 0usize;
        let start_at_word = is_word_boundary_at(stem, start);
        if !start_at_word && pat.len() < 4 {
            continue;
        }
        let allowed_total_gap = if start_at_word { max_total_gap } else { 1 };
        let allowed_single_gap = if start_at_word { MAX_SINGLE_GAP } else { 1 };
        let mut word_hits = usize::from(start_at_word);
        let mut matched = true;

        for &b in &pat[1..] {
            let mut found = None;
            let search_end = (prev + 1 + allowed_single_gap + 1).min(hay.len());
            for (idx, &h) in hay[prev + 1..search_end].iter().enumerate() {
                if h == b {
                    found = Some(prev + 1 + idx);
                    break;
                }
            }
            let Some(pos) = found else {
                matched = false;
                break;
            };
            let gap = pos - prev - 1;
            if gap == 0 {
                contiguous += 1;
            } else {
                max_gap = max_gap.max(gap);
                total_gap += gap;
                if total_gap > allowed_total_gap {
                    matched = false;
                    break;
                }
            }
            if is_word_boundary_at(stem, pos) {
                word_hits += 1;
            }
            prev = pos;
        }

        if !matched {
            continue;
        }

        let contiguous_bonus = ((contiguous * 60) / (pat.len() - 1)) as i32;
        let extra_word_hits = word_hits.saturating_sub(usize::from(start_at_word)) as i32;
        let boundary_bonus = if start_at_word { 30 } else { 0 } + (extra_word_hits * 10).min(20);
        let compactness_bonus = (20 - (total_gap as i32) * 4).max(0);
        let gap_penalty = (max_gap as i32) * 5;
        let score = (260 + contiguous_bonus + boundary_bonus + compactness_bonus - gap_penalty)
            .clamp(260, 380);
        best = Some(best.map_or(score, |cur| cur.max(score)));
    }

    best
}

fn pinyin_term_score(term: &str, pinyin: Option<&PinyinIndex>) -> Option<i32> {
    if term.is_empty() || !term.is_ascii() {
        return None;
    }
    let py = pinyin?;
    if py.initials == term || py.full == term {
        Some(950)
    } else if py.initials.starts_with(term) || py.full.starts_with(term) {
        Some(780)
    } else if py.initials.contains(term) || py.full.contains(term) {
        Some(580)
    } else {
        None
    }
}

#[inline]
fn norm_path_byte(b: u8) -> u8 {
    if b == b'/' {
        b'\\'
    } else {
        b.to_ascii_lowercase()
    }
}

/// Zero-allocation case-insensitive path match for an already-lowercased ASCII `needle`.
fn ascii_path_match_score(path: &str, needle: &str) -> Option<i32> {
    let hay = path.as_bytes();
    let pat = needle.as_bytes();
    if pat.is_empty() || pat.len() > hay.len() {
        return None;
    }
    let first = pat[0];
    let mut found_substring = false;
    let last_start = hay.len() - pat.len();
    for i in 0..=last_start {
        if norm_path_byte(hay[i]) != first {
            continue;
        }
        if hay[i + 1..i + pat.len()]
            .iter()
            .zip(&pat[1..])
            .all(|(&h, &p)| norm_path_byte(h) == p)
        {
            // Every matched byte is ASCII, so `i` is guaranteed to lie on a UTF-8 char boundary.
            if path[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric())
            {
                return Some(250);
            }
            found_substring = true;
        }
    }
    if found_substring { Some(200) } else { None }
}

fn path_term_score(term: &str, path: &str, path_lower_cache: &mut Option<String>) -> Option<i32> {
    if term.is_ascii() {
        return ascii_path_match_score(path, term);
    }
    let path_lower = path_lower_cache.get_or_insert_with(|| path.replace('/', "\\").to_lowercase());
    if has_word_start(path_lower, term) {
        Some(250)
    } else if path_lower.contains(term) {
        Some(200)
    } else {
        None
    }
}

fn single_term_score(
    term: &str,
    pre: &PrecomputedName,
    path: &str,
    path_lower_cache: &mut Option<String>,
) -> Option<i32> {
    let stem = pre.stem();
    let name_lower = pre.name_lower();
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

    let acronym = acronym_term_score(term, pre.acronym());
    let py = pinyin_term_score(term, pre.pinyin());
    if let Some(best) = ascii.into_iter().chain(acronym).chain(py).max() {
        return Some(best);
    }

    if let Some(fuzzy) = fuzzy_subsequence_score(term, stem) {
        return Some(fuzzy);
    }

    path_term_score(term, path, path_lower_cache)
}

fn match_score_parsed(parsed: &ParsedQuery, pre: &PrecomputedName, path: &str) -> Option<i32> {
    if parsed.terms.is_empty() {
        return Some(0);
    }

    let mut path_lower_cache: Option<String> = None;
    let full_query = parsed.full_str();
    if let Some(full_score) = single_term_score(full_query, pre, path, &mut path_lower_cache)
        && (parsed.terms.len() == 1 || full_score >= 400)
    {
        return Some(full_score);
    }

    if parsed.terms.len() == 1 {
        return None;
    }

    let mut total = 0i32;
    for term in &parsed.terms {
        let s = single_term_score(term, pre, path, &mut path_lower_cache)?;
        total += s;
    }
    Some(total / parsed.terms.len() as i32)
}

/// Computes a case-insensitive relevance score for `query` against `name` and `path`.
///
/// Higher scores indicate better matches: exact > prefix > word-start > acronym > substring >
/// fuzzy subsequence > path match.
/// Returns `None` if any query term fails to match.
pub fn match_score(query: &str, name: &str, path: &str) -> Option<i32> {
    let parsed = ParsedQuery::parse(query);
    if parsed.terms.is_empty() {
        return Some(0);
    }
    let pre = precompute_name(name);
    match_score_parsed(&parsed, &pre, path)
}

fn match_score_open_window_parsed(
    parsed: &ParsedQuery,
    title: &PrecomputedName,
    process: Option<&PrecomputedName>,
) -> Option<i32> {
    if parsed.terms.is_empty() {
        return Some(1000);
    }

    let mut no_path_cache: Option<String> = None;
    let full_query = parsed.full_str();
    let full_title = single_term_score(full_query, title, "", &mut no_path_cache);
    let full_proc = process
        .and_then(|proc_pre| single_term_score(full_query, proc_pre, "", &mut no_path_cache));
    if let Some(full_score) = full_title.into_iter().chain(full_proc).max()
        && (parsed.terms.len() == 1 || full_score >= 400)
    {
        return Some(full_score);
    }

    if parsed.terms.len() == 1 {
        return None;
    }

    let mut total = 0i32;
    for term in &parsed.terms {
        let t_score = single_term_score(term, title, "", &mut no_path_cache);
        let p_score =
            process.and_then(|proc_pre| single_term_score(term, proc_pre, "", &mut no_path_cache));
        let best = t_score.into_iter().chain(p_score).max()?;
        total += best;
    }
    Some(total / parsed.terms.len() as i32)
}

/// Computes a case-insensitive relevance score for `query` against an open window's title and
/// process name using ASCII, acronym, pinyin, and fuzzy subsequence scoring.
pub fn match_score_open_window(query: &str, title: &str, process_name: &str) -> Option<i32> {
    let parsed = ParsedQuery::parse(query);
    let pre_title = precompute_name(title);
    let pre_proc = (!process_name.trim().is_empty()).then(|| precompute_name(process_name));
    match_score_open_window_parsed(&parsed, &pre_title, pre_proc.as_ref())
}

pub(crate) fn filter_open_windows(
    filter: &str,
    open_windows: &[OpenWindow],
    max_results: usize,
) -> Vec<SearchResult> {
    if max_results == 0 || open_windows.is_empty() {
        return Vec::new();
    }
    let trimmed = filter.trim();
    if trimmed.is_empty() {
        return open_windows
            .iter()
            .take(max_results)
            .map(|w| SearchResult {
                id: None,
                name: w.title.clone(),
                target: win_target(w.hwnd),
                kind: ShortcutKind::App,
                source: ResultSource::OpenWindow,
                score: 1000,
                use_count: 0,
            })
            .collect();
    }

    let parsed = ParsedQuery::parse(trimmed);
    let mut matched: Vec<SearchResult> = Vec::new();
    for w in open_windows {
        let pre_title = cached_precomputed_name(&w.title);
        let pre_proc =
            (!w.process_name.trim().is_empty()).then(|| cached_precomputed_name(&w.process_name));
        if let Some(score) =
            match_score_open_window_parsed(&parsed, &pre_title, pre_proc.as_deref())
        {
            matched.push(SearchResult {
                id: None,
                name: w.title.clone(),
                target: win_target(w.hwnd),
                kind: ShortcutKind::App,
                source: ResultSource::OpenWindow,
                score,
                use_count: 0,
            });
        }
    }
    matched.sort_by_cached_key(|r| {
        let name_lower = r.name.to_lowercase();
        (std::cmp::Reverse(r.score), name_lower.len(), name_lower)
    });
    matched.truncate(max_results);
    matched
}

fn push_scored(
    out: &mut Vec<(SearchResult, i32)>,
    parsed: &ParsedQuery,
    pre: &PrecomputedName,
    item: SearchResult,
    filter_junk: bool,
    bonus: i32,
) {
    if filter_junk && is_junk_path(&item.target) {
        return;
    }
    let Some(score) = match_score_parsed(parsed, pre, &item.target) else {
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
        &[],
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
    open_windows: &[OpenWindow],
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
    let parsed = ParsedQuery::parse(trimmed);
    let mut ranked = Vec::with_capacity(
        shortcuts.len()
            + open_windows.len()
            + installed_apps.len()
            + prescored_apps.len()
            + everything_hits.len(),
    );

    for sc in shortcuts {
        let bonus = usage_bonus(sc.use_count).saturating_add(recency_bonus(sc.last_used, now));
        let pre = cached_precomputed_name(&sc.name);
        push_scored(
            &mut ranked,
            &parsed,
            &pre,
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

    for w in open_windows {
        let pre_title = cached_precomputed_name(&w.title);
        let pre_proc =
            (!w.process_name.trim().is_empty()).then(|| cached_precomputed_name(&w.process_name));
        if let Some(score) =
            match_score_open_window_parsed(&parsed, &pre_title, pre_proc.as_deref())
        {
            ranked.push((
                SearchResult {
                    id: None,
                    name: w.title.clone(),
                    target: win_target(w.hwnd),
                    kind: ShortcutKind::App,
                    source: ResultSource::OpenWindow,
                    score,
                    use_count: 0,
                },
                score,
            ));
        }
    }

    for app in installed_apps {
        let pre = cached_precomputed_name(&app.name);
        push_scored(
            &mut ranked,
            &parsed,
            &pre,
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
        let pre = precompute_name(&hit.name);
        let score = match_score_parsed(&parsed, &pre, &hit.target).unwrap_or_else(|| {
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
        assert!(is_junk_path(
            r"C:\Users\A\AppData\Roaming\Microsoft\Windows\Recent\doc.lnk"
        ));
        assert!(is_junk_path(r"C:\Windows\Prefetch\CODE.EXE-1234.pf"));
        assert!(is_junk_path(r"C:\Users\A\AppData\Local\CrashDumps\app.dmp"));
        assert!(is_junk_path(
            r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\foo"
        ));
        assert!(is_junk_path(r"D:\$RECYCLE.BIN\S-1-5-21\file.txt"));
        assert!(is_junk_path("c:/windows/winsxs/x/y.dll"));
        // Dev/build/cache/runtime environments
        assert!(is_junk_path(
            r"D:\app\node_modules\.pnpm\@babel+core\index.js"
        ));
        assert!(is_junk_path(r"D:\py\.venv\Lib\site-packages\foo.py"));
        assert!(is_junk_path(r"D:\py\venv\Scripts\python.exe"));
        assert!(is_junk_path(r"D:\py\src\__pycache__\main.cpython-311.pyc"));
        assert!(is_junk_path(r"C:\Users\u\.cargo\registry\src\foo.rs"));
        assert!(is_junk_path(
            r"C:\Users\u\.rustup\toolchains\stable\bin\rustc.exe"
        ));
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
        assert!(!is_junk_path(
            r"C:\Users\u\Downloads\Documents\rea\README.md"
        ));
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
        let both_name =
            match_score("code visual", "Visual Studio Code", r"C:\Apps\vsc.exe").unwrap();
        assert_eq!(both_name, (600 + 800) / 2);

        // "readme" is prefix of "readme.txt" (800), "projects" is word-start in path (250) => avg 525
        let mixed =
            match_score("readme projects", "readme.txt", r"D:\projects\readme.txt").unwrap();
        assert_eq!(mixed, (800 + 250) / 2);

        // Missing any term returns None
        assert_eq!(
            match_score("visual missing", "Visual Studio Code", r"C:\Apps\vsc.exe"),
            None
        );
    }

    #[test]
    fn rank_results_enforces_strict_tier_ordering_and_filters_junk() {
        let shortcuts = vec![make_shortcut(
            1,
            "Visual Studio Code",
            r"C:\Apps\vscode.exe",
            1,
        )];
        let apps = vec![make_result(
            "Code",
            r"C:\StartMenu\Code.lnk",
            ResultSource::InstalledApp,
        )];
        let everything = vec![
            make_result(
                "code.exe",
                r"C:\Windows\WinSxS\x\code.exe",
                ResultSource::Everything,
            ),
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
        let apps = vec![make_result(
            "App",
            r"c:/program files/app/app.exe",
            ResultSource::InstalledApp,
        )];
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
            make_shortcut_used(
                3,
                "My Notes App",
                r"C:\c\notes_app.exe",
                10_000,
                Some(recent),
            ),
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
            make_result(
                "豆包工作",
                r"C:\Users\u\Desktop\豆包工作.lnk",
                ResultSource::Everything,
            ),
            make_result(
                "##0C46A2D11E1A1BDB",
                r"D:\cache\##0C46A2D11E1A1BDB",
                ResultSource::Everything,
            ),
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
        assert_eq!(
            match_score("doubao", "豆包工作", r"C:\Apps\豆包工作.lnk"),
            Some(780)
        );
        // Exact initials "wx" -> "微信" (950)
        assert_eq!(match_score("wx", "微信", r"C:\Apps\微信.lnk"), Some(950));
        // Mid-string pinyin "gz" -> "dbgz" (580)
        assert_eq!(
            match_score("gz", "豆包工作", r"C:\Apps\豆包工作.lnk"),
            Some(580)
        );

        // Tier ordering: InstalledApp matching "db" via pinyin outranks Everything cache folders.
        let apps = vec![
            make_result(
                "HandBrake",
                r"C:\StartMenu\HandBrake.lnk",
                ResultSource::InstalledApp,
            ),
            make_result(
                "豆包工作",
                r"C:\StartMenu\豆包工作.lnk",
                ResultSource::InstalledApp,
            ),
        ];
        let ranked = rank_results("db", &[], &apps, &[], 10);
        assert_eq!(ranked[0].name, "豆包工作");
        assert_eq!(ranked[1].name, "HandBrake");
    }

    #[test]
    fn precompute_name_and_cache_reuse_pinyin_index() {
        let ascii = precompute_name("Visual Studio Code.lnk");
        assert_eq!(ascii.stem(), "visual studio code");
        assert!(ascii.pinyin().is_none());

        let zh = precompute_name("豆包工作.lnk");
        assert_eq!(zh.stem(), "豆包工作");
        let py = zh
            .pinyin()
            .expect("non-ASCII stem should have pinyin index");
        assert_eq!(py.initials, "dbgz");
        assert_eq!(py.full, "doubaogongzuo");

        // Repeated lookups for stable shortcut/app names reuse the same cached Arc entry.
        let a = cached_precomputed_name("微信.lnk");
        let b = cached_precomputed_name("微信.lnk");
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(a.pinyin().map(|p| p.initials.as_str()), Some("wx"));
    }

    #[test]
    fn is_junk_path_respects_separator_boundaries() {
        // Without trailing separator, `\winsxs\` should not match a file/dir literally at the end.
        assert!(!is_junk_path(r"C:\Windows\WinSxS"));
        assert!(!is_junk_path(r"D:\proj\target\debug"));
        // Leading and trailing separators DO match.
        assert!(is_junk_path(r"C:\Windows\WinSxS\"));
        assert!(is_junk_path(r"\winsxs\a.dll"));
        assert!(is_junk_path("d:/proj/TARGET/Release/app.exe"));
        // Non-adjacent `target` and `debug` should not match `\target\debug\`.
        assert!(!is_junk_path(r"D:\target\other\debug\app.exe"));
    }

    #[test]
    fn non_ascii_path_matching_still_works() {
        let score = match_score("文档", "readme.txt", r"D:\我的文档\readme.txt");
        assert_eq!(score, Some(200));
        let word_score = match_score("文档", "readme.txt", r"D:\文档\readme.txt");
        assert_eq!(word_score, Some(250));
    }

    #[test]
    fn precompute_name_extracts_ascii_acronyms_without_splitting_all_caps() {
        let vsc = precompute_name("Visual Studio Code.lnk");
        assert_eq!(vsc.acronym(), "vsc");
        assert!(vsc.pinyin().is_none());

        assert_eq!(precompute_name("Google Chrome.lnk").acronym(), "gc");
        assert_eq!(precompute_name("HandBrake.exe").acronym(), "hb");
        assert_eq!(precompute_name("HTTPServer.exe").acronym(), "hs");
        assert_eq!(precompute_name("7-Zip.lnk").acronym(), "7z");
        assert_eq!(precompute_name("my_cool_app").acronym(), "mca");

        // All-uppercase names must not treat every uppercase letter as a CamelCase boundary.
        assert_eq!(precompute_name("README").acronym(), "r");
        assert_eq!(precompute_name("CMD.exe").acronym(), "c");
    }

    #[test]
    fn match_score_supports_ascii_acronyms() {
        // Multi-word exact acronyms
        assert_eq!(
            match_score("vsc", "Visual Studio Code", r"C:\Apps\code.exe"),
            Some(550)
        );
        assert_eq!(
            match_score("gc", "Google Chrome", r"C:\Apps\chrome.exe"),
            Some(550)
        );
        // Acronym prefix
        assert_eq!(
            match_score("vs", "Visual Studio Code", r"C:\Apps\code.exe"),
            Some(480)
        );
        // CamelCase acronym
        assert_eq!(
            match_score("hb", "HandBrake", r"C:\Apps\handbrake.exe"),
            Some(550)
        );
        // All-uppercase names do not match arbitrary acronym pairs like "re" or "cm"
        assert_eq!(
            match_score("cm", "CMD.exe", r"C:\Windows\system32.exe"),
            Some(800)
        );
        assert_eq!(
            match_score("md", "CMD.exe", r"C:\Windows\system32.exe"),
            Some(400)
        );
        assert_eq!(match_score("rm", "README", r"C:\Docs\file.txt"), None);
    }

    #[test]
    fn match_score_supports_fuzzy_subsequence_typos_and_rejects_noise() {
        let chrme = match_score("chrme", "Google Chrome", r"C:\Apps\browser.exe")
            .expect("chrme should fuzzy-match Google Chrome");
        assert!((260..=380).contains(&chrme));

        let ntpd = match_score("ntpd", "Notepad", r"C:\Windows\editor.exe")
            .expect("ntpd should fuzzy-match Notepad");
        assert!((260..=380).contains(&ntpd));

        // Short 1-char and 2-char queries must skip general fuzzy subsequence matching.
        assert_eq!(match_score("ce", "Chrome", r"C:\Apps\browser.exe"), None);
        assert_eq!(match_score("np", "Notepad", r"C:\Windows\editor.exe"), None);

        // Excessive gaps and unrelated queries must return None.
        assert_eq!(
            match_score("cat", "Calculator", r"C:\Windows\calc.exe"),
            None
        );
        assert_eq!(
            match_score("xyz", "Visual Studio Code", r"C:\Apps\code.exe"),
            None
        );
    }

    #[test]
    fn match_score_preserves_full_ranking_hierarchy_above_fuzzy() {
        let exact = match_score("code", "Code", r"C:\Apps\a.exe").unwrap();
        let pinyin_exact = match_score("wx", "微信", r"C:\Apps\a.exe").unwrap();
        let prefix = match_score("code", "Code Helper", r"C:\Apps\a.exe").unwrap();
        let pinyin_prefix = match_score("db", "豆包工作", r"C:\Apps\a.exe").unwrap();
        let word_start = match_score("code", "Visual Studio Code", r"C:\Apps\a.exe").unwrap();
        let pinyin_sub = match_score("gz", "豆包工作", r"C:\Apps\a.exe").unwrap();
        let acronym_exact = match_score("vsc", "Visual Studio Code", r"C:\Apps\a.exe").unwrap();
        let acronym_prefix = match_score("vs", "Visual Studio Code", r"C:\Apps\a.exe").unwrap();
        let substring = match_score("code", "Unicode Tools", r"C:\Apps\a.exe").unwrap();
        let fuzzy = match_score("chrme", "Google Chrome", r"C:\Apps\a.exe").unwrap();
        let path_word = match_score("code", "readme.txt", r"D:\code\readme.txt").unwrap();
        let path_sub = match_score("code", "readme.txt", r"D:\mycode\readme.txt").unwrap();

        assert!(exact > pinyin_exact);
        assert!(pinyin_exact > prefix);
        assert!(prefix > pinyin_prefix);
        assert!(pinyin_prefix > word_start);
        assert!(word_start > pinyin_sub);
        assert!(pinyin_sub > acronym_exact);
        assert!(acronym_exact > acronym_prefix);
        assert!(acronym_prefix > substring);
        assert!(substring > fuzzy);
        assert!(fuzzy > path_word);
        assert!(path_word > path_sub);
    }

    #[test]
    fn match_score_open_window_matches_title_process_acronym_pinyin_and_multiterm() {
        assert_eq!(
            match_score_open_window("code", "Cargo.toml - Visual Studio Code", "Code.exe"),
            Some(1000)
        );
        assert!(
            match_score_open_window("vsc", "Visual Studio Code", "Code.exe")
                .is_some_and(|s| s >= 550)
        );
        assert!(
            match_score_open_window("wx", "微信 - 聊天", "WeChat.exe").is_some_and(|s| s >= 780)
        );
        // Multi-term spanning process name and window title.
        assert!(
            match_score_open_window("code cargo", "Cargo.toml - Visual Studio Code", "Code.exe")
                .is_some()
        );
        // Unrelated query does not match.
        assert_eq!(
            match_score_open_window("win:12345", "Notepad", "notepad.exe"),
            None
        );
    }

    #[test]
    fn rank_results_orders_open_window_between_shortcut_and_installed_app() {
        let shortcuts = vec![make_shortcut(1, "Code", r"C:\Apps\code.exe", 5)];
        let windows = vec![OpenWindow {
            hwnd: 777,
            title: "main.rs - Visual Studio Code".into(),
            process_name: "Code.exe".into(),
            exe_path: r"C:\Apps\code.exe".into(),
        }];
        let installed = vec![make_result(
            "Visual Studio Code",
            r"C:\Program Files\VSCode\Code.exe",
            ResultSource::InstalledApp,
        )];
        let everything = vec![make_result(
            "code.txt",
            r"D:\Docs\code.txt",
            ResultSource::Everything,
        )];

        let ranked = rank_results_with_extras_at(
            "code",
            &shortcuts,
            &windows,
            &installed,
            &[],
            &everything,
            10,
            0,
        );
        assert_eq!(ranked.len(), 4);
        assert_eq!(ranked[0].source, ResultSource::Shortcut);
        assert_eq!(ranked[1].source, ResultSource::OpenWindow);
        assert_eq!(ranked[1].target, "win:777");
        assert_eq!(ranked[2].source, ResultSource::InstalledApp);
        assert_eq!(ranked[3].source, ResultSource::Everything);
    }
}
