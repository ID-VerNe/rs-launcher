# rs-launcher

面向 Windows 的纯 Win32 (`windows-sys` + GDI/GDI+) 桌面启动器与文件搜索工具。不安装后台服务、不修改 Windows Search，运行期数据只写入 `%LOCALAPPDATA%\rs-launcher\`；通过 Everything 1.5 IPC（配 `IbEverythingExt` 拼音插件）获得实时全盘文件检索，Everything 未运行时自动回退到固定快捷方式、开始菜单/桌面应用及 Windows Shell `AppsFolder` UWP/MSIX 应用扫描。程序清单声明 `requireAdministrator`，启动时经 UAC 请求管理员权限（保证全局热键在管理员窗口内生效与置顶显示），安装包同样以管理员权限安装。

## 功能特性

- **零外部 UI 框架**：基于 `windows-sys 0.61.2` + GDI/GDI+ 双缓冲绘制，ClearType 文本渲染；Win11 用 DWM 圆角，旧系统回退 `CreateRoundRectRgn`；单实例互斥体 `Local\rs-launcher-single-instance`，重复启动通过 `WM_SHOW_EXISTING` 唤醒已有窗口；系统托盘与无边框圆角弹窗。
- **两阶段搜索**：每次按键先在 UI 线程同步得出已打开窗口、网页搜索、命令模式、计算器、系统命令、Windows 设置项与本地结果（同时在列表底部提示「正在搜索更多结果…」）；Everything IPC 经 `30 ms` 去抖后交给单一搜索线程（`Mutex<SearchSlot>` + `Condvar` 槽位，连续按键自动合并；已被新击键取代的作业直接跳过、不占 IPC，过期结果按序号丢弃）。全盘结果到达后就地刷新列表并保持当前选中项。输入窗口切换、命令、网页搜索或表达式时因此不会被 IPC 超时拖慢。
- **即时输入模式**：
  - **已打开窗口切换（`<` / `＜`）**：弹窗显示时在内存捕获当前可见、未隐藏（非 DWM cloaked）的顶层桌面窗口快照，日常搜索直接按标题与进程名命中；输入 `<` 或 `＜` 可仅筛选已打开窗口（纯内存即时返回，不触发 Everything IPC）；选中窗口按 `Enter` 激活切换，点击行右侧关闭按钮可发送 `WM_CLOSE` 优雅关闭窗口。
  - **计算器**：纯 Rust 递归下降解析（`+ - * / %`、括号、小数、一元正负号，嵌套深度上限 64，无 `eval` 与子进程），合法表达式置顶为一行结果，副标题写明「回车复制计算结果」，回车复制结果到剪贴板（窗口不关闭，底部弹出「已复制计算结果」）；非表达式、除零、溢出静默跳过。
  - **命令模式**：`>` 或 `$` 前缀执行命令，回车经所选终端运行并隐藏窗口（仅允许实时命令模式触发）；可在设置页选择终端类型（`CMD` 默认 / `PowerShell` / `Windows Terminal`，`wt.exe` 启动失败时自动回退 `cmd.exe`）与「命令执行后保持窗口」（默认开启，`cmd /k` 或 `powershell -NoExit`）；命令为空时给出「输入命令后回车」提示行并保持窗口。
  - **快捷网络搜索（可自定义）**：`?` / `？` 触发在线搜索——内置 5 个默认引擎：`? 关键词` 走 Google AI（`udm=50`，默认），`?gg` 谷歌、`?bd` 百度、`?gh` GitHub、`?fy` 百度翻译；关键词前缀必须后接空格或直接结尾（`?gh` 单独输入为 GitHub 首页，`?ghost` 这类单词回落到默认引擎而不是被切成 `?gh` + `ost`）。引擎列表存储在 SQLite `web_engines` 表中，可在设置页直接点击按钮循环切换默认引擎，或进入「网页搜索引擎」子视图增删改、启停、设为默认、调整顺序与恢复默认。直接输入域名/URL 或 `https://…` 置顶为「打开网址：github.com」。
  - **内置系统命令**：支持锁屏、睡眠、休眠、重启、关机、注销、打开回收站、清空回收站（`sys:` 虚拟目标），支持中英文与拼音关键词匹配；对破坏性命令（重启/关机/注销/清空回收站）默认启用列表内二次确认（再次按 `Enter` 确认，`Esc` 取消，可在设置页开关）。
  - **Windows 设置快捷项**：内置常用 `ms-settings:` 页面清单，支持中文名、英文与拼音关键字。
- **可配置应用索引源（含 UWP / MSIX 与 `PATH`）**：启动时后台按「应用索引源」配置扫描已启用的内置源（开始菜单、桌面、Windows Shell `FOLDERID_AppsFolder` UWP/MSIX 应用，默认开启；跳过目录重解析点/联接）、用户添加的自定义文件夹（递归 5 层）以及可选的 `PATH` 环境变量顶层可执行文件（默认关闭，仅深度 0 不递归子目录），按目标与显示名称去重。可在设置 →「应用索引源」随时开关源、增删自定义文件夹或手动立即重扫。
- **可选 Everything 1.5 IPC 加速、自动重连与提权路径安全**：检测到 `EVERYTHING_TASKBAR_NOTIFICATION` 窗口时用 `WM_COPYDATA` 查询全盘（`3000 ms` 超时保护、不拉起子进程、32 条 LRU + `15 s` TTL 查询缓存）；未运行时后台自动尝试启动随包或系统安装版本（`-startup -db %LOCALAPPDATA%\rs-launcher\everything\Everything.db`），均不存在则只使用本地结果。内置后台存活探测（2 秒节流，自动感知 Everything 离线/恢复重连）与设置页引导操作（未找到时可手动选择本地 `Everything.exe`，启动失败时展示中文原因并支持一键重试）。管理员提权运行时强制校验目标目录归属与 DACL（`is_dir_admin_protected` 仅允许 `Administrators`/`SYSTEM`/`TrustedInstaller` 拥有且非特权主体无写权限的目录，自动排除 `%LOCALAPPDATA%`/`%APPDATA%`/`%USERPROFILE%`/`%TEMP%` 等用户可写目录，防止提权劫持）。
- **拼音、首字母缩写、模糊子序列与分级排序**：
  - 结果严格按 `Shortcut`（固定项，结合使用次数与匹配分）> `OpenWindow`（已打开窗口）> `InstalledApp`（已安装应用、系统命令与设置项）> `Everything`（文件/文件夹）排序。
  - 匹配分覆盖：名称完全匹配 1000、前缀 800、词首 600、子串 400、路径词 250、路径子串 200；中文原生全拼/首字母匹配（`pinyin` crate：完全 950、前缀 780、子串 580）；ASCII 首字母缩写索引（支持驼峰与分隔符，完全 550、前缀 480）；ASCII 模糊子序列匹配（长度 ≥ 3，评分 260–380）；叠加溢出安全的 `ln(1+use_count)*18`（上限 120）与 14 天半衰期的 `60/(1+age_days/14)`（上限 60）加权。
  - 过滤 25 类单段与 6 类双段系统/开发缓存噪声目录（`\winsxs\`、`\windowsapps\`、`\windows\recent\`、`\windows\prefetch\`、`\crashdumps\`、`\wer\reportarchive\`、`\$recycle.bin\`、`node_modules`、`.pnpm`、`.venv`、`.cargo`、`\target\debug\`、`\target\release\`、`.git`、`.cache` 等），并与 `Everything.ini` 的 `exclude_folders` 保持同步。
- **SQLite 本地持久化**：基于 `rusqlite`（`bundled`）保存在 `%LOCALAPPDATA%\rs-launcher\launcher.db`（WAL 模式，`PRAGMA busy_timeout = 3000`，`PRAGMA user_version = 4`），记录快捷方式、使用次数、最近使用时间、网格坐标、设置项、搜索历史（上限 200 条、大小写不敏感去重）、网页搜索引擎与自定义应用索引源（`app_scan_sources`）。旧版 `%APPDATA%\rs-launcher\` 数据在首次启动时做一次非破坏性拷贝，原文件保留；若磁盘库打开失败则回退内存库并在界面显示临时存储警告，数据库错误统一映射为中文提示。
- **并发图标池、磁盘缓存与网址图标**：`src/icon_pool.rs` 将图标提取隔离为 4 个本地 COM STA 工作线程与 2 个 HTTP favicon 工作线程，支持按视图代号取消过期任务；`icon_cache\` 下磁盘缓存 32 位 BGRA 图标（`IC32`，跳过全透明遮罩的旧缓存以免白框）；内置 Google、百度、百度翻译、GitHub 的 64×64 favicon，其他域名用系统 `curl.exe` 异步取回并按域名缓存。
- **网格自由布局与快捷方式管理**：拖拽快捷方式（或用 `Ctrl+↑↓←→` 键盘移动）到任意空格或与已有项互换位置，坐标以 `grid_col` / `grid_row` 持久化；`+ 添加` 常驻右下角槽位；右键菜单（或 `Shift+F10` / `Menu` 键）支持编辑名称/目标、更换自定义图标（`.ico`/`.exe`/`.dll`）或移除；URL 与 UWP 快捷方式自动隐藏无意义的「打开文件所在位置」与文件动作面板。
- **完整键盘、焦点管理与无障碍操作**：
  - 方向键/Tab/Enter/Esc 全视图导航；`F6` / `Shift+F6` 在当前视图内循环切换焦点区域（`FocusRegion`：主内容区、页脚「新版本」chip/设置齿轮、列表固定按钮/最近搜索 chip、子视图顶部/底部操作栏），`Ctrl+,` 直接打开设置页，全视图统一采用 `:focus-visible` 焦点环语义（仅键盘导航时显示强调色描边，鼠标点击不残留焦点框）。
  - 输入框支持 `Ctrl+A/C/X/V`、`Ctrl+←/→` 按词移动、`Ctrl+Backspace` 删词、`Delete` 前向删除；输入法（IME / Unicode 代理对）搜索与候选框跟随光标；`WM_DROPFILES` 拖入文件或文件夹直接添加。
  - **搜索列表快捷热键与右键菜单**：`Alt+1..9` 直接快速启动当前可见范围内的第 1–9 项（非选中行右侧展示 `Alt+N` 徽标，不可见行不会误触发）；`Ctrl+P` 固定/取消固定选中项，`Tab` 或 `Shift+Enter` 打开动作面板，`Ctrl+Enter` 在资源管理器中显示，`Ctrl+Shift+Enter` 以管理员身份运行，`Ctrl+Shift+C` 复制完整路径（均按目标类型自动门控）；右键点击真实文件/应用行可直接打开动作面板。
- **搜索体验细节**：
  - 结果行副标题只展示人性化文案：算术行「回车复制计算结果」、命令行「回车运行命令」、系统命令展示中文动作描述（待确认时切换为「再次按 Enter 确认… · Esc 取消」）、已打开窗口「`<进程名>` · 已打开窗口」、设置项「Windows 设置」、UWP 应用「Windows 应用」、网址/搜索行「回车在浏览器中打开」，不再泄露 `calc:` / `cmd:` / `ms-settings:` / `sys:` / `win:` / `shell:AppsFolder\` 等内部协议。
  - 搜索框占位文案一次列全入口（「搜索应用、文件，输入网址、算式或 > 命令，? 在线搜索」）；有查询时右侧出现 `×` 清除按钮（回到首页网格）。
  - 页脚提示随场景与窗口宽度自适应：窄网格（如 `4×2`）自动按优先级裁剪尾部提示避免截断；输入 `?` 时动态展示已启用的搜索引擎速查；选中算术/命令/窗口/设置/系统命令行时切换对应动作文案；鼠标悬停在选中行的固定/定位/关闭窗口快捷按钮上时显示操作说明。
  - 快捷按钮与 `Tab` 动作面板只对真实本地目标生效：虚拟项、网址与 UWP 行不显示无意义的「打开所在位置」等文件操作（已打开窗口行改为显示关闭窗口按钮），`→` 不误触发动作面板。
  - 空态更友好：仅空白字符不会进入空白搜索；空查询页显示「输入关键词开始搜索 + 支持算式、> 命令、? 在线搜索」；无匹配时显示「没有找到「关键词」」并提示在搜索框最前面加 `?` 即可在线搜索（`<` 窗口模式提示检查标题/进程名或删去 `<`）；有历史记录时以可点击的「最近搜索」chip 回填查询（最多 4 条，窄窗口自动收缩排版）。点击首页空搜索框即可进入该页面浏览最近搜索。
- **主题、高对比度与自启**：浅色（默认）/ 深色 / 跟随系统（读取 `AppsUseLightTheme`），并在系统开启 Windows 高对比度（`SPI_GETHIGHCONTRAST` / `HCF_HIGHCONTRASTON`）时自动接管为实时系统配色（监听 `WM_THEMECHANGED` / `WM_SYSCOLORCHANGE` / `WM_SETTINGCHANGE`）；调色板按表面区分悬停强度（`hover` / `control_hover` / `row_btn_hover`）与描边强度（`btn_border` / `field_border` / `dashed` / `grid_sel_border`），满足 WCAG 2.2 AA（正文 SC 1.4.3 ≥ 4.5:1，边框/图标/滚动条/选中边界等非文本元素 SC 1.4.11 ≥ 3.0:1），由单元测试锁定；通过计划任务 `rs-launcher` 配置当前用户开机自启（登录时触发、`RunLevel=HighestAvailable`；`launcher.exe` 声明 `requireAdministrator`，无法从 `HKCU\...\Run` 在登录时启动）。
- **自动更新**：检查 GitHub Releases 的 `update.json`，强制校验 64 位 SHA-256 与 GitHub 官方域名白名单后静默下载，支持配置公钥后启用 Ed25519 签名验证；检测到可用更新时在网格页脚显示常驻「新版本」chip 入口，安装时以 `/VERYSILENT` 参数无交互升级。

## 界面视图

应用包含 8 个 `ViewMode` 状态，窗口尺寸由 `grid_cols × grid_rows` 推导（二级视图不小于 `720×440`），各视图共用同一套几何与圆角常量（`WIN_RADIUS = 14`、`RADIUS_PANEL = 10`、`RADIUS_ITEM = 8`、`RADIUS_BADGE = 6`；添加页标签宽 `128`、URL 表单右边距 `32`；字号为逻辑像素，最小 11 号正文、12 号副说明；单行垂直居中文本按 YaHei UI 字体度量自动做亚像素级光学居中修正，图标字形（Segoe MDL2 Assets）不受影响）；按钮/标签页有清晰的默认、悬停、选中（强调色填充）与禁用（浅灰字形 + 常驻描边、不响应点击）四态。

| 视图状态 | 对应界面 | 说明 |
| --- | --- | --- |
| `Grid` | 首页快捷网格 | 顶部圆角搜索框 + 快捷网格（列 4–12，默认 7；行 2–8，默认 4）+ `+ 添加` 虚线格 + 右下角设置齿轮（有待安装更新时左侧显示「新版本」chip，临时存储模式显示警告徽标）；支持拖拽与 `Ctrl+↑↓←→` 键盘重排、`Shift+F10`/`Menu` 打开右键菜单、`Ctrl+,` 打开设置、`F6` 切焦点区；底部提示随窗口宽度自适应 |
| `SearchList` | 搜索结果列表 | 图标 + 名称 + 副标题列表（可见行按窗口高度动态计算，默认 6 行）；选中行右侧按目标类型显示固定（Pin）与打开所在位置（或已打开窗口的关闭窗口）快捷按钮，非选中可见行 1–9 显示 `Alt+N` 提示；支持 `Alt+1..9`、`Ctrl+P` 固定、`Tab`/`Shift+Enter`、`Ctrl+Enter`、`Ctrl+Shift+Enter`、`Ctrl+Shift+C`、`Ctrl+,` 打开设置、`F6` 切焦点区与右键打开动作面板 |
| `ActionPanel` | 动作与预览双栏 | 左侧 8 项操作菜单（打开、打开方式、以管理员身份运行、打开文件所在位置、复制完整文件路径、复制、剪切、属性），右侧大图标与文件元数据预览（名称、类型、位置、大小、修改时间） |
| `AddView(AddTab::Software)` | 添加软件 | 顶部 `< 返回`、3 个标签页与内联筛选输入框；网格展示扫描到的已安装应用（含 UWP/MSIX、自定义文件夹与可选 `PATH`，扫描中显示「正在扫描已安装软件...」），已添加项带绿色对勾徽章，支持键盘方向键与回车固定/移除，底部提供 `+ 添加本地软件` 文件选择按钮 |
| `AddView(AddTab::Url)` | 添加网址 | 名称与网址两个输入框、就地格式校验提示（支持 `http://`、`https://` 或裸域名自动补全 `https://`，留空名称默认使用域名）与添加按钮 |
| `AddView(AddTab::Files)` | 添加文件/文件夹 | 「选择文件」与「选择文件夹」原生系统对话框按钮，并提示可直接拖入主界面网格 |
| `Settings` | 设置页 | 12 行可滚动卡片：呼出快捷键（预设 + 自定义组合键录制）、界面主题、开机自启动、网格面板尺寸（列/行 `−` `+` 图标步进器，到边界自动禁用）、系统命令二次确认、Everything 搜索加速（状态徽章/选择程序/重新启动）、管理员权限（未提权时提供「以管理员重启」）、软件更新（当前版本与检查/下载/重启安装按钮）、网页搜索引擎（快速切换默认引擎 + 进入管理）、命令模式终端（CMD / PowerShell / Windows Terminal）、命令执行后保持窗口开关、应用索引源（进入管理）；键盘焦点框采用 `:focus-visible` 语义，鼠标点击仅锚定行号不显示焦点框 |
| `EditShortcut` | 编辑快捷方式 | 从首页网格右键「编辑」进入，修改已有快捷方式的名称与目标（URL/路径就地校验），`Tab` 切换字段、`Enter` 保存、`Esc` 取消 |
| `WebEngines` | 网页搜索引擎管理 | 管理 SQLite `web_engines` 列表：添加/编辑引擎表单（名称、关键词、含 `{q}` 的搜索 URL 模板、首页 URL）、启用/停用、设为默认、上下排序、删除与恢复默认；删除与恢复默认带二次确认，支持完整快捷键（`Ctrl+N` 添加、`Enter` 编辑、`Space` 启停、`Ctrl+D` 默认、`Ctrl+↑↓` 排序、`Del` 删除、`Ctrl+R` 重置、`F6` 切焦点区）及中文错误提示 |
| `AppSources` | 应用索引源管理 | 管理 4 个内置源开关（开始菜单、桌面快捷方式、Windows 应用 UWP、PATH 环境变量深度 0）与 SQLite `app_scan_sources` 自定义文件夹列表；支持头部「立即扫描」与「+ 添加文件夹」按钮及完整快捷键（`Space`/`Enter` 启停、`Ctrl+N` 添加文件夹、`Del` 删除自定义源、`Ctrl+R` 立即扫描、`F6` 切焦点区） |

> `Esc` 按层级逐级返回（动作面板 / 添加 / 编辑 / 设置 / 搜索引擎 / 应用索引源 → 上一级或网格；二次确认态优先取消确认），在顶层时隐藏窗口。

## 热键与托盘

- **呼出 / 隐藏**：默认 `Alt + Space`（`RegisterHotKey`）；可在设置页切换为双击 `Ctrl`（`WH_KEYBOARD_LL` 低级键盘钩子，判定间隔 `380 ms`），或点击「自定义」直接录制任意带修饰键的全局组合键（`Ctrl`/`Alt`/`Shift`/`Win` + 主键，持久化为 `custom:<mods>+<key>`；录制中按 `Esc` 取消）。
- **系统托盘**：托盘菜单提供 **显示 / 隐藏**、**设置**、**退出** 项；左键点击或全局热键切换弹窗显隐。
- **上下文菜单**：
  - **网格右键菜单**：打开 / 打开文件所在位置（仅真实文件系统快捷方式显示）/ 编辑 / 更换图标 / 从主面板移除；支持键盘 `Shift+F10` 或 `Menu` 键呼出。
  - **搜索列表右键**：对真实本地文件/应用结果直接打开双栏动作面板（`ActionPanel`）。

## 搜索与线程模型

- 每次显示窗口时捕获可见顶层桌面窗口快照（`win_shell::enumerate_open_windows`），保证按键搜索全程纯内存、不反复调用 `EnumWindows`。
- 输入变化时 UI 线程立即执行 `search_instant()`：`<`/`＜` 窗口切换、`?`/`？` 网页搜索与 `>`/`$` 命令模式命中即短路返回（不触发 Everything IPC），否则计算系统命令、Windows 设置项、快捷方式、已打开窗口与已安装应用排序，并将直达 URL 与计算器结果置顶。
- 非即时模式再经 `TIMER_SEARCH`（`30 ms`）去抖，把查询投递到唯一的搜索线程执行 Everything IPC 与合并排序，结果通过 `WM_SEARCH_DONE` 带回；序号不匹配的旧结果直接丢弃，仍在槽位里等待的过期作业会被工作线程直接跳过。全盘结果到达后由 `UiState::refresh_results()` 就地替换列表并保留选中项，期间 `search_pending` 驱动「正在搜索…」/「正在搜索更多结果…」提示。
- 应用索引源扫描（开始菜单、桌面、自定义文件夹、UWP `AppsFolder` 及可选深度 0 `PATH`）在启动时后台执行一次（`spawn_apps_scan`），进入「添加软件」页且缓存为空或在「应用索引源」修改配置/点击「立即扫描」时触发重扫，结果经 `WM_APPS_DONE` 回主线程，全程不阻塞消息循环。
- 图标提取由常驻 `IconWorkerPool`（4 个本地 COM STA 线程 + 2 个 HTTP favicon 线程）异步完成，切换视图或查询变化时按 `view_gen` 剪枝取消不可见图标任务。

## Everything IPC 说明

- 通过 `FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION", NULL)` 检测 Everything 是否运行。随包发行的 Everything 1.5 带 `No_Alpha_Instance` 标记与 `alpha_instance=0` 配置，保持 IPC 窗口类名不变。
- 查询时创建临时回复窗口类 `RsLauncherEverythingReplyWindow`（普通隐藏窗口，非 `HWND_MESSAGE`，配 `PeekMessageW` 泵循环收消息），用 `SendMessageTimeoutW`（超时 `3000 ms`，带 `SMTO_ABORTIFHUNG`）发送 `WM_COPYDATA`（`dwData = 2`），从回复缓冲区（回复标记 `0x4C52_0001`）解析路径与目录/磁盘标志（`0x01` 目录、`0x02` 磁盘）。
- 查询词原样发送，不追加 `!` 排除模式：系统与开发缓存垃圾目录已由 `Everything.ini` 的 `exclude_folders` 在索引层排除，结果返回后再由 `ranking::is_junk_path` 兜底过滤；实测给每次 IPC 追加 `!` 排除会让短查询从 ~0.10 s 恶化到 1.3–2.6 s。
- Everything 未运行、超时或返回异常缓冲区时静默返回空列表，本地快捷方式与已安装应用的搜索和启动不受影响；查询结果按 LRU + TTL 缓存（仅缓存成功结果）。

## 数据目录与文件

运行期数据统一位于 `db::default_data_dir()`，即 `%LOCALAPPDATA%\rs-launcher\`：

| 路径 | 用途 |
| --- | --- |
| `launcher.db`（含 `-wal` / `-shm`） | 快捷方式、设置、搜索历史、网页搜索引擎、自定义应用索引源（schema v4） |
| `icon_cache\` | 磁盘图标缓存（`IC32`，32 位 BGRA） |
| `updates\` | 自动更新下载的 Inno Setup 安装包（先写 `.part` 再原子改名） |
| `update-state.json` | 上次自动检查时间，用于 6 小时节流 |
| `everything\` | 持久化的 `Everything.db` 索引（由 `-db` 指定，升级重装不丢索引），以及非提权模式下内嵌构建提取的 `Everything.exe` 与配置 |

首次启动且新库不存在时，`migrate_legacy_data_dir_if_needed()` 从旧 `%APPDATA%\rs-launcher\` 复制数据库与图标缓存（非破坏性，旧文件保留）。设置键为 `hotkey`、`theme`、`autostart`、`confirm_sys_commands`（默认 `true`）、`max_results`（默认 50）、`grid_cols`、`grid_rows`、`everything_path`、`command_shell`（默认 `cmd`）、`keep_cmd_shell_open`（默认 `true`）、`scan_start_menu`（默认 `true`）、`scan_desktop`（默认 `true`）、`scan_uwp_apps`（默认 `true`）、`scan_path_env`（默认 `false`）。

## 自动更新

- 清单地址 `https://github.com/ID-VerNe/rs-launcher/releases/latest/download/update.json`，经 `%SystemRoot%\System32\curl.exe`（`CREATE_NO_WINDOW`、`--proto =https --proto-redir =https --`、`--max-time 12`）拉取，解析 `version` / `html_url` / `notes` / `installer{name,url,sha256}`；安装包文件名经 `sanitize_asset_name` 过滤路径穿越且必须为 `.exe`，下载地址必须通过官方 GitHub 域名白名单校验（`is_allowed_release_url`）。
- 启动后延迟 5 秒静默检查一次，按 `AUTO_CHECK_INTERVAL_SECS`（6 小时）节流；发现新版本时弹出 Toast 提示并在网格页脚常驻「新版本」chip，下载与安装由用户在设置页点击触发。
- 版本号支持三段式（`0.1.0`）与时间戳标签（`2026.1224.102500`）比较；当前版本来自编译期 `option_env!("RS_LAUNCHER_RELEASE_VERSION")`，未设置时回退 `CARGO_PKG_VERSION`（CI 构建时注入时间戳版本）。
- 清单必须提供有效的 64 位十六进制 `installer.sha256`（缺失或校验不符均拒绝并删除临时文件）；`src/updater/verify.rs` 已内置零额外依赖的纯 Rust Ed25519 签名验证（在配置 `RELEASE_SIGNING_PUBLIC_KEY` 后生效）。状态机 `UpdateStatus`（Idle / Checking / UpToDate / Available / Downloading / Ready / Failed）经 `WM_UPDATE_STATUS` 回主线程；点击「重启安装」以 `/VERYSILENT /SUPPRESSMSGBOXES /CLOSEAPPLICATIONS /NORESTART /SP- /AUTORELAUNCH` 启动安装包。

## 打包与发布

两种打包方式均随包附带 voidtools Everything 的 `License.txt` 版权声明：

1. **便携分包（默认推荐，`launcher.exe` 不含 Everything）**
   - `scripts\fetch-everything.ps1` 拉取并校验 SHA-256 的 `Everything.v1.5.0.1416b_IbEverythingExt_v0.11.0.zip` 到 `vendor\everything\`，整理 `Everything.exe`、`No_Alpha_Instance`、`Everything.lng`、`WindowsCodecs.dll`、`Plugins\IbEverythingExt.dll` 与预配置好的 `Plugins\IbEverythingExt\config.yaml`（开启拼音与部分匹配，关闭资源管理器注入和自动更新弹窗）。
   - `scripts\package.ps1` 生成 `dist\rs-launcher-portable.zip` 与 `dist\rs-launcher-portable\`（含 `launcher.exe` 及 `everything\` 下的核心文件、插件、`Everything.ini` 与 `Plugins.ini`），并在检测到 Inno Setup 6 时调用 `installer\rs-launcher.iss` 编译 `dist\rs-launcher-setup-<版本>.exe`（默认 `0.1.0`，可用 `/DAppVersion=` 覆盖）。脚本支持 `-SkipBuild` 跳过 `cargo build`。
   - 安装器默认安装至管理员保护的 `{autopf}\rs-launcher`（`Program Files\rs-launcher`，`PrivilegesRequired=admin`、`CloseApplications=yes`、`RestartApplications=no`），升级/静默更新时自动将旧版 `%LOCALAPPDATA%\Programs\rs-launcher` 迁移至 `Program Files` 并在安装完成后清理旧目录二进制（不触碰 `%LOCALAPPDATA%\rs-launcher` 用户数据）。安装前在 `PrepareToInstall` 中结束运行中的 `launcher.exe`，并通过 64 位 `sysnative` PowerShell（经环境变量传递目标路径防注入）向同路径/旧路径的 `Everything.exe` 发送 `CloseMainWindow()` 并轮询最多 5 秒后强制结束（不以管理员身份执行未校验的旧二进制，避免误杀用户独立安装的 Everything 且让 `Everything.db` 安全落盘），安装结束时由 `launcher.exe --register-autostart` 注册登录触发的计划任务 `rs-launcher`（最高权限、电池不受限；同时清理旧版 `HKCU\...\Run` 值，卸载时由 `schtasks /Delete` 删除任务）。
2. **单文件内嵌构建（可选 Cargo feature）**
   - `scripts\package.ps1 -EmbedEverything`（等价 `cargo build --release --features embed-everything`）产出 `dist\rs-launcher-embedded.zip`。
   - `Everything.exe` 编译进 `launcher.exe`，非提权模式下首次启动解压到 `%LOCALAPPDATA%\rs-launcher\everything\` 并静默启动（管理员提权模式下禁止向用户可写目录释放，以遵循 ACL 安全策略）。

**CI 检查与发布**：
- **CI（`.github/workflows/ci.yml`，PR 与 push 到 `master` / `main`）**：在 `windows-latest` 上运行 `check` 任务（`cargo fmt --all -- --check`、`cargo test --all-targets --locked`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo check --all-targets --features embed-everything --locked`）和 `coverage` 任务（`cargo llvm-cov --all-targets --locked` 并上传 `lcov.info`）。
- **Release（`.github/workflows/release.yml`，push 到 `master` / `main` 或手动触发）**：计算 UTC+8 时间戳版本（形如 `2026.1224.102500`，重名自动递增）→ `cargo fmt` + `cargo test` + `cargo clippy --all-targets --locked -- -D warnings` → 拉取 Everything 1.5 + `IbEverythingExt` → `scripts\package.ps1`（版本号经 `RS_LAUNCHER_RELEASE_VERSION` 注入）→ 复制 `dist\rs-launcher-<版本>-portable-x64.zip` → 安装固定版本的 Inno Setup（`6.7.1`）并编译安装包 → 通过 `pip install --require-hashes --only-binary=:all: -r scripts/requirements-release.txt` 安装哈希锁定的签名依赖 → `scripts\generate_update_manifest.py` 生成 `SHA256SUMS` 与 `update.json`（设置 `UPDATE_SIGNING_KEY` 时附加 Ed25519 签名与 `SHA256SUMS.sig`）→ 以 `v<版本>` 标签发布 GitHub Release。

## 构建、运行与测试

环境要求：Windows、Rust 工具链（`edition = 2024`）。

```powershell
# 格式与静态检查（与 CI 保持一致）
cargo fmt --all -- --check
cargo test --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo check --all-targets --features embed-everything --locked

# 按模块运行单元测试
cargo test --lib db --locked
cargo test --lib search --locked
cargo test --lib updater --locked
cargo test --lib win_shell --locked
cargo test --lib ui_state --locked
cargo test --lib theme --locked
cargo test --test icon_pool --locked

# 代码覆盖率（需安装 cargo-llvm-cov 与 llvm-tools-preview）
cargo llvm-cov --all-targets --locked --summary-only

# 开发构建与运行
cargo build --locked
cargo run --locked

# Release 构建（lto = true, codegen-units = 1, strip = true）
cargo build --release --locked
```

> 启用本地预提交钩子（检查已暂存 `.rs` 格式并运行 `scripts/check-staged.ps1 -Staged` 拦截私钥、编译产物和超限二进制资源）：`pwsh -File scripts/enable-hooks.ps1`（关闭可用 `-Disable`）。

生成的可执行文件位于 `target\release\launcher.exe`。图标与资源（`app.ico`、UAC 清单）由 `build.rs` + `app.rc` 经 `embed-resource` 嵌入。

## 项目结构

```text
rs-launcher
├── Cargo.toml                  # 依赖（windows-sys 0.61.2, rusqlite bundled, sha2, pinyin）与 release 优化
├── app.manifest                # requireAdministrator + PerMonitorV2 DPI 清单
├── app.rc / build.rs           # 图标与清单嵌入
├── assets/favicons/            # 内置搜索引擎 favicon (PNG)
├── .githooks/pre-commit        # 本地预提交钩子（格式与资产策略检查）
├── .github/workflows/          # ci.yml（测试/Clippy/覆盖率）与 release.yml（打包/发布）
├── docs/
│   ├── architecture.md         # 模块划分、消息流、IPC 协议、SQLite Schema、UI 几何规范
│   └── backlog.md              # 已完成迭代记录与候选调优项
├── installer/
│   ├── rs-launcher.iss         # Inno Setup 6 安装脚本
│   └── Everything-License.txt  # voidtools Everything 许可证
├── scripts/
│   ├── fetch-everything.ps1        # 下载并校验 Everything 1.5 + IbEverythingExt 到 vendor/everything/
│   ├── package.ps1                 # 打包便携包 / 内嵌包 / 调用 ISCC
│   ├── generate_update_manifest.py # 生成 update.json、SHA256SUMS 与可选 Ed25519 签名
│   ├── requirements-release.txt    # 哈希锁定的 Release 签名 Python 依赖（cryptography 等）
│   ├── enable-hooks.ps1            # 启用/关闭 .githooks 预提交钩子
│   └── check-staged.ps1            # 拦截私钥、构建产物与 >512 KiB 二进制资源
├── tests/
│   └── icon_pool.rs            # 图标线程池并发调度与取消集成测试
└── src/
    ├── lib.rs                  # 库入口，导出各模块（ui_paint 为 #[cfg(windows)]）
    ├── main.rs                 # Win32 窗口、消息循环、热键、图标池接线、托盘挂载
    ├── model.rs                # 共享数据结构、CommandShell、OpenWindow、AppScanSource、自定义热键、UWP/窗口判定
    ├── db.rs                   # SQLite 持久化、schema v4 迁移、CRUD、设置/历史/搜索引擎/应用索引源、数据目录
    ├── everything_mgr.rs       # Everything 1.5 发现（含提权 ACL 安全校验）、INI 初始化、内嵌解压与静默启动
    ├── icon_cache.rs           # 磁盘图标缓存（IC32）
    ├── icon_pool.rs            # 分池有界图标工作线程（4 本地 COM STA + 2 HTTP）与视图级取消
    ├── favicon.rs              # GDI+ favicon 解码、内置图标与异步抓取
    ├── theme.rs                # Light / Dark / System / Windows High Contrast 调色板与 WCAG 2.2 AA 对比度约束
    ├── app/                    # 宿主逻辑：commands.rs、hotkey.rs、tray_menu.rs、win_util.rs
    ├── search/                 # mod.rs 聚合（含 < 窗口切换）、everything_ipc.rs、scanner.rs（含 UWP/自定义/PATH）、
    │                           # ranking.rs、web.rs、calc.rs、run_cmd.rs、sys_cmd.rs、win_settings.rs
    ├── ui_state/               # 无头状态机：types.rs（含 FocusRegion）、layout.rs、grid.rs、input.rs、text_edit.rs、presentation.rs
    ├── ui_paint/               # GDI/GDI+ 双缓冲绘制：primitives.rs + views/{grid,search_list,action_panel,
    │                           # add_view,settings,edit_shortcut,web_engines,app_sources}.rs
    ├── updater/                # GitHub Releases 更新：feed.rs、download.rs、state.rs、types.rs、verify.rs
    └── win_shell/              # shell.rs、format.rs、clipboard.rs、autostart.rs、sys_cmd.rs、windows.rs
```

## 后续计划

`docs/backlog.md` 中第 1–9 条早期迭代及后续强制 SHA-256 校验、自定义热键、系统命令、UWP 扫描、自定义搜索引擎、Everything 自动重连与 ACL 安全加固、命令模式终端选择、`<` 已打开窗口切换、`AppSources` 应用索引源管理、键盘焦点区域与高对比度无障碍支持等特性均已落地。当前代码中可指认、尚未开工的调优项：

1. 更新链路依赖系统自带的 `curl.exe`（Windows 10 1803+），旧系统或缺失时更新会失败。
2. `feed.rs` 的手写 JSON 解析只覆盖有限转义与扁平结构，清单结构扩展时需同步维护。
3. `src/updater/verify.rs` 已实现 Ed25519 签名验证，待正式配置仓库 `UPDATE_SIGNING_KEY` 与 `RELEASE_SIGNING_PUBLIC_KEY` 后即可启用强制签名校验。

更多实现细节见 [docs/architecture.md](docs/architecture.md)，工程约束与校验命令见 [AGENTS.md](AGENTS.md)。
