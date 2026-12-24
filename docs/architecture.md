# 架构设计文档

本文档基于 `d:\projects\launcher` 当前实际代码整理，描述模块职责、线程与消息模型、Everything IPC 协议实现、SQLite Schema，以及与 WinRust `rs.exe` 的安全与权限对比。

## 1. 模块划分

项目将可测试的纯逻辑与依赖 Win32 句柄的宿主逻辑分离，库入口为 `src/lib.rs`（`ui_paint` 通过 `#[cfg(windows)]` 条件导出），可执行入口为 `src/main.rs`。

| 模块 | 文件 | 核心职责 |
| --- | --- | --- |
| `model` | `src/model.rs` | 共享类型：`ShortcutKind`、`Shortcut`、`ResultSource`（定义 `Shortcut < InstalledApp < Everything` 排序）、`SearchResult`、`FileMeta`、`HotkeyMode`（默认 `AltSpace`）、`ThemeMode`（默认 `Light`）、`AppSettings`（默认 `max_results = 50`）。 |
| `db` | `src/db.rs` | SQLite 持久化层 `Database`：打开/内存库、WAL 配置、Schema 迁移、快捷方式 CRUD、归一化重复目标检查、使用次数递增、重排（`reorder_shortcuts`）、设置读写、搜索历史记录与查询；默认路径 `default_db_path()` 为 `%APPDATA%\rs-launcher\launcher.db`。 |
| `search` | `src/search.rs` | 搜索与发现后端：Everything IPC 检测与 `WM_COPYDATA` 查询（含 `build_everything_query_payload` / `parse_everything_list_w`）、开始菜单与桌面扫描（最大递归深度 `MAX_SCAN_DEPTH = 5`）、垃圾路径过滤 `JUNK_PATTERNS`、评分匹配与分级排序、高层组合入口。 |
| `win_shell` | `src/win_shell.rs` | Win32 Shell 与系统集成：`to_wide`/`from_wide`、纯格式化辅助（`format_size`、`format_systemtime`、`file_type_label`、`normalize_url`、`display_name_from_path`）、8 项动作对应的 Shell 调用、文件元数据读取 `get_file_meta`、图标提取/销毁、文件/文件夹选择对话框、剪贴板文本与 `CF_HDROP`、当前用户 `HKCU\...\Run` 自启管理。 |
| `theme` | `src/theme.rs` | 配色系统 `Palette`（`LIGHT`、`DARK`）、`to_colorref` / `to_argb` 转换、`resolve(ThemeMode)` 及读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme` 的系统主题检测。 |
| `ui_state` | `src/ui_state.rs` | 无 Win32 窗口依赖的状态机与几何模块：定义窗口/面板/项/徽章同心圆角常量（`WIN_RADIUS = 14`、`RADIUS_PANEL = 10`、`RADIUS_ITEM = 8`、`RADIUS_BADGE = 6`、`concentric_radius`）、各视图矩形计算、命中测试、滚动/分页、键盘导航及 URL 输入就地校验。 |
| `ui_paint` | `src/ui_paint.rs` | 纯 `windows-sys` GDI/GDI+ 双缓冲渲染器：`create_fonts`/`destroy_fonts`（DPI 缩放 ClearType 字体）、`DrawIconEx` 图标绘制、圆角矩形/虚线格/徽章绘制，渲染全部 5 个 `ViewMode`。 |
| `main` | `src/main.rs` | `#![windows_subsystem = "windows"]` 宿主进程：单实例互斥体、无边框圆角弹窗、DPI 计算、全局热键 `Alt + Space`、低级键盘钩子双击 `Ctrl`（`DOUBLE_CTRL_MS = 380`）、系统托盘、拖放与右键菜单、异步工作线程及 `WM_APP + N` 消息分发。 |

## 2. 线程模型与 `WM_APP + N` 消息流

主 UI 线程维护 `thread_local! static APP: RefCell<Option<App>>`，所有 GDI/GDI+ 绘制、SQLite 连接读写和 `UiState` 变更均在 UI 线程完成，避免跨线程共享句柄或锁竞争。

耗时操作派发到后台 `std::thread::spawn` 线程，完成后通过 `PostMessageW` 向主窗口发送自定义消息：

| 常量 | 消息值 | 用途 |
| --- | --- | --- |
| `WM_TRAY` | `WM_APP + 1` | 系统托盘回调（左键切换显示、右键弹出托盘菜单） |
| `WM_SEARCH_DONE` | `WM_APP + 2` | 后台搜索任务完成；携带 `SEARCH_SEQ` 序号，UI 线程丢弃过期搜索结果 |
| `WM_APPS_DONE` | `WM_APP + 3` | 开始菜单/桌面已安装应用扫描完成，回填「添加 → 软件」网格并清除加载态 |
| `WM_META_DONE` | `WM_APP + 4` | 动作面板选中目标的文件元数据读取完成，刷新右侧预览栏 |
| `WM_ICON_DONE` | `WM_APP + 5` | 目标大/小 `HICON` 异步提取完成，写入 `icons_large` / `icons_small` 缓存并重绘 |
| `WM_TOGGLE_SHOW` | `WM_APP + 6` | 全局热键或双击 `Ctrl` 钩子触发的窗口显隐切换（确保钩子回调本身快速返回） |

定时器 ID：

- `TIMER_SEARCH = 1`：输入防抖后触发异步搜索
- `TIMER_CARET = 2`：输入框光标闪烁
- `TIMER_TOAST = 3`：`1800 ms` 自动清除底部状态提示

## 3. Everything IPC (`WM_COPYDATA`) 设计

`src/search.rs` 不依赖 Everything SDK DLL，也不启动子进程，直接按 Win32 IPC 协议通信：

1. **存活检测**：`is_everything_running()` 调用 `FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION", NULL)`，返回窗口是否存在。
2. **临时接收窗口**：每次查询前确保注册消息窗口类 `RsLauncherEverythingReplyWindow`，以 `HWND_MESSAGE` 为父窗口创建隐藏接收窗口，并通过 `GWLP_USERDATA` 绑定 `ReplyCapture` 指针。
3. **请求构造**：`build_everything_query_payload` 按小端序序列化 `EverythingIpcQueryHeader`（`reply_hwnd`、`reply_copydata_message = 0x4C52_0001`、`search_flags = 0`、`offset = 0`、`max_results`）及 NUL 结尾的 UTF-16 搜索词。
4. **超时发送**：使用 `SendMessageTimeoutW` 发送 `WM_COPYDATA`（`dwData = EVERYTHING_IPC_COPYDATAQUERYW = 2`），标志位为 `SMTO_ABORTIFHUNG`，默认超时 `DEFAULT_EVERYTHING_TIMEOUT_MS = 300` ms，防止 Everything 窗口无响应阻塞工作线程。
5. **安全解析**：`reply_wnd_proc` 捕获匹配 `expected_msg` 的回复字节；随后销毁临时窗口，交由 `parse_everything_list_w` 进行边界检查解析，产出 `(full_path, is_dir)` 列表。`EVERYTHING_IPC_FOLDER (0x01)` 与 `EVERYTHING_IPC_DRIVE (0x02)` 视为目录。
6. **过滤与回退**：对异常/截断缓冲区安全返回空或仅已校验条目；Everything 未运行或超时时返回空列表，上层仍正常返回本地 `Shortcut` 与 `InstalledApp` 结果。

### 垃圾路径过滤

对 Everything 返回的命中项，使用大小写不敏感子串过滤以下 7 类目录片段：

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

当前版本 `PRAGMA user_version = 1`，包含 3 张表与 2 个索引：

### `shortcuts`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` | 主键 |
| `name` | `TEXT NOT NULL` | 显示名称 |
| `target` | `TEXT NOT NULL` | 原始路径或 URL |
| `target_norm` | `TEXT NOT NULL UNIQUE` | `target.trim().to_ascii_lowercase()`，用于去重与冲突检测 |
| `kind` | `TEXT NOT NULL` | `app` / `url` / `file` / `folder` |
| `icon_path` | `TEXT` | 可选自定义图标路径（预留） |
| `sort_order` | `INTEGER NOT NULL DEFAULT 0` | 网格排序位置 |
| `use_count` | `INTEGER NOT NULL DEFAULT 0` | 启动次数 |
| `last_used` | `INTEGER` | 最近使用 Unix 时间戳 |
| `created_at` | `INTEGER NOT NULL` | 创建 Unix 时间戳 |

索引：`idx_shortcuts_sort ON shortcuts(sort_order, id)`。

### `settings`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `key` | `TEXT PRIMARY KEY` | 键名：`hotkey` / `theme` / `autostart` / `max_results` |
| `value` | `TEXT NOT NULL` | 序列化后的字符串值 |

### `search_history`

| 列 | 类型 / 约束 | 说明 |
| --- | --- | --- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` | 主键 |
| `query` | `TEXT NOT NULL` | 查询词（写入时按大小写不敏感去重并置顶） |
| `created_at` | `INTEGER NOT NULL` | 记录 Unix 时间戳 |

索引：`idx_search_history_time ON search_history(created_at DESC, id DESC)`。表内最多保留 `MAX_SEARCH_HISTORY = 200` 条记录。

## 5. 与 WinRust `rs.exe` 的安全与权限对比

依据本机参考仓库 `D:\projects\WinRust\src\install\search.rs` 的实现逻辑，两者在系统改动面与权限需求上差异如下：

| 对比项 | WinRust (`rs.exe` + `rs-launcher.exe`) | `d:\projects\launcher` (`launcher.exe`) |
| --- | --- | --- |
| 安装位置 | 需复制到 `%ProgramFiles%\rs-search\` | 任意目录直接运行，数据仅写入 `%APPDATA%\rs-launcher\launcher.db` |
| 权限要求 | 安装与卸载涉及 `HKLM`、服务控制及计划任务，需要管理员权限；启动 `rs-launcher.exe` 时需额外降权避免子进程继承高权限 | 全程以普通用户权限运行，仅「以管理员身份运行」动作按需触发 UAC (`runas`) |
| 后台服务与启动任务 | 调用 `rs.exe --install` 注册开机任务并运行自有 NTFS 索引服务 | 无内置 MFT/NTFS 服务；无常驻提权进程 |
| 对 Windows Search 的影响 | 禁用并停止 `WSearch` 服务 | 不触碰 `WSearch` |
| 对系统搜索 UI 的影响 | 在 `HKLM\...\Image File Execution Options\SearchHost.exe` 写入 `Debugger = "cmd.exe /c exit"` 并强制结束 `SearchHost.exe`，同时尝试修改 `SearchboxTaskbarMode` | 不修改 IFEO、不结束系统进程、不修改任务栏搜索框配置 |
| 开机自启方式 | 优先注册计划任务 `rs-launcher`，失败回退 `HKCU\...\Run` | 仅写入/删除当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` |
| 文件索引来源 | 自建 NTFS MFT 索引 | 复用用户已运行的 Everything（通过 `WM_COPYDATA`），未运行时回退至本地快捷方式与开始菜单/桌面扫描 |

该设计减少了系统级副作用和卸载残留风险；代价是在未安装或未运行 Everything 的机器上，搜索范围限于用户固定的快捷方式及开始菜单/桌面目录中的常见启动项，不包含全盘任意文件。

## 6. UI 几何与圆角规范

`src/ui_state.rs` 集中维护逻辑像素常量（默认 `720 × 440`），`src/ui_paint.rs` 按监视器 DPI 缩放绘制，避免硬编码分散数值：

- `WIN_RADIUS = 14`：外框圆角
- `RADIUS_PANEL = 10`：顶部搜索框与二级面板圆角（`SEARCH_RADIUS` 复用此常量）
- `RADIUS_ITEM = 8`：网格选中格、虚线添加格、列表选中行与按钮圆角
- `RADIUS_BADGE = 6`：小徽章与快捷按钮圆角
- `concentric_radius(outer, pad)`：按 `max(outer - pad, 4)` 计算同心内圆角
- 文本垂直居中统一采用 `DT_VCENTER | DT_SINGLELINE`；浅色/深色对比度及状态反馈（加载态、空结果、URL 校验错误、Everything 在线/离线状态）由 `ui_state` 状态字段驱动。
