//! Quick online web-search prefix parser and omnibox URL detector.
//!
//! Supports both half-width `?` and full-width `？` triggers backed by customizable SQLite
//! `web_engines` entries. The 5 built-in defaults are:
//! - `?gg <query>` / `？gg <query>` -> Google Search
//! - `?bd <query>` / `？bd <query>` -> Baidu
//! - `?gh <query>` / `？gh <query>` -> GitHub
//! - `?fy <query>` / `？fy <query>` -> Baidu Translate (en2zh)
//! - `? <query>` / `？ <query>`     -> Google AI Search (`udm=50`, default)
//!
//! Keyword prefixes must be followed by whitespace or end of input, so words such as `?ghost`
//! fall through to the active default engine instead of being misread as `?gh ost`.

use crate::model::{ResultSource, SearchResult, ShortcutKind, WebEngine};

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

/// Cycles to the next (or previous when `delta < 0`) enabled engine relative to the current
/// default engine and returns its database `id`.
///
/// Returns `None` when fewer than two enabled engines exist.
pub fn next_default_web_engine_id(engines: &[WebEngine], delta: isize) -> Option<i64> {
    let enabled: Vec<&WebEngine> = engines.iter().filter(|e| e.enabled).collect();
    if enabled.len() < 2 {
        return None;
    }
    let cur = enabled.iter().position(|e| e.is_default).unwrap_or(0);
    let len = enabled.len() as isize;
    let next = (cur as isize + delta).rem_euclid(len) as usize;
    Some(enabled[next].id)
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
    fn next_default_web_engine_id_cycles_enabled_engines_with_wrap_around() {
        let mut engines = default_web_engines();
        // Assign non-sequential SQLite IDs to verify real DB IDs are returned.
        for (i, eng) in engines.iter_mut().enumerate() {
            eng.id = (i as i64 + 1) * 10;
        }
        // Disable Google (id 20) to verify disabled engines are skipped.
        engines[1].enabled = false;

        // Default is Google AI (id 10); forward skips disabled id 20 -> 百度 (id 30).
        assert_eq!(next_default_web_engine_id(&engines, 1), Some(30));
        // Backward from first wraps to last enabled -> 翻译 (id 50).
        assert_eq!(next_default_web_engine_id(&engines, -1), Some(50));

        // Forward from last wraps back to first -> Google AI (id 10).
        engines[0].is_default = false;
        engines[4].is_default = true;
        assert_eq!(next_default_web_engine_id(&engines, 1), Some(10));

        // Fewer than two enabled engines -> None (no-op).
        for eng in engines.iter_mut().take(4) {
            eng.enabled = false;
        }
        assert_eq!(next_default_web_engine_id(&engines, 1), None);
        assert_eq!(next_default_web_engine_id(&[], 1), None);
    }
}
