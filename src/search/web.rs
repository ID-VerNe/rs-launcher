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

use crate::model::{ResultSource, SearchResult, ShortcutKind};

struct WebEngine {
    /// Keyword between the `?` trigger and the query; `""` is the default engine that accepts
    /// any remainder. Longer keywords are listed first.
    keyword: &'static str,
    url_base: &'static str,
    home_url: &'static str,
    label: &'static str,
}

const WEB_ENGINES: &[WebEngine] = &[
    WebEngine {
        keyword: "gg",
        url_base: "https://www.google.com/search?q=",
        home_url: "https://www.google.com/",
        label: "Google",
    },
    WebEngine {
        keyword: "bd",
        url_base: "https://www.baidu.com/s?wd=",
        home_url: "https://www.baidu.com/",
        label: "百度",
    },
    WebEngine {
        keyword: "gh",
        url_base: "https://github.com/search?q=",
        home_url: "https://github.com/",
        label: "GitHub",
    },
    WebEngine {
        keyword: "fy",
        url_base: "https://fanyi.baidu.com/mtpe-individual/transText?lang=en2zh&query=",
        home_url: "https://fanyi.baidu.com/",
        label: "翻译",
    },
    WebEngine {
        keyword: "",
        url_base: "https://www.google.com/search?udm=50&q=",
        home_url: "https://www.google.com/search?udm=50",
        label: "Google AI",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchHit {
    pub label: &'static str,
    pub query: String,
    pub url: String,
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

/// Parses a quick online search command (if `input` starts with `?` / `？`).
pub fn parse_web_search(input: &str) -> Option<WebSearchHit> {
    let trimmed = input.trim_start();
    // Everything after the `?` / `？` trigger; `None` when the trigger itself is absent.
    let after_trigger = trimmed
        .strip_prefix('?')
        .or_else(|| trimmed.strip_prefix('？'))?;
    for engine in WEB_ENGINES {
        let rest = if engine.keyword.is_empty() {
            Some(after_trigger)
        } else {
            match after_trigger.strip_prefix(engine.keyword) {
                // A keyword engine only matches when the keyword stands alone (`?gh` -> home)
                // or is separated from the query by whitespace (`?gh rusqlite`).
                Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => Some(rest),
                _ => None,
            }
        };
        if let Some(rest) = rest {
            let q = rest.trim();
            let url = if q.is_empty() {
                engine.home_url.to_string()
            } else {
                format!("{}{}", engine.url_base, encode_query_component(q))
            };
            return Some(WebSearchHit {
                label: engine.label,
                query: q.to_string(),
                url,
            });
        }
    }
    None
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
    if let Some((h, port)) = host_port.rsplit_once(':') {
        if !h.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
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
    // Domain with 2..=6 ASCII-letter TLD (avoid treating plain filenames like `a.rs` or
    // `foo.exe` as URLs by checking common web TLDs or excluding known file extensions).
    if octets.len() >= 2 {
        let tld = octets[octets.len() - 1];
        let is_file_ext = matches!(
            tld,
            "exe" | "lnk" | "bat" | "cmd" | "ps1" | "dll" | "sys" | "txt" | "md" | "rs" | "py"
                | "js" | "ts" | "tsx" | "json" | "toml" | "yaml" | "yml" | "ini" | "db" | "log"
                | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "zip" | "rar" | "7z"
                | "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "mp3" | "mp4" | "mkv" | "wav"
                | "url" | "html" | "htm" | "css"
        );
        if !is_file_ext && (2..=6).contains(&tld.len()) && tld.bytes().all(|b| b.is_ascii_alphabetic())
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
    let url = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else if lower.starts_with("localhost")
        || lower.starts_with("127.0.0.1")
        || lower
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|hp| hp.split(':').next().is_some_and(|h| h.bytes().all(|b| b.is_ascii_digit() || b == b'.')))
    {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    };
    Some(WebSearchHit {
        label: "打开网址",
        query: trimmed.to_string(),
        url,
    })
}

/// Converts a `WebSearchHit` into a top-ranked `SearchResult` row.
pub fn to_search_result(hit: WebSearchHit) -> SearchResult {
    let name = if hit.label == "打开网址" {
        // Drop the scheme so the title reads like a human address ("打开网址：github.com").
        let shown = hit
            .url
            .strip_prefix("https://")
            .or_else(|| hit.url.strip_prefix("http://"))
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
        assert_eq!(hit.url, "https://www.google.com/search?udm=50&q=rust%20launcher");

        let hit_full = parse_web_search("？你好").unwrap();
        assert_eq!(hit_full.label, "Google AI");
        assert!(hit_full.url.starts_with("https://www.google.com/search?udm=50&q="));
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
}
