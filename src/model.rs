//! Shared domain models (`Shortcut`, `WebEngine`, `AppScanSource`, `OpenWindow`, `SearchResult`),
//! settings & shell types (`AppSettings`, `CommandShell`, `HotkeyMode`, `ThemeMode`), UWP/window
//! target helpers, and unified target normalization (`normalize_target_key`).

use std::borrow::Cow;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebEngine {
    pub id: i64,
    pub keyword: String,
    pub label: String,
    pub url_template: String,
    pub home_url: String,
    pub is_default: bool,
    pub enabled: bool,
    pub sort_order: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppScanSource {
    pub id: i64,
    pub path: String,
    pub enabled: bool,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResultSource {
    Shortcut,
    OpenWindow,
    InstalledApp,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub exe_path: String,
}

/// Canonical prefix for virtual open-window switcher targets (`win:<hwnd>`).
pub const WIN_TARGET_PREFIX: &str = "win:";

/// Builds a virtual open-window target (`win:<hwnd>`) for a Win32 `HWND`.
pub fn win_target(hwnd: isize) -> String {
    format!("{WIN_TARGET_PREFIX}{hwnd}")
}

/// Returns `true` when `target` is a virtual open-window target (`win:<hwnd>`).
pub fn is_win_target(target: &str) -> bool {
    target.starts_with(WIN_TARGET_PREFIX)
}

/// Parses a virtual open-window target (`win:<hwnd>`) into a non-zero `HWND` value.
pub fn parse_win_target(target: &str) -> Option<isize> {
    let raw = target.strip_prefix(WIN_TARGET_PREFIX)?;
    if raw.is_empty() || raw != raw.trim() {
        return None;
    }
    let hwnd = raw.parse::<isize>().ok()?;
    (hwnd != 0).then_some(hwnd)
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

/// Win32 `MOD_ALT` bit for `RegisterHotKey`.
pub const HOTKEY_MOD_ALT: u32 = 0x0001;
/// Win32 `MOD_CONTROL` bit for `RegisterHotKey`.
pub const HOTKEY_MOD_CONTROL: u32 = 0x0002;
/// Win32 `MOD_SHIFT` bit for `RegisterHotKey`.
pub const HOTKEY_MOD_SHIFT: u32 = 0x0004;
/// Win32 `MOD_WIN` bit for `RegisterHotKey`.
pub const HOTKEY_MOD_WIN: u32 = 0x0008;
/// Mask of all supported Win32 hotkey modifier bits.
pub const HOTKEY_MOD_MASK: u32 =
    HOTKEY_MOD_ALT | HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT | HOTKEY_MOD_WIN;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HotkeyMode {
    #[default]
    AltSpace,
    DoubleCtrl,
    Custom {
        modifiers: u32,
        vk: u32,
    },
}

impl HotkeyMode {
    /// Returns `true` if `vk` is a standalone modifier virtual key code (`Shift`, `Ctrl`, `Alt`, `Win`).
    pub const fn is_modifier_vk(vk: u32) -> bool {
        matches!(
            vk,
            0x10..=0x12 // VK_SHIFT, VK_CONTROL, VK_MENU
                | 0x5B..=0x5C // VK_LWIN, VK_RWIN
                | 0xA0..=0xA5 // VK_LSHIFT..=VK_RMENU
        )
    }

    /// Builds a valid `HotkeyMode` from a Win32 modifier bitmask and virtual key code.
    ///
    /// Rejects combinations without at least one modifier (`Ctrl`, `Alt`, `Shift`, `Win`),
    /// modifier-only keys, `Escape` (`0x1B`), `VK_PROCESSKEY` (`0xE5`), and out-of-range VKs.
    /// Normalizes `Alt + Space` to [`HotkeyMode::AltSpace`].
    pub const fn from_combo(modifiers: u32, vk: u32) -> Option<Self> {
        let mods = modifiers & HOTKEY_MOD_MASK;
        if mods == 0
            || vk < 0x08
            || vk > 0xFE
            || vk == 0x1B
            || vk == 0xE5
            || Self::is_modifier_vk(vk)
        {
            return None;
        }
        if mods == HOTKEY_MOD_ALT && vk == 0x20 {
            return Some(Self::AltSpace);
        }
        Some(Self::Custom {
            modifiers: mods,
            vk,
        })
    }

    pub fn as_str(&self) -> Cow<'static, str> {
        match self {
            Self::AltSpace => Cow::Borrowed("alt_space"),
            Self::DoubleCtrl => Cow::Borrowed("double_ctrl"),
            Self::Custom { modifiers, vk } => {
                Cow::Owned(format!("custom:{}", format_combo(*modifiers, *vk, true)))
            }
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "alt_space" | "alt+space" | "altspace" => return Some(Self::AltSpace),
            "double_ctrl" | "doublectrl" | "ctrl_ctrl" => return Some(Self::DoubleCtrl),
            _ => {}
        }
        let body = lower.strip_prefix("custom:").unwrap_or(&lower).trim();
        if body.is_empty() {
            return None;
        }
        let mut modifiers = 0u32;
        let mut key_vk: Option<u32> = None;
        for part in body.split('+') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            match token {
                "ctrl" | "control" => modifiers |= HOTKEY_MOD_CONTROL,
                "alt" | "menu" => modifiers |= HOTKEY_MOD_ALT,
                "shift" => modifiers |= HOTKEY_MOD_SHIFT,
                "win" | "super" | "meta" | "cmd" => modifiers |= HOTKEY_MOD_WIN,
                _ => {
                    if key_vk.is_some() {
                        return None;
                    }
                    key_vk = parse_vk_token(token);
                    key_vk?;
                }
            }
        }
        Self::from_combo(modifiers, key_vk?)
    }

    pub fn label(&self) -> Cow<'static, str> {
        match self {
            Self::AltSpace => Cow::Borrowed("Alt + Space"),
            Self::DoubleCtrl => Cow::Borrowed("双击 Ctrl"),
            Self::Custom { modifiers, vk } => Cow::Owned(format_combo(*modifiers, *vk, false)),
        }
    }
}

fn format_combo(modifiers: u32, vk: u32, storage: bool) -> String {
    let mut parts: Vec<Cow<'static, str>> = Vec::with_capacity(5);
    if modifiers & HOTKEY_MOD_CONTROL != 0 {
        parts.push(Cow::Borrowed(if storage { "ctrl" } else { "Ctrl" }));
    }
    if modifiers & HOTKEY_MOD_ALT != 0 {
        parts.push(Cow::Borrowed(if storage { "alt" } else { "Alt" }));
    }
    if modifiers & HOTKEY_MOD_SHIFT != 0 {
        parts.push(Cow::Borrowed(if storage { "shift" } else { "Shift" }));
    }
    if modifiers & HOTKEY_MOD_WIN != 0 {
        parts.push(Cow::Borrowed(if storage { "win" } else { "Win" }));
    }
    parts.push(format_vk_token(vk, storage));
    let sep = if storage { "+" } else { " + " };
    parts.join(sep)
}

fn format_vk_token(vk: u32, storage: bool) -> Cow<'static, str> {
    match vk {
        0x41..=0x5A => {
            let ch = (vk as u8) as char;
            if storage {
                Cow::Owned(ch.to_ascii_lowercase().to_string())
            } else {
                Cow::Owned(ch.to_string())
            }
        }
        0x30..=0x39 => Cow::Owned(((vk as u8) as char).to_string()),
        0x70..=0x87 => {
            let n = vk - 0x70 + 1;
            if storage {
                Cow::Owned(format!("f{n}"))
            } else {
                Cow::Owned(format!("F{n}"))
            }
        }
        0x60..=0x69 => {
            let n = vk - 0x60;
            if storage {
                Cow::Owned(format!("num{n}"))
            } else {
                Cow::Owned(format!("Num{n}"))
            }
        }
        0x20 => Cow::Borrowed(if storage { "space" } else { "Space" }),
        0x09 => Cow::Borrowed(if storage { "tab" } else { "Tab" }),
        0x0D => Cow::Borrowed(if storage { "enter" } else { "Enter" }),
        0x08 => Cow::Borrowed(if storage { "backspace" } else { "Backspace" }),
        0x2D => Cow::Borrowed(if storage { "insert" } else { "Insert" }),
        0x2E => Cow::Borrowed(if storage { "delete" } else { "Delete" }),
        0x24 => Cow::Borrowed(if storage { "home" } else { "Home" }),
        0x23 => Cow::Borrowed(if storage { "end" } else { "End" }),
        0x21 => Cow::Borrowed(if storage { "pageup" } else { "PageUp" }),
        0x22 => Cow::Borrowed(if storage { "pagedown" } else { "PageDown" }),
        0x26 => Cow::Borrowed(if storage { "up" } else { "Up" }),
        0x28 => Cow::Borrowed(if storage { "down" } else { "Down" }),
        0x25 => Cow::Borrowed(if storage { "left" } else { "Left" }),
        0x27 => Cow::Borrowed(if storage { "right" } else { "Right" }),
        0x14 => Cow::Borrowed(if storage { "capslock" } else { "CapsLock" }),
        0x13 => Cow::Borrowed(if storage { "pause" } else { "Pause" }),
        0x2C => Cow::Borrowed(if storage { "printscreen" } else { "PrtSc" }),
        0x6A => Cow::Borrowed(if storage { "nummul" } else { "Num*" }),
        0x6B => Cow::Borrowed(if storage { "numadd" } else { "Num+" }),
        0x6D => Cow::Borrowed(if storage { "numsub" } else { "Num-" }),
        0x6E => Cow::Borrowed(if storage { "numdec" } else { "Num." }),
        0x6F => Cow::Borrowed(if storage { "numdiv" } else { "Num/" }),
        0xC0 => Cow::Borrowed(if storage { "oem3" } else { "`" }),
        0xBD => Cow::Borrowed(if storage { "oemminus" } else { "-" }),
        0xBB => Cow::Borrowed(if storage { "oemplus" } else { "=" }),
        0xDB => Cow::Borrowed(if storage { "oem4" } else { "[" }),
        0xDD => Cow::Borrowed(if storage { "oem6" } else { "]" }),
        0xDC => Cow::Borrowed(if storage { "oem5" } else { "\\" }),
        0xBA => Cow::Borrowed(if storage { "oem1" } else { ";" }),
        0xDE => Cow::Borrowed(if storage { "oem7" } else { "'" }),
        0xBC => Cow::Borrowed(if storage { "oemcomma" } else { "," }),
        0xBE => Cow::Borrowed(if storage { "oemperiod" } else { "." }),
        0xBF => Cow::Borrowed(if storage { "oem2" } else { "/" }),
        other => {
            if storage {
                Cow::Owned(format!("vk_0x{other:02x}"))
            } else {
                Cow::Owned(format!("0x{other:02X}"))
            }
        }
    }
}

fn parse_vk_token(token: &str) -> Option<u32> {
    if token.len() == 1 {
        let b = token.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Some(b.to_ascii_uppercase() as u32);
        }
        if b.is_ascii_digit() {
            return Some(b as u32);
        }
    }
    if let Some(rest) = token.strip_prefix('f')
        && let Ok(n) = rest.parse::<u32>()
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    if let Some(rest) = token.strip_prefix("num")
        && rest.len() == 1
        && rest.as_bytes()[0].is_ascii_digit()
    {
        return Some(0x60 + (rest.as_bytes()[0] - b'0') as u32);
    }
    if let Some(hex) = token.strip_prefix("vk_0x") {
        return u32::from_str_radix(hex, 16).ok();
    }
    match token {
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "backspace" | "back" => Some(0x08),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        "capslock" => Some(0x14),
        "pause" => Some(0x13),
        "printscreen" | "prtsc" => Some(0x2C),
        "nummul" | "num*" => Some(0x6A),
        "numadd" => Some(0x6B),
        "numsub" | "num-" => Some(0x6D),
        "numdec" | "num." => Some(0x6E),
        "numdiv" | "num/" => Some(0x6F),
        "oem3" | "`" => Some(0xC0),
        "oemminus" | "-" => Some(0xBD),
        "oemplus" | "=" => Some(0xBB),
        "oem4" | "[" => Some(0xDB),
        "oem6" | "]" => Some(0xDD),
        "oem5" | "\\" => Some(0xDC),
        "oem1" | ";" => Some(0xBA),
        "oem7" | "'" => Some(0xDE),
        "oemcomma" | "," => Some(0xBC),
        "oemperiod" | "." => Some(0xBE),
        "oem2" | "/" => Some(0xBF),
        _ => None,
    }
}

impl fmt::Display for HotkeyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandShell {
    #[default]
    Cmd,
    PowerShell,
    WindowsTerminal,
}

impl CommandShell {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cmd => "cmd",
            Self::PowerShell => "powershell",
            Self::WindowsTerminal => "windows_terminal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cmd" => Some(Self::Cmd),
            "powershell" => Some(Self::PowerShell),
            "windows_terminal" | "wt" => Some(Self::WindowsTerminal),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Cmd => "CMD",
            Self::PowerShell => "PowerShell",
            Self::WindowsTerminal => "Windows Terminal",
        }
    }
}

impl fmt::Display for CommandShell {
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
    pub confirm_sys_commands: bool,
    pub max_results: usize,
    pub grid_cols: usize,
    pub grid_rows: usize,
    pub everything_path: Option<String>,
    pub command_shell: CommandShell,
    pub keep_cmd_shell_open: bool,
    pub scan_start_menu: bool,
    pub scan_desktop: bool,
    pub scan_uwp_apps: bool,
    pub scan_path_env: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hotkey: HotkeyMode::default(),
            theme: ThemeMode::default(),
            autostart: false,
            confirm_sys_commands: true,
            max_results: 50,
            grid_cols: DEFAULT_GRID_COLS,
            grid_rows: DEFAULT_GRID_ROWS,
            everything_path: None,
            command_shell: CommandShell::default(),
            keep_cmd_shell_open: true,
            scan_start_menu: true,
            scan_desktop: true,
            scan_uwp_apps: true,
            scan_path_env: false,
        }
    }
}

/// Canonical prefix for Windows Shell `AppsFolder` targets (`shell:AppsFolder\<AUMID>`).
pub const APPS_FOLDER_PREFIX: &str = r"shell:AppsFolder\";

/// Returns `true` when `target` is a Windows Shell `AppsFolder` UWP/MSIX target
/// (`shell:AppsFolder\<AUMID>`, matched case-insensitively with a non-empty AUMID).
pub fn is_uwp_target(target: &str) -> bool {
    let trimmed = target.trim();
    let prefix_len = APPS_FOLDER_PREFIX.len();
    let Some(prefix) = trimmed.get(..prefix_len) else {
        return false;
    };
    let matches_prefix = prefix.eq_ignore_ascii_case(APPS_FOLDER_PREFIX)
        || prefix.eq_ignore_ascii_case("shell:AppsFolder/");
    matches_prefix
        && !trimmed[prefix_len..]
            .trim_matches(['\\', '/', ' '])
            .is_empty()
}

/// Normalizes a shortcut/search target for deduplication and cache keys.
///
/// - URLs (`http://` / `https://`): trimmed, scheme and host lowercased while preserving
///   path/query/fragment case, trailing `/` removed.
/// - Paths and `shell:AppsFolder\<AUMID>` targets: trimmed, `/` replaced with `\`,
///   trailing `\` removed, lowercased.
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
            HotkeyMode::parse(&HotkeyMode::AltSpace.as_str()),
            Some(HotkeyMode::AltSpace)
        );
        assert_eq!(
            HotkeyMode::parse(&HotkeyMode::DoubleCtrl.as_str()),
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
    fn custom_hotkey_parse_format_and_validation() {
        let ctrl_shift_k =
            HotkeyMode::from_combo(HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT, b'K' as u32)
                .expect("valid custom combo");
        assert_eq!(
            ctrl_shift_k,
            HotkeyMode::Custom {
                modifiers: HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
                vk: b'K' as u32,
            }
        );
        assert_eq!(ctrl_shift_k.as_str(), "custom:ctrl+shift+k");
        assert_eq!(ctrl_shift_k.label(), "Ctrl + Shift + K");
        assert_eq!(
            HotkeyMode::parse(&ctrl_shift_k.as_str()),
            Some(ctrl_shift_k)
        );
        assert_eq!(HotkeyMode::parse("Ctrl + Shift + K"), Some(ctrl_shift_k));
        assert_eq!(HotkeyMode::parse("shift+ctrl+k"), Some(ctrl_shift_k));

        // Win + F1 and Ctrl + Alt + Space round-trip cleanly.
        let win_f1 = HotkeyMode::parse("Win + F1").unwrap();
        assert_eq!(
            win_f1,
            HotkeyMode::Custom {
                modifiers: HOTKEY_MOD_WIN,
                vk: 0x70,
            }
        );
        assert_eq!(win_f1.as_str(), "custom:win+f1");
        assert_eq!(win_f1.label(), "Win + F1");
        assert_eq!(HotkeyMode::parse(&win_f1.as_str()), Some(win_f1));

        let ctrl_alt_space = HotkeyMode::parse("custom:ctrl+alt+space").unwrap();
        assert_eq!(ctrl_alt_space.label(), "Ctrl + Alt + Space");
        assert_eq!(
            HotkeyMode::parse(&ctrl_alt_space.as_str()),
            Some(ctrl_alt_space)
        );

        // Fallback hex VK round-trip.
        let hex_vk = HotkeyMode::from_combo(HOTKEY_MOD_ALT, 0x90).unwrap();
        assert_eq!(hex_vk.as_str(), "custom:alt+vk_0x90");
        assert_eq!(HotkeyMode::parse(&hex_vk.as_str()), Some(hex_vk));

        // Alt + Space normalizes to the built-in AltSpace preset.
        assert_eq!(
            HotkeyMode::from_combo(HOTKEY_MOD_ALT, 0x20),
            Some(HotkeyMode::AltSpace)
        );
        assert_eq!(
            HotkeyMode::parse("custom:alt+space"),
            Some(HotkeyMode::AltSpace)
        );
        assert_eq!(HotkeyMode::parse("Alt + Space"), Some(HotkeyMode::AltSpace));

        // Invalid inputs: missing modifier, modifier-only, escape, empty, duplicate keys.
        assert_eq!(HotkeyMode::from_combo(0, b'K' as u32), None);
        assert_eq!(HotkeyMode::from_combo(HOTKEY_MOD_CONTROL, 0x11), None); // VK_CONTROL
        assert_eq!(HotkeyMode::from_combo(HOTKEY_MOD_ALT, 0x12), None); // VK_MENU
        assert_eq!(HotkeyMode::from_combo(HOTKEY_MOD_WIN, 0x5B), None); // VK_LWIN
        assert_eq!(HotkeyMode::from_combo(HOTKEY_MOD_CONTROL, 0x1B), None); // VK_ESCAPE
        assert_eq!(HotkeyMode::from_combo(HOTKEY_MOD_CONTROL, 0xE5), None); // VK_PROCESSKEY
        assert_eq!(HotkeyMode::parse(""), None);
        assert_eq!(HotkeyMode::parse("custom:"), None);
        assert_eq!(HotkeyMode::parse("k"), None);
        assert_eq!(HotkeyMode::parse("ctrl+"), None);
        assert_eq!(HotkeyMode::parse("ctrl+alt"), None);
        assert_eq!(HotkeyMode::parse("ctrl+a+b"), None);
        assert_eq!(HotkeyMode::parse("ctrl+nonexistent"), None);
    }

    #[test]
    fn result_source_ordering() {
        assert!(ResultSource::Shortcut < ResultSource::OpenWindow);
        assert!(ResultSource::OpenWindow < ResultSource::InstalledApp);
        assert!(ResultSource::InstalledApp < ResultSource::Everything);
    }

    #[test]
    fn win_target_roundtrip_and_validation() {
        assert_eq!(win_target(12345), "win:12345");
        assert!(is_win_target("win:12345"));
        assert!(!is_win_target("sys:lock"));
        assert_eq!(parse_win_target("win:12345"), Some(12345));
        assert_eq!(parse_win_target("win:-42"), Some(-42));
        assert_eq!(parse_win_target("win:0"), None);
        assert_eq!(parse_win_target("win:"), None);
        assert_eq!(parse_win_target("win: 123"), None);
        assert_eq!(parse_win_target("win:abc"), None);
        assert_eq!(parse_win_target("sys:123"), None);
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
        assert_eq!(normalize_target_key(r"D:\Docs\"), r"d:\docs");
        assert_eq!(normalize_target_key("中文路径"), "中文路径");
    }

    #[test]
    fn uwp_target_detection_and_normalization_are_deterministic() {
        let terminal = r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert!(is_uwp_target(terminal));
        assert!(is_uwp_target(
            r"  SHELL:APPSFOLDER\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App  "
        ));
        assert!(is_uwp_target(
            "shell:AppsFolder/Microsoft.WindowsStore_8wekyb3d8bbwe!App"
        ));

        assert!(!is_uwp_target(""));
        assert!(!is_uwp_target(r"shell:AppsFolder\"));
        assert!(!is_uwp_target(r"shell:AppsFolder\   "));
        assert!(!is_uwp_target("shell:AppsFolder/"));
        assert!(!is_uwp_target(r"C:\Program Files\WindowsApps\wt.exe"));
        assert!(!is_uwp_target("ms-settings:display"));
        assert!(!is_uwp_target("https://example.com"));

        assert_eq!(
            normalize_target_key(terminal),
            r"shell:appsfolder\microsoft.windowsterminal_8wekyb3d8bbwe!app"
        );
        assert_eq!(
            normalize_target_key(terminal),
            normalize_target_key(
                r"  SHELL:APPSFOLDER/microsoft.windowsterminal_8wekyb3d8bbwe!app\ "
            )
        );
        assert_ne!(
            normalize_target_key(terminal),
            normalize_target_key(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
        );
    }

    #[test]
    fn command_shell_roundtrip_and_defaults() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.command_shell, CommandShell::Cmd);
        assert!(defaults.keep_cmd_shell_open);
        assert!(defaults.scan_start_menu);
        assert!(defaults.scan_desktop);
        assert!(defaults.scan_uwp_apps);
        assert!(!defaults.scan_path_env);

        for (shell, raw, label) in [
            (CommandShell::Cmd, "cmd", "CMD"),
            (CommandShell::PowerShell, "powershell", "PowerShell"),
            (
                CommandShell::WindowsTerminal,
                "windows_terminal",
                "Windows Terminal",
            ),
        ] {
            assert_eq!(shell.as_str(), raw);
            assert_eq!(shell.to_string(), raw);
            assert_eq!(shell.label(), label);
            assert_eq!(CommandShell::parse(raw), Some(shell));
            assert_eq!(
                CommandShell::parse(&format!("  {}  ", raw.to_ascii_uppercase())),
                Some(shell)
            );
        }
        assert_eq!(
            CommandShell::parse("wt"),
            Some(CommandShell::WindowsTerminal)
        );
        assert_eq!(CommandShell::parse("unknown"), None);
    }
}
