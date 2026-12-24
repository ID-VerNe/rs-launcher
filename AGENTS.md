# AGENTS.md — `rs-launcher`

Engineering guide for AI coding agents working in `d:\projects\launcher`.

## Overview & Module Boundaries

`rs-launcher` is a lightweight pure Win32 (`windows-sys` + GDI/GDI+) desktop launcher with SQLite persistence (`rusqlite` bundled), optional Everything IPC full-disk search, quick web search / omnibox URL opening, inline calculator, Windows Settings shortcuts, and Run/command mode.

- `src/model.rs`: shared DTOs/enums (`Shortcut`, `ShortcutKind`, `SearchResult`, `ResultSource`, `AppSettings`, `HotkeyMode`, `ThemeMode`, grid min/max/default constants) and unified `normalize_target_key()`.
- `src/db.rs`: SQLite v2 persistence (`shortcuts` with `grid_col`/`grid_row`/`icon_path`, `settings`, `search_history`), `default_data_dir()` (`%LOCALAPPDATA%\rs-launcher\`), `default_db_path()`, and one-time non-destructive `migrate_legacy_data_dir_if_needed()` from `%APPDATA%\rs-launcher\`.
- `src/everything_mgr.rs`: Everything binary discovery, silent `Everything.ini` generation (`run_as_admin=1`, `ipc=1`), `is_process_elevated()`, optional `--features embed-everything` extraction, and silent startup (inherits elevation when running as admin, otherwise falls back to `runas`).
- `src/icon_cache.rs`: disk-backed 32-bit BGRA icon cache (`IC32`) under `%LOCALAPPDATA%\rs-launcher\icon_cache\`. Skips legacy mask-only icons whose alpha channel is all zero to avoid white-box rendering.
- `src/favicon.rs`: embedded 64×64 PNG favicons for Google/Google AI, Baidu, Baidu Translate, and GitHub (`assets/favicons/`), GDI+ stream-to-`HICON` decoding, and async domain-keyed fetching for custom URLs via system `curl.exe`.
- `src/search/`:
  - `everything_ipc.rs`: Win32 `WM_COPYDATA` IPC (`EVERYTHING_IPC_QUERYW`, `1500 ms` timeout, regular hidden reply window + `PeekMessageW` pump) and bounded LRU+TTL `QueryCache` (32 entries, 15s TTL, caching `Ok` only).
  - `scanner.rs`: recursive Start Menu / Desktop app scanner (fallback when Everything is absent or slow).
  - `ranking.rs`: junk path filtering, exact/prefix/word/substring scoring, overflow-safe logarithmic `usage_bonus` + 14-day half-life `recency_bonus`, strict tier ordering (`Shortcut > InstalledApp > Everything`).
  - `web.rs`: `?` / `？` quick web search (`?` default Google AI `udm=50`, `?gg` Google, `?bd` Baidu, `?gh` GitHub, `?fy` Translate) and heuristic omnibox URL detection.
  - `calc.rs`: pure Rust recursive-descent arithmetic evaluator (`calc:<result>`).
  - `win_settings.rs`: curated `ms-settings:` quick items with Chinese, English, and pinyin keywords.
  - `run_cmd.rs`: `>` / `$` command mode (`cmd:<command>`).
- `src/win_shell/`: `format.rs` (wide strings, formatting, URL helpers), `clipboard.rs` (`with_clipboard`, copy text/files, `read_text_from_clipboard`), `shell.rs` (`shell_execute`, shell actions, metadata, COM STA `extract_icon_hicon`, dialogs), `autostart.rs` (`HKCU\...\Run`).
- `src/theme.rs`: Light (default), Dark, and System (`AppsUseLightTheme`) palettes.
- `src/ui_state/`: headless UI state machine (`layout.rs`, `types.rs`, `grid.rs`, `input.rs`, `text_edit.rs`, `mod.rs`) with zero Win32 window dependencies.
- `src/ui_paint/`: GDI/GDI+ double-buffered renderer (`primitives.rs` + `views/{grid,search_list,action_panel,add_view,settings}.rs`).
- `src/app/` + `src/main.rs`: Win32 window lifecycle, `WM_SHOW_EXISTING` single-instance wake-up, `Alt+Space` / `DoubleCtrl` hotkey, system tray & context menu (`CTX_CHANGE_ICON`), dedicated single search worker thread coalescing rapid keystrokes, one-time startup `spawn_apps_scan`, IME caret positioning, and free-position grid drag-and-drop.

## Key Invariants

1. **Data directory**: Always use `db::default_data_dir()` (`%LOCALAPPDATA%\rs-launcher\`). Never reintroduce hardcoded `%APPDATA%` paths.
2. **UI sizing & radii**: All 5 views share `UiState::window_size()` (derived from `grid_cols × grid_rows`), and visible row counts come from `list_visible_rows()` / `add_sw_visible_rows()`. Corner radii come from `ui_state::layout` constants (`WIN_RADIUS = 14`, `RADIUS_PANEL = 10`, `RADIUS_ITEM = 8`, `RADIUS_BADGE = 6`).
3. **Bottom-right `+ 添加` & free grid layout**: Cell `(grid_rows - 1, grid_cols - 1)` is permanently reserved for `+ 添加`. Shortcuts use persisted `(grid_col, grid_row)` when present.
4. **COM STA for icons**: `win_shell::extract_icon_hicon` initializes COM (`COINIT_APARTMENTTHREADED`) with an RAII guard so `.lnk` target icons resolve correctly on worker threads.
5. **Startup focus guard**: Keep the `350 ms` `shown_at` grace period in `WM_ACTIVATE` so initial `WA_INACTIVE` messages do not immediately hide the popup window.
6. **Everything IPC**: Never revert the reply window to `HWND_MESSAGE` or drop the `PeekMessageW` pump loop; keep timeout generous (`1500 ms`) for large NTFS indices.
7. **UAC manifest & single instance**: `app.manifest` sets `requireAdministrator` and `PerMonitorV2` DPI awareness, embedded alongside `app.ico` via `build.rs` + `app.rc`. Duplicate launches send `WM_SHOW_EXISTING` to the running window.

## Verification & Release

```powershell
$env:RUSTC_WRAPPER=""
cargo test --all-targets
cargo clippy --all-targets
cargo check --features embed-everything
cargo build --release
```

Packaging scripts:
- `scripts/fetch-everything.ps1`: downloads official voidtools Everything 1.4.1.1032 x64 to `vendor/everything/`.
- `scripts/package.ps1`: builds `dist/rs-launcher-portable.zip` (and installer if Inno Setup 6 is installed). Pass `-EmbedEverything` for a single-file build.
- `.github/workflows/release.yml`: pushing to `master` (or `main`) automatically runs tests, clippy, fetches Everything, packages portable zip + Inno Setup installer, generates `SHA256SUMS`, and publishes a GitHub Release with a UTC+8 timestamp tag.
