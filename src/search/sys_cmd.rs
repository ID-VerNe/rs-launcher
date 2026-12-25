//! Built-in global Windows system commands (power, session, Recycle Bin) with bilingual matching.

use crate::model::{ResultSource, SearchResult, ShortcutKind};

use super::ranking::match_score;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysCommand {
    pub target: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub destructive: bool,
    pub keywords: &'static [&'static str],
}

/// Built-in system commands available globally from the query bar.
pub const SYS_COMMANDS: &[SysCommand] = &[
    SysCommand {
        target: "sys:lock",
        name: "锁屏",
        subtitle: "锁定当前会话",
        destructive: false,
        keywords: &[
            "lock",
            "lock screen",
            "lockscreen",
            "suoping",
            "suoding",
            "sp",
            "锁屏",
            "锁定",
            "锁定屏幕",
        ],
    },
    SysCommand {
        target: "sys:sleep",
        name: "睡眠",
        subtitle: "使电脑进入睡眠状态",
        destructive: false,
        keywords: &[
            "sleep", "suspend", "standby", "shuimian", "sm", "睡眠", "待机", "挂起",
        ],
    },
    SysCommand {
        target: "sys:hibernate",
        name: "休眠",
        subtitle: "保存当前状态并进入休眠",
        destructive: false,
        keywords: &["hibernate", "hibernation", "xiumian", "xm", "休眠"],
    },
    SysCommand {
        target: "sys:restart",
        name: "重启",
        subtitle: "重新启动电脑",
        destructive: true,
        keywords: &["restart", "reboot", "chongqi", "cq", "重启", "重新启动"],
    },
    SysCommand {
        target: "sys:shutdown",
        name: "关机",
        subtitle: "关闭电脑",
        destructive: true,
        keywords: &[
            "shutdown",
            "shut down",
            "power off",
            "poweroff",
            "guanji",
            "gj",
            "关机",
            "关闭电脑",
        ],
    },
    SysCommand {
        target: "sys:signout",
        name: "注销",
        subtitle: "注销当前用户会话",
        destructive: true,
        keywords: &[
            "sign out",
            "signout",
            "log off",
            "logoff",
            "logout",
            "log out",
            "zhuxiao",
            "zx",
            "注销",
            "登出",
            "退出登录",
        ],
    },
    SysCommand {
        target: "sys:recycle-open",
        name: "打开回收站",
        subtitle: "在资源管理器中打开回收站",
        destructive: false,
        keywords: &[
            "recycle",
            "recycle bin",
            "open recycle",
            "open recycle bin",
            "trash",
            "huishouzhan",
            "dakaihuishouzhan",
            "hsz",
            "回收站",
            "打开回收站",
        ],
    },
    SysCommand {
        target: "sys:recycle-empty",
        name: "清空回收站",
        subtitle: "永久删除回收站中的项目",
        destructive: true,
        keywords: &[
            "empty recycle",
            "empty recycle bin",
            "clear recycle bin",
            "empty trash",
            "clear trash",
            "qingkonghuishouzhan",
            "qkhsz",
            "清空回收站",
            "清理回收站",
        ],
    },
];

/// Returns `true` when `target` uses the built-in `sys:` virtual scheme.
pub fn is_sys_target(target: &str) -> bool {
    target.starts_with("sys:")
}

/// Looks up the built-in system command metadata for a `sys:` target.
pub fn find_sys_command(target: &str) -> Option<&'static SysCommand> {
    SYS_COMMANDS.iter().find(|cmd| cmd.target == target)
}

/// Returns `true` when `target` is a destructive system command that supports inline confirmation.
pub fn is_destructive_sys_target(target: &str) -> bool {
    find_sys_command(target).is_some_and(|cmd| cmd.destructive)
}

/// Returns matching built-in system commands for a non-empty query.
///
/// Exact matches score `1100` so executable commands rank ahead of Windows Settings pages
/// (such as `ms-settings:powersleep`) while keeping Settings entries available below them.
pub fn matching_sys_commands(query: &str) -> Vec<SearchResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let q_lower = trimmed.to_lowercase();
    let terms: Vec<&str> = q_lower.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for item in SYS_COMMANDS {
        let exact_match = item.name.to_lowercase() == q_lower
            || item.keywords.iter().any(|k| k.to_lowercase() == q_lower);
        let prefix_match = item.name.to_lowercase().starts_with(&q_lower)
            || item
                .keywords
                .iter()
                .any(|k| k.to_lowercase().starts_with(&q_lower));

        let score = if exact_match {
            Some(1_100)
        } else if prefix_match {
            Some(850)
        } else {
            let haystack = format!(
                "{} {}",
                item.name.to_lowercase(),
                item.keywords.join(" ").to_lowercase()
            );
            let kw_match = if terms.iter().all(|t| haystack.contains(t)) {
                Some(500)
            } else {
                None
            };
            let name_match = match_score(trimmed, item.name, "");
            kw_match.into_iter().chain(name_match).max()
        };

        if let Some(score) = score {
            out.push(SearchResult {
                id: None,
                name: item.name.to_string(),
                target: item.target.to_string(),
                kind: ShortcutKind::App,
                source: ResultSource::InstalledApp,
                score,
                use_count: 0,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_all_eight_commands_by_english_chinese_and_pinyin() {
        let cases = [
            ("lock", "sys:lock"),
            ("锁屏", "sys:lock"),
            ("suoping", "sys:lock"),
            ("sleep", "sys:sleep"),
            ("睡眠", "sys:sleep"),
            ("shuimian", "sys:sleep"),
            ("hibernate", "sys:hibernate"),
            ("休眠", "sys:hibernate"),
            ("xiumian", "sys:hibernate"),
            ("restart", "sys:restart"),
            ("重启", "sys:restart"),
            ("chongqi", "sys:restart"),
            ("shutdown", "sys:shutdown"),
            ("关机", "sys:shutdown"),
            ("guanji", "sys:shutdown"),
            ("sign out", "sys:signout"),
            ("注销", "sys:signout"),
            ("zhuxiao", "sys:signout"),
            ("recycle", "sys:recycle-open"),
            ("回收站", "sys:recycle-open"),
            ("huishouzhan", "sys:recycle-open"),
            ("empty recycle", "sys:recycle-empty"),
            ("清空回收站", "sys:recycle-empty"),
            ("qingkonghuishouzhan", "sys:recycle-empty"),
        ];
        for (query, expected_target) in cases {
            let hits = matching_sys_commands(query);
            assert!(
                hits.iter().any(|r| r.target == expected_target),
                "query `{query}` should match `{expected_target}`, got: {hits:?}"
            );
        }
    }

    #[test]
    fn destructive_flags_match_spec() {
        assert!(!is_destructive_sys_target("sys:lock"));
        assert!(!is_destructive_sys_target("sys:sleep"));
        assert!(!is_destructive_sys_target("sys:hibernate"));
        assert!(!is_destructive_sys_target("sys:recycle-open"));
        assert!(is_destructive_sys_target("sys:restart"));
        assert!(is_destructive_sys_target("sys:shutdown"));
        assert!(is_destructive_sys_target("sys:signout"));
        assert!(is_destructive_sys_target("sys:recycle-empty"));
        assert!(!is_destructive_sys_target("ms-settings:powersleep"));
    }

    #[test]
    fn empty_or_unrelated_query_returns_no_sys_commands() {
        assert!(matching_sys_commands("").is_empty());
        assert!(matching_sys_commands("   ").is_empty());
        assert!(matching_sys_commands("notepad_xyz_123").is_empty());
    }

    #[test]
    fn exact_keyword_scores_higher_than_prefix_and_substring() {
        let exact = matching_sys_commands("sleep")
            .into_iter()
            .find(|r| r.target == "sys:sleep")
            .unwrap();
        let prefix = matching_sys_commands("slee")
            .into_iter()
            .find(|r| r.target == "sys:sleep")
            .unwrap();
        let sub = matching_sys_commands("leep")
            .into_iter()
            .find(|r| r.target == "sys:sleep")
            .unwrap();
        assert!(exact.score > prefix.score);
        assert!(prefix.score > sub.score);
    }
}
