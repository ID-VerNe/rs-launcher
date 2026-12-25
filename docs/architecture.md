# 架构设计文档

本文档基于 `d:\projects\launcher` 当前实际代码整理，描述模块职责、线程与消息模型、Everything IPC 协议实现、SQLite Schema、自动更新流程，以及与 WinRust `rs.exe` 的安全与权限对比。

## 1. 模块划分

项目将可测试的纯逻辑与依赖 Win32 句柄的宿主逻辑分离，库入口为 `src/lib.rs`（`ui_paint` 通过 `#[cfg(windows)]` 条件导出），可执行入口为 `src/main.rs`。

| 模块 | 文件 | 核心职责 |
| --- | --- | --- |
| `model` | `src/model.rs` | 共享类型：`ShortcutKind`、`Shortcut`、`ResultSource`（定义 `Shortcut < InstalledApp < Everything` 排序）、`SearchResult`、`FileMeta`、`HotkeyMode`（默认 `AltSpace`）、`ThemeMode`（默认 `Light`）、`AppSettings`（默认 `max_results = 50`，`grid_cols = 7`、`grid_rows = 4`），网格常量 `MIN/MAX_GRID_COLS = 4..12`、`MIN/MAX_GRID_ROWS = 2..8`，以及统一的目标归一化 `normalize_target_key()`。 |
| `db` | `src/db.rs` | SQLite 持久化层 `Database`：打开/内存库、WAL 配置、Schema 迁移（v1→v2 追加 `grid_col`/`grid_row`）、快捷方式 CRUD、归一化重复目标检查、使用次数递增、网格坐标批量持久化 `set_shortcut_positions`（`[(id, col, row)]`）、设置读写（`grid_cols`/`grid_rows` 按上下界钳制）、搜索历史记录与查询。默认数据目录 `default_data_dir()` 为 `%LOCALAPPDATA%\rs-launcher\`，`default_db_path()` 为其下 `launcher.db`；`migrate_legacy_data_dir_if_needed()` 在启动时做一次性、非破坏性的 `%APPDATA%\rs-launcher\` → `%LOCALAPPDATA%\rs-launcher\` 迁移（含 WAL/SHM 与图标缓存目录）。 |
| `search` | `src/search/`（`mod.rs`、`everything_ipc.rs`、`scanner.rs`、`ranking.rs`、`web.rs`、`calc.rs`、`win_settings.rs`、`run_cmd.rs`） | 搜索与发现后端：`search_instant` 纯内存即时阶段（`?`/`？` 网络搜索、命令模式、算术表达式、Windows 设置项、固定快捷方式、已安装应用）与防抖后的 Everything IPC 阶段两段式组合；开始菜单/桌面递归扫描（`scanner`）、垃圾路径过滤与对数 `usage_bonus` + 14 天半衰期 `recency_bonus` 分级排序（`ranking`）、`?` 快捷网络搜索与裸域名/URL 识别（`web`，`?gg`/`?bd`/`?gh`/`?fy` 关键词前缀须后接空白或串尾，`?ghost` 之类回落到默认 Google AI）、递归下降算术求值（`calc`）、`ms-settings:` 快捷项（`win_settings`）、`>`/`$` 命令模式（`run_cmd`）。 |
| `updater` | `src/updater/`（`mod.rs`、`types.rs`、`feed.rs`、`state.rs`、`download.rs`） | GitHub Releases 自动更新：`update.json` 清单拉取与解析、三段式版本号比较、系统 `curl.exe` 下载安装包并做 SHA-256 校验后原子改名、6 小时节流状态持久化与残留安装包清理（`cleanup_old_downloads` 删除除保留文件外的全部 `rs-launcher-setup-*.exe` 与 `.part`）（详见第 5 节）。 |
| `win_shell` | `src/win_shell/`（`mod.rs`、`format.rs`、`shell.rs`、`clipboard.rs`、`autostart.rs`） | Win32 Shell 与系统集成：宽字符串与格式化辅助（`format_size`、`format_systemtime`、`file_type_label`、`normalize_url`、`display_name_from_path`）、Shell 动作调用、文件元数据读取、COM STA（`COINIT_APARTMENTTHREADED` + RAII guard）图标提取/销毁、文件/文件夹选择对话框、剪贴板文本与 `CF_HDROP`、当前用户 `HKCU\...\Run` 自启管理。 |
| `everything_mgr` | `src/everything_mgr.rs` | Everything 可执行文件发现、静默生成 `Everything.ini`（`run_as_admin=1`、`ipc=1`、`check_for_updates_on_startup=0`）、`is_process_elevated()` 判断、可选 `embed-everything` 特性解包，以及静默启动（随主进程提权，否则回退 `runas`）。 |
| `icon_cache` | `src/icon_cache.rs` | 磁盘持久化的 32 位 BGRA（`IC32`）图标缓存，位于 `%LOCALAPPDATA%\rs-launcher\icon_cache\`；跳过 alpha 全零的旧式遮罩图标以避免白框渲染。 |
| `favicon` | `src/favicon.rs` | 内置 64×64 PNG favicon（Google/Google AI、百度、百度翻译、GitHub，来自 `assets/favicons/`），GDI+ 流解码为 `HICON`，以及对自定义域名经系统 `curl.exe` 的异步抓取。 |
| `theme` | `src/theme.rs` | 配色系统 `Palette`（`LIGHT`、`DARK`），按表面语义区分 `hover` / `control_hover` / `row_btn_hover` 与 `border` / `btn_border` / `field_border` / `dashed` / `scrollbar`（见 §7.1），`to_colorref` / `to_argb` 转换、`resolve(ThemeMode)` 及读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme` 的系统主题检测。 |
| `ui_state` | `src/ui_state/`（`mod.rs`、`layout.rs`、`types.rs`、`grid.rs`、`input.rs`、`text_edit.rs`、`presentation.rs`） | 无 Win32 窗口依赖的状态机与几何模块：`layout.rs` 集中维护圆角常量（`WIN_RADIUS = 14`、`RADIUS_PANEL = 10`、`RADIUS_ITEM = 8`、`RADIUS_BADGE = 6`、`concentric_radius`）与矩形计算（含搜索框清除按钮 `search_clear_btn_rect_for`、最近搜索 chip `recent_chip_rect`、`RECENT_MAX = 4`），窗口尺寸由 `grid_cols × grid_rows` 推导（`window_size()`），可见行数由 `list_visible_rows()` / `add_sw_visible_rows()` 决定；另含命中测试、滚动/分页、键盘导航、文本编辑与 URL 输入就地校验。`presentation.rs` 以纯函数承载 SearchList 的全部面向用户文案：结果副标题 `result_subtitle()`（虚拟项描述回车动作而非泄露 `calc:`/`cmd:`/`ms-settings:` 内部协议）、空态 `search_empty_copy()`、随选中行/悬停/`?` 模式变化的页脚提示 `search_list_footer_hint()`，以及快捷按钮与动作面板可用性判定 `result_can_pin()` / `result_can_reveal()` / `result_supports_action_panel()`（虚拟项与 URL 行不提供文件类操作）。`UiState::recent_searches` 由宿主在启动与每次 `show_window_at_grid` 时从 `db.recent_searches(RECENT_MAX)` 回填，在空态渲染为可点击回填的最近搜索 chip（`recent_chips_visible()` / `apply_query()`）。 |
| `ui_paint` | `src/ui_paint/`（`mod.rs`、`primitives.rs`、`views/{grid,search_list,action_panel,add_view,settings}.rs`） | 纯 `windows-sys` GDI/GDI+ 双缓冲渲染器：`primitives.rs` 提供 `create_fonts`/`destroy_fonts`（逻辑像素字号、DPI 缩放 ClearType 字体）、`button_colors` 统一按钮状态解析、`draw_button` / `draw_button_ex` / `draw_glyph_button`、`DrawIconEx` 图标绘制、圆角矩形/虚线格/徽章绘制与 6px 滚动条，`views/` 渲染全部 5 个视图（网格、搜索结果列表、动作面板、添加视图、设置）。 |
| `app` | `src/app/`（`mod.rs`、`commands.rs`、`hotkey.rs`、`tray_menu.rs`、`win_util.rs`） | 宿主逻辑：`commands.rs` 处理 `UiCommand`（含更新动作 `UpdateAction` / `UpdateSettings` 与启动时更新检查），`hotkey.rs` 全局热键与双击 `Ctrl`，`tray_menu.rs` 系统托盘菜单，`win_util.rs` Win32 辅助。 |
| `main` | `src/main.rs` | `#![windows_subsystem = "windows"]` 宿主进程：单实例（`CreateMutexW` + `FindWindowW` 找到旧窗口后 `PostMessageW(WM_SHOW_EXISTING)` 唤起）、无边框圆角弹窗、DPI 计算、系统托盘、拖放、消息分发循环。 |

## 2. 线程模型与 `WM_APP + N` 消息流

主 UI 线程维护 `thread_local! static APP: RefCell<Option<App>>`，所有 GDI/GDI+ 绘制、SQLite 连接读写和 `UiState` 变更均在 UI 线程完成，避免跨线程共享句柄或锁竞争。

搜索分两段执行：`search_instant`（命令模式、算术、设置项、快捷方式、已安装应用）在 UI 线程按键时同步执行，即时命令与表达式不会被 `30 ms` 防抖或 Everything IPC 超时阻塞；其余查询同时把 `UiState::search_pending` 置真（渲染「正在搜索…」/「正在搜索更多结果…」进度提示），Everything IPC 阶段经防抖后派发到专门的搜索工作线程（合并连续击键；已被新击键取代的槽位作业直接跳过不发 IPC），完成后经 `PostMessageW(WM_SEARCH_DONE)` 回投 UI 线程。`SEARCH_SEQ` 在每次 `QueryChanged` 与 `show_window_at_grid` 时递增，工作线程发出的作业携带当时的代号：序号过期的回复在 `WM_SEARCH_DONE` 被丢弃，命中的才调用 `UiState::refresh_results()` 就地替换列表并保留当前选中目标（目标不在新列表中时收敛到合法范围）并清除 `search_pending`。

耗时操作派发到后台 `std::thread::spawn` 线程，完成后通过 `PostMessageW` 向主窗口发送自定义消息：

| 常量 | 消息值 | 用途 |
| --- | --- | --- |
| `WM_TRAY` | `WM_APP + 1` | 系统托盘回调（左键切换显示、右键弹出托盘菜单） |
| `WM_SEARCH_DONE` | `WM_APP + 2` | 后台 Everything 搜索任务完成；携带 `SEARCH_SEQ` 序号，UI 线程丢弃过期搜索结果 |
| `WM_APPS_DONE` | `WM_APP + 3` | 开始菜单/桌面已安装应用扫描完成，回填「添加 → 软件」网格并清除加载态 |
| `WM_META_DONE` | `WM_APP + 4` | 动作面板选中目标的文件元数据读取完成，刷新右侧预览栏 |
| `WM_ICON_DONE` | `WM_APP + 5` | 目标大/小 `HICON` 异步提取完成，写入 `icons_large` / `icons_small` 缓存并重绘 |
| `WM_TOGGLE_SHOW` | `WM_APP + 6` | 全局热键或双击 `Ctrl` 钩子触发的窗口显隐切换（确保钩子回调本身快速返回） |
| `WM_EV_STATUS` | `WM_APP + 7` | Everything 存活状态变化回调 |
| `WM_SHOW_EXISTING` | `WM_APP + 8` | 重复启动实例向已运行窗口发送的唤起消息（单实例唤醒） |
| `WM_UPDATE_STATUS` | `WM_APP + 9` | 后台更新检查/下载线程完成，回填设置页「软件更新」行状态 |

定时器 ID：

- `TIMER_SEARCH = 1`：输入防抖（`SEARCH_DEBOUNCE_MS = 30 ms`）后触发异步搜索
- `TIMER_CARET = 2`：输入框光标闪烁
- `TIMER_TOAST = 3`：`1800 ms` 自动清除底部状态提示

## 3. Everything IPC (`WM_COPYDATA`) 设计

`src/search/everything_ipc.rs` 不依赖 Everything SDK DLL，也不启动子进程，直接按 Win32 IPC 协议通信：

1. **存活检测**：`is_everything_running()` 调用 `FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION", NULL)`，返回窗口是否存在。
2. **临时接收窗口**：每次查询前确保注册消息窗口类 `RsLauncherEverythingReplyWindow`，以普通隐藏窗口（**不是** `HWND_MESSAGE`，源码注释说明这样 Everything 的 `WM_COPYDATA` 回复才能可靠送达）创建接收窗口，并通过 `GWLP_USERDATA` 绑定 `ReplyCapture` 指针。
3. **请求构造**：`build_everything_query_payload` 按小端序序列化 `EverythingIpcQueryHeader`（`reply_hwnd`、`reply_copydata_message = 0x4C52_0001`、`search_flags = 0`、`offset = 0`、`max_results`）及 NUL 结尾的 UTF-16 搜索词。用户输入**原样发送**（`send_ipc_query(ipc_query, …)`），不追加 `!pattern` 排除——噪音系统目录由 `Everything.ini` 的 `exclude_folders` 在索引层排除、`ranking::is_junk_path` 做返回后兜底；实测给 IPC 追加 7 个 `!` 排除会把短查询从 ~0.10 s 拖慢到 1.3–2.6 s（`r` 1.3 s、`e` 2.6 s）。请求条数 `max_results` 对 Everything 应答耗时几乎无影响，`search_all_with_status` 以 `max_results * 4` 过取为后过滤留余量。
4. **超时发送**：使用 `SendMessageTimeoutW` 发送 `WM_COPYDATA`（`dwData = EVERYTHING_IPC_COPYDATAQUERYW = 2`），标志位为 `SMTO_ABORTIFHUNG`，默认超时 `DEFAULT_EVERYTHING_TIMEOUT_MS = 3000` ms，为大容量 NTFS 索引留足余量，防止 Everything 窗口无响应阻塞工作线程。
5. **消息泵与解析**：等待回复期间用 `PeekMessageW` + `PM_REMOVE` 循环泵送本线程消息；`reply_wnd_proc` 捕获匹配 `expected_msg` 的回复字节，随后销毁临时窗口，交由 `parse_everything_list_w` 进行边界检查解析，产出 `(full_path, is_dir)` 列表。`EVERYTHING_IPC_FOLDER (0x01)` 与 `EVERYTHING_IPC_DRIVE (0x02)` 视为目录。
6. **查询缓存**：全局 `QueryCache` 为有界 LRU（`QUERY_CACHE_CAPACITY = 32` 条、`QUERY_CACHE_TTL = 15s`），只缓存 `Ok` 结果；`clear_query_cache()` 可清空。
7. **过滤与回退**：对异常/截断缓冲区安全返回空或仅已校验条目；Everything 未运行或超时时返回空列表，上层仍正常返回本地 `Shortcut` 与 `InstalledApp` 结果。

### 垃圾路径过滤

对 Everything 返回的命中项，`src/search/ranking.rs` 使用大小写不敏感子串过滤以下 7 类目录片段：

```text
\winsxs\
\windowsapps\
\windows\recent\
\windows\prefetch\
\crashdumps\
\wer\reportarchive\
\$recycle.bin\
```

## 4. SQLite Schema

`src/db.rs` 在打开数据库时执行：

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
```

当前版本 `SCHEMA_VERSION`：`PRAGMA user_version = 2`，包含 3 张表与 2 个索引。v1→v2 迁移通过 `ALTER TABLE shortcuts ADD COLUMN grid_col / grid_row INTEGER` 完成，保留全部既有行。

### `shortcuts`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` | 主键 |
| `name` | `TEXT NOT NULL` | 显示名称 |
| `target` | `TEXT NOT NULL` | 原始路径或 URL |
| `target_norm` | `TEXT NOT NULL UNIQUE` | 归一化目标（`normalize_target_key`），用于去重与冲突检测 |
| `kind` | `TEXT NOT NULL` | `app` / `url` / `file` / `folder` |
| `icon_path` | `TEXT` | 自定义图标路径（由网格右键菜单的图标选择器写入） |
| `sort_order` | `INTEGER NOT NULL DEFAULT 0` | 排序位置 |
| `use_count` | `INTEGER NOT NULL DEFAULT 0` | 启动次数 |
| `last_used` | `INTEGER` | 最近使用 Unix 时间戳 |
| `created_at` | `INTEGER NOT NULL` | 创建 Unix 时间戳 |
| `grid_col` | `INTEGER` | 自由拖拽网格列（v2 新增，`None` 时回退排序位置） |
| `grid_row` | `INTEGER` | 自由拖拽网格行（v2 新增） |

索引：`idx_shortcuts_sort ON shortcuts(sort_order, id)`。单元格 `(grid_rows - 1, grid_cols - 1)` 永久保留给「+ 添加」。

### `settings`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `key` | `TEXT PRIMARY KEY` | 键名：`hotkey` / `theme` / `autostart` / `max_results` / `grid_cols` / `grid_rows` |
| `value` | `TEXT NOT NULL` | 序列化后的字符串值（网格尺寸读取时按 `MIN/MAX` 常量钳制） |

### `search_history`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` | 主键 |
| `query` | `TEXT NOT NULL` | 查询词（写入时按大小写不敏感去重并置顶） |
| `created_at` | `INTEGER NOT NULL` | 记录 Unix 时间戳 |

索引：`idx_search_history_time ON search_history(created_at DESC, id DESC)`。表内最多保留 `MAX_SEARCH_HISTORY = 200` 条记录；最近 4 条通过 `recent_searches()` 回填到 `UiState::recent_searches`，在搜索列表空态（空查询提示页或「没有找到」页）显示为可点击回填的最近搜索 chip，并在 `show_window_at_grid` 时刷新。

## 5. 自动更新（`src/updater/`）

基于 GitHub Releases 的轻量更新器，仿 `abdm-rs` 设计，纯逻辑与 Win32 依赖分离：

- **`types.rs`**：`Version`（三段式，兼容 `v2026.1224.102000` 时间戳 tag 与 `major.minor.patch`）的解析与比较 `is_newer_version`；`UpdateInfo`（版本、页面 URL、安装包名/下载 URL、可选 SHA-256、发布说明）；`UpdateStatus` 状态机（`Idle` / `Checking` / `UpToDate` / `Available` / `Downloading` / `Ready` / `Failed`），并提供设置页副标题与按钮文案。`current_version()` 优先取编译期注入的 `option_env!("RS_LAUNCHER_RELEASE_VERSION")`（Release CI 写入），否则回退 `CARGO_PKG_VERSION`。
- **`feed.rs`**：从 `MANIFEST_URL`（`https://github.com/ID-VerNe/rs-launcher/releases/latest/download/update.json`）经系统 `curl.exe`（`CREATE_NO_WINDOW`）拉取清单，`parse_manifest` 解析出 `UpdateInfo` 并与当前版本比较；`sanitize_asset_name` 防路径注入。清单由 `scripts/generate_update_manifest.py` 在 Release CI 中生成（同时产出 `SHA256SUMS` 与可选 Ed25519 签名）。
- **`download.rs`**：`download_and_verify` 用 `curl.exe` 下载 `.exe` 安装包到 `%LOCALAPPDATA%\rs-launcher\updates\`（先写 `.part` 临时文件），`sha256_file` 校验通过后原子改名；校验失败即丢弃。
- **`state.rs`**：`update-state.json` 持久化 `last_check_secs`，启动时自动检查按 `AUTO_CHECK_INTERVAL_SECS = 6 * 3600`（6 小时）节流（`should_auto_check` / `record_check_now`）；`cleanup_old_downloads` 清理残留 `.part` 文件与旧的 `rs-launcher-setup-*.exe` 安装包（除显式保留的文件外全部删除，不按时间判断）。
- **宿主接线**：`src/app/commands.rs` 在启动时按节流条件触发后台检查，设置页「软件更新」行经 `UiCommand::UpdateAction` 手动检查/下载，结果经 `WM_UPDATE_STATUS` 回投 UI 线程刷新。下载完成的安装包以静默参数启动：`/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH`（`installer/rs-launcher.iss` 相应配置 `DirExistsWarning=no` 与 `[Run]` 段的 `shellexec` 标志，非提权安装器经 `shellexec` 触发 UAC；`PrivilegesRequired=admin` 保证安装前能 `taskkill` 正在运行的提权 `launcher.exe`）。

## 6. 与 WinRust `rs.exe` 的安全与权限对比

依据本机参考仓库 `D:\projects\WinRust\src\install\search.rs` 的实现逻辑，两者在系统改动面与权限需求上差异如下：

| 对比项 | WinRust (`rs.exe` + `rs-launcher.exe`) | `d:\projects\launcher` (`launcher.exe`) |
| --- | --- | --- |
| 安装位置 | 需复制到 `%ProgramFiles%\rs-search\` | 任意目录直接运行（或经 Inno Setup 安装器），数据仅写入 `%LOCALAPPDATA%\rs-launcher\`（`launcher.db`、`icon_cache\`、`updates\`、`update-state.json`） |
| 权限要求 | 安装与卸载涉及 `HKLM`、服务控制及计划任务，需要管理员权限；启动 `rs-launcher.exe` 时需额外降权避免子进程继承高权限 | 主程序经 `app.manifest` 声明 `requireAdministrator`（连同 `PerMonitorV2` DPI 感知由 `build.rs` + `app.rc` 嵌入）；Everything 由 `everything_mgr` 静默生成 `run_as_admin=1` 配置并继承提权启动 |
| 后台服务与启动任务 | 调用 `rs.exe --install` 注册开机任务并运行自有 NTFS 索引服务 | 无内置 MFT/NTFS 服务；无常驻提权进程（更新检查为节流后台任务） |
| 对 Windows Search 的影响 | 禁用并停止 `WSearch` 服务 | 不触碰 `WSearch` |
| 对系统搜索 UI 的影响 | 在 `HKLM\...\Image File Execution Options\SearchHost.exe` 写入 `Debugger = "cmd.exe /c exit"` 并强制结束 `SearchHost.exe`，同时尝试修改 `SearchboxTaskbarMode` | 不修改 IFEO、不结束系统进程、不修改任务栏搜索框配置 |
| 开机自启方式 | 优先注册计划任务 `rs-launcher`，失败回退 `HKCU\...\Run` | 仅写入/删除当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| 文件索引来源 | 自建 NTFS MFT 索引 | 复用用户已运行的 Everything（通过 `WM_COPYDATA`），未运行时回退至本地快捷方式与开始菜单/桌面扫描 |

该设计减少了系统级副作用和卸载残留风险；代价是主程序自身需要管理员权限运行，且在未安装或未运行 Everything 的机器上，搜索范围限于用户固定的快捷方式及开始菜单/桌面目录中的常见启动项，不包含全盘任意文件。

## 7. UI 几何、圆角与配色规范

`src/ui_state/layout.rs` 集中维护逻辑像素常量，窗口尺寸由 `UiState::window_size()` 从 `grid_cols × grid_rows` 推导（`Settings` / `ActionPanel` / `AddView` 以 `(WIN_W, WIN_H)` 为最小尺寸），`src/ui_paint/` 按监视器 DPI 缩放绘制，避免硬编码分散数值：

- `WIN_RADIUS = 14`：外框圆角
- `RADIUS_PANEL = 10`：顶部搜索框与二级面板圆角（`SEARCH_RADIUS` 复用此常量）
- `RADIUS_ITEM = 8`：网格选中格、虚线添加格、列表选中行与按钮圆角
- `RADIUS_BADGE = 6`：小徽章与快捷按钮圆角（含 `calc:` / `cmd:` / `ms-settings:` 专用 Segoe MDL2 Assets 徽章）
- `concentric_radius(outer, pad)`：按 `max(outer - pad, 4)` 计算同心内圆角
- `ADD_TAB_W = 128`：添加视图 3 个标签页的宽度，给最长标签「添加文件/文件夹」留出约 16px 两侧内边距；URL 表单右边距 `URL_FORM_PAD_R = 32`，与左侧 32px 标签列镜像对齐；设置页标题与 `ADD_TAB_START_X = 108` 共线
- 字号（`primitives::create_fonts`）以逻辑像素计、由 DPI 缩放：`F_SMALL 11`、`F_SUB 12`、`F_NAME 13`、`F_INPUT 15`、`F_ICON 15`（Segoe MDL2 Assets）、`F_TITLE 16`、`F_ICON_LARGE 24`（Segoe MDL2 Assets，仅用于网格 `+ 添加` 格的大号加号）；正文/说明文字不小于 11 逻辑像素
- 图标字形统一用 Segoe MDL2 Assets：齿轮 `E713`、清除 `E711`、搜索 `E721`；设置页步进器 `E738`（减）/ `E710`（加）通过 `draw_glyph_button` 以 `F_ICON` 居中绘制，到达网格上下界时切到禁用态（`faint` 字形 + 卡片描边、不响应悬停，命中测试返回 `None` 不再发出 `UpdateSettings`）；网格 `+ 添加` 格使用 `F_ICON_LARGE` 的 `E710`（ink 约 27×24px，与相邻 28–34px 应用图标视觉重量相当；原先 15px 字形仅 ~17×15px 偏轻），加号盒与快捷图标盒同为 `cell.top + 8 .. + 42`；搜索列表快捷按钮固定用 `E840`（图钉）、定位用 `E8B7`（文件夹）
- 滚动条：位于 `win_w - 12 .. win_w - 6`，宽 6px、圆角 3px 的滑块，颜色 `pal.scrollbar`
- 文本垂直居中统一采用 `DT_VCENTER | DT_SINGLELINE`；`draw_text` 对单行垂直居中文本自动施加**光学居中修正**：仅当所选字体 face 为 `Microsoft YaHei UI` 时，用 `GetTextMetricsW` + `GetGlyphOutlineW(U+4E2D, GGO_METRICS)` 计算 `delta = (tmAscent − tmHeight/2) + (bbH/2 − glyphOriginY)`（`optical_shift_from_metrics`，结果按字体句柄缓存），并把绘制矩形上移 `round(delta)` 物理像素 —— GDI 的 `DT_VCENTER` 居中整条 `tmHeight` 行盒，导致 YaHei 所有字号（16/15/13/12/11）墨迹中心偏低约 0.4–1.0 逻辑像素（125% DPI 实测）；MDL2 图标字形本身已在 em 盒内居中（实测 ±0.4px），不得参与平移。
- 光学节奏（Apple UI 审计实测）：搜索结果行标题/路径两行盒为 `row.top + 5 .. +27` 与 `row.top + 27 .. row.bottom − 7`，墨迹距行上/下边约 10px 平衡；动作面板预览区标题盒为 `preview.top + 94 .. +122`、分隔线 `+134`、元数据首行 `+148`（行距 32），使图标→标题、标题→分隔线、分隔线→元数据三段留白均为 ~20px（标题归属图标一侧）；设置页 列/行 步进器两组间隔为 `SETTINGS_STEPPER_GROUP_GAP = 32`（列组整体左移 8px），让「行」标签紧贴自己的减号按钮（约 4px）而与上一组的加号按钮拉开约 17px。
- 设置页键盘焦点框采用 `:focus-visible` 语义（`settings_focus_visible` + `settings_row_focused(row)`）：鼠标打开设置页或点击任意控件后不显示强调色描边，仅当用户开始键盘导航（`↑`/`↓`/`Home`/`End`，或对鼠标锚定的行按 `←`/`→`/`Enter`/`Tab`）时才在对应行显示；鼠标点击会把键盘锚点（`settings_focus: Option<usize>`）设为实际点击的那一行（由 `settings_row_at(x, y)` 按布局几何推导，禁止在点击分支手写行号），之后 `↑`/`↓` 从该行继续；`settings_focus` 为 `None` 时行操作键不产生任何修改。行 3 的活动轴标签强调色同样只在键盘焦点框可见时显示。

### 7.1 配色语义与无障碍对比度（`src/theme.rs`）

调色板按用途区分悬停/描边强度，单元测试 `light_and_dark_meet_wcag_aa_contrast` 以数值锁定：

| token | 用途 | 约束 |
| --- | --- | --- |
| `hover` | 直接位于 `bg` 上的大目标悬停（网格格、动作面板行、添加格、返回按钮、拖拽源） | 对 `bg` ≥ 1.12:1 |
| `control_hover` | 位于 `panel_bg` / `input_bg` 上的紧凑控件悬停（中性按钮、标签页、最近搜索 chip、清除按钮、齿轮） | 对 `panel_bg` ≥ 1.15:1、对 `input_bg` ≥ 1.05:1 |
| `row_btn_hover` | 选中列表行（`list_sel`）上的快捷按钮悬停 | 对 `list_sel` ≥ 1.15:1 |
| `btn_border` | 中性按钮 / 标签页 / chip 描边 | 对 `panel_bg` ≥ 1.85:1、对 `control_hover` ≥ 1.55:1 |
| `field_border` | 输入框描边 | 对 `field_bg` ≥ 2.3:1 |
| `dashed` | `+ 添加` 格虚线、拖拽占位 | 对 `bg` ≥ 3:1；对 `hover` ≥ 2.5:1、对 `panel_bg` ≥ 2.8:1 |
| `scrollbar` | 滚动条滑块 | 对 `bg` ≥ 3:1 |
| `icon_muted` | 选中行快捷按钮图标 | 对 `list_sel` / `row_btn_hover` / `hover` ≥ 3:1 |
| 文本 token（`text` / `dim` / `faint` / `danger`） | `bg` / `panel_bg` / `list_sel` / `hover` / `control_hover` / `row_btn_hover` / `field_bg` / `input_bg` | WCAG AA ≥ 4.5:1 |

按钮状态由 `primitives::button_colors(pal, primary, active, enabled, hovered)` 按 **disabled → primary → active（强调色填充的选中态）→ neutral** 的互斥优先级解析：禁用态只保留中性填充 + `faint` 文案 + `border` 描边，绝不使用强调色填充，避免把「不可用」误画成「已选中」。