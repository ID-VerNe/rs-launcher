//! Core updater types and version parsing/comparison (modeled after `abdm-rs`).

use std::path::PathBuf;

/// Version compiled into this binary.
/// Release builds inject the UTC+8 timestamp tag via `RS_LAUNCHER_RELEASE_VERSION`.
pub fn current_version() -> &'static str {
    option_env!("RS_LAUNCHER_RELEASE_VERSION")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Three-part numeric version (`yyyy.MMdd.HHmmss` for timestamp tags or `major.minor.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

/// Parses `v2026.1224.102000`, `v0.1.0`, `1.2.3-beta`, or `1.2` into a comparable `Version`.
pub fn parse_version(raw: &str) -> Option<Version> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some(Version {
        major,
        minor,
        patch,
    })
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    matches!(
        (parse_version(candidate), parse_version(current)),
        (Some(c), Some(cur)) if c > cur
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub html_url: String,
    pub installer_name: String,
    pub installer_url: String,
    pub installer_sha256: Option<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading(UpdateInfo),
    Ready {
        info: UpdateInfo,
        installer_path: PathBuf,
    },
    Failed(String),
}

impl UpdateStatus {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_))
    }

    /// Short Chinese status text for the Settings row subtitle.
    pub fn subtitle(&self, current: &str) -> String {
        match self {
            Self::Idle => format!("当前版本 v{current}"),
            Self::Checking => "正在检查更新...".to_string(),
            Self::UpToDate => format!("已是最新版本（v{current}）"),
            Self::Available(info) => format!("发现新版本 v{}（当前 v{current}）", info.version),
            Self::Downloading(info) => format!("正在下载 v{}...", info.version),
            Self::Ready { info, .. } => format!("v{} 已下载校验，重启即可安装", info.version),
            Self::Failed(msg) => format!("检查/更新失败：{msg}"),
        }
    }

    /// Label for the right-side action button in Settings.
    pub fn button_label(&self) -> &'static str {
        match self {
            Self::Checking => "检查中...",
            Self::Available(_) => "下载更新",
            Self::Downloading(_) => "下载中...",
            Self::Ready { .. } => "重启安装",
            Self::Failed(_) => "重试",
            Self::Idle | Self::UpToDate => "检查更新",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ordering_handles_timestamps_and_semver() {
        assert!(is_newer_version("v2026.1224.102500", "0.1.0"));
        assert!(is_newer_version("2026.1224.102501", "2026.1224.102500"));
        assert!(!is_newer_version("v2026.1224.102500", "2026.1224.102500"));
        assert!(!is_newer_version("0.1.0", "2026.1224.102500"));
        assert_eq!(
            parse_version("1.2-beta"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 0
            })
        );
        assert_eq!(parse_version("invalid"), None);
    }
}
