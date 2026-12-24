# rs-launcher

面向 Windows 的纯 Win32 (`windows-sys` + GDI/GDI+) 桌面启动器与文件搜索工具。以普通用户权限运行，不安装后台服务，不修改 Windows Search，支持通过 Everything IPC 获得实时全盘文件检索，并在未运行 Everything 时自动回退到已固定快捷方式与开始菜单/桌面应用扫描。

## 功能特性

- **零外部 UI 框架**：基于 `windows-sys 0.61.2` + GDI/GDI+ 双缓冲绘制，ClearType 文本渲染，单实例互斥体（Mutex）运行，支持系统托盘与无边框圆角弹窗。
- **可选 Everything IPC 加速与回退**：检测到 Everything 的 `EVERYTHING_TASKBAR_NOTIFICATION` 窗口时通过 `WM_COPYDATA` 查询全盘文件（带超时保护，不拉起子进程）；未运行时后台自动尝试启动同目录 `everything\Everything.exe`、已提取的内嵌副本或系统安装版本（`-startup`），若均不存在则回退到 SQLite 快捷方式与开始菜单/桌面扫描结果。
- **分级排序与垃圾路径过滤**：结果严格按 `Shortcut`（固定项，结合使用次数与匹配分）> `InstalledApp`（已安装应用）> `Everything`（文件/文件夹）排序，过滤 `\winsxs\`、`\windowsapps\`、`\windows\recent\`、`\windows\prefetch\`、`\crashdumps\`、`\wer\reportarchive\`、`\$recycle.bin\` 等噪声目录。
- **SQLite 本地持久化**：基于 `rusqlite`（`bundled`）保存在 `%APPDATA%\rs-launcher\launcher.db`，记录快捷方式、使用次数、最近使用时间、设置项与搜索历史。
- **完整键盘与鼠标操作**：支持方向键/Tab/Enter/Esc 导航、输入法（IME / Unicode 代理对）搜索、拖放文件到网格（`WM_DROPFILES`）添加快捷方式，以及网格项右键菜单（打开 / 打开所在位置 / 移除）。
- **主题与自启**：支持浅色（默认）/ 深色 / 跟随系统（读取 `AppsUseLightTheme`）切换，支持通过 `HKCU\...\Run` 配置当前用户开机自启（无需管理员权限）。

## 界面视图

应用包含 5 个核心 `ViewMode` 状态，对应 6 个参考界面：

| 视图状态 | 对应界面 | 说明 |
| --- | --- | --- |
| `Grid` | 首页快捷网格 | 顶部圆角搜索框 + 7 列快捷方式网格（最多 4 个可见行）+ `+ 添加` 虚线格 + 右下角设置齿轮 |
| `SearchList` | 搜索结果列表 | 图标 + 名称 + 路径列表（6 个可见行），选中行右侧显示固定（Pin）与打开所在位置快捷按钮；无结果时显示提示 |
| `ActionPanel` | 动作与预览双栏 | 左侧 8 项操作菜单（打开、打开方式、以管理员身份运行、打开文件所在位置、复制完整文件路径、复制、剪切、属性），右侧大图标与文件元数据预览（名称、类型、位置、大小、修改时间） |
| `AddView(AddTab::Software)` | 添加软件 | 顶部 `< 返回` 与 3 个标签页；网格展示扫描到的已安装应用（加载中显示「加载中...」），已添加项带绿色对勾徽章，底部提供 `+ 添加其他软件(绿色软件)` 文件选择按钮 |
| `AddView(AddTab::Url)` | 添加网址 | 标题与 URL 输入框、就地格式校验提示（支持 `http://`、`https://` 或裸域名自动补全 `https://`）与提交按钮 |
| `AddView(AddTab::Files)` | 添加文件/文件夹 | 提供「选择文件」与「选择文件夹」原生系统对话框按钮 |
| `Settings` | 设置页 | 呼出热键（`Alt + Space` / 双击 `Ctrl`）、外观主题（浅色 / 深色 / 跟随系统）、开机自启开关及 Everything 连接状态指示 |

> `Esc` 按层级逐级返回（动作面板 / 添加 / 设置 → 搜索或网格），在顶层时隐藏窗口。

## 热键与托盘

- **呼出 / 隐藏**：默认使用 `Alt + Space`（`RegisterHotKey`）；可在设置中切换为双击 `Ctrl`（`WH_KEYBOARD_LL` 低级键盘钩子，判定间隔 `380 ms`）。
- **系统托盘**：托盘菜单提供 **显示**、**设置**、**退出** 项；左键点击或全局热键可切换弹窗显隐。

## Everything IPC 说明

- 启动器通过 `FindWindowW("EVERYTHING_TASKBAR_NOTIFICATION", NULL)` 检测 Everything 是否运行。
- 搜索词非空时，创建一个临时消息窗口 `RsLauncherEverythingReplyWindow`，使用 `SendMessageTimeoutW`（默认超时 `300 ms`，带 `SMTO_ABORTIFHUNG`）发送 `WM_COPYDATA`（`EVERYTHING_IPC_COPYDATAQUERYW = 2`），从回复缓冲区的 `EVERYTHING_IPC_LISTW` 结构解析路径与目录标志。
- 若 Everything 未运行、超时或返回异常缓冲区，则静默返回空列表，不影响本地快捷方式与已安装应用的搜索与启动。

## Everything 内嵌与打包方案

提供两种打包方式（均遵循 voidtools Everything 的 MIT 类开源许可，随包附带 `License.txt` 版权声明）：

1. **便携分包（默认推荐，保持 `launcher.exe` 约 2 MB）**：
   - 运行 `scripts\fetch-everything.ps1` 拉取官方 `Everything-1.4.1.1032.x64.zip` 至 `vendor\everything\`。
   - 运行 `scripts\package.ps1` 生成 `dist\rs-launcher-portable.zip`（含 `launcher.exe` 与 `everything\{Everything.exe, License.txt, Everything.ini}`）。
   - 若本机已安装 Inno Setup 6，脚本会自动调用 `installer\rs-launcher.iss` 编译单文件安装包 `dist\rs-launcher-setup-0.1.0.exe`。
2. **单文件内嵌构建（可选 Cargo feature）**：
   - 运行 `scripts\package.ps1 -EmbedEverything`（等价于 `cargo build --release --features embed-everything`）。
   - `Everything.exe` 会编译进 `launcher.exe`，首次启动自动解压到 `%APPDATA%\rs-launcher\everything\` 并静默启动。

## 构建、运行与测试

环境要求：Windows、Rust 工具链（`edition = 2024`）。

```powershell
# 运行全部单元测试
cargo test --all-targets

# 按模块运行测试
cargo test --lib db
cargo test --lib search
cargo test --lib win_shell
cargo test --lib ui_state
cargo test --lib theme

# 开发构建与运行
cargo build
cargo run

# Release 构建（启用 lto = true, codegen-units = 1, strip = true）
cargo build --release
```

生成的可执行文件位于 `target\release\launcher.exe`。

## 项目结构

```text
d:\projects\launcher
├── Cargo.toml            # 依赖配置（windows-sys 0.61.2, rusqlite bundled）与 release 优化选项
├── .gitignore            # 忽略 target/ 与本地 *.db* 文件
├── README.md             # 项目概览与使用说明
├── docs/
│   ├── architecture.md   # 模块架构、消息流、IPC 协议、SQLite Schema 与权限对比
│   └── backlog.md        # 待建 Issue 与后续迭代计划
└── src/
    ├── lib.rs            # 库入口，导出各模块（ui_paint 为 #[cfg(windows)]）
    ├── model.rs          # 共享数据结构与枚举定义
    ├── db.rs             # SQLite 持久化、迁移、CRUD 与设置/历史存储
    ├── everything_mgr.rs # Everything 发现、默认 INI 初始化、可选内嵌解压与静默启动
    ├── search.rs         # Everything IPC 客户端、开始菜单/桌面扫描、过滤与排序
    ├── win_shell.rs      # Win32 Shell 操作、元数据读取、图标提取、对话框、剪贴板、自启
    ├── theme.rs          # Light / Dark / System 调色板与系统主题读取
    ├── ui_state.rs       # 无头 UI 状态机、几何/同心圆角常量、命中测试与键盘导航
    ├── ui_paint.rs       # GDI/GDI+ 双缓冲绘制实现
    └── main.rs           # Win32 窗口、热键、钩子、托盘、异步线程与消息循环
```

## 路线图与后续计划

以下功能未包含在 `0.1.0` 范围内，已整理在 [docs/backlog.md](docs/backlog.md) 中，待连接远程仓库后建单推进：

1. 计算器即时结果行
2. Windows 系统设置快捷入口
3. 运行 / 命令模式
4. 自定义图标选择器
5. 网格拖拽重排（数据库接口 `reorder_shortcuts` 已预留）
6. 基于使用频率与最近使用时间的排序权重调优

更多实现细节见 [docs/architecture.md](docs/architecture.md)。
