use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutKind {
    App,
    Url,
    File,
    Folder,
}

impl ShortcutKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Url => "url",
            Self::File => "file",
            Self::Folder => "folder",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "app" => Some(Self::App),
            "url" => Some(Self::Url),
            "file" => Some(Self::File),
            "folder" | "dir" | "directory" => Some(Self::Folder),
            _ => None,
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        Self::parse(s).unwrap_or(Self::App)
    }
}

impl fmt::Display for ShortcutKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub id: i64,
    pub name: String,
    pub target: String,
    pub kind: ShortcutKind,
    pub icon_path: Option<String>,
    pub sort_order: i64,
    pub grid_col: Option<i64>,
    pub grid_row: Option<i64>,
    pub use_count: i64,
    pub last_used: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResultSource {
    Shortcut,
    InstalledApp,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub id: Option<i64>,
    pub name: String,
    pub target: String,
    pub kind: ShortcutKind,
    pub source: ResultSource,
    pub score: i32,
    pub use_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileMeta {
    pub name: String,
    pub file_type: String,
    pub location: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub modified_text: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HotkeyMode {
    #[default]
    AltSpace,
    DoubleCtrl,
}

impl HotkeyMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AltSpace => "alt_space",
            Self::DoubleCtrl => "double_ctrl",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "alt_space" | "alt+space" | "altspace" => Some(Self::AltSpace),
            "double_ctrl" | "doublectrl" | "ctrl_ctrl" => Some(Self::DoubleCtrl),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::AltSpace => "Alt + Space",
            Self::DoubleCtrl => "双击 Ctrl",
        }
    }
}

impl fmt::Display for HotkeyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
    System,
}

impl ThemeMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => "跟随系统",
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub const MIN_GRID_COLS: usize = 4;
pub const MAX_GRID_COLS: usize = 12;
pub const MIN_GRID_ROWS: usize = 2;
pub const MAX_GRID_ROWS: usize = 8;
pub const DEFAULT_GRID_COLS: usize = 7;
pub const DEFAULT_GRID_ROWS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub hotkey: HotkeyMode,
    pub theme: ThemeMode,
    pub autostart: bool,
    pub max_results: usize,
    pub grid_cols: usize,
    pub grid_rows: usize,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: HotkeyMode::default(),
            theme: ThemeMode::default(),
            autostart: false,
            max_results: 50,
            grid_cols: DEFAULT_GRID_COLS,
            grid_rows: DEFAULT_GRID_ROWS,
        }
    }
}

/// Normalizes a shortcut/search target for deduplication and cache keys.
///
/// - URLs (`http://` / `https://`): trimmed, scheme and host lowercased while preserving
///   path/query/fragment case, trailing `/` removed.
/// - Paths: trimmed, `/` replaced with `\`, trailing `\` removed, lowercased.
pub fn normalize_target_key(target: &str) -> String {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let scheme_len = if trimmed
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        Some(7)
    } else if trimmed
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        Some(8)
    } else {
        None
    };
    if let Some(slen) = scheme_len {
        let scheme = trimmed[..slen].to_ascii_lowercase();
        let after = &trimmed[slen..];
        let host_end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let host = after[..host_end].to_ascii_lowercase();
        let rest = &after[host_end..];
        format!("{scheme}{host}{rest}")
            .trim_end_matches('/')
            .to_string()
    } else {
        trimmed
            .to_lowercase()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_kind_roundtrip() {
        for kind in [
            ShortcutKind::App,
            ShortcutKind::Url,
            ShortcutKind::File,
            ShortcutKind::Folder,
        ] {
            assert_eq!(ShortcutKind::parse(kind.as_str()), Some(kind));
            assert_eq!(ShortcutKind::from_str_lossy(&kind.to_string()), kind);
        }
        assert_eq!(ShortcutKind::parse("DIR"), Some(ShortcutKind::Folder));
        assert_eq!(ShortcutKind::parse("unknown"), None);
        assert_eq!(ShortcutKind::from_str_lossy("unknown"), ShortcutKind::App);
    }

    #[test]
    fn hotkey_and_theme_roundtrip() {
        assert_eq!(
            HotkeyMode::parse(HotkeyMode::AltSpace.as_str()),
            Some(HotkeyMode::AltSpace)
        );
        assert_eq!(
            HotkeyMode::parse(HotkeyMode::DoubleCtrl.as_str()),
            Some(HotkeyMode::DoubleCtrl)
        );
        assert_eq!(HotkeyMode::parse("invalid"), None);

        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
            assert_eq!(ThemeMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(ThemeMode::default(), ThemeMode::Light);
        assert_eq!(ThemeMode::parse("invalid"), None);
    }

    #[test]
    fn result_source_ordering() {
        assert!(ResultSource::Shortcut < ResultSource::InstalledApp);
        assert!(ResultSource::InstalledApp < ResultSource::Everything);
    }

    #[test]
    fn normalize_target_key_handles_urls_and_paths() {
        assert_eq!(normalize_target_key("   "), "");
        assert_eq!(
            normalize_target_key("  HTTPS://GitHub.com/user/repo/// "),
            "https://github.com/user/repo"
        );
        assert_eq!(
            normalize_target_key("https://Example.COM/Path/Case?v=AbC#Frag"),
            "https://example.com/Path/Case?v=AbC#Frag"
        );
        assert_ne!(
            normalize_target_key("https://example.com/?v=AbC"),
            normalize_target_key("https://example.com/?v=abc")
        );
        assert_eq!(
            normalize_target_key("  C:/Program Files/App/  "),
            r"c:\program files\app"
        );
        assert_eq!(
            normalize_target_key(r"D:\Docs\"),
            r"d:\docs"
        );
        assert_eq!(normalize_target_key("中文路径"), "中文路径");
    }
}
