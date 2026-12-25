# rs-launcher

面向 Windows 的纯 Win32 (`windows-sys` + GDI/GDI+) 桌面启动器与文件搜索工具。不安装后台服务、不修改 Windows Search，运行期数据只写入 `%LOCALAPPDATA%\rs-launcher\`；通过 Everything IPC 获得实时全盘文件检索，Everything 未运行时自动回退到固定快捷方式与开始菜单/桌面应用扫描。程序清单声明 `requireAdministrator`，启动时经 UAC 请求管理员权限（保证全局热键在管理员窗口内生效与置顶显示），安装包同样以管理员权限安装。

## 功能特性

- **零外部 UI 框架**：基于 `windows-sys 0.61.2` + GDI/GDI+ 双缓冲绘制，ClearType 文本渲染；Win11 用 DWM 圆角，旧系统回退 `CreateRoundRectRgn`；单实例互斥体 `Local\rs-launcher-single-instance`，重复启动通过 `WM_SHOW_EXISTING` 唤醒已有窗口；系统托盘与无边框圆角弹窗。
- **两阶段搜索**：每次按键先在 UI 线程同步得出命令模式、计算器、Windows 设置项与本地结果（同时在列表底部提示「正在搜索更多结果…」）；Everything IPC 经 `30 ms` 去抖后交给单一搜索线程（`Mutex<SearchSlot>` + `Condvar` 槽位，连续按键自动合并；已被新击键取代的作业直接跳过、不占 IPC，过期结果按序号丢弃）。全盘结果到达后就地刷新列表并保持当前选中项。输入命令或表达式时因此不会被 IPC 超时拖慢。
- **即时输入模式**：
  - **计算器**：纯 Rust 递归下降解析（`+ - * / %`、括号、小数、一元正负号，无 `eval` 与子进程），合法表达式置顶为一行结果，副标题写明「回车复制计算结果」，回车复制结果到剪贴板（窗口不关闭，底部弹出「已复制计算结果」）；非表达式、除零、溢出静默跳过。
  - **命令模式**：`>` 或 `$` 前缀执行命令，回车经系统外壳运行并隐藏窗口；命令为空时给出「输入命令后回车」提示行并保持窗口。
  - **快捷网络搜索**：`?` / `？` 触发在线搜索——`? 关键词` 走 Google AI（`udm=50`，默认），`?gg` 谷歌、`?bd` 百度、`?gh` GitHub、`?fy` 百度翻译；关键词前缀必须后接空格或直接结尾（`?gh` 单独输入为 GitHub 首页，`?ghost` 这类单词回落到默认 Google AI 而不是被切成 `?gh` + `ost`）。直接输入域名/URL 或 `https://…` 置顶为「打开网址：github.com」。
  - **Windows 设置快捷项**：内置常用 `ms-settings:` 页面清单，支持中文名、英文与拼音关键字。
- **可选 Everything IPC 加速与回退**：检测到 `EVERYTHING_TASKBAR_NOTIFICATION` 窗口时用 `WM_COPYDATA` 查询全盘（`3000 ms` 超时保护、不拉起子进程、32 条 LRU + `15 s` TTL 查询缓存）；未运行时后台自动尝试启动同目录 `everything\Everything.exe`、已提取的内嵌副本或系统安装版本（`-startup`），均不存在则只使用本地结果。
- **分级排序与垃圾路径过滤**：结果严格按 `Shortcut`（固定项，结合使用次数与匹配分）> `InstalledApp`（已安装应用与设置项）> `Everything`（文件/文件夹）排序，匹配分依次为完全匹配 1000、前缀 800、词首 600、子串 400、路径词 250、路径子串 200，叠加溢出安全的 `ln(1+use_count)*18`（上限 120）与 14 天半衰期的 `60/(1+age_days/14)`（上限 60）加权；过滤 `\winsxs\`、`\windowsapps\`、`\windows\recent\`、`\windows\prefetch\`、`\crashdumps\`、`\wer\reportarchive\`、`\$recycle.bin\` 等噪声目录。
- **SQLite 本地持久化**：基于 `rusqlite`（`bundled`）保存在 `%LOCALAPPDATA%\rs-launcher\launcher.db`（WAL 模式，`PRAGMA user_version = 2`），记录快捷方式、使用次数、最近使用时间、网格坐标、设置项与搜索历史（上限 200 条、大小写不敏感去重）。旧版 `%APPDATA%\rs-launcher\` 数据在首次启动时做一次非破坏性拷贝，原文件保留。
- **图标缓存与网址图标**：`icon_cache\` 下磁盘缓存 32 位 BGRA 图标（`IC32`，跳过全透明遮罩的旧缓存以免白框）；内置 Google、百度、百度翻译、GitHub 的 64×64 favicon，其他域名用系统 `curl.exe` 异步取回并按域名缓存。
- **网格自由布局**：拖拽快捷方式到任意空格或与已有项互换位置，坐标以 `grid_col` / `grid_row` 持久化；`+ 添加` 常驻右下角槽位；右键菜单支持更换自定义图标（`.ico`/`.exe`/`.dll`）。
- **完整键盘与鼠标操作**：方向键/Tab/Enter/Esc 导航，输入框支持 `Ctrl+A/C/X/V`、`Ctrl+←/→` 按词移动、`Ctrl+Backspace` 删词、`Delete` 前向删除、`Ctrl+Enter` 在资源管理器中显示目标（仅真实文件目标）；输入法（IME / Unicode 代理对）搜索与候选框跟随光标；`WM_DROPFILES` 拖入文件或文件夹直接添加。
- **搜索体验细节**：
  - 结果行副标题只展示人性化文案：算术行「回车复制计算结果」、命令行「回车运行命令」、设置项「Windows 设置」、网址/搜索行「回车在浏览器中打开」，不再泄露 `calc:` / `cmd:` / `ms-settings:` 内部协议，也不重复显示网址标题。
  - 搜索框占位文案一次列全入口（「搜索应用、文件，输入网址、算式或 > 命令，? 在线搜索」）；有查询时右侧出现 `×` 清除按钮（回到首页网格）。
  - 页脚提示随场景变化：输入 `?` 时显示引擎速查（`? 谷歌AI  ?gg 谷歌  ?bd 百度  ?gh GitHub  ?fy 翻译`），选中算术/命令/设置行时把「↵ 打开」换成对应动作；鼠标悬停在选中行的固定/定位快捷按钮上时显示「点击固定到主面板 / 点击取消固定 / 点击在资源管理器中显示」。
  - 快捷按钮与 `Tab` 动作面板只对真实本地目标生效：算术、命令模式、设置项与网址行不显示无意义的「打开所在位置」等文件操作，`→` 不再误触发动作面板（仅 `Tab`）。
  - 空态更友好：仅空白字符不会进入空白搜索；空查询页显示「输入关键词开始搜索 + 支持算式、> 命令、? 在线搜索」；无匹配时显示「没有找到「关键词」」并提示在搜索框最前面加 `?` 即可在线搜索；在有历史记录时以可点击的「最近搜索」chip 回填查询（最多 4 条）。点击首页空搜索框即可进入该页面浏览最近搜索。
- **主题与自启**：浅色（默认）/ 深色 / 跟随系统（读取 `AppsUseLightTheme`）；调色板按表面区分悬停强度（`hover` / `control_hover` / `row_btn_hover`）与描边强度（`btn_border` / `field_border` / `dashed`），文本对比度满足 WCAG AA（≥ 4.5:1）、图标与滚动条等非文本元素 ≥ 3:1，由单元测试锁定；通过 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 配置当前用户开机自启。
- **自动更新**：检查 GitHub Releases 的 `update.json`，SHA-256 校验后静默下载，安装时以 `/VERYSILENT` 参数无交互升级。

## 界面视图

应用包含 5 个核心 `ViewMode` 状态，窗口尺寸由 `grid_cols × grid_rows` 推导（设置 / 动作面板 / 添加视图不小于 `720×440`），5 个视图共用同一套几何与圆角常量（`WIN_RADIUS = 14`、`RADIUS_PANEL = 10`、`RADIUS_ITEM = 8`、`RADIUS_BADGE = 6`；添加页标签宽 `128`、URL 表单右边距 `32`；字号为逻辑像素，最小 11 号正文、12 号副说明；单行垂直居中文本按 YaHei UI 字体度量自动做亚像素级光学居中修正，图标字形（Segoe MDL2 Assets）不受影响）；按钮/标签页有清晰的默认、悬停、选中（强调色填充）与禁用（浅灰字形 + 常驻描边、不响应点击）四态。

| 视图状态 | 对应界面 | 说明 |
| --- | --- | --- |
| `Grid` | 首页快捷网格 | 顶部圆角搜索框 + 快捷网格（列 4–12，默认 7；可见行随窗口高度）+ `+ 添加` 虚线格 + 右下角设置齿轮；底部提示「↑↓←→ 选择　↵ 打开　Tab 更多操作　拖动排序　右键管理」 |
| `SearchList` | 搜索结果列表 | 图标 + 名称 + 副标题（文件显示路径，虚拟项显示回车动作）列表（可见行按窗口高度动态计算，默认 6 行）；选中行右侧按目标类型显示固定（Pin）与打开所在位置快捷按钮；空态显示提示与最近搜索 chip；页脚提示随选中行/悬停/`?` 模式变化 |
| `ActionPanel` | 动作与预览双栏 | 左侧 8 项操作菜单（打开、打开方式、以管理员身份运行、打开文件所在位置、复制完整文件路径、复制、剪切、属性），右侧大图标与文件元数据预览（名称、类型、位置、大小、修改时间） |
| `AddView(AddTab::Software)` | 添加软件 | 顶部 `< 返回` 与 3 个标签页；网格展示扫描到的已安装应用（扫描中显示「正在扫描已安装软件...」），已添加项带绿色对勾徽章，底部提供 `+ 添加本地软件` 文件选择按钮 |
| `AddView(AddTab::Url)` | 添加网址 | 名称与网址两个输入框、就地格式校验提示（支持 `http://`、`https://` 或裸域名自动补全 `https://`，留空名称默认使用域名）与添加按钮 |
| `AddView(AddTab::Files)` | 添加文件/文件夹 | 「选择文件」与「选择文件夹」原生系统对话框按钮，并提示可直接拖入主界面网格 |
| `Settings` | 设置页 | 9 行卡片：呼出快捷键、界面主题、开机自启动、网格面板尺寸（列/行 `−` `+` 图标步进器，到达上下界时对应按钮禁用）、系统命令二次确认、Everything 搜索加速状态徽章、管理员权限（未提权时提供「以管理员重启」）、软件更新（当前版本与检查/下载/重启安装按钮）、网页搜索引擎（管理自定义搜索源）；键盘焦点框采用 `:focus-visible` 语义，鼠标进入或点击时不显示，仅在键盘导航时高亮当前行 |

> `Esc` 按层级逐级返回（动作面板 / 添加 / 设置 → 搜索或网格），在顶层时隐藏窗口。

## 热键与托盘

- **呼出 / 隐藏**：默认 `Alt + Space`（`RegisterHotKey`）；可在设置中切换为双击 `Ctrl`（`WH_KEYBOARD_LL` 低级键盘钩子，判定间隔 `380 ms`）。
- **系统托盘**：托盘菜单提供 **显示 / 隐藏**、**设置**、**退出** 项；左键点击或全局热键切换弹窗显隐。
- **网格右键菜单**：打开 / 打开文件所在位置 / 更换图标 / 从主面板移除。

## 搜索与线程模型

- 输入变化时 UI 线程立即执行 `search_instant()`：命令模式命中即短路返回（不触发 Everything IPC），否则计算 Windows 设置项、快捷方式与已安装应用排序，并把计算器结果插入首行。
- 非即时模式再经 `TIMER_SEARCH`（`30 ms`）去抖，把查询投递到唯一的搜索线程执行 Everything IPC 与合并排序，结果通过 `WM_SEARCH_DONE` 带回；序号不匹配的旧结果直接丢弃，仍在槽位里等待的过期作业会被工作线程直接跳过。全盘结果到达后由 `UiState::refresh_results()` 就地替换列表并保留选中项（目标仍在列表中则跟随），期间 `search_pending` 驱动「正在搜索…」/「正在搜索更多结果…」提示。
- 开始菜单/桌面应用扫描在启动时后台执行一次（`spawn_apps_scan`），进入「添加软件」页且缓存为空时再触发一次，结果经 `WM_APPS_DONE` 回主线程，全程不阻塞消息循环。

## Everything IPC 说明

- 通过 `FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION", NULL)` 检测 Everything 是否运行。
- 查询时创建临时回复窗口类 `RsLauncherEverythingReplyWindow`（普通隐藏窗口，非 `HWND_MESSAGE`，配 `PeekMessageW` 泵循环收消息），用 `SendMessageTimeoutW`（超时 `3000 ms`，带 `SMTO_ABORTIFHUNG`）发送 `WM_COPYDATA`（`dwData = 2`），从回复缓冲区（回复标记 `0x4C52_0001`）解析路径与目录/磁盘标志（`0x01` 目录、`0x02` 磁盘）。
- 查询词原样发送，不追加 `!` 排除模式：系统垃圾目录已由 `Everything.ini` 的 `exclude_folders` 在索引层排除，结果返回后再由 `ranking::is_junk_path` 兜底过滤；实测给每次 IPC 追加 7 个 `!` 排除会让短查询从 ~0.10 s 恶化到 1.3–2.6 s。
- Everything 未运行、超时或返回异常缓冲区时静默返回空列表，本地快捷方式与已安装应用的搜索和启动不受影响；查询结果按 LRU + TTL 缓存（仅缓存成功结果）。

## 数据目录与文件

运行期数据统一位于 `db::default_data_dir()`，即 `%LOCALAPPDATA%\rs-launcher\`：

| 路径 | 用途 |
| --- | --- |
| `launcher.db`（含 `-wal` / `-shm`） | 快捷方式、设置、搜索历史（schema v2） |
| `icon_cache\` | 磁盘图标缓存（`IC32`，32 位 BGRA） |
| `updates\` | 自动更新下载的 Inno Setup 安装包（先写 `.part` 再原子改名） |
| `update-state.json` | 上次自动检查时间，用于 6 小时节流 |
| `everything\` | 内嵌构建首次启动解压出的 `Everything.exe` 与配置 |

首次启动且新库不存在时，`migrate_legacy_data_dir_if_needed()` 从旧 `%APPDATA%\rs-launcher\` 复制数据库与图标缓存（非破坏性，旧文件保留）。设置键为 `hotkey`、`theme`、`autostart`、`max_results`（默认 50）、`grid_cols`、`grid_rows`。

## 自动更新

- 清单地址 `https://github.com/ID-VerNe/rs-launcher/releases/latest/download/update.json`，由系统 `curl.exe` 取回（`--max-time 12`），解析 `version` / `html_url` / `notes` / `installer{name,url,sha256}`；安装包文件名经 `sanitize_asset_name` 过滤路径穿越且必须为 `.exe`，下载地址必须为 `https://`。
- 启动后延迟 5 秒静默检查一次，按 `AUTO_CHECK_INTERVAL_SECS`（6 小时）节流；发现新版本仅提示「可在设置中更新」，下载与安装需用户在设置页点击触发。
- 版本号支持三段式（`0.1.0`）与时间戳标签（`2026.1224.102500`）比较；当前版本来自编译期 `option_env!("RS_LAUNCHER_RELEASE_VERSION")`，未设置时回退 `CARGO_PKG_VERSION`（CI 构建时注入时间戳版本）。
- 下载完成后按清单 `sha256` 校验（不符即删除），状态机 `UpdateStatus`（Idle / Checking / UpToDate / Available / Downloading / Ready / Failed）经 `WM_UPDATE_STATUS` 回主线程；点击「重启安装」以 `/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH` 启动安装包。

## 打包与发布

两种打包方式均随包附带 voidtools Everything 的 `License.txt` 版权声明：

1. **便携分包（默认推荐，`launcher.exe` 不含 Everything，本机 release 构建产物约 2.5 MB）**
   - `scripts\fetch-everything.ps1` 拉取官方 `Everything-1.4.1.1032.x64.zip` 到 `vendor\everything\`。
   - `scripts\package.ps1` 生成 `dist\rs-launcher-portable.zip`（含 `launcher.exe` 与 `everything\{Everything.exe, License.txt, Everything.ini}`），并在检测到 Inno Setup 6 时调用 `installer\rs-launcher.iss` 编译 `dist\rs-launcher-setup-<版本>.exe`（默认 `0.1.0`，可用 `/DAppVersion=` 覆盖）。脚本支持 `-SkipBuild` 跳过 `cargo build`。
   - 安装器 `PrivilegesRequired=admin`，`CloseApplications=yes`，安装前 `taskkill /F /IM launcher.exe` 结束运行实例以释放单实例互斥与文件锁，并默认写入 `HKCU\...\Run` 自启项（卸载时 `uninsdeletevalue`）。
2. **单文件内嵌构建（可选 Cargo feature）**
   - `scripts\package.ps1 -EmbedEverything`（等价 `cargo build --release --features embed-everything`）产出 `dist\rs-launcher-embedded.zip`。
   - `Everything.exe` 编译进 `launcher.exe`，首次启动解压到 `%LOCALAPPDATA%\rs-launcher\everything\` 并静默启动。

**CI 发布**（`.github\workflows\release.yml`，push 到 `master` / `main` 或手动触发）：计算 UTC+8 时间戳版本（形如 `2026.1224.102500`，重名自动递增）→ `cargo test` + `cargo clippy` → 拉取 Everything → `scripts\package.ps1`（版本号经 `RS_LAUNCHER_RELEASE_VERSION` 注入）→ 复制 `dist\rs-launcher-<版本>-portable-x64.zip` → 安装 Inno Setup 并编译安装包 → `scripts\generate_update_manifest.py` 生成 `SHA256SUMS` 与 `update.json`（设置 `UPDATE_SIGNING_KEY` 时附加签名）→ 以 `v<版本>` 标签发布 Release，附带安装包、便携包、`SHA256SUMS`、`update.json` 与自动生成的变更记录。

## 构建、运行与测试

环境要求：Windows、Rust 工具链（`edition = 2024`）。

```powershell
# 运行全部单元测试
cargo test --all-targets

# 按模块运行测试
cargo test --lib db
cargo test --lib search
cargo test --lib updater
cargo test --lib win_shell
cargo test --lib ui_state
cargo test --lib theme

# 静态检查与内嵌构建校验
cargo clippy --all-targets
cargo check --features embed-everything

# 开发构建与运行
cargo build
cargo run

# Release 构建（lto = true, codegen-units = 1, strip = true）
cargo build --release
```

生成的可执行文件位于 `target\release\launcher.exe`。图标与资源（`app.ico`、UAC 清单）由 `build.rs` + `app.rc` 经 `embed-resource` 嵌入。

## 项目结构

```text
d:\projects\launcher
├── Cargo.toml            # 依赖（windows-sys 0.61.2, rusqlite bundled, sha2）与 release 优化
├── app.manifest          # requireAdministrator + PerMonitorV2 DPI 清单
├── app.rc / build.rs     # 图标与清单嵌入
├── assets\favicons\      # 内置搜索引擎 favicon (PNG)
├── docs\
│   ├── architecture.md   # 模块划分、消息流、IPC 协议、SQLite Schema、UI 几何规范
│   └── backlog.md        # 已完成迭代记录与候选调优项
├── installer\rs-launcher.iss  # Inno Setup 安装脚本
├── scripts\
│   ├── fetch-everything.ps1        # 下载 Everything 到 vendor\everything\
│   ├── package.ps1                 # 打包便携包 / 内嵌包 / 调用 ISCC
│   └── generate_update_manifest.py # 生成 update.json 与 SHA256SUMS
└── src\
    ├── lib.rs              # 库入口，导出各模块（ui_paint 为 #[cfg(windows)]）
    ├── main.rs             # Win32 窗口、消息循环、热键、图标线程、托盘挂载
    ├── model.rs            # 共享数据结构、枚举、网格常量、normalize_target_key
    ├── db.rs               # SQLite 持久化、schema v2 迁移、CRUD、设置与历史、数据目录
    ├── everything_mgr.rs   # Everything 发现、默认 INI 初始化、内嵌解压与静默启动
    ├── icon_cache.rs       # 磁盘图标缓存（IC32）
    ├── favicon.rs          # GDI+ favicon 解码、内置图标与异步抓取
    ├── theme.rs            # Light / Dark / System 调色板
    ├── app\                # 应用状态与命令分发：commands.rs、hotkey.rs、tray_menu.rs、win_util.rs
    ├── search\             # mod.rs 聚合、everything_ipc.rs、scanner.rs、ranking.rs、web.rs、
    │                       # calc.rs、run_cmd.rs、win_settings.rs
    ├── ui_state\           # 无头状态机：types.rs、layout.rs、grid.rs、input.rs、text_edit.rs、presentation.rs
    ├── ui_paint\           # GDI/GDI+ 双缓冲绘制：primitives.rs + views\{grid,search_list,action_panel,add_view,settings}.rs
    ├── updater\            # GitHub Releases 更新：feed.rs、download.rs、state.rs、types.rs
    └── win_shell\          # shell.rs、format.rs、clipboard.rs、autostart.rs
```

## 后续计划

`docs/backlog.md` 中第 1–9 条迭代（计算器即时结果行、Windows 设置快捷项、运行/命令模式、自定义图标选择器、网格拖拽重排、排序权重调优、自动更新器、数据目录迁移、安装器改进）均已落地。当前代码中可指认、尚未开工的调优项：

1. `update.json` 缺 `sha256` 时安装包不经校验落盘，可改为必填或在 UI 明示未校验。
2. 更新链路硬依赖系统自带的 `curl.exe`，旧系统或缺失时更新静默失败。
3. `feed.rs` 的手写 JSON 解析只覆盖有限转义与扁平结构，清单结构扩展时需同步维护。

更多实现细节见 [docs/architecture.md](docs/architecture.md)，工程约束与校验命令见 [AGENTS.md](AGENTS.md)。