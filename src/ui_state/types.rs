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
    WebEngines,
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
pub enum SettingsRow {
    Hotkey,
    Theme,
    Autostart,
    GridSize,
    ConfirmSysCommands,
    Everything,
    Admin,
    Update,
    WebEngines,
}

impl SettingsRow {
    pub const ALL: [Self; 9] = [
        Self::Hotkey,
        Self::Theme,
        Self::Autostart,
        Self::GridSize,
        Self::ConfirmSysCommands,
        Self::Everything,
        Self::Admin,
        Self::Update,
        Self::WebEngines,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Hotkey => 0,
            Self::Theme => 1,
            Self::Autostart => 2,
            Self::GridSize => 3,
            Self::ConfirmSysCommands => 4,
            Self::Everything => 5,
            Self::Admin => 6,
            Self::Update => 7,
            Self::WebEngines => 8,
        }
    }

    pub const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Self::Hotkey),
            1 => Some(Self::Theme),
            2 => Some(Self::Autostart),
            3 => Some(Self::GridSize),
            4 => Some(Self::ConfirmSysCommands),
            5 => Some(Self::Everything),
            6 => Some(Self::Admin),
            7 => Some(Self::Update),
            8 => Some(Self::WebEngines),
            _ => None,
        }
    }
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
    OpenWebEngines,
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
    Delete,
    MoveUp,
    MoveDown,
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
}
