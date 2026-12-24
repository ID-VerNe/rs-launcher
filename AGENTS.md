# AGENTS.md — `rs-launcher`

Engineering guide for AI coding agents working in `d:\projects\launcher`.

## Overview & Module Boundaries

`rs-launcher` is a lightweight pure Win32 (`windows-sys` + GDI/GDI+) desktop launcher with SQLite persistence (`rusqlite` bundled), optional Everything IPC full-disk search, inline calculator, Windows Settings shortcuts, Run/command mode, and a GitHub Releases auto-updater (SHA-256 verified installer download). The `?`-prefix quick web search and omnibox URL opening are **not** part of the build (see `src/search/web.rs` below).

- `src/model.rs`: shared DTOs/enums (`Shortcut`, `ShortcutKind`, `SearchResult`, `ResultSource`, `AppSettings`, `HotkeyMode`, `ThemeMode`, grid min/max/default constants) and unified `normalize_target_key()`.
- `src/db.rs`: SQLite v2 persistence (`shortcuts` with `grid_col`/`grid_row`/`icon_path`, `settings`, `search_history`), `default_data_dir()` (`%LOCALAPPDATA%\rs-launcher\`), `default_db_path()`, and one-time non-destructive `migrate_legacy_data_dir_if_needed()` from `%APPDATA%\rs-launcher\`.
- `src/everything_mgr.rs`: Everything binary discovery, silent `Everything.ini` generation (`run_as_admin=1`, `ipc=1`), `is_process_elevated()`, optional `--features embed-everything` extraction, and silent startup (inherits elevation when running as admin, otherwise falls back to `runas`).
- `src/icon_cache.rs`: disk-backed 32-bit BGRA icon cache (`IC32`) under `%LOCALAPPDATA%\rs-launcher\icon_cache\`. Skips legacy mask-only icons whose alpha channel is all zero to avoid white-box rendering.
- `src/favicon.rs`: embedded 64×64 PNG favicons for Google/Google AI, Baidu, Baidu Translate, and GitHub (`assets/favicons/`), GDI+ stream-to-`HICON` decoding, and async domain-keyed fetching for custom URLs via system `curl.exe`.
- `src/updater/`: GitHub Releases auto-updater (`mod.rs`, `types.rs`, `feed.rs`, `download.rs`, `state.rs`), modeled after `abdm-rs`.
  - `types.rs`: `current_version()` (prefers `RS_LAUNCHER_RELEASE_VERSION` from CI, else `CARGO_PKG_VERSION`), `parse_version()` / `is_newer_version()` handling both `yyyy.MMdd.HHmmss` timestamp tags and semver, `UpdateInfo`, and the `UpdateStatus` machine (`Idle`/`Checking`/`UpToDate`/`Available`/`Downloading`/`Ready`/`Failed`) with `is_busy()`, `subtitle()`, and `button_label()` for the Settings row.
  - `feed.rs`: `MANIFEST_URL` points at `releases/latest/download/update.json`; fetched with system `curl.exe` (`CREATE_NO_WINDOW`, `--max-time 12`), parsed by the dependency-free `extract_json_str`/`extract_json_u64`/`extract_object_slice` helpers, guarded by `sanitize_asset_name()` (rejects separators, `..`, non-`.exe`) and an `https://` requirement on the installer URL.
  - `download.rs`: `sha256_file()` (`sha2` crate) and `download_and_verify()` — downloads to a `.part` file under `%LOCALAPPDATA%\rs-launcher\updates\` (`--max-time 180`), verifies SHA-256 when the manifest supplies one, then renames atomically to the final installer and calls `cleanup_old_downloads()`.
  - `state.rs`: `update-state.json` under the data dir, `AUTO_CHECK_INTERVAL_SECS` (`6 h`) throttle via `should_auto_check()` / `record_check_now()`, plus stale `.part` / installer cleanup.
- `src/search/`:
  - `mod.rs`: query orchestration — `search_instant()` is the pure in-memory phase 1 returning `(results, skip_everything)`, `search_all_with_status()` is phase 2 that merges Everything IPC hits and reports running/timeout state.
  - `everything_ipc.rs`: Win32 `WM_COPYDATA` IPC (`EVERYTHING_IPC_COPYDATAQUERYW` as `dwData`, reply tag `EVERYTHING_IPC_REPLY_MSG`, `1500 ms` timeout, regular hidden reply window + `PeekMessageW` pump) and bounded LRU+TTL `QueryCache` (32 entries, 15s TTL, caching `Ok` only).
  - `scanner.rs`: recursive Start Menu / Desktop app scanner (fallback when Everything is absent or slow).
  - `ranking.rs`: junk path filtering, exact/prefix/word/substring scoring, overflow-safe logarithmic `usage_bonus` + 14-day half-life `recency_bonus`, strict tier ordering (`Shortcut > InstalledApp > Everything`).
  - `web.rs`: `?` / `？` quick web search (`?gg` / `?bd` / `?gh` / `?fy`, default Google AI `udm=50`) and heuristic omnibox URL detection — **dead code**: `src/search/mod.rs` does not declare `pub mod web;`, nothing in the repo calls into it, so these prefixes do nothing at runtime. Treat any change to it as unverifiable by tests; wire it into `mod.rs` and `search_instant()` before documenting it as a feature.
  - `calc.rs`: pure Rust recursive-descent arithmetic evaluator (`calc:<result>`).
  - `win_settings.rs`: curated `ms-settings:` quick items with Chinese, English, and pinyin keywords.
  - `run_cmd.rs`: `>` / `$` command mode (`cmd:<command>`).
- `src/win_shell/`: `format.rs` (wide strings, formatting, URL helpers), `clipboard.rs` (`with_clipboard`, copy text/files, `read_text_from_clipboard`), `shell.rs` (`shell_execute`, shell actions, metadata, COM STA `extract_icon_hicon`, dialogs), `autostart.rs` (`HKCU\...\Run`).
- `src/theme.rs`: Light (default), Dark, and System (`AppsUseLightTheme`) palettes.
- `src/ui_state/`: headless UI state machine (`layout.rs`, `types.rs`, `grid.rs`, `input.rs`, `text_edit.rs`, `mod.rs`) with zero Win32 window dependencies. Holds `update_status` (`updater::UpdateStatus`) and emits `SettingsHit::UpdateAction` / `UiCommand::UpdateAction`; row geometry lives in `layout.rs` (7 settings rows, `settings_update_btn_rect_w`).
- `src/ui_paint/`: GDI/GDI+ double-buffered renderer (`primitives.rs` + `views/{grid,search_list,action_panel,add_view,settings}.rs`). The settings view draws 7 rows, the last being 软件更新 driven by `UpdateStatus::subtitle()` / `button_label()` with a primary-styled button when an update is available or downloaded.
- `src/app/` + `src/main.rs`: Win32 window lifecycle, `WM_SHOW_EXISTING` single-instance wake-up, `Alt+Space` / `DoubleCtrl` hotkey, system tray & context menu (`CTX_CHANGE_ICON`), IME caret positioning, and free-position grid drag-and-drop.
  - `src/app/commands.rs`: `handle_command` dispatch plus background workers — the single dedicated search worker thread (Mutex + Condvar slot, coalescing stale queries), `spawn_apps_scan`, `spawn_everything_bootstrap`, and the updater workers `spawn_update_check()` / `spawn_update_download()` / `handle_update_action()`. Keystrokes render phase 1 (`search::search_instant`) synchronously on the UI frame; only when `skip_everything` is false is Everything IPC debounced (`TIMER_SEARCH`, `80 ms`) and merged.
  - `src/app/hotkey.rs`, `src/app/tray_menu.rs`, `src/app/win_util.rs`: hotkey registration, tray context menu, window/DPI/IME helpers.
  - `src/main.rs`: window proc, `WM_UPDATE_STATUS` (`WM_APP + 9`) applying `update_status` — `UpToDate` and `Failed` toast only for manual runs, while `Available` and `Ready` always toast — plus one-time startup `spawn_apps_scan` + `spawn_update_check(hwnd, false)`, and the `TIMER_SEARCH` handler feeding the search worker.

## Key Invariants

1. **Data directory**: Always use `db::default_data_dir()` (`%LOCALAPPDATA%\rs-launcher\`). Never reintroduce hardcoded `%APPDATA%` paths.
2. **UI sizing & radii**: All 5 views share `UiState::window_size()` (derived from `grid_cols × grid_rows`), and visible row counts come from `list_visible_rows()` / `add_sw_visible_rows()`. Corner radii come from `ui_state::layout` constants (`WIN_RADIUS = 14`, `RADIUS_PANEL = 10`, `RADIUS_ITEM = 8`, `RADIUS_BADGE = 6`).
3. **Bottom-right `+ 添加` & free grid layout**: Cell `(grid_rows - 1, grid_cols - 1)` is permanently reserved for `+ 添加`. Shortcuts use persisted `(grid_col, grid_row)` when present.
4. **COM STA for icons**: `win_shell::extract_icon_hicon` initializes COM (`COINIT_APARTMENTTHREADED`) with an RAII guard so `.lnk` target icons resolve correctly on worker threads.
5. **Startup focus guard**: Keep the `350 ms` `shown_at` grace period in `WM_ACTIVATE` so initial `WA_INACTIVE` messages do not immediately hide the popup window.
6. **Everything IPC**: Never revert the reply window to `HWND_MESSAGE` or drop the `PeekMessageW` pump loop; keep timeout generous (`1500 ms`) for large NTFS indices.
7. **UAC manifest & single instance**: `app.manifest` sets `requireAdministrator` and `PerMonitorV2` DPI awareness, embedded alongside `app.ico` via `build.rs` + `app.rc`. Duplicate launches send `WM_SHOW_EXISTING` to the running window.
8. **Instant commands before Everything IPC**: `search_instant()` must keep its `skip_everything` short-circuit for `cmd:`/`$` command mode and calculator rows so those results never wait on the `80 ms` debounce or the `1500 ms` IPC timeout; `search_all_with_status()` reuses the same function, so keep the two paths in sync.
9. **Update download safety**: never install a file that bypassed `sanitize_asset_name()` and the SHA-256 check in `download_and_verify()`. Keep the `.part` staging + atomic rename, the `https://` installer-URL requirement, and `CREATE_NO_WINDOW` on every updater `curl.exe` call. Downloads stay inside `db::default_data_dir()`.
10. **Automatic checks are quiet, not silent**: `spawn_update_check(hwnd, false)` sleeps `5 s`, honours `should_auto_check()` (`6 h` throttle via `update-state.json`), never sets `Checking`, and returns without posting on error. When it finds a newer version it posts `WM_UPDATE_STATUS` unconditionally, and `main.rs` toasts `Available` without a `manual` guard (only `UpToDate`/`Failed` are guarded), so an automatic check does toast 发现新版本… and backfill the settings row. Do not document auto checks as fully silent; if that is the intent, add the guard in `main.rs` rather than in this file.
11. **Installer replaces the running binary**: `handle_update_action()` launches the setup with `/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH` and then destroys the launcher window. `installer/rs-launcher.iss` keeps `PrivilegesRequired=admin`, `CloseApplications=yes`, the `taskkill /F /IM launcher.exe` in `PrepareToInstall`, and the HKCU `Run` autostart value; drop any of them and updating a running instance fails.
12. **Settings row geometry**: the settings view has exactly 7 rows (hotkey, theme, autostart, grid cols/rows, Everything status, admin, updater) with the updater row at index `6`. Adding or removing a row means changing `layout.rs` (`SETTINGS_ROW_*`), `input.rs` hit-testing, `types.rs` (`SettingsHit`), and the paint view together.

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
- `scripts/package.ps1`: builds `dist/rs-launcher-portable.zip` and stages `dist/rs-launcher-portable/` (exe + `everything/`) which is what `installer/rs-launcher.iss` consumes; compiles the installer too when Inno Setup 6 is on PATH. Pass `-EmbedEverything` for a single-file bundle, `-SkipBuild` to repackage an existing binary.
- `scripts/generate_update_manifest.py --version --tag --dist-dir --notes-file`: writes `dist/SHA256SUMS` and `dist/update.json` (the manifest the in-app updater reads). When `UPDATE_SIGNING_KEY` holds an Ed25519 PKCS#8 PEM, it also writes `dist/SHA256SUMS.sig` and a `signed` block (requires the `cryptography` package).
- `.github/workflows/release.yml`: pushing to `master` (or `main`) computes a UTC+8 `yyyy.MMdd.HHmmss` tag, runs tests and clippy, fetches Everything, builds with `RS_LAUNCHER_RELEASE_VERSION` injected, compiles the installer via ISCC with `/DAppVersion=`, generates release notes + `SHA256SUMS` + `update.json`, and publishes a GitHub Release carrying the setup exe, portable zip, `SHA256SUMS`, and `update.json`. Because `MANIFEST_URL` resolves to `releases/latest/download/update.json`, the manifest asset must ship with every release or in-app checks fail.
