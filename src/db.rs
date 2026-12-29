//! SQLite persistence layer (`PRAGMA user_version = 4`, WAL mode) for shortcuts, settings,
//! search history, customizable web search engines, and custom app scan folders, plus
//! `%LOCALAPPDATA%\rs-launcher\` data directory management and legacy `%APPDATA%` migration.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

pub use crate::model::normalize_target_key as normalize_target;
use crate::model::{
    AppScanSource, AppSettings, CommandShell, HotkeyMode, Shortcut, ShortcutKind, ThemeMode,
    WebEngine,
};

const SCHEMA_VERSION: i64 = 4;

const SHORTCUT_COLS: &str = "id, name, target, kind, icon_path, sort_order, use_count, last_used, created_at, grid_col, grid_row";
const WEB_ENGINE_COLS: &str =
    "id, keyword, label, url_template, home_url, is_default, enabled, sort_order";
const APP_SCAN_SOURCE_COLS: &str = "id, path, enabled, sort_order";

const SETTING_HOTKEY: &str = "hotkey";
const SETTING_THEME: &str = "theme";
const SETTING_AUTOSTART: &str = "autostart";
const SETTING_CONFIRM_SYS_COMMANDS: &str = "confirm_sys_commands";
const SETTING_MAX_RESULTS: &str = "max_results";
const SETTING_GRID_COLS: &str = "grid_cols";
const SETTING_GRID_ROWS: &str = "grid_rows";
const SETTING_EVERYTHING_PATH: &str = "everything_path";
const SETTING_COMMAND_SHELL: &str = "command_shell";
const SETTING_KEEP_CMD_SHELL_OPEN: &str = "keep_cmd_shell_open";
const SETTING_SCAN_START_MENU: &str = "scan_start_menu";
const SETTING_SCAN_DESKTOP: &str = "scan_desktop";
const SETTING_SCAN_UWP_APPS: &str = "scan_uwp_apps";
const SETTING_SCAN_PATH_ENV: &str = "scan_path_env";

const APP_DIR_NAME: &str = "rs-launcher";
const MAX_SEARCH_HISTORY: i64 = 200;

#[derive(Debug)]
pub enum DbError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    InvalidInput(String),
    DuplicateTarget(String),
    NotFound(i64),
}

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "SQLite error: {e}"),
            Self::Io(e) => write!(f, "IO error: {e}"),
            Self::InvalidInput(msg) => write!(f, "Invalid input: {msg}"),
            Self::DuplicateTarget(t) => write!(f, "Shortcut target already exists: {t}"),
            Self::NotFound(id) => write!(f, "Shortcut not found: {id}"),
        }
    }
}

impl DbError {
    /// Returns a concise Simplified Chinese message suitable for user-facing toasts.
    /// Never exposes raw SQLite error codes, OS paths, or English Rust error strings.
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::DuplicateTarget(_) => "该快捷方式已存在",
            Self::InvalidInput(_) => "输入内容无效，请检查名称和路径",
            Self::NotFound(_) => "快捷方式不存在或已被移除",
            Self::Io(_) => "读写本地数据失败",
            Self::Sqlite(_) => "保存数据失败，请稍后重试",
        }
    }

    /// Returns a Simplified Chinese error message suitable for Web Search Engine banners and
    /// toasts. Preserves localized `InvalidInput` validation copy without English prefixes, maps
    /// `NotFound` to engine-specific wording, and delegates storage errors to [`Self::user_message`].
    pub fn web_engine_user_message(&self) -> Cow<'_, str> {
        match self {
            Self::InvalidInput(msg) => {
                let trimmed = msg.trim();
                if trimmed.is_empty() || trimmed.is_ascii() {
                    Cow::Borrowed("搜索引擎配置无效，请检查输入内容")
                } else {
                    Cow::Borrowed(trimmed)
                }
            }
            Self::NotFound(_) => Cow::Borrowed("搜索引擎不存在或已被移除"),
            Self::DuplicateTarget(_) => Cow::Borrowed("该搜索引擎已存在"),
            Self::Io(_) | Self::Sqlite(_) => Cow::Borrowed(self.user_message()),
        }
    }

    /// Returns a concise Simplified Chinese error message suitable for App Sources banners and
    /// toasts. Preserves localized `InvalidInput` validation copy without English prefixes, maps
    /// `DuplicateTarget`/`NotFound` to folder-specific wording, and delegates storage errors to
    /// [`Self::user_message`].
    pub fn app_scan_source_user_message(&self) -> Cow<'_, str> {
        match self {
            Self::InvalidInput(msg) => {
                let trimmed = msg.trim();
                if trimmed.is_empty() || trimmed.is_ascii() {
                    Cow::Borrowed("文件夹路径无效，请选择有效的文件夹")
                } else {
                    Cow::Borrowed(trimmed)
                }
            }
            Self::DuplicateTarget(_) => Cow::Borrowed("该文件夹已在索引源列表中"),
            Self::NotFound(_) => Cow::Borrowed("该索引源不存在或已被移除"),
            Self::Io(_) | Self::Sqlite(_) => Cow::Borrowed(self.user_message()),
        }
    }
}

impl std::error::Error for DbError {}

impl From<rusqlite::Error> for DbError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

impl From<std::io::Error> for DbError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub type DbResult<T> = Result<T, DbError>;

pub struct Database {
    conn: Connection,
}

/// RAII SQLite `BEGIN IMMEDIATE` transaction guard that rolls back automatically on error or drop.
struct TxGuard<'a> {
    conn: &'a Connection,
    committed: bool,
}

impl<'a> TxGuard<'a> {
    fn begin(conn: &'a Connection) -> DbResult<Self> {
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        Ok(Self {
            conn,
            committed: false,
        })
    }

    fn commit(mut self) -> DbResult<()> {
        self.conn.execute_batch("COMMIT;")?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for TxGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
    }
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> DbResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> DbResult<Self> {
        let db = Self { conn };
        db.configure()?;
        db.migrate()?;
        Ok(db)
    }

    fn configure(&self) -> DbResult<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 3000;",
        )?;
        Ok(())
    }

    fn migrate(&self) -> DbResult<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))?;

        if version < 1 {
            let tx = TxGuard::begin(&self.conn)?;
            self.conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS shortcuts (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    name        TEXT NOT NULL,
                    target      TEXT NOT NULL,
                    target_norm TEXT NOT NULL UNIQUE,
                    kind        TEXT NOT NULL,
                    icon_path   TEXT,
                    sort_order  INTEGER NOT NULL DEFAULT 0,
                    use_count   INTEGER NOT NULL DEFAULT 0,
                    last_used   INTEGER,
                    created_at  INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_shortcuts_sort ON shortcuts(sort_order, id);

                CREATE TABLE IF NOT EXISTS settings (
                    key   TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS search_history (
                    id         INTEGER PRIMARY KEY AUTOINCREMENT,
                    query      TEXT NOT NULL,
                    created_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_search_history_time ON search_history(created_at DESC, id DESC);",
            )?;
            self.conn.pragma_update(None, "user_version", 1)?;
            tx.commit()?;
        }

        if version < 2 {
            let tx = TxGuard::begin(&self.conn)?;
            let mut has_grid_col = false;
            let mut has_grid_row = false;
            {
                let mut stmt = self.conn.prepare("PRAGMA table_info(shortcuts);")?;
                let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
                for col in cols {
                    match col?.as_str() {
                        "grid_col" => has_grid_col = true,
                        "grid_row" => has_grid_row = true,
                        _ => {}
                    }
                }
            }
            if !has_grid_col {
                self.conn
                    .execute("ALTER TABLE shortcuts ADD COLUMN grid_col INTEGER", [])?;
            }
            if !has_grid_row {
                self.conn
                    .execute("ALTER TABLE shortcuts ADD COLUMN grid_row INTEGER", [])?;
            }
            self.conn.pragma_update(None, "user_version", 2)?;
            tx.commit()?;
        }

        if version < 3 {
            let tx = TxGuard::begin(&self.conn)?;
            self.conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS web_engines (
                    id           INTEGER PRIMARY KEY AUTOINCREMENT,
                    keyword      TEXT NOT NULL DEFAULT '',
                    label        TEXT NOT NULL,
                    url_template TEXT NOT NULL,
                    home_url     TEXT NOT NULL,
                    is_default   INTEGER NOT NULL DEFAULT 0,
                    enabled      INTEGER NOT NULL DEFAULT 1,
                    sort_order   INTEGER NOT NULL DEFAULT 0
                );
                CREATE UNIQUE INDEX IF NOT EXISTS idx_web_engines_keyword
                    ON web_engines(LOWER(keyword)) WHERE keyword != '';
                CREATE INDEX IF NOT EXISTS idx_web_engines_sort
                    ON web_engines(sort_order, id);",
            )?;
            let count: i64 =
                self.conn
                    .query_row("SELECT COUNT(*) FROM web_engines", [], |row| row.get(0))?;
            if count == 0 {
                for engine in crate::search::web::default_web_engines() {
                    self.conn.execute(
                        "INSERT INTO web_engines (keyword, label, url_template, home_url, is_default, enabled, sort_order)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            engine.keyword,
                            engine.label,
                            engine.url_template,
                            engine.home_url,
                            i64::from(engine.is_default),
                            i64::from(engine.enabled),
                            engine.sort_order,
                        ],
                    )?;
                }
            }
            self.conn.pragma_update(None, "user_version", 3)?;
            tx.commit()?;
        }

        if version < 4 {
            let tx = TxGuard::begin(&self.conn)?;
            self.conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS app_scan_sources (
                    id         INTEGER PRIMARY KEY AUTOINCREMENT,
                    path       TEXT NOT NULL,
                    path_norm  TEXT NOT NULL UNIQUE,
                    enabled    INTEGER NOT NULL DEFAULT 1,
                    sort_order INTEGER NOT NULL DEFAULT 0
                );
                CREATE INDEX IF NOT EXISTS idx_app_scan_sources_sort
                    ON app_scan_sources(sort_order, id);",
            )?;
            self.conn
                .pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }

        Ok(())
    }

    pub fn schema_version(&self) -> DbResult<i64> {
        let v: i64 = self
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        Ok(v)
    }

    pub fn list_shortcuts(&self) -> DbResult<Vec<Shortcut>> {
        let sql = format!("SELECT {SHORTCUT_COLS} FROM shortcuts ORDER BY sort_order ASC, id ASC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_shortcut)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_shortcut(&self, id: i64) -> DbResult<Option<Shortcut>> {
        let sql = format!("SELECT {SHORTCUT_COLS} FROM shortcuts WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], row_to_shortcut)
            .optional()
            .map_err(Into::into)
    }

    pub fn has_target(&self, target: &str) -> DbResult<bool> {
        let norm = normalize_target(target);
        if norm.is_empty() {
            return Ok(false);
        }
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM shortcuts WHERE target_norm = ?1 LIMIT 1",
                params![norm],
                |row| row.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn add_shortcut(
        &self,
        name: &str,
        target: &str,
        kind: ShortcutKind,
        icon_path: Option<&str>,
    ) -> DbResult<Shortcut> {
        let (name, target, norm, icon) = validate_shortcut_input(name, target, icon_path)?;
        let tx = TxGuard::begin(&self.conn)?;
        if self.has_target(&norm)? {
            return Err(DbError::DuplicateTarget(target.to_string()));
        }

        let next_order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM shortcuts",
            [],
            |row| row.get(0),
        )?;
        let now = unix_now();

        self.conn.execute(
            "INSERT INTO shortcuts (name, target, target_norm, kind, icon_path, sort_order, use_count, last_used, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, ?7)",
            params![name, target, norm, kind.as_str(), icon, next_order, now],
        )?;
        let id = self.conn.last_insert_rowid();
        tx.commit()?;
        Ok(Shortcut {
            id,
            name: name.to_string(),
            target: target.to_string(),
            kind,
            icon_path: icon.map(ToString::to_string),
            sort_order: next_order,
            grid_col: None,
            grid_row: None,
            use_count: 0,
            last_used: None,
            created_at: now,
        })
    }

    pub fn update_shortcut(
        &self,
        id: i64,
        name: &str,
        target: &str,
        kind: ShortcutKind,
        icon_path: Option<&str>,
    ) -> DbResult<Shortcut> {
        let (name, target, norm, icon) = validate_shortcut_input(name, target, icon_path)?;
        let tx = TxGuard::begin(&self.conn)?;
        let conflict: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM shortcuts WHERE target_norm = ?1 AND id != ?2 LIMIT 1",
                params![norm, id],
                |row| row.get(0),
            )
            .optional()?;
        if conflict.is_some() {
            return Err(DbError::DuplicateTarget(target.to_string()));
        }

        let updated = self.conn.execute(
            "UPDATE shortcuts
             SET name = ?1, target = ?2, target_norm = ?3, kind = ?4, icon_path = ?5
             WHERE id = ?6",
            params![name, target, norm, kind.as_str(), icon, id],
        )?;
        if updated == 0 {
            return Err(DbError::NotFound(id));
        }

        let shortcut = self.get_shortcut(id)?.ok_or(DbError::NotFound(id))?;
        tx.commit()?;
        Ok(shortcut)
    }

    pub fn delete_shortcut(&self, id: i64) -> DbResult<bool> {
        let deleted = self
            .conn
            .execute("DELETE FROM shortcuts WHERE id = ?1", params![id])?;
        Ok(deleted > 0)
    }

    pub fn delete_shortcut_by_target(&self, target: &str) -> DbResult<bool> {
        let norm = normalize_target(target);
        if norm.is_empty() {
            return Ok(false);
        }
        let deleted = self.conn.execute(
            "DELETE FROM shortcuts WHERE target_norm = ?1",
            params![norm],
        )?;
        Ok(deleted > 0)
    }

    pub fn increment_usage(&self, id: i64) -> DbResult<()> {
        let now = unix_now();
        let updated = self.conn.execute(
            "UPDATE shortcuts
             SET use_count = use_count + 1, last_used = ?1
             WHERE id = ?2",
            params![now, id],
        )?;
        if updated == 0 {
            return Err(DbError::NotFound(id));
        }
        Ok(())
    }

    /// Persists explicit `(id, col, row)` grid coordinates for free-position shortcut layout.
    pub fn set_shortcut_positions(&mut self, positions: &[(i64, i64, i64)]) -> DbResult<()> {
        let tx = self.conn.transaction()?;
        for &(id, col, row) in positions {
            tx.execute(
                "UPDATE shortcuts SET grid_col = ?1, grid_row = ?2 WHERE id = ?3",
                params![col, row, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_settings(&self) -> DbResult<AppSettings> {
        let mut settings = AppSettings::default();
        let mut stmt = self.conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            let k: String = row.get(0)?;
            let v: String = row.get(1)?;
            Ok((k, v))
        })?;
        for row in rows {
            let (k, v) = row?;
            match k.as_str() {
                SETTING_HOTKEY => {
                    if let Some(mode) = HotkeyMode::parse(&v) {
                        settings.hotkey = mode;
                    }
                }
                SETTING_THEME => {
                    if let Some(mode) = ThemeMode::parse(&v) {
                        settings.theme = mode;
                    }
                }
                SETTING_AUTOSTART => {
                    settings.autostart = matches!(v.as_str(), "1" | "true" | "TRUE" | "yes");
                }
                SETTING_CONFIRM_SYS_COMMANDS => {
                    settings.confirm_sys_commands =
                        matches!(v.as_str(), "1" | "true" | "TRUE" | "yes");
                }
                SETTING_MAX_RESULTS => {
                    if let Ok(n) = v.parse::<usize>()
                        && n > 0
                    {
                        settings.max_results = n;
                    }
                }
                SETTING_GRID_COLS => {
                    if let Ok(n) = v.parse::<usize>() {
                        settings.grid_cols =
                            n.clamp(crate::model::MIN_GRID_COLS, crate::model::MAX_GRID_COLS);
                    }
                }
                SETTING_GRID_ROWS => {
                    if let Ok(n) = v.parse::<usize>() {
                        settings.grid_rows =
                            n.clamp(crate::model::MIN_GRID_ROWS, crate::model::MAX_GRID_ROWS);
                    }
                }
                SETTING_EVERYTHING_PATH => {
                    let trimmed = v.trim();
                    settings.everything_path = (!trimmed.is_empty()).then(|| trimmed.to_string());
                }
                SETTING_COMMAND_SHELL => {
                    if let Some(shell) = CommandShell::parse(&v) {
                        settings.command_shell = shell;
                    }
                }
                SETTING_KEEP_CMD_SHELL_OPEN => match v.trim().to_ascii_lowercase().as_str() {
                    "1" | "true" | "yes" => settings.keep_cmd_shell_open = true,
                    "0" | "false" | "no" => settings.keep_cmd_shell_open = false,
                    _ => {}
                },
                SETTING_SCAN_START_MENU => {
                    if let Some(b) = parse_setting_bool(&v) {
                        settings.scan_start_menu = b;
                    }
                }
                SETTING_SCAN_DESKTOP => {
                    if let Some(b) = parse_setting_bool(&v) {
                        settings.scan_desktop = b;
                    }
                }
                SETTING_SCAN_UWP_APPS => {
                    if let Some(b) = parse_setting_bool(&v) {
                        settings.scan_uwp_apps = b;
                    }
                }
                SETTING_SCAN_PATH_ENV => {
                    if let Some(b) = parse_setting_bool(&v) {
                        settings.scan_path_env = b;
                    }
                }
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&mut self, settings: &AppSettings) -> DbResult<()> {
        let tx = self.conn.transaction()?;
        let entries = [
            (SETTING_HOTKEY, settings.hotkey.as_str().to_string()),
            (SETTING_THEME, settings.theme.as_str().to_string()),
            (
                SETTING_AUTOSTART,
                if settings.autostart { "1" } else { "0" }.to_string(),
            ),
            (
                SETTING_CONFIRM_SYS_COMMANDS,
                if settings.confirm_sys_commands {
                    "1"
                } else {
                    "0"
                }
                .to_string(),
            ),
            (SETTING_MAX_RESULTS, settings.max_results.max(1).to_string()),
            (
                SETTING_GRID_COLS,
                settings
                    .grid_cols
                    .clamp(crate::model::MIN_GRID_COLS, crate::model::MAX_GRID_COLS)
                    .to_string(),
            ),
            (
                SETTING_GRID_ROWS,
                settings
                    .grid_rows
                    .clamp(crate::model::MIN_GRID_ROWS, crate::model::MAX_GRID_ROWS)
                    .to_string(),
            ),
            (
                SETTING_COMMAND_SHELL,
                settings.command_shell.as_str().to_string(),
            ),
            (
                SETTING_KEEP_CMD_SHELL_OPEN,
                if settings.keep_cmd_shell_open {
                    "1"
                } else {
                    "0"
                }
                .to_string(),
            ),
            (
                SETTING_SCAN_START_MENU,
                if settings.scan_start_menu { "1" } else { "0" }.to_string(),
            ),
            (
                SETTING_SCAN_DESKTOP,
                if settings.scan_desktop { "1" } else { "0" }.to_string(),
            ),
            (
                SETTING_SCAN_UWP_APPS,
                if settings.scan_uwp_apps { "1" } else { "0" }.to_string(),
            ),
            (
                SETTING_SCAN_PATH_ENV,
                if settings.scan_path_env { "1" } else { "0" }.to_string(),
            ),
        ];
        for (key, value) in entries {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        match settings
            .everything_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(path) => {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![SETTING_EVERYTHING_PATH, path],
                )?;
            }
            None => {
                tx.execute(
                    "DELETE FROM settings WHERE key = ?1",
                    params![SETTING_EVERYTHING_PATH],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn record_search(&self, query: &str) -> DbResult<()> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let now = unix_now();
        let tx = TxGuard::begin(&self.conn)?;
        // Keep the latest entry unique for the same query (case-insensitive).
        self.conn.execute(
            "DELETE FROM search_history WHERE LOWER(query) = LOWER(?1)",
            params![trimmed],
        )?;
        self.conn.execute(
            "INSERT INTO search_history (query, created_at) VALUES (?1, ?2)",
            params![trimmed, now],
        )?;
        self.conn.execute(
            "DELETE FROM search_history
             WHERE id NOT IN (
                 SELECT id FROM search_history
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?1
             )",
            params![MAX_SEARCH_HISTORY],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn recent_searches(&self, limit: usize) -> DbResult<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT query FROM search_history
             ORDER BY created_at DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_web_engines(&self) -> DbResult<Vec<WebEngine>> {
        let sql =
            format!("SELECT {WEB_ENGINE_COLS} FROM web_engines ORDER BY sort_order ASC, id ASC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_web_engine)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_web_engine(&self, id: i64) -> DbResult<Option<WebEngine>> {
        let sql = format!("SELECT {WEB_ENGINE_COLS} FROM web_engines WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], row_to_web_engine)
            .optional()
            .map_err(Into::into)
    }

    pub fn add_web_engine(
        &self,
        keyword: &str,
        label: &str,
        url_template: &str,
        home_url: &str,
        is_default: bool,
        enabled: bool,
    ) -> DbResult<WebEngine> {
        let (kw, lbl, tpl, home) =
            validate_web_engine_input(keyword, label, url_template, home_url)?;
        let tx = TxGuard::begin(&self.conn)?;
        if !kw.is_empty() {
            let conflict: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM web_engines WHERE LOWER(keyword) = LOWER(?1) LIMIT 1",
                    params![kw],
                    |row| row.get(0),
                )
                .optional()?;
            if conflict.is_some() {
                return Err(DbError::InvalidInput(format!("关键词 \"{kw}\" 已存在")));
            }
        }
        let effective_enabled = enabled || is_default;
        if is_default {
            self.conn
                .execute("UPDATE web_engines SET is_default = 0", [])?;
        }
        let next_order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM web_engines",
            [],
            |row| row.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO web_engines (keyword, label, url_template, home_url, is_default, enabled, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                kw,
                lbl,
                tpl,
                home,
                i64::from(is_default),
                i64::from(effective_enabled),
                next_order
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        tx.commit()?;
        Ok(WebEngine {
            id,
            keyword: kw,
            label: lbl,
            url_template: tpl,
            home_url: home,
            is_default,
            enabled: effective_enabled,
            sort_order: next_order,
        })
    }

    pub fn update_web_engine(
        &self,
        id: i64,
        keyword: &str,
        label: &str,
        url_template: &str,
        home_url: &str,
    ) -> DbResult<WebEngine> {
        let (kw, lbl, tpl, home) =
            validate_web_engine_input(keyword, label, url_template, home_url)?;
        let tx = TxGuard::begin(&self.conn)?;
        if !kw.is_empty() {
            let conflict: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM web_engines WHERE LOWER(keyword) = LOWER(?1) AND id != ?2 LIMIT 1",
                    params![kw, id],
                    |row| row.get(0),
                )
                .optional()?;
            if conflict.is_some() {
                return Err(DbError::InvalidInput(format!("关键词 \"{kw}\" 已存在")));
            }
        }
        let updated = self.conn.execute(
            "UPDATE web_engines
             SET keyword = ?1, label = ?2, url_template = ?3, home_url = ?4
             WHERE id = ?5",
            params![kw, lbl, tpl, home, id],
        )?;
        if updated == 0 {
            return Err(DbError::NotFound(id));
        }
        let engine = self.get_web_engine(id)?.ok_or(DbError::NotFound(id))?;
        tx.commit()?;
        Ok(engine)
    }

    pub fn set_default_web_engine(&self, id: i64) -> DbResult<()> {
        let tx = TxGuard::begin(&self.conn)?;
        if self.get_web_engine(id)?.is_none() {
            return Err(DbError::NotFound(id));
        }
        self.conn
            .execute("UPDATE web_engines SET is_default = 0", [])?;
        self.conn.execute(
            "UPDATE web_engines SET is_default = 1, enabled = 1 WHERE id = ?1",
            params![id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn toggle_web_engine_enabled(&self, id: i64, enabled: bool) -> DbResult<()> {
        let tx = TxGuard::begin(&self.conn)?;
        let engine = self.get_web_engine(id)?.ok_or(DbError::NotFound(id))?;
        if !enabled && engine.is_default {
            return Err(DbError::InvalidInput("不能停用当前默认搜索引擎".into()));
        }
        self.conn.execute(
            "UPDATE web_engines SET enabled = ?1 WHERE id = ?2",
            params![i64::from(enabled), id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_web_engine(&self, id: i64) -> DbResult<()> {
        let tx = TxGuard::begin(&self.conn)?;
        let engine = self.get_web_engine(id)?.ok_or(DbError::NotFound(id))?;
        if engine.is_default {
            return Err(DbError::InvalidInput("不能删除当前默认搜索引擎".into()));
        }
        self.conn
            .execute("DELETE FROM web_engines WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn reorder_web_engines(&mut self, ordered_ids: &[i64]) -> DbResult<()> {
        let tx = self.conn.transaction()?;
        for (idx, id) in ordered_ids.iter().enumerate() {
            tx.execute(
                "UPDATE web_engines SET sort_order = ?1 WHERE id = ?2",
                params![idx as i64, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn reset_web_engines_to_defaults(&mut self) -> DbResult<Vec<WebEngine>> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM web_engines", [])?;
        for engine in crate::search::web::default_web_engines() {
            tx.execute(
                "INSERT INTO web_engines (keyword, label, url_template, home_url, is_default, enabled, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    engine.keyword,
                    engine.label,
                    engine.url_template,
                    engine.home_url,
                    i64::from(engine.is_default),
                    i64::from(engine.enabled),
                    engine.sort_order,
                ],
            )?;
        }
        tx.commit()?;
        self.list_web_engines()
    }

    pub fn list_app_scan_sources(&self) -> DbResult<Vec<AppScanSource>> {
        let sql = format!(
            "SELECT {APP_SCAN_SOURCE_COLS} FROM app_scan_sources ORDER BY sort_order ASC, id ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_app_scan_source)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_app_scan_source(&self, id: i64) -> DbResult<Option<AppScanSource>> {
        let sql = format!("SELECT {APP_SCAN_SOURCE_COLS} FROM app_scan_sources WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], row_to_app_scan_source)
            .optional()
            .map_err(Into::into)
    }

    pub fn add_app_scan_source(&self, path: &str) -> DbResult<AppScanSource> {
        let (clean_path, path_norm) = validate_app_scan_source_path(path)?;
        let tx = TxGuard::begin(&self.conn)?;
        let conflict: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM app_scan_sources WHERE path_norm = ?1 LIMIT 1",
                params![path_norm],
                |row| row.get(0),
            )
            .optional()?;
        if conflict.is_some() {
            return Err(DbError::DuplicateTarget(clean_path.to_string()));
        }
        let next_order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM app_scan_sources",
            [],
            |row| row.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO app_scan_sources (path, path_norm, enabled, sort_order)
             VALUES (?1, ?2, 1, ?3)",
            params![clean_path, path_norm, next_order],
        )?;
        let id = self.conn.last_insert_rowid();
        tx.commit()?;
        Ok(AppScanSource {
            id,
            path: clean_path.to_string(),
            enabled: true,
            sort_order: next_order,
        })
    }

    pub fn toggle_app_scan_source_enabled(&self, id: i64, enabled: bool) -> DbResult<()> {
        let tx = TxGuard::begin(&self.conn)?;
        let updated = self.conn.execute(
            "UPDATE app_scan_sources SET enabled = ?1 WHERE id = ?2",
            params![i64::from(enabled), id],
        )?;
        if updated == 0 {
            return Err(DbError::NotFound(id));
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_app_scan_source(&self, id: i64) -> DbResult<()> {
        let tx = TxGuard::begin(&self.conn)?;
        let deleted = self
            .conn
            .execute("DELETE FROM app_scan_sources WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(DbError::NotFound(id));
        }
        tx.commit()?;
        Ok(())
    }
}

/// Returns the default application data directory under `%LOCALAPPDATA%\rs-launcher`.
/// Falls back to `%APPDATA%\rs-launcher` or a relative `rs-launcher` folder if unavailable.
pub fn default_data_dir() -> PathBuf {
    for var in ["LOCALAPPDATA", "APPDATA"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join(APP_DIR_NAME);
            }
        }
    }
    PathBuf::from(APP_DIR_NAME)
}

pub fn default_db_path() -> PathBuf {
    default_data_dir().join("launcher.db")
}

/// Performs a one-time lossless copy from legacy `%APPDATA%\rs-launcher` to
/// `%LOCALAPPDATA%\rs-launcher` when the new database does not yet exist.
/// Leaves the legacy directory untouched for safe rollback.
pub fn migrate_legacy_data_dir_if_needed() -> bool {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return false;
    };
    let trimmed = appdata.trim();
    if trimmed.is_empty() {
        return false;
    }
    let legacy_dir = PathBuf::from(trimmed).join(APP_DIR_NAME);
    let new_dir = default_data_dir();
    migrate_data_dir(&legacy_dir, &new_dir)
}

fn migrate_data_dir(legacy_dir: &Path, new_dir: &Path) -> bool {
    if legacy_dir == new_dir {
        return false;
    }
    let old_db = legacy_dir.join("launcher.db");
    let new_db = new_dir.join("launcher.db");
    if new_db.exists() || !old_db.is_file() {
        return false;
    }
    if std::fs::create_dir_all(new_dir).is_err() {
        return false;
    }
    if std::fs::copy(&old_db, &new_db).is_err() {
        return false;
    }
    for name in ["launcher.db-wal", "launcher.db-shm"] {
        let src = legacy_dir.join(name);
        if src.is_file() {
            let _ = std::fs::copy(&src, new_dir.join(name));
        }
    }
    let old_cache = legacy_dir.join("icon_cache");
    if old_cache.is_dir() {
        let new_cache = new_dir.join("icon_cache");
        if std::fs::create_dir_all(&new_cache).is_ok()
            && let Ok(entries) = std::fs::read_dir(&old_cache)
        {
            for entry in entries.flatten() {
                let src = entry.path();
                if src.is_file() {
                    let _ = std::fs::copy(&src, new_cache.join(entry.file_name()));
                }
            }
        }
    }
    true
}

fn validate_shortcut_input<'a>(
    name: &'a str,
    target: &'a str,
    icon_path: Option<&'a str>,
) -> DbResult<(&'a str, &'a str, String, Option<&'a str>)> {
    let name = name.trim();
    let target = target.trim();
    if name.is_empty() {
        return Err(DbError::InvalidInput("name cannot be empty".into()));
    }
    if target.is_empty() {
        return Err(DbError::InvalidInput("target cannot be empty".into()));
    }
    let norm = normalize_target(target);
    let icon = icon_path.map(str::trim).filter(|s| !s.is_empty());
    Ok((name, target, norm, icon))
}

fn row_to_shortcut(row: &rusqlite::Row<'_>) -> rusqlite::Result<Shortcut> {
    let kind_str: String = row.get(3)?;
    Ok(Shortcut {
        id: row.get(0)?,
        name: row.get(1)?,
        target: row.get(2)?,
        kind: ShortcutKind::from_str_lossy(&kind_str),
        icon_path: row.get(4)?,
        sort_order: row.get(5)?,
        grid_col: row.get(9)?,
        grid_row: row.get(10)?,
        use_count: row.get(6)?,
        last_used: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn validate_web_engine_input(
    keyword: &str,
    label: &str,
    url_template: &str,
    home_url: &str,
) -> DbResult<(String, String, String, String)> {
    let lbl = label.trim();
    if lbl.is_empty() {
        return Err(DbError::InvalidInput("名称不能为空".into()));
    }
    let kw = keyword.trim().to_ascii_lowercase();
    if kw.chars().any(char::is_whitespace) {
        return Err(DbError::InvalidInput("关键词不能包含空格".into()));
    }
    let tpl = url_template.trim();
    if !crate::search::web::is_valid_http_url(tpl) {
        return Err(DbError::InvalidInput(
            "搜索 URL 必须以 http:// 或 https:// 开头".into(),
        ));
    }
    let home_trimmed = home_url.trim();
    let home = if home_trimmed.is_empty() {
        crate::search::web::derive_home_url(tpl)
            .ok_or_else(|| DbError::InvalidInput("无法从搜索 URL 提取主页地址".into()))?
    } else if !crate::search::web::is_valid_http_url(home_trimmed) {
        return Err(DbError::InvalidInput(
            "主页 URL 必须以 http:// 或 https:// 开头".into(),
        ));
    } else {
        home_trimmed.to_string()
    };
    Ok((kw, lbl.to_string(), tpl.to_string(), home))
}

fn row_to_web_engine(row: &rusqlite::Row<'_>) -> rusqlite::Result<WebEngine> {
    Ok(WebEngine {
        id: row.get(0)?,
        keyword: row.get(1)?,
        label: row.get(2)?,
        url_template: row.get(3)?,
        home_url: row.get(4)?,
        is_default: row.get::<_, i64>(5)? != 0,
        enabled: row.get::<_, i64>(6)? != 0,
        sort_order: row.get(7)?,
    })
}

fn parse_setting_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn validate_app_scan_source_path(path: &str) -> DbResult<(&str, String)> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(DbError::InvalidInput("文件夹路径不能为空".into()));
    }
    if !Path::new(trimmed).is_dir() {
        return Err(DbError::InvalidInput("所选文件夹不存在或无法访问".into()));
    }
    let norm = normalize_target(trimmed);
    if norm.is_empty() {
        return Err(DbError::InvalidInput(
            "文件夹路径无效，请选择有效的文件夹".into(),
        ));
    }
    Ok((trimmed, norm))
}

fn row_to_app_scan_source(row: &rusqlite::Row<'_>) -> rusqlite::Result<AppScanSource> {
    Ok(AppScanSource {
        id: row.get(0)?,
        path: row.get(1)?,
        enabled: row.get::<_, i64>(2)? != 0,
        sort_order: row.get(3)?,
    })
}

fn unix_now() -> i64 {
    crate::win_shell::format::unix_now() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_in_memory_sets_schema_version() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(db.list_shortcuts().unwrap().is_empty());
    }

    #[test]
    fn open_file_db_creates_parent_and_persists() {
        let dir = std::env::temp_dir().join(format!(
            "rs_launcher_db_test_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let path = dir.join("nested").join("launcher.db");
        {
            let db = Database::open(&path).unwrap();
            db.add_shortcut("GitHub", "https://github.com", ShortcutKind::Url, None)
                .unwrap();
        }
        {
            let db = Database::open(&path).unwrap();
            let list = db.list_shortcuts().unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].name, "GitHub");
            assert_eq!(list[0].kind, ShortcutKind::Url);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crud_and_duplicate_handling() {
        let db = Database::open_in_memory().unwrap();
        let a = db
            .add_shortcut(
                "Notepad",
                "C:\\Windows\\notepad.exe",
                ShortcutKind::App,
                Some("C:\\Windows\\notepad.exe"),
            )
            .unwrap();
        assert_eq!(a.sort_order, 0);
        assert_eq!(a.use_count, 0);
        assert!(a.last_used.is_none());

        assert!(db.has_target("c:\\windows\\notepad.exe").unwrap());
        assert!(!db.has_target("C:\\Windows\\calc.exe").unwrap());

        let dup = db.add_shortcut("Dup", " c:\\WINDOWS\\notepad.exe ", ShortcutKind::App, None);
        assert!(matches!(dup, Err(DbError::DuplicateTarget(_))));

        let b = db
            .add_shortcut("Docs", "D:\\Docs", ShortcutKind::Folder, None)
            .unwrap();
        assert_eq!(b.sort_order, 1);

        let updated = db
            .update_shortcut(b.id, "My Docs", "D:\\MyDocs", ShortcutKind::Folder, None)
            .unwrap();
        assert_eq!(updated.name, "My Docs");
        assert_eq!(updated.target, "D:\\MyDocs");

        let conflict = db.update_shortcut(
            b.id,
            "Conflict",
            "C:\\Windows\\notepad.exe",
            ShortcutKind::App,
            None,
        );
        assert!(matches!(conflict, Err(DbError::DuplicateTarget(_))));

        assert!(db.delete_shortcut(a.id).unwrap());
        assert!(!db.delete_shortcut(a.id).unwrap());
        assert!(db.get_shortcut(a.id).unwrap().is_none());

        assert!(db.delete_shortcut_by_target("d:\\mydocs").unwrap());
        assert!(!db.delete_shortcut_by_target("d:\\mydocs").unwrap());
        assert!(db.list_shortcuts().unwrap().is_empty());
    }

    #[test]
    fn invalid_inputs_rejected() {
        let db = Database::open_in_memory().unwrap();
        assert!(matches!(
            db.add_shortcut("   ", "C:\\a.exe", ShortcutKind::App, None),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.add_shortcut("App", "", ShortcutKind::App, None),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.update_shortcut(999, "App", "C:\\a.exe", ShortcutKind::App, None),
            Err(DbError::NotFound(999))
        ));
        assert!(matches!(
            db.increment_usage(999),
            Err(DbError::NotFound(999))
        ));
        assert!(!db.has_target("   ").unwrap());
        assert!(!db.delete_shortcut_by_target("   ").unwrap());
    }

    #[test]
    fn increment_usage_updates_count_and_timestamp() {
        let db = Database::open_in_memory().unwrap();
        let s = db
            .add_shortcut("Calc", "C:\\Windows\\calc.exe", ShortcutKind::App, None)
            .unwrap();
        db.increment_usage(s.id).unwrap();
        db.increment_usage(s.id).unwrap();
        let loaded = db.get_shortcut(s.id).unwrap().unwrap();
        assert_eq!(loaded.use_count, 2);
        assert!(loaded.last_used.is_some());
    }

    #[test]
    fn settings_default_and_roundtrip() {
        let mut db = Database::open_in_memory().unwrap();
        assert_eq!(db.load_settings().unwrap(), AppSettings::default());

        let custom = AppSettings {
            hotkey: HotkeyMode::DoubleCtrl,
            theme: ThemeMode::Dark,
            autostart: true,
            confirm_sys_commands: false,
            max_results: 25,
            grid_cols: 9,
            grid_rows: 5,
            everything_path: Some(r"D:\Portable\Everything.exe".to_string()),
            command_shell: CommandShell::PowerShell,
            keep_cmd_shell_open: false,
            scan_start_menu: false,
            scan_desktop: false,
            scan_uwp_apps: false,
            scan_path_env: true,
        };
        db.save_settings(&custom).unwrap();
        assert_eq!(db.load_settings().unwrap(), custom);

        let wt_settings = AppSettings {
            command_shell: CommandShell::WindowsTerminal,
            keep_cmd_shell_open: true,
            ..custom.clone()
        };
        db.save_settings(&wt_settings).unwrap();
        assert_eq!(db.load_settings().unwrap(), wt_settings);

        let custom_hk = AppSettings {
            hotkey: HotkeyMode::Custom {
                modifiers: crate::model::HOTKEY_MOD_CONTROL | crate::model::HOTKEY_MOD_SHIFT,
                vk: b'K' as u32,
            },
            ..custom
        };
        db.save_settings(&custom_hk).unwrap();
        assert_eq!(db.load_settings().unwrap(), custom_hk);

        // Existing preset strings remain backwards-compatible.
        db.save_settings(&AppSettings {
            hotkey: HotkeyMode::AltSpace,
            ..custom_hk
        })
        .unwrap();
        assert_eq!(db.load_settings().unwrap().hotkey, HotkeyMode::AltSpace);
    }

    #[test]
    fn settings_unknown_command_shell_values_fall_back_to_defaults() {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2), (?3, ?4)",
                params![
                    SETTING_COMMAND_SHELL,
                    "unknown_shell",
                    SETTING_KEEP_CMD_SHELL_OPEN,
                    "not_a_bool"
                ],
            )
            .unwrap();
        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded.command_shell, CommandShell::Cmd);
        assert!(loaded.keep_cmd_shell_open);
    }

    #[test]
    fn search_history_dedups_and_orders_recent_first() {
        let db = Database::open_in_memory().unwrap();
        db.record_search("   ").unwrap();
        db.record_search("notepad").unwrap();
        db.record_search("calc").unwrap();
        db.record_search("Notepad").unwrap();

        assert_eq!(
            db.recent_searches(10).unwrap(),
            vec!["Notepad".to_string(), "calc".to_string()]
        );
        assert_eq!(db.recent_searches(1).unwrap(), vec!["Notepad".to_string()]);
        assert!(db.recent_searches(0).unwrap().is_empty());
    }

    #[test]
    fn default_db_path_ends_with_expected_suffix() {
        let dir = default_data_dir();
        assert_eq!(dir.file_name().unwrap(), "rs-launcher");
        let path = default_db_path();
        assert_eq!(path.file_name().unwrap(), "launcher.db");
        assert_eq!(path.parent().unwrap(), dir.as_path());
    }

    #[test]
    fn migrate_data_dir_copies_db_wal_shm_and_icon_cache_losslessly() {
        let base = std::env::temp_dir().join(format!(
            "rs_launcher_migrate_test_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let legacy = base.join("roaming").join("rs-launcher");
        let new_dir = base.join("local").join("rs-launcher");
        std::fs::create_dir_all(legacy.join("icon_cache")).unwrap();
        std::fs::write(legacy.join("launcher.db"), b"db-bytes").unwrap();
        std::fs::write(legacy.join("launcher.db-wal"), b"wal-bytes").unwrap();
        std::fs::write(legacy.join("launcher.db-shm"), b"shm-bytes").unwrap();
        std::fs::write(legacy.join("icon_cache").join("abc.ic32"), b"icon-bytes").unwrap();

        assert!(migrate_data_dir(&legacy, &new_dir));
        assert_eq!(
            std::fs::read(new_dir.join("launcher.db")).unwrap(),
            b"db-bytes"
        );
        assert_eq!(
            std::fs::read(new_dir.join("launcher.db-wal")).unwrap(),
            b"wal-bytes"
        );
        assert_eq!(
            std::fs::read(new_dir.join("launcher.db-shm")).unwrap(),
            b"shm-bytes"
        );
        assert_eq!(
            std::fs::read(new_dir.join("icon_cache").join("abc.ic32")).unwrap(),
            b"icon-bytes"
        );
        // Legacy files are preserved untouched for rollback safety.
        assert!(legacy.join("launcher.db").is_file());

        // Subsequent runs are no-ops and do not overwrite the new DB.
        std::fs::write(new_dir.join("launcher.db"), b"new-db-bytes").unwrap();
        assert!(!migrate_data_dir(&legacy, &new_dir));
        assert_eq!(
            std::fs::read(new_dir.join("launcher.db")).unwrap(),
            b"new-db-bytes"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn migrates_v1_database_to_v2_preserving_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE shortcuts (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                name        TEXT NOT NULL,
                target      TEXT NOT NULL,
                target_norm TEXT NOT NULL UNIQUE,
                kind        TEXT NOT NULL,
                icon_path   TEXT,
                sort_order  INTEGER NOT NULL DEFAULT 0,
                use_count   INTEGER NOT NULL DEFAULT 0,
                last_used   INTEGER,
                created_at  INTEGER NOT NULL
            );
            INSERT INTO shortcuts (name, target, target_norm, kind, sort_order, use_count, created_at)
            VALUES ('Legacy', 'C:\\legacy.exe', 'c:\\legacy.exe', 'app', 0, 3, 100);
            PRAGMA user_version = 1;",
        )
        .unwrap();

        let mut db = Database::init(conn).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let list = db.list_shortcuts().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Legacy");
        assert_eq!(list[0].use_count, 3);
        assert_eq!(list[0].grid_col, None);
        assert_eq!(list[0].grid_row, None);

        db.set_shortcut_positions(&[(list[0].id, 2, 1)]).unwrap();
        let updated = db.get_shortcut(list[0].id).unwrap().unwrap();
        assert_eq!(updated.grid_col, Some(2));
        assert_eq!(updated.grid_row, Some(1));
    }

    #[test]
    fn migrates_v2_database_to_v3_and_seeds_builtin_engines() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE shortcuts (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                name        TEXT NOT NULL,
                target      TEXT NOT NULL,
                target_norm TEXT NOT NULL UNIQUE,
                kind        TEXT NOT NULL,
                icon_path   TEXT,
                sort_order  INTEGER NOT NULL DEFAULT 0,
                use_count   INTEGER NOT NULL DEFAULT 0,
                last_used   INTEGER,
                created_at  INTEGER NOT NULL,
                grid_col    INTEGER,
                grid_row    INTEGER
            );
            CREATE TABLE settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE search_history (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                query      TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            INSERT INTO shortcuts (name, target, target_norm, kind, sort_order, use_count, created_at)
            VALUES ('V2App', 'C:\\v2.exe', 'c:\\v2.exe', 'app', 0, 1, 200);
            PRAGMA user_version = 2;",
        )
        .unwrap();

        let db = Database::init(conn).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(db.list_shortcuts().unwrap().len(), 1);

        let engines = db.list_web_engines().unwrap();
        assert_eq!(engines.len(), 5);
        assert!(engines[0].is_default);
        assert_eq!(engines[0].label, "Google AI");
        let keywords: Vec<&str> = engines.iter().map(|e| e.keyword.as_str()).collect();
        assert_eq!(keywords, vec!["", "gg", "bd", "gh", "fy"]);

        // Existing queries continue to work identically after migration.
        assert_eq!(
            crate::search::web::parse_web_search_with_engines("? rust", &engines)
                .unwrap()
                .url,
            "https://www.google.com/search?udm=50&q=rust"
        );
        assert_eq!(
            crate::search::web::parse_web_search_with_engines("?gh rusqlite", &engines)
                .unwrap()
                .url,
            "https://github.com/search?q=rusqlite"
        );
    }

    #[test]
    fn web_engines_crud_validation_default_guards_reorder_and_reset() {
        let mut db = Database::open_in_memory().unwrap();
        let initial = db.list_web_engines().unwrap();
        assert_eq!(initial.len(), 5);
        let default_id = initial[0].id;
        let gg_id = initial[1].id;

        // Cannot disable or delete the active default engine.
        assert!(matches!(
            db.toggle_web_engine_enabled(default_id, false),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.delete_web_engine(default_id),
            Err(DbError::InvalidInput(_))
        ));

        // Add custom engine with auto-derived home_url.
        let so = db
            .add_web_engine(
                "SO",
                "Stack Overflow",
                "https://stackoverflow.com/search?q={q}",
                "",
                false,
                true,
            )
            .unwrap();
        assert_eq!(so.keyword, "so");
        assert_eq!(so.home_url, "https://stackoverflow.com/");

        // Reject duplicate non-empty keyword (case-insensitive), whitespace, empty label, invalid scheme.
        assert!(matches!(
            db.add_web_engine("so", "Dup", "https://example.com/?q={q}", "", false, true),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.add_web_engine(
                "my kw",
                "BadKw",
                "https://example.com/?q={q}",
                "",
                false,
                true
            ),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.add_web_engine("rs", "   ", "https://docs.rs/?q={q}", "", false, true),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.add_web_engine("cmd", "Evil", "cmd:calc", "", false, true),
            Err(DbError::InvalidInput(_))
        ));
        assert!(matches!(
            db.add_web_engine(
                "rs",
                "Docs",
                "https://docs.rs/?q={q}",
                "javascript:alert(1)",
                false,
                true
            ),
            Err(DbError::InvalidInput(_))
        ));

        // Update engine.
        let updated = db
            .update_web_engine(
                so.id,
                "rs",
                "docs.rs",
                "https://docs.rs/releases/search?query={q}",
                "https://docs.rs/",
            )
            .unwrap();
        assert_eq!(updated.keyword, "rs");
        assert_eq!(updated.label, "docs.rs");

        // Switch default engine (also re-enables if disabled).
        db.toggle_web_engine_enabled(gg_id, false).unwrap();
        assert!(!db.get_web_engine(gg_id).unwrap().unwrap().enabled);
        db.set_default_web_engine(gg_id).unwrap();
        let gg = db.get_web_engine(gg_id).unwrap().unwrap();
        assert!(gg.is_default && gg.enabled);
        assert!(!db.get_web_engine(default_id).unwrap().unwrap().is_default);

        // Now the old default can be deleted.
        db.delete_web_engine(default_id).unwrap();
        assert!(db.get_web_engine(default_id).unwrap().is_none());

        // Reorder engines.
        let current = db.list_web_engines().unwrap();
        let mut reversed: Vec<i64> = current.iter().map(|e| e.id).collect();
        reversed.reverse();
        db.reorder_web_engines(&reversed).unwrap();
        let after_reorder: Vec<i64> = db
            .list_web_engines()
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(after_reorder, reversed);

        // Reset to defaults restores the 5 built-in engines with Google AI as default.
        let reset = db.reset_web_engines_to_defaults().unwrap();
        assert_eq!(reset.len(), 5);
        assert_eq!(reset[0].label, "Google AI");
        assert!(reset[0].is_default);
    }

    #[test]
    fn record_search_rolls_back_atomically_on_mid_operation_failure() {
        let db = Database::open_in_memory().unwrap();
        db.record_search("existing_query").unwrap();
        db.record_search("other_query").unwrap();

        // Inject a failure on the INSERT step after the leading DELETE has already run.
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_insert_existing
                 BEFORE INSERT ON search_history
                 WHEN LOWER(NEW.query) = 'existing_query'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected insert failure');
                 END;",
            )
            .unwrap();

        let err = db.record_search("EXISTING_QUERY");
        assert!(matches!(err, Err(DbError::Sqlite(_))));

        // Because the transaction rolled back, the previous row must still be intact.
        assert_eq!(
            db.recent_searches(10).unwrap(),
            vec!["other_query".to_string(), "existing_query".to_string()]
        );

        // Subsequent writes succeed cleanly (no dangling open transaction).
        db.record_search("fresh_query").unwrap();
        assert_eq!(
            db.recent_searches(10).unwrap(),
            vec![
                "fresh_query".to_string(),
                "other_query".to_string(),
                "existing_query".to_string()
            ]
        );
    }

    #[test]
    fn db_error_user_message_maps_every_variant_to_concise_chinese() {
        let cases: Vec<(DbError, &str)> = vec![
            (
                DbError::DuplicateTarget(r"C:\secret\app.exe".into()),
                "该快捷方式已存在",
            ),
            (
                DbError::InvalidInput("name cannot be empty".into()),
                "输入内容无效，请检查名称和路径",
            ),
            (DbError::NotFound(42), "快捷方式不存在或已被移除"),
            (
                DbError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    r"C:\secret\launcher.db",
                )),
                "读写本地数据失败",
            ),
            (
                DbError::Sqlite(rusqlite::Error::InvalidQuery),
                "保存数据失败，请稍后重试",
            ),
        ];

        for (err, expected) in cases {
            let msg = err.user_message();
            assert_eq!(msg, expected);
            assert!(
                !msg.is_ascii(),
                "user_message must be localized Chinese, got: {msg}"
            );
            assert!(!msg.contains("SQLite"));
            assert!(!msg.contains("IO error"));
            assert!(!msg.contains("Invalid"));
            assert!(!msg.contains("already exists"));
            assert!(!msg.contains("not found"));
            assert!(!msg.contains(r"C:\"));
        }

        // Display stays developer-facing English for diagnostics.
        assert!(
            DbError::DuplicateTarget("foo".into())
                .to_string()
                .contains("Shortcut target already exists")
        );
    }

    #[test]
    fn settings_roundtrip_persists_and_clears_everything_path() {
        let mut db = Database::open_in_memory().unwrap();
        let initial = db.load_settings().unwrap();
        assert_eq!(initial.everything_path, None);

        let mut updated = initial.clone();
        updated.everything_path = Some(r"  D:\Tools\Everything\Everything.exe  ".to_string());
        db.save_settings(&updated).unwrap();

        let loaded = db.load_settings().unwrap();
        assert_eq!(
            loaded.everything_path.as_deref(),
            Some(r"D:\Tools\Everything\Everything.exe")
        );

        let mut cleared = loaded;
        cleared.everything_path = None;
        db.save_settings(&cleared).unwrap();
        assert_eq!(db.load_settings().unwrap().everything_path, None);
    }

    #[test]
    fn db_error_web_engine_user_message_returns_pure_chinese() {
        let cases: Vec<(DbError, &str)> = vec![
            (
                DbError::InvalidInput("关键词 \"gg\" 已存在".into()),
                "关键词 \"gg\" 已存在",
            ),
            (
                DbError::InvalidInput("不能删除当前默认搜索引擎".into()),
                "不能删除当前默认搜索引擎",
            ),
            (
                DbError::InvalidInput("raw ascii error".into()),
                "搜索引擎配置无效，请检查输入内容",
            ),
            (DbError::NotFound(7), "搜索引擎不存在或已被移除"),
            (DbError::DuplicateTarget("dup".into()), "该搜索引擎已存在"),
            (
                DbError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    r"C:\secret\launcher.db",
                )),
                "读写本地数据失败",
            ),
            (
                DbError::Sqlite(rusqlite::Error::InvalidQuery),
                "保存数据失败，请稍后重试",
            ),
        ];

        for (err, expected) in cases {
            let msg = err.web_engine_user_message();
            assert_eq!(msg.as_ref(), expected);
            assert!(
                !msg.is_ascii(),
                "web_engine_user_message must be localized Chinese, got: {msg}"
            );
            assert!(!msg.contains("Invalid input:"));
            assert!(!msg.contains("SQLite error:"));
            assert!(!msg.contains("IO error:"));
            assert!(!msg.contains("Shortcut not found:"));
            assert!(!msg.contains(r"C:\"));
        }
    }

    #[test]
    fn migration_v3_to_v4_creates_app_scan_sources_table_and_preserves_data() {
        let dir = std::env::temp_dir().join(format!(
            "rs_launcher_mig_v4_test_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let db_path = dir.join("launcher.db");
        let custom_dir = dir.join("PortableTools");
        std::fs::create_dir_all(&custom_dir).unwrap();

        // Simulate a v3 database before opening via Database::open.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE shortcuts (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    target TEXT NOT NULL,
                    target_norm TEXT NOT NULL UNIQUE,
                    kind TEXT NOT NULL,
                    icon_path TEXT,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    use_count INTEGER NOT NULL DEFAULT 0,
                    last_used INTEGER,
                    created_at INTEGER NOT NULL,
                    grid_col INTEGER,
                    grid_row INTEGER
                );
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE search_history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    query TEXT NOT NULL,
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE web_engines (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    keyword TEXT NOT NULL DEFAULT '',
                    label TEXT NOT NULL,
                    url_template TEXT NOT NULL,
                    home_url TEXT NOT NULL,
                    is_default INTEGER NOT NULL DEFAULT 0,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    sort_order INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO settings (key, value) VALUES ('theme', 'dark');
                PRAGMA user_version = 3;",
            )
            .unwrap();
        }

        let db = Database::open(&db_path).unwrap();
        assert_eq!(db.schema_version().unwrap(), 4);
        assert!(db.list_app_scan_sources().unwrap().is_empty());
        let settings = db.load_settings().unwrap();
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert!(settings.scan_start_menu);
        assert!(settings.scan_desktop);
        assert!(settings.scan_uwp_apps);
        assert!(!settings.scan_path_env);

        let added = db
            .add_app_scan_source(&custom_dir.to_string_lossy())
            .unwrap();
        assert!(added.enabled);
        assert_eq!(db.list_app_scan_sources().unwrap(), vec![added]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_scan_sources_crud_validation_and_duplicate_rejection() {
        let dir = std::env::temp_dir().join(format!(
            "rs_launcher_app_sources_crud_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let folder_a = dir.join("ToolsA");
        let folder_b = dir.join("ToolsB");
        let file_c = dir.join("not_a_dir.exe");
        std::fs::create_dir_all(&folder_a).unwrap();
        std::fs::create_dir_all(&folder_b).unwrap();
        std::fs::write(&file_c, b"").unwrap();

        let db = Database::open_in_memory().unwrap();

        // Reject empty, whitespace, missing directory, and regular file paths.
        for bad in [
            "".to_string(),
            "   ".to_string(),
            dir.join("DoesNotExist").to_string_lossy().into_owned(),
            file_c.to_string_lossy().into_owned(),
        ] {
            let err = db.add_app_scan_source(&bad).unwrap_err();
            assert!(matches!(err, DbError::InvalidInput(_)));
            assert!(!err.app_scan_source_user_message().is_ascii());
        }

        let path_a = folder_a.to_string_lossy().into_owned();
        let src_a = db.add_app_scan_source(&path_a).unwrap();
        assert!(src_a.enabled);
        assert_eq!(src_a.sort_order, 0);

        // Duplicate normalized path (trailing slash + mixed case / separators) is rejected.
        let dup_variant = format!("  {}/  ", path_a.replace('\\', "/").to_uppercase());
        let dup_err = db.add_app_scan_source(&dup_variant);
        // On case-sensitive filesystems, uppercased path may not exist on disk, so also test
        // exact path with trailing separator directly.
        if dup_err.is_err() {
            assert!(matches!(
                dup_err,
                Err(DbError::DuplicateTarget(_) | DbError::InvalidInput(_))
            ));
        }
        let trailing_slash = format!("{path_a}{}", std::path::MAIN_SEPARATOR);
        let dup_err2 = db.add_app_scan_source(&trailing_slash).unwrap_err();
        assert!(matches!(dup_err2, DbError::DuplicateTarget(_)));
        assert_eq!(
            dup_err2.app_scan_source_user_message().as_ref(),
            "该文件夹已在索引源列表中"
        );

        let src_b = db.add_app_scan_source(&folder_b.to_string_lossy()).unwrap();
        assert_eq!(src_b.sort_order, 1);

        // Toggle off and back on.
        db.toggle_app_scan_source_enabled(src_a.id, false).unwrap();
        assert!(!db.get_app_scan_source(src_a.id).unwrap().unwrap().enabled);
        db.toggle_app_scan_source_enabled(src_a.id, true).unwrap();
        assert!(db.get_app_scan_source(src_a.id).unwrap().unwrap().enabled);

        // Unknown id returns NotFound.
        let nf = db.toggle_app_scan_source_enabled(99999, false).unwrap_err();
        assert!(matches!(nf, DbError::NotFound(99999)));
        assert_eq!(
            nf.app_scan_source_user_message().as_ref(),
            "该索引源不存在或已被移除"
        );

        // Delete removes record and keeps remaining rows intact.
        db.delete_app_scan_source(src_a.id).unwrap();
        assert!(db.get_app_scan_source(src_a.id).unwrap().is_none());
        assert_eq!(db.list_app_scan_sources().unwrap(), vec![src_b]);
        assert!(matches!(
            db.delete_app_scan_source(src_a.id),
            Err(DbError::NotFound(_))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
