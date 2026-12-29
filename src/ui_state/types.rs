//! UI view enums, action descriptors, input keys, and commands emitted by `UiState`.

use crate::model::{AppSettings, CommandShell, HotkeyMode, ShortcutKind, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    SearchList,
    ActionPanel,
    AddView(AddTab),
    Settings,
    EditShortcut,
    WebEngines,
    AppSources,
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
    CloseWindow,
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
    CycleDefaultWebEngine,
    OpenWebEngines,
    CommandShell(CommandShell),
    KeepCmdShellOpenToggle,
    OpenAppSources,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebEngineField {
    Label,
    Keyword,
    UrlTemplate,
    HomeUrl,
}

impl WebEngineField {
    pub const ALL: [Self; 4] = [Self::Label, Self::Keyword, Self::UrlTemplate, Self::HomeUrl];

    pub const fn next(self) -> Self {
        match self {
            Self::Label => Self::Keyword,
            Self::Keyword => Self::UrlTemplate,
            Self::UrlTemplate => Self::HomeUrl,
            Self::HomeUrl => Self::Label,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Label => Self::HomeUrl,
            Self::Keyword => Self::Label,
            Self::UrlTemplate => Self::Keyword,
            Self::HomeUrl => Self::UrlTemplate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebEngineForm {
    pub editing_id: Option<i64>,
    pub label: String,
    pub label_edit: super::TextEdit,
    pub keyword: String,
    pub keyword_edit: super::TextEdit,
    pub url_template: String,
    pub url_template_edit: super::TextEdit,
    pub home_url: String,
    pub home_url_edit: super::TextEdit,
    pub focus: WebEngineField,
    pub error: Option<String>,
}

impl WebEngineForm {
    pub fn new_empty() -> Self {
        Self {
            editing_id: None,
            label: String::new(),
            label_edit: super::TextEdit::new(),
            keyword: String::new(),
            keyword_edit: super::TextEdit::new(),
            url_template: String::new(),
            url_template_edit: super::TextEdit::new(),
            home_url: String::new(),
            home_url_edit: super::TextEdit::new(),
            focus: WebEngineField::Label,
            error: None,
        }
    }

    pub fn from_engine(e: &crate::model::WebEngine) -> Self {
        Self {
            editing_id: Some(e.id),
            label_edit: super::TextEdit {
                cursor: e.label.chars().count(),
                anchor: None,
            },
            label: e.label.clone(),
            keyword_edit: super::TextEdit {
                cursor: e.keyword.chars().count(),
                anchor: None,
            },
            keyword: e.keyword.clone(),
            url_template_edit: super::TextEdit {
                cursor: e.url_template.chars().count(),
                anchor: None,
            },
            url_template: e.url_template.clone(),
            home_url_edit: super::TextEdit {
                cursor: e.home_url.chars().count(),
                anchor: None,
            },
            home_url: e.home_url.clone(),
            focus: WebEngineField::Label,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebEngineAction {
    SetDefault,
    ToggleEnabled,
    Edit,
    MoveUp,
    MoveDown,
    Delete,
}

impl WebEngineAction {
    pub const ALL: [Self; 6] = [
        Self::SetDefault,
        Self::ToggleEnabled,
        Self::Edit,
        Self::MoveUp,
        Self::MoveDown,
        Self::Delete,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebEngineConfirm {
    Delete(i64),
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebEngineHit {
    AddBtn,
    ResetBtn,
    Row(usize),
    RowToggle(usize),
    Action(WebEngineAction),
    FormField(WebEngineField),
    FormSave,
    FormCancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusRegion {
    #[default]
    Primary,
    GridUpdateChip,
    GridGear,
    SearchListPinBtn,
    SearchListRecentChip(usize),
    SearchListGear,
    WebEnginesResetBtn,
    WebEnginesAddBtn,
    WebEnginesAction(WebEngineAction),
    AppSourcesRescanBtn,
    AppSourcesAddBtn,
    AppSourcesAction(AppSourceAction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinAppSource {
    StartMenu,
    Desktop,
    UwpApps,
    PathEnv,
}

impl BuiltinAppSource {
    pub const ALL: [Self; 4] = [Self::StartMenu, Self::Desktop, Self::UwpApps, Self::PathEnv];
    pub const COUNT: usize = 4;

    pub const fn from_row(row: usize) -> Option<Self> {
        match row {
            0 => Some(Self::StartMenu),
            1 => Some(Self::Desktop),
            2 => Some(Self::UwpApps),
            3 => Some(Self::PathEnv),
            _ => None,
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            Self::StartMenu | Self::Desktop | Self::UwpApps => "内置",
            Self::PathEnv => "PATH",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::StartMenu => "开始菜单",
            Self::Desktop => "桌面快捷方式",
            Self::UwpApps => "Windows 应用 (UWP)",
            Self::PathEnv => "PATH 环境变量",
        }
    }

    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::StartMenu => "扫描公共与当前用户开始菜单中的程序快捷方式",
            Self::Desktop => "扫描公共桌面与当前用户桌面中的可执行文件与快捷方式",
            Self::UwpApps => "索引 Microsoft Store 与系统已打包的现代应用",
            Self::PathEnv => "仅扫描 PATH 各目录顶层可执行文件（不递归子目录）",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSourceAction {
    ToggleEnabled,
    Remove,
}

impl AppSourceAction {
    pub const ALL: [Self; 2] = [Self::ToggleEnabled, Self::Remove];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSourceHit {
    AddBtn,
    RescanBtn,
    Row(usize),
    RowToggle(usize),
    Action(AppSourceAction),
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
    /// Move focus forward to the next view-scoped region (`F6`).
    FocusNextRegion,
    /// Move focus backward to the previous view-scoped region (`Shift+F6`).
    FocusPrevRegion,
    /// Open Settings from Grid or SearchList (`Ctrl+,`).
    OpenSettings,
    /// Toggle pin on the selected pinnable SearchList result (`Ctrl+P`).
    TogglePin,
    Escape,
    Backspace,
    Delete,
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    /// Add a new web search engine (`Ctrl+N`).
    WebEngineAdd,
    /// Set the selected web search engine as default (`Ctrl+D`).
    WebEngineSetDefault,
    /// Reset web search engines to built-in defaults (`Ctrl+R`).
    WebEngineReset,
    /// Add a custom app scan folder (`Ctrl+N`).
    AppSourcesAdd,
    /// Trigger an immediate app scan (`Ctrl+R`).
    AppSourcesRescan,
    Home,
    End,
    Char(char),
    /// Quick-launch visible SearchList row at 0-based offset `0..9` (`Alt+1..9`).
    QuickLaunch(usize),
    /// Run the selected SearchList file result as administrator (`Ctrl+Shift+Enter`).
    RunAsAdmin,
    /// Copy the selected SearchList file result's full path (`Ctrl+Shift+C`).
    CopyPath,
    /// Open the ActionPanel for the selected SearchList file result (`Shift+Enter`).
    OpenActions,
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
    MoveGridTile {
        src: usize,
        dst_row: usize,
        dst_col: usize,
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
    CloseWindow(isize),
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
    SaveWebEngine {
        id: Option<i64>,
        keyword: String,
        label: String,
        url_template: String,
        home_url: String,
    },
    SetDefaultWebEngine(i64),
    ToggleWebEngineEnabled {
        id: i64,
        enabled: bool,
    },
    DeleteWebEngine(i64),
    ReorderWebEngines(Vec<i64>),
    ResetWebEngines,
    PickAppScanSourceFolder,
    ToggleBuiltinAppSource(BuiltinAppSource),
    ToggleAppScanSource {
        id: i64,
        enabled: bool,
    },
    RemoveAppScanSource(i64),
}
