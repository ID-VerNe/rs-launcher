//! UI view enums, action descriptors, input keys, and commands emitted by `UiState`.

use crate::model::{AppSettings, HotkeyMode, ShortcutKind, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    SearchList,
    ActionPanel,
    AddView(AddTab),
    Settings,
    EditShortcut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddTab {
    Software,
    Url,
    Files,
}

impl AddTab {
    pub const ALL: [Self; 3] = [Self::Software, Self::Url, Self::Files];

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Software => "添加软件",
            Self::Url => "添加网址",
            Self::Files => "添加文件/文件夹",
        }
    }
}

/// Exact 8 items matching the reference ActionPanel screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionItem {
    Open,
    OpenWith,
    RunAsAdmin,
    Reveal,
    CopyPath,
    Copy,
    Cut,
    Properties,
}

impl ActionItem {
    pub const ALL: [Self; 8] = [
        Self::Open,
        Self::OpenWith,
        Self::RunAsAdmin,
        Self::Reveal,
        Self::CopyPath,
        Self::Copy,
        Self::Cut,
        Self::Properties,
    ];

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Open => "打开",
            Self::OpenWith => "打开方式",
            Self::RunAsAdmin => "以管理员身份运行",
            Self::Reveal => "打开文件所在位置",
            Self::CopyPath => "复制完整文件路径",
            Self::Copy => "复制",
            Self::Cut => "剪切",
            Self::Properties => "属性",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridHit {
    Shortcut(usize),
    AddTile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListQuickBtn {
    Pin,
    Reveal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlField {
    Title,
    Url,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesBtn {
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    Name,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsHit {
    Hotkey(HotkeyMode),
    HotkeyCustom,
    Theme(ThemeMode),
    AutostartToggle,
    GridCols(i32),
    GridRows(i32),
    EverythingAction,
    ConfirmSysCommandsToggle,
    RestartAsAdmin,
    UpdateAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Tab,
    NextTab,
    PrevTab,
    Escape,
    Backspace,
    Home,
    End,
    Char(char),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    None,
    HideWindow,
    QueryChanged(String),
    Launch {
        target: String,
        kind: ShortcutKind,
        shortcut_id: Option<i64>,
    },
    ExecuteAction {
        action: ActionItem,
        target: String,
        kind: ShortcutKind,
    },
    RequestFileMeta {
        target: String,
        kind: ShortcutKind,
    },
    TogglePinResult {
        name: String,
        target: String,
        kind: ShortcutKind,
    },
    RevealTarget(String),
    AddShortcut {
        name: String,
        target: String,
        kind: ShortcutKind,
    },
    UpdateShortcut {
        id: i64,
        name: String,
        target: String,
        kind: ShortcutKind,
        icon_path: Option<String>,
    },
    RemoveShortcutByTarget(String),
    OpenPortableFilePicker,
    OpenFilePicker,
    OpenFolderPicker,
    UpdateSettings {
        settings: AppSettings,
        prev_autostart: bool,
    },
    EverythingAction,
    SetHotkeyRecording(bool),
    RestartAsAdmin,
    UpdateAction,
    ScanInstalledApps,
}
