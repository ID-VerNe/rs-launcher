//! Quick online web-search prefix parser matching the user's bookmark omnibox conventions.
//!
//! Supports both half-width `?` and full-width `？` triggers:
//! - `?gg <query>` / `？gg <query>` -> Google Search
//! - `?bd <query>` / `？bd <query>` -> Baidu
//! - `?gh <query>` / `？gh <query>` -> GitHub
//! - `?fy <query>` / `？fy <query>` -> Baidu Translate (en2zh)
//! - `? <query>` / `？ <query>`     -> Google AI Search (`udm=50`, default!)
//!
//! Keyword prefixes (`gg`/`bd`/`gh`/`fy`) must be followed by whitespace or end of input, so
//! words such as `?ghost` fall through to the default Google AI search instead of being
//! misread as `?gh ost`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::model::{ResultSource, SearchResult, ShortcutKind, WebEngine};

/// Filename of the human-editable web search engines configuration under `default_data_dir()`.
pub const WEB_ENGINES_CONF_NAME: &str = "web_engines.conf";

/// Built-in default web search engines seeded on SQLite v2->v3 migration and Reset to Defaults.
pub fn default_web_engines() -> Vec<WebEngine> {
    vec![
        WebEngine {
            id: 1,
            keyword: String::new(),
            label: "Google AI".to_string(),
            url_template: "https://www.google.com/search?udm=50&q={q}".to_string(),
            home_url: "https://www.google.com/search?udm=50".to_string(),
            is_default: true,
            enabled: true,
            sort_order: 0,
        },
        WebEngine {
            id: 2,
            keyword: "gg".to_string(),
            label: "Google".to_string(),
            url_template: "https://www.google.com/search?q={q}".to_string(),
            home_url: "https://www.google.com/".to_string(),
            is_default: false,
            enabled: true,
            sort_order: 1,
        },
        WebEngine {
            id: 3,
            keyword: "bd".to_string(),
            label: "百度".to_string(),
            url_template: "https://www.baidu.com/s?wd={q}".to_string(),
            home_url: "https://www.baidu.com/".to_string(),
            is_default: false,
            enabled: true,
            sort_order: 2,
        },
        WebEngine {
            id: 4,
            keyword: "gh".to_string(),
            label: "GitHub".to_string(),
            url_template: "https://github.com/search?q={q}".to_string(),
            home_url: "https://github.com/".to_string(),
            is_default: false,
            enabled: true,
            sort_order: 3,
        },
        WebEngine {
            id: 5,
            keyword: "fy".to_string(),
            label: "翻译".to_string(),
            url_template: "https://fanyi.baidu.com/mtpe-individual/transText?lang=en2zh&query={q}"
                .to_string(),
            home_url: "https://fanyi.baidu.com/".to_string(),
            is_default: false,
            enabled: true,
            sort_order: 4,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebEnginesParseResult {
    pub engines: Vec<WebEngine>,
    pub ignored_lines: usize,
    pub used_fallback: bool,
}

/// Returns the default `web_engines.conf` contents seeded on first run, containing the five
/// built-in search engines and commented examples for custom templates.
pub fn default_web_engines_config_content() -> String {
    let mut out = String::from(
        "# rs-launcher web search engines configuration\n\
         # Format: keyword | label | url_template | home_url\n\
         # - Leave keyword empty for a default-only engine (used by bare `? <query>`).\n\
         # - Use `{q}` in url_template for the URL-encoded query (or omit `{q}` to append at end).\n\
         # - Only http:// and https:// URLs are accepted; invalid or duplicate lines are skipped.\n\
         # - Save this file and reopen the launcher (or close Settings) to reload automatically.\n\
         #\n\
         # Examples:\n\
         # wiki | Wikipedia | https://en.wikipedia.org/w/index.php?search={q} | https://en.wikipedia.org/\n\
         # so | Stack Overflow | https://stackoverflow.com/search?q={q} | https://stackoverflow.com/\n\n",
    );
    for eng in default_web_engines() {
        out.push_str(&format!(
            "{} | {} | {} | {}\n",
            eng.keyword, eng.label, eng.url_template, eng.home_url
        ));
    }
    out
}

/// Ensures `web_engines.conf` exists at `path`, creating parent directories and seeding the five
/// built-in engines with commented examples on first run.
///
/// Returns `Ok(true)` if the file was created, or `Ok(false)` if it already existed.
pub fn ensure_web_engines_config(path: &Path) -> std::io::Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, default_web_engines_config_content())?;
    Ok(true)
}

/// Parses pipe-delimited `keyword | label | url_template | home_url` entries from `content`.
///
/// - Blank lines and `#` comments are skipped.
/// - Only `http://` and `https://` URLs are accepted.
/// - Duplicate keywords (case-insensitive) after the first valid definition are skipped.
/// - Malformed lines are counted in `ignored_lines` without aborting parsing.
/// - Falls back to `default_web_engines()` when zero valid entries are found.
pub fn parse_web_engines_config(content: &str) -> WebEnginesParseResult {
    let mut engines = Vec::new();
    let mut seen_keywords: HashSet<String> = HashSet::new();
    let mut ignored_lines = 0usize;

    for (line_idx, raw_line) in content.lines().enumerate() {
        let stripped_bom = if line_idx == 0 {
            raw_line.strip_prefix('\u{FEFF}').unwrap_or(raw_line)
        } else {
            raw_line
        };
        let trimmed = stripped_bom.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let parts: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        if !(3..=4).contains(&parts.len()) {
            ignored_lines += 1;
            continue;
        }

        let keyword = parts[0];
        let label = parts[1];
        let url_template = parts[2];
        let raw_home = parts.get(3).copied().unwrap_or("");

        if keyword.chars().any(char::is_whitespace)
            || label.is_empty()
            || !is_valid_http_url(url_template)
        {
            ignored_lines += 1;
            continue;
        }

        let home_url = if raw_home.is_empty() {
            let Some(derived) = derive_home_url(url_template) else {
                ignored_lines += 1;
                continue;
            };
            derived
        } else if is_valid_http_url(raw_home) {
            raw_home.to_string()
        } else {
            ignored_lines += 1;
            continue;
        };

        let key_norm = keyword.to_ascii_lowercase();
        if !seen_keywords.insert(key_norm) {
            ignored_lines += 1;
            continue;
        }

        let sort_order = engines.len() as i64;
        engines.push(WebEngine {
            id: sort_order + 1,
            keyword: keyword.to_string(),
            label: label.to_string(),
            url_template: url_template.to_string(),
            home_url,
            is_default: false,
            enabled: true,
            sort_order,
        });
    }

    if engines.is_empty() {
        return WebEnginesParseResult {
            engines: default_web_engines(),
            ignored_lines,
            used_fallback: true,
        };
    }

    WebEnginesParseResult {
        engines,
        ignored_lines,
        used_fallback: false,
    }
}

/// Marks the active default engine in `engines` matching `default_key` (by keyword
/// case-insensitively, then label case-insensitively, else the first enabled engine).
pub fn apply_default_web_engine(engines: &mut [WebEngine], default_key: &str) {
    for eng in engines.iter_mut() {
        eng.is_default = false;
    }
    let needle = default_key.trim();
    let idx = engines
        .iter()
        .position(|e| e.enabled && e.keyword.eq_ignore_ascii_case(needle))
        .or_else(|| {
            (!needle.is_empty())
                .then(|| {
                    engines
                        .iter()
                        .position(|e| e.enabled && e.label.eq_ignore_ascii_case(needle))
                })
                .flatten()
        })
        .or_else(|| engines.iter().position(|e| e.enabled));

    if let Some(i) = idx {
        engines[i].is_default = true;
    }
}

/// Cycles to the next (or previous when `delta < 0`) enabled engine relative to the current
/// default engine and returns its keyword.
pub fn next_default_web_engine(engines: &[WebEngine], delta: isize) -> Option<String> {
    let enabled: Vec<&WebEngine> = engines.iter().filter(|e| e.enabled).collect();
    if enabled.is_empty() {
        return None;
    }
    let cur = enabled.iter().position(|e| e.is_default).unwrap_or(0);
    let len = enabled.len() as isize;
    let next = (cur as isize + delta).rem_euclid(len) as usize;
    Some(enabled[next].keyword.clone())
}

/// Loads and parses `web_engines.conf` from `path`, applying `default_key` and falling back to
/// built-in engines if the file is missing, unreadable, or contains zero valid entries.
pub fn load_web_engines_from_file(path: &Path, default_key: &str) -> WebEnginesParseResult {
    let mut res = match std::fs::read_to_string(path) {
        Ok(content) => parse_web_engines_config(&content),
        Err(_) => WebEnginesParseResult {
            engines: default_web_engines(),
            ignored_lines: 0,
            used_fallback: true,
        },
    };
    apply_default_web_engine(&mut res.engines, default_key);
    res
}

/// Tracks `web_engines.conf` modification timestamp + length so the launcher reloads engines only
/// when the file has changed on disk.
#[derive(Debug, Clone)]
pub struct WebEngineConfigWatcher {
    path: PathBuf,
    last_stamp: Option<(SystemTime, u64)>,
    initialized: bool,
}

impl WebEngineConfigWatcher {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            last_stamp: None,
            initialized: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reloads `web_engines.conf` if it has not been loaded yet or its `(mtime, len)` changed.
    pub fn reload_if_changed(&mut self, default_key: &str) -> Option<WebEnginesParseResult> {
        let stamp = std::fs::metadata(&self.path)
            .ok()
            .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
        if self.initialized && stamp == self.last_stamp {
            return None;
        }
        self.initialized = true;
        self.last_stamp = stamp;
        Some(load_web_engines_from_file(&self.path, default_key))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchHit {
    pub label: String,
    pub query: String,
    pub url: String,
}

/// Validates that `url` uses an explicit `http://` or `https://` scheme, contains no whitespace,
/// and has a non-empty host component.
pub fn is_valid_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let after = strip_prefix_ignore_ascii_case(trimmed, "https://")
        .or_else(|| strip_prefix_ignore_ascii_case(trimmed, "http://"));
    let Some(after) = after else {
        return false;
    };
    let host = after.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty()
}

/// Derives a scheme + host home URL (e.g. `https://docs.rs/`) from a valid `http(s)://` URL template.
pub fn derive_home_url(template: &str) -> Option<String> {
    let trimmed = template.trim();
    if !is_valid_http_url(trimmed) {
        return None;
    }
    let (scheme, after) = if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "https://") {
        ("https://", rest)
    } else {
        let rest = strip_prefix_ignore_ascii_case(trimmed, "http://")?;
        ("http://", rest)
    };
    let host = after.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}{host}/"))
}

/// Substitutes `{q}` with the percent-encoded query, or appends the encoded query to the end
/// when `template` omits `{q}`.
pub fn render_url_template(template: &str, query: &str) -> String {
    let encoded = encode_query_component(query);
    if template.contains("{q}") {
        template.replace("{q}", &encoded)
    } else {
        format!("{template}{encoded}")
    }
}

/// Percent-encodes a UTF-8 query component following RFC 3986 unreserved characters.
pub fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_upper(b >> 4));
            out.push(hex_upper(b & 0x0F));
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

/// Parses a quick online search command (if `input` starts with `?` / `？`) against `engines`.
///
/// Enabled non-empty keyword prefixes are matched case-insensitively by longest keyword first,
/// requiring whitespace or end-of-input immediately after the keyword. Bare `?` queries (and
/// words that do not match an enabled keyword boundary, such as `?ghost`) route to the active
/// default engine.
pub fn parse_web_search_with_engines(input: &str, engines: &[WebEngine]) -> Option<WebSearchHit> {
    let trimmed = input.trim_start();
    // Everything after the `?` / `？` trigger; `None` when the trigger itself is absent.
    let after_trigger = trimmed
        .strip_prefix('?')
        .or_else(|| trimmed.strip_prefix('？'))?;

    // Match enabled non-empty keyword prefixes case-insensitively, longest keyword first.
    let mut best_match: Option<(&WebEngine, &str)> = None;
    for engine in engines {
        if !engine.enabled || engine.keyword.is_empty() {
            continue;
        }
        if let Some(rest) = strip_prefix_ignore_ascii_case(after_trigger, &engine.keyword)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            let replace = match best_match {
                None => true,
                Some((prev, _)) => {
                    engine.keyword.len() > prev.keyword.len()
                        || (engine.keyword.len() == prev.keyword.len()
                            && (engine.sort_order, engine.id) < (prev.sort_order, prev.id))
                }
            };
            if replace {
                best_match = Some((engine, rest));
            }
        }
    }

    let (engine, rest) = if let Some((eng, rest)) = best_match {
        (eng, rest)
    } else {
        // Fall back to the active default engine.
        let default_eng = engines
            .iter()
            .find(|e| e.enabled && e.is_default)
            .or_else(|| engines.iter().find(|e| e.enabled && e.keyword.is_empty()))
            .or_else(|| engines.iter().find(|e| e.enabled))?;
        (default_eng, after_trigger)
    };

    let q = rest.trim();
    let url = if q.is_empty() {
        if engine.home_url.is_empty() {
            derive_home_url(&engine.url_template).unwrap_or_else(|| engine.url_template.clone())
        } else {
            engine.home_url.clone()
        }
    } else {
        render_url_template(&engine.url_template, q)
    };

    Some(WebSearchHit {
        label: engine.label.clone(),
        query: q.to_string(),
        url,
    })
}

/// Parses a quick online search command using the built-in default web engines.
pub fn parse_web_search(input: &str) -> Option<WebSearchHit> {
    parse_web_search_with_engines(input, &default_web_engines())
}

/// File extensions that must NOT be treated as bare web domain TLDs (e.g. `main.go`, `data.csv`).
pub const NON_DOMAIN_EXTS: &[&str] = &[
    // Executables, scripts, and system binaries
    "exe", "lnk", "bat", "cmd", "ps1", "dll", "sys", "msi", "sh", "bash", "zsh", "wasm", "lib",
    "obj", "pdb", "jar", "pyc", // Source code
    "rs", "py", "js", "ts", "tsx", "jsx", "mjs", "cjs", "go", "c", "h", "cpp", "cxx", "hpp", "hxx",
    "cs", "java", "kt", "kts", "swift", "rb", "php", "lua", "scala", "zig", "nim", "dart", "vue",
    "html", "htm", "css", "scss", "sass", "less", "sql", "ipynb",
    // Data, config, and text
    "txt", "md", "rst", "rtf", "tex", "json", "toml", "yaml", "yml", "xml", "csv", "tsv", "ini",
    "cfg", "conf", "env", "db", "sqlite", "log", "lock", "bak", "tmp", "url",
    // Documents and e-books
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "epub",
    // Archives and disk images
    "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "iso",
    // Images, audio, video, fonts, and keys
    "png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "bmp", "tiff", "mp3", "mp4", "mkv", "wav",
    "flac", "ogg", "avi", "mov", "webm", "ttf", "otf", "woff", "woff2", "pem", "crt", "key",
];

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

/// Heuristic omnibox URL detector ported from `bookmark/frontend/src/utils/url.ts`.
///
/// Matches `http(s)://...`, `localhost`, `127.0.0.1`, IPv4 addresses, `host:port`, and bare
/// domains (including paths/queries/fragments like `github.com/rust-lang/rust`).
pub fn is_omnibox_url(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.contains(' ') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return trimmed.len() > 8;
    }
    if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
        return true;
    }
    let host_port = lower.split(['/', '?', '#']).next().unwrap_or("");
    if host_port.is_empty() {
        return false;
    }
    // host:port (e.g. my-server:8080)
    if let Some((h, port)) = host_port.rsplit_once(':')
        && !h.is_empty()
        && !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    // IPv4 literal
    let octets: Vec<&str> = host_port.split('.').collect();
    if octets.len() == 4
        && octets.iter().all(|o| {
            !o.is_empty()
                && o.len() <= 3
                && o.bytes().all(|b| b.is_ascii_digit())
                && o.parse::<u8>().is_ok()
        })
    {
        return true;
    }
    // Domain with 2..=6 ASCII-letter TLD (avoid treating plain filenames like `a.rs`, `main.go`,
    // `data.csv`, or `foo.exe` as URLs by excluding known file extensions).
    if octets.len() >= 2 {
        let tld = octets[octets.len() - 1];
        let is_file_ext = NON_DOMAIN_EXTS.contains(&tld);
        if !is_file_ext
            && (2..=6).contains(&tld.len())
            && tld.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return true;
        }
    }
    false
}

/// Converts a URL-like omnibox input into a direct-open `WebSearchHit`.
pub fn parse_direct_url(input: &str) -> Option<WebSearchHit> {
    let trimmed = input.trim();
    if !is_omnibox_url(trimmed) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let url = if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "https://") {
        format!("https://{rest}")
    } else if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "http://") {
        format!("http://{rest}")
    } else if lower.starts_with("localhost")
        || lower.starts_with("127.0.0.1")
        || lower.split(['/', '?', '#']).next().is_some_and(|hp| {
            hp.split(':')
                .next()
                .is_some_and(|h| h.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        })
    {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    };
    Some(WebSearchHit {
        label: "打开网址".to_string(),
        query: trimmed.to_string(),
        url,
    })
}

/// Converts a `WebSearchHit` into a top-ranked `SearchResult` row.
pub fn to_search_result(hit: WebSearchHit) -> SearchResult {
    let name = if hit.label == "打开网址" {
        // Drop the scheme (case-insensitively) so the title reads like a human address
        // ("打开网址：github.com").
        let shown = strip_prefix_ignore_ascii_case(&hit.url, "https://")
            .or_else(|| strip_prefix_ignore_ascii_case(&hit.url, "http://"))
            .unwrap_or(&hit.url)
            .trim_end_matches('/');
        format!("打开网址：{shown}")
    } else if hit.query.is_empty() {
        format!("{} 搜索：输入关键词后回车", hit.label)
    } else {
        format!("{} 搜索：{}", hit.label, hit.query)
    };
    SearchResult {
        id: None,
        name,
        target: hit.url,
        kind: ShortcutKind::Url,
        source: ResultSource::Shortcut,
        score: 10_000,
        use_count: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_question_mark_uses_google_ai() {
        let hit = parse_web_search("? rust launcher").unwrap();
        assert_eq!(hit.label, "Google AI");
        assert_eq!(
            hit.url,
            "https://www.google.com/search?udm=50&q=rust%20launcher"
        );

        let hit_full = parse_web_search("？你好").unwrap();
        assert_eq!(hit_full.label, "Google AI");
        assert!(
            hit_full
                .url
                .starts_with("https://www.google.com/search?udm=50&q=")
        );
        assert!(hit_full.url.contains("%E4%BD%A0%E5%A5%BD"));
    }

    #[test]
    fn keyword_prefixes_route_to_matching_engines() {
        let gg = parse_web_search("?gg hello world").unwrap();
        assert_eq!(gg.label, "Google");
        assert_eq!(gg.url, "https://www.google.com/search?q=hello%20world");

        let bd = parse_web_search("？bd 百度测试").unwrap();
        assert_eq!(bd.label, "百度");
        assert!(bd.url.starts_with("https://www.baidu.com/s?wd="));

        let gh = parse_web_search("?gh rusqlite").unwrap();
        assert_eq!(gh.label, "GitHub");
        assert_eq!(gh.url, "https://github.com/search?q=rusqlite");

        let fy = parse_web_search("?fy launch").unwrap();
        assert_eq!(fy.label, "翻译");
        assert_eq!(
            fy.url,
            "https://fanyi.baidu.com/mtpe-individual/transText?lang=en2zh&query=launch"
        );
    }

    #[test]
    fn non_prefixed_and_empty_queries() {
        assert!(parse_web_search("notepad").is_none());
        let empty = parse_web_search("?").unwrap();
        assert_eq!(empty.label, "Google AI");
        assert_eq!(empty.query, "");
        assert_eq!(empty.url, "https://www.google.com/search?udm=50");
        let empty_full = parse_web_search("？").unwrap();
        assert_eq!(empty_full.label, "Google AI");
        assert_eq!(empty_full.query, "");
    }

    #[test]
    fn keyword_prefixes_need_whitespace_or_end_of_query() {
        // Standalone keyword -> engine home page hint.
        let gh_home = parse_web_search("?gh").unwrap();
        assert_eq!(gh_home.label, "GitHub");
        assert_eq!(gh_home.query, "");
        assert_eq!(gh_home.url, "https://github.com/");
        let bd_home = parse_web_search("？bd").unwrap();
        assert_eq!(bd_home.label, "百度");
        assert_eq!(bd_home.url, "https://www.baidu.com/");
        let fy_home = parse_web_search("?fy").unwrap();
        assert_eq!(fy_home.label, "翻译");
        assert_eq!(fy_home.url, "https://fanyi.baidu.com/");

        // Words that merely start with a keyword must fall through to the default engine
        // instead of being sliced into e.g. `?gh` + "ost".
        for (input, query) in [
            ("?ghost", "ghost"),
            ("?gh-pages", "gh-pages"),
            ("?bdays", "bdays"),
            ("?ggwp", "ggwp"),
            ("?fyi", "fyi"),
            ("？ghost", "ghost"),
        ] {
            let hit = parse_web_search(input).unwrap();
            assert_eq!(hit.label, "Google AI", "input {input}");
            assert_eq!(hit.query, query, "input {input}");
            assert_eq!(
                hit.url,
                format!("https://www.google.com/search?udm=50&q={query}"),
                "input {input}"
            );
        }
    }

    #[test]
    fn direct_url_rows_hide_scheme_in_title() {
        let hit = parse_direct_url("github.com").unwrap();
        let row = to_search_result(hit);
        assert_eq!(row.name, "打开网址：github.com");
        assert_eq!(row.target, "https://github.com");

        let local = parse_direct_url("localhost:3000").unwrap();
        assert_eq!(to_search_result(local).name, "打开网址：localhost:3000");
    }

    #[test]
    fn direct_url_detection_handles_domains_localhost_ip_and_ignores_files() {
        assert_eq!(
            parse_direct_url("github.com/rust-lang/rust").unwrap().url,
            "https://github.com/rust-lang/rust"
        );
        assert_eq!(
            parse_direct_url("localhost:3000").unwrap().url,
            "http://localhost:3000"
        );
        assert_eq!(
            parse_direct_url("192.168.1.1").unwrap().url,
            "http://192.168.1.1"
        );
        assert_eq!(
            parse_direct_url("https://example.com/a?b=1").unwrap().url,
            "https://example.com/a?b=1"
        );
        // Plain filenames and queries with spaces must NOT trigger direct URL open.
        assert!(parse_direct_url("notepad.exe").is_none());
        assert!(parse_direct_url("main.rs").is_none());
        assert!(parse_direct_url("hello github.com").is_none());
        assert!(parse_direct_url("hku").is_none());
        assert!(parse_direct_url("999.999.999.999").is_none());
        assert!(parse_direct_url("256.1.1.1").is_none());
    }

    #[test]
    fn non_domain_exts_exclude_common_code_and_data_filenames() {
        for filename in [
            "main.go",
            "data.csv",
            "hello.c",
            "header.h",
            "engine.cpp",
            "engine.hpp",
            "deploy.sh",
            "schema.sql",
            "script.rb",
            "index.php",
            "Main.kt",
            "App.swift",
            "init.lua",
            "settings.ini",
            "app.cfg",
            "nginx.conf",
            "prod.env",
            "server.log",
            "build.bat",
            "setup.ps1",
        ] {
            assert!(
                !is_omnibox_url(filename),
                "expected `{filename}` to be excluded as a filename"
            );
            assert!(
                parse_direct_url(filename).is_none(),
                "expected `{filename}` not to parse as a direct URL"
            );
        }
        // Explicit schemes still work even when TLD matches an extension (e.g. `https://bun.sh`).
        assert_eq!(
            parse_direct_url("https://bun.sh").unwrap().url,
            "https://bun.sh"
        );
    }

    #[test]
    fn direct_url_normalizes_scheme_case_insensitively() {
        let upper_https = parse_direct_url("HTTPS://example.com/Path").unwrap();
        assert_eq!(upper_https.url, "https://example.com/Path");
        assert_eq!(
            to_search_result(upper_https).name,
            "打开网址：example.com/Path"
        );

        let mixed_http = parse_direct_url("Http://Example.com/Foo?Bar=1").unwrap();
        assert_eq!(mixed_http.url, "http://Example.com/Foo?Bar=1");
        assert_eq!(
            to_search_result(mixed_http).name,
            "打开网址：Example.com/Foo?Bar=1"
        );

        let mixed_https = parse_direct_url("hTtPs://github.com/rust-lang/rust/").unwrap();
        assert_eq!(mixed_https.url, "https://github.com/rust-lang/rust/");
        assert_eq!(
            to_search_result(mixed_https).name,
            "打开网址：github.com/rust-lang/rust"
        );
    }

    #[test]
    fn template_substitution_replaces_placeholder_or_appends() {
        assert_eq!(
            render_url_template("https://stackoverflow.com/search?q={q}", "rust borrow"),
            "https://stackoverflow.com/search?q=rust%20borrow"
        );
        assert_eq!(
            render_url_template(
                "https://docs.rs/releases/search?query={q}&tab=crates",
                "rusqlite"
            ),
            "https://docs.rs/releases/search?query=rusqlite&tab=crates"
        );
        assert_eq!(
            render_url_template("https://www.google.com/search?q=", "a+b c"),
            "https://www.google.com/search?q=a%2Bb%20c"
        );
    }

    #[test]
    fn custom_engines_support_longest_keyword_case_insensitive_disabled_and_default_switch() {
        let mut engines = default_web_engines();
        // Switch default from Google AI to Google.
        engines[0].is_default = false;
        engines[1].is_default = true;
        // Disable Baidu (`bd`).
        engines[2].enabled = false;
        // Add `so` and `ghr` (longer prefix starting with `gh`).
        engines.push(WebEngine {
            id: 10,
            keyword: "so".into(),
            label: "Stack Overflow".into(),
            url_template: "https://stackoverflow.com/search?q={q}".into(),
            home_url: "https://stackoverflow.com/".into(),
            is_default: false,
            enabled: true,
            sort_order: 5,
        });
        engines.push(WebEngine {
            id: 11,
            keyword: "ghr".into(),
            label: "GitHub Repos".into(),
            url_template: "https://github.com/search?type=repositories&q={q}".into(),
            home_url: "https://github.com/".into(),
            is_default: false,
            enabled: true,
            sort_order: 6,
        });

        // Bare `?` and `？` route to new default (Google).
        let bare = parse_web_search_with_engines("? test", &engines).unwrap();
        assert_eq!(bare.label, "Google");
        assert_eq!(bare.url, "https://www.google.com/search?q=test");

        let bare_full = parse_web_search_with_engines("？test", &engines).unwrap();
        assert_eq!(bare_full.label, "Google");
        assert_eq!(bare_full.url, "https://www.google.com/search?q=test");

        // Custom `so` with `{q}` placeholder, matched case-insensitively.
        let so = parse_web_search_with_engines("?SO rust borrow", &engines).unwrap();
        assert_eq!(so.label, "Stack Overflow");
        assert_eq!(so.url, "https://stackoverflow.com/search?q=rust%20borrow");

        // Longer keyword `ghr` beats `gh`.
        let ghr = parse_web_search_with_engines("?ghr rs-launcher", &engines).unwrap();
        assert_eq!(ghr.label, "GitHub Repos");
        assert_eq!(
            ghr.url,
            "https://github.com/search?type=repositories&q=rs-launcher"
        );

        // `?ghost` still falls through to the active default engine (Google).
        let ghost = parse_web_search_with_engines("?ghost", &engines).unwrap();
        assert_eq!(ghost.label, "Google");
        assert_eq!(ghost.query, "ghost");
        assert_eq!(ghost.url, "https://www.google.com/search?q=ghost");

        // Disabled `bd` no longer matches as a prefix and falls through to default.
        let bd = parse_web_search_with_engines("?bd rust", &engines).unwrap();
        assert_eq!(bd.label, "Google");
        assert_eq!(bd.query, "bd rust");
    }

    #[test]
    fn http_url_validation_and_home_derivation() {
        assert!(is_valid_http_url("https://docs.rs/search?q={q}"));
        assert!(is_valid_http_url("http://localhost:8080/search?q={q}"));
        assert!(is_valid_http_url("HTTPS://Example.COM/s?q={q}"));
        assert!(!is_valid_http_url(""));
        assert!(!is_valid_http_url("   "));
        assert!(!is_valid_http_url("javascript:alert(1)"));
        assert!(!is_valid_http_url("file:///C:/Windows/cmd.exe"));
        assert!(!is_valid_http_url("cmd:calc"));
        assert!(!is_valid_http_url("https://"));
        assert!(!is_valid_http_url("https://bad host.com/s?q={q}"));

        assert_eq!(
            derive_home_url("https://stackoverflow.com/search?q={q}").as_deref(),
            Some("https://stackoverflow.com/")
        );
        assert_eq!(
            derive_home_url("http://localhost:3000/s?q={q}").as_deref(),
            Some("http://localhost:3000/")
        );
        assert_eq!(derive_home_url("ftp://example.com"), None);
    }

    #[test]
    fn default_config_roundtrips_and_preserves_builtin_behavior() {
        let content = default_web_engines_config_content();
        let mut parsed = parse_web_engines_config(&content);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.ignored_lines, 0);
        assert_eq!(parsed.engines.len(), 5);
        apply_default_web_engine(&mut parsed.engines, "");

        let ai = parse_web_search_with_engines("? rust", &parsed.engines).unwrap();
        assert_eq!(ai.label, "Google AI");
        assert_eq!(ai.url, "https://www.google.com/search?udm=50&q=rust");

        for (input, label) in [
            ("?gg test", "Google"),
            ("?bd 测试", "百度"),
            ("?gh rs-launcher", "GitHub"),
            ("?fy hello", "翻译"),
        ] {
            let hit = parse_web_search_with_engines(input, &parsed.engines).unwrap();
            assert_eq!(hit.label, label, "input {input}");
        }
    }

    #[test]
    fn config_parser_supports_custom_entries_comments_bom_and_derived_home() {
        let content = "\u{FEFF}# comment\n\n\
            wiki | Wikipedia | https://en.wikipedia.org/w/index.php?search={q} | https://en.wikipedia.org/\n\
            so | Stack Overflow | https://stackoverflow.com/search?q={q}\n";
        let mut parsed = parse_web_engines_config(content);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.ignored_lines, 0);
        assert_eq!(parsed.engines.len(), 2);
        assert_eq!(parsed.engines[1].home_url, "https://stackoverflow.com/");

        apply_default_web_engine(&mut parsed.engines, "so");
        let wiki = parse_web_search_with_engines("?wiki rust", &parsed.engines).unwrap();
        assert_eq!(wiki.label, "Wikipedia");
        assert_eq!(wiki.url, "https://en.wikipedia.org/w/index.php?search=rust");

        let bare = parse_web_search_with_engines("? borrow checker", &parsed.engines).unwrap();
        assert_eq!(bare.label, "Stack Overflow");
        assert_eq!(
            bare.url,
            "https://stackoverflow.com/search?q=borrow%20checker"
        );
    }

    #[test]
    fn config_parser_skips_malformed_non_http_and_duplicate_lines() {
        let content = "\
            # valid first\n\
            gg | Google | https://www.google.com/search?q={q} | https://www.google.com/\n\
            GG | Duplicate Google | https://google.com/search?q={q}\n\
            bad_scheme | File | file:///C:/Windows/cmd.exe\n\
            js | XSS | javascript:alert(1)\n\
            bad_home | BadHome | https://example.com/?q={q} | ftp://example.com/\n\
            too_few | MissingUrl\n\
            a | b | https://example.com/?q={q} | https://example.com/ | extra\n\
            has space | BadKw | https://example.com/?q={q}\n\
            nolbl |   | https://example.com/?q={q}\n\
            wiki | Wikipedia | https://en.wikipedia.org/w/index.php?search={q} | https://en.wikipedia.org/\n";
        let parsed = parse_web_engines_config(content);
        assert!(!parsed.used_fallback);
        assert_eq!(parsed.ignored_lines, 8);
        assert_eq!(parsed.engines.len(), 2);
        assert_eq!(parsed.engines[0].keyword, "gg");
        assert_eq!(parsed.engines[0].label, "Google");
        assert_eq!(parsed.engines[1].keyword, "wiki");
    }

    #[test]
    fn config_parser_falls_back_to_builtin_defaults_when_empty_or_all_invalid() {
        let only_bad = "bad | Bad | file:///C:/cmd.exe\nnot_a_pipe_line\n";
        let parsed = parse_web_engines_config(only_bad);
        assert!(parsed.used_fallback);
        assert_eq!(parsed.ignored_lines, 2);
        assert_eq!(parsed.engines.len(), 5);
        assert_eq!(parsed.engines[0].label, "Google AI");

        let empty = parse_web_engines_config("# only comments\n   \n");
        assert!(empty.used_fallback);
        assert_eq!(empty.ignored_lines, 0);
        assert_eq!(empty.engines.len(), 5);
    }

    #[test]
    fn default_engine_apply_and_cycle_wrap_around() {
        let mut engines = default_web_engines();
        apply_default_web_engine(&mut engines, "bd");
        assert!(engines[2].is_default);
        assert!(!engines[0].is_default);

        let next = next_default_web_engine(&engines, 1).unwrap();
        assert_eq!(next, "gh");
        apply_default_web_engine(&mut engines, &next);
        assert!(engines[3].is_default);

        // Wrap around from last (`fy`) back to first (`` Google AI).
        apply_default_web_engine(&mut engines, "fy");
        assert_eq!(next_default_web_engine(&engines, 1).as_deref(), Some(""));
        // Step backward from first wraps to last (`fy`).
        apply_default_web_engine(&mut engines, "");
        assert_eq!(next_default_web_engine(&engines, -1).as_deref(), Some("fy"));
    }

    #[test]
    fn ensure_and_watcher_detect_file_changes_and_missing_fallback() {
        let dir =
            std::env::temp_dir().join(format!("rs_launcher_web_conf_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conf_path = dir.join(WEB_ENGINES_CONF_NAME);

        // Missing file falls back cleanly.
        let missing = load_web_engines_from_file(&conf_path, "gg");
        assert!(missing.used_fallback);
        assert!(missing.engines[1].is_default);

        // First run creates config with 5 built-in engines; second call is a no-op.
        assert!(ensure_web_engines_config(&conf_path).unwrap());
        assert!(!ensure_web_engines_config(&conf_path).unwrap());

        let mut watcher = WebEngineConfigWatcher::new(conf_path.clone());
        let first = watcher.reload_if_changed("").expect("initial load");
        assert!(!first.used_fallback);
        assert_eq!(first.engines.len(), 5);

        // Unchanged file does not reload.
        assert!(watcher.reload_if_changed("").is_none());

        // Appending a custom engine triggers reload on next check.
        let mut updated = std::fs::read_to_string(&conf_path).unwrap();
        updated.push_str(
            "wiki | Wikipedia | https://en.wikipedia.org/w/index.php?search={q} | https://en.wikipedia.org/\n",
        );
        std::fs::write(&conf_path, updated).unwrap();

        let reloaded = watcher
            .reload_if_changed("wiki")
            .expect("should reload after edit");
        assert_eq!(reloaded.engines.len(), 6);
        let hit = parse_web_search_with_engines("? rust", &reloaded.engines).unwrap();
        assert_eq!(hit.label, "Wikipedia");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
