//! Command-mode prefix parser (`>` / `$`) producing pinned `cmd:<command>` rows.

use crate::model::{ResultSource, SearchResult, ShortcutKind};

/// Parses a `>` or `$` prefixed command-mode query into a pinned `SearchResult`.
pub fn try_run_cmd_result(query: &str) -> Option<SearchResult> {
    let trimmed = query.trim_start();
    let rest = trimmed
        .strip_prefix('>')
        .or_else(|| trimmed.strip_prefix('$'))?;
    let cmd = rest.trim();

    if cmd.is_empty() {
        Some(SearchResult {
            id: None,
            name: "命令模式：输入命令或路径后回车".to_string(),
            target: "cmd:".to_string(),
            kind: ShortcutKind::App,
            source: ResultSource::Shortcut,
            score: 9_800,
            use_count: 0,
        })
    } else {
        Some(SearchResult {
            id: None,
            name: format!("运行命令：{cmd}"),
            target: format!("cmd:{cmd}"),
            kind: ShortcutKind::App,
            source: ResultSource::Shortcut,
            score: 9_800,
            use_count: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gt_and_dollar_command_prefixes() {
        let empty_gt = try_run_cmd_result(">").expect("cmd hint");
        assert_eq!(empty_gt.name, "命令模式：输入命令或路径后回车");
        assert_eq!(empty_gt.target, "cmd:");
        assert_eq!(empty_gt.score, 9_800);

        let empty_dollar = try_run_cmd_result("  $   ").expect("cmd hint");
        assert_eq!(empty_dollar.target, "cmd:");

        let cmd = try_run_cmd_result("> ipconfig /all ").expect("cmd row");
        assert_eq!(cmd.name, "运行命令：ipconfig /all");
        assert_eq!(cmd.target, "cmd:ipconfig /all");
        assert_eq!(cmd.source, ResultSource::Shortcut);

        let dollar = try_run_cmd_result("$ wt").expect("dollar row");
        assert_eq!(dollar.name, "运行命令：wt");
        assert_eq!(dollar.target, "cmd:wt");
    }

    #[test]
    fn non_command_queries_return_none() {
        assert!(try_run_cmd_result("").is_none());
        assert!(try_run_cmd_result("notepad").is_none());
        assert!(try_run_cmd_result("1 > 0").is_none());
    }
}
