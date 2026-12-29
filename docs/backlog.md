# 待办 Issue 清单（Backlog）

第 1–9 条为早期迭代已落地项，后续已继续落地强制 SHA-256 校验与 Ed25519 验签模块、自定义全局热键、系统命令与二次确认、UWP `AppsFolder` 应用扫描、SQLite 驱动的自定义网页搜索引擎、拼音/首字母缩写/模糊子序列排序、SearchList 快捷热键，以及第 10–17 条近期完成的 Tier 1 / Tier 2 功能与安全/无障碍加固。全部条目保留作为变更记录与后续调优索引。文末「候选调优项」为当前代码中可指认的待改进点，均未开工。

---

## 1. 计算器即时结果行 — 已完成

- **标题**：`feat(search): add inline calculator instant result row`
- **实现模块**：`src/search/calc.rs`、`src/app/commands.rs`、`src/ui_paint/primitives.rs`
- **说明**：
  - 实现纯 Rust 递归下降四则运算解析器（支持 `+`、`-`、`*`、`/`、`%`、括号、小数、一元 `+`/`-`，无 `eval` 或子进程）。
  - 非表达式、纯单个数字、除零、溢出或语法错误均返回 `None` 静默跳过。
  - 合法表达式在 `search_all_with_status` 中置顶注入（`target = "calc:<结果>"`），回车复制结果到剪贴板并显示 Toast，不写入搜索历史。
  - 在 `ui_paint/primitives.rs` 中绘制 `Segoe MDL2 Assets` 计算器徽章，跳过 `SHGetFileInfoW`。

## 2. Windows 系统设置快捷项 — 已完成

- **标题**：`feat(search): add built-in Windows Settings quick items`
- **实现模块**：`src/search/win_settings.rs`、`src/ui_paint/primitives.rs`
- **说明**：
  - 内置常用 `ms-settings:` 页面清单（显示、声音、网络、WLAN、蓝牙、应用、存储、Windows 更新、个性化、主题、任务栏、时间与语言、电源、辅助功能、隐私、系统信息、默认应用、键盘、鼠标、多显示器等），含中文名与英文/拼音关键字。
  - 纳入 `search_all_with_status` 排序（`source = ResultSource::InstalledApp`）。
  - 在 `ui_paint/primitives.rs` 中绘制统一齿轮徽章图标，跳过 shell 图标提取线程。

## 3. 运行 / 命令模式 — 已完成

- **标题**：`feat(launcher): add Run / command mode prefix`
- **实现模块**：`src/search/run_cmd.rs`、`src/app/commands.rs`、`src/ui_paint/primitives.rs`
- **说明**：
  - 解析 `>` / `$` 前缀：命令为空返回提示行，非空返回置顶运行结果行（`target = "cmd:<命令>"`）。
  - 空命令回车提示并保持窗口打开；非空命令通过系统外壳执行后隐藏窗口。
  - 在 `ui_paint/primitives.rs` 中绘制命令行徽章图标，跳过 shell 图标提取线程。

## 4. 自定义图标选择器 — 已完成

- **标题**：`feat(ui): add custom icon picker for shortcuts`
- **实现模块**：`src/app/tray_menu.rs`、`src/main.rs`、`src/ui_paint/views/grid.rs`、`src/ui_paint/views/action_panel.rs`
- **说明**：
  - 在网格右键菜单新增 `更换图标`（`CTX_CHANGE_ICON`），复用 `win_shell::pick_file_dialog` 选择 `.ico`/`.exe`/`.dll` 文件。
  - 通过 `Database::update_shortcut` 持久化 `icon_path`，清除旧内存/磁盘缓存并立即刷新。
  - 绘制与图标提取优先使用 `shortcut.icon_path`，缺失或加载失败时自动回退至 `shortcut.target` 或类别徽章。

## 5. 网格拖拽重排 — 已完成

- **标题**：`feat(ui): implement drag-to-reorder on shortcut grid`
- **实现模块**：`src/ui_state/grid.rs`、`src/ui_paint/views/grid.rs`、`src/db.rs`（`set_shortcut_positions`）
- **说明**：
  - 支持自由拖拽快捷方式到任意空格或与已有项互换位置，`+ 添加` 固定在右下角槽位。
  - 坐标以 `grid_col` / `grid_row` 持久化至 SQLite schema v2。

## 6. 使用频率与最近使用时间排序调优 — 已完成

- **标题**：`feat(search): tune ranking weights using use_count and last_used`
- **实现模块**：`src/search/ranking.rs`
- **说明**：
  - 使用 `saturating_*` 溢出安全计算对数缩放的 `usage_bonus(use_count)` 与平滑衰减的 `recency_bonus(last_used, now)`。
  - 提供 `rank_results_at(..., now)` 并保持 `rank_results` 兼容，严格维持 `Shortcut > InstalledApp > Everything` 层级。

## 7. GitHub Releases 自动更新器 — 已完成

- **标题**：`feat: add GitHub Releases auto-updater with SHA-256 verification`
- **实现模块**：`src/updater/`（`feed.rs`、`download.rs`、`state.rs`、`types.rs`）、`src/app/commands.rs`、`scripts/generate_update_manifest.py`、`.github/workflows/release.yml`
- **说明**：
  - 启动时静默检查：`spawn_update_check(hwnd, false)` 经 `should_auto_check` 按 6 小时节流（`AUTO_CHECK_INTERVAL_SECS`），状态持久化于 `%LOCALAPPDATA%\rs-launcher\update-state.json`。
  - `feed.rs` 用系统 `curl.exe` 拉取 latest release 的 `update.json`（手写最小 JSON 解析），校验版本号新旧、要求 https URL、`sanitize_asset_name` 拒绝路径穿越与非 `.exe` 文件名。
  - `download.rs` 下载至 `updates\` 目录，强制校验清单中的 64 位 `sha256` 与 GitHub 官方域名白名单（缺失或不符即拒绝并删除临时文件），`.part` → 最终 `.exe` 原子改名，`cleanup_old_downloads` 清理残留。
  - 状态机 `UpdateStatus`（Idle/Checking/UpToDate/Available/Downloading/Ready/Failed）经 `WM_UPDATE_STATUS` 回主线程；`Ready` 后提示重启安装；CI 由 `generate_update_manifest.py` 生成并发布 `update.json` 与 `SHA256SUMS`。

## 8. 数据目录迁移至 LocalAppData — 已完成

- **标题**：`feat: migrate data dir to LocalAppData`
- **实现模块**：`src/db.rs`（`default_data_dir`、`migrate_legacy_data_dir_if_needed`）
- **说明**：
  - `default_data_dir()` 返回 `%LOCALAPPDATA%\rs-launcher\`，图标缓存、更新包、更新状态均基于该目录。
  - 首次启动且新库不存在时执行一次性非破坏性迁移（`migrate_legacy_data_dir_if_needed`）。

## 9. Inno Setup 安装器改进 — 已完成

- **标题**：`fix(installer): elevate setup to terminate running launcher.exe and default autostart`
- **实现模块**：`installer/rs-launcher.iss`
- **说明**：
  - `PrivilegesRequired=admin`；`PrepareToInstall` 以 `taskkill /F /IM launcher.exe` 结束运行中的实例并短暂等待释放单实例互斥与文件锁（对应 commit `de3d8a1`）。
  - 自启动项由 `launcher.exe --register-autostart` 注册为登录触发的计划任务 `rs-launcher`（`RunLevel=HighestAvailable`；安装结束时静默执行，卸载时 `schtasks /Delete` 删除，并清理旧版 `HKCU\...\Run` 值）。此前直接写入 `HKCU\...\Run` 的方案在 `requireAdministrator` 清单下会被 Windows 在登录阶段静默拒绝（`ERROR_ELEVATION_REQUIRED` / 740）。注意 `AppSettings::default()` 的 `autostart` 为 `false`（`src/model.rs`），但应用启动时会以 `is_autostart_enabled(APP_NAME)` 的实际任务状态覆盖该设置，故安装后应用内开关显示为开启。
  - 捆绑 portable 版 `launcher.exe` 与 `Everything.exe`（含 License 与 `onlyifdoesntexist` 的 `Everything.ini`），安装后可选立即启动，支持 `/AUTORELAUNCH` 参数静默重启。

## 10. 发布链路严格 Clippy 与依赖哈希锁定（PR #39） — 已完成

- **实现模块**：`.github/workflows/release.yml`、`scripts/requirements-release.txt`
- **说明**：Release 流水线启用 `cargo clippy --all-targets --locked -- -D warnings`，固定 Inno Setup 版本（`6.7.1`），并通过 `pip install --require-hashes --only-binary=:all: -r scripts/requirements-release.txt` 锁定签名 Python 依赖。

## 11. 可见行快速启动与网格目标类型门控（PR #40） — 已完成

- **实现模块**：`src/ui_state/input.rs`、`src/ui_state/presentation.rs`、`src/app/tray_menu.rs`、`src/app/commands.rs`
- **说明**：`Alt+1..9` 仅触发当前可见范围内的列表项；首页网格的 `Tab` 动作面板与右键「打开文件所在位置」按目标类型门控，URL 与 UWP 快捷方式不再暴露文件专属动作。

## 12. Everything 自动重连监控与引导配置（PR #37） — 已完成

- **实现模块**：`src/app/commands.rs`、`src/everything_mgr.rs`、`src/db.rs`、`src/ui_state/presentation.rs`、`src/ui_paint/views/settings.rs`
- **说明**：新增 2 秒节流的后台 IPC 存活探测（`EverythingStatusUpdate::Probe`）自动感知 Everything 离线/重连；设置页支持未安装时选择本地 `Everything.exe`（持久化 `everything_path`）、启动失败时展示中文错误并一键重试。

## 13. 设置页默认网页搜索引擎快速切换（PR #30） — 已完成

- **实现模块**：`src/search/web.rs`、`src/ui_state/input.rs`、`src/ui_state/layout.rs`、`src/ui_paint/views/settings.rs`
- **说明**：设置页「网页搜索引擎」行新增快捷按钮（`SettingsHit::CycleDefaultWebEngine`），可直接循环切换 SQLite `web_engines` 中的默认引擎。

## 14. 命令模式终端选择与保持窗口开关（PR #41） — 已完成

- **实现模块**：`src/model.rs`、`src/db.rs`、`src/app/commands.rs`、`src/ui_state/`、`src/ui_paint/views/settings.rs`
- **说明**：新增 `CommandShell`（`CMD` / `PowerShell` / `Windows Terminal`，`wt.exe` 不可用时回退 `cmd.exe`）与 `keep_cmd_shell_open`（默认 `true`）持久化设置及对应设置行（行 9、行 10）。

## 15. `Program Files` 管理员安装目录与 Everything ACL 安全加固（PR #42） — 已完成

- **实现模块**：`installer/rs-launcher.iss`、`src/everything_mgr.rs`
- **说明**：默认安装路径迁移至 `{autopf}\rs-launcher`（升级自动迁移旧 `{localappdata}\Programs\rs-launcher` 并清理旧二进制）；`PrepareToInstall` 通过 64 位 `sysnative` PowerShell 环境变量传参温和关闭捆绑 Everything；`everything_mgr::is_dir_admin_protected()` 在提权模式下校验目录所有者与 DACL，拒绝从用户可写目录发现或释放 `Everything.exe`。

## 16. 全局内联已打开窗口切换（`<` / `＜`）（PR #43） — 已完成

- **实现模块**：`src/win_shell/windows.rs`、`src/model.rs`、`src/search/mod.rs`、`src/search/ranking.rs`、`src/ui_state/`、`src/app/commands.rs`
- **说明**：弹窗显示时在内存捕获可见非 cloaked 顶层窗口快照，支持日常搜索命中（层级 `Shortcut > OpenWindow > InstalledApp > Everything`）与 `<`/`＜` 专属筛选，回车切换焦点、行内快捷按钮 `WM_CLOSE` 关闭窗口。

## 17. 应用索引源管理、Schema v4 与无障碍键盘焦点/高对比度（PR #44、PR #45） — 已完成

- **实现模块**：`src/db.rs`、`src/search/scanner.rs`、`src/theme.rs`、`src/ui_state/`、`src/ui_paint/views/app_sources.rs`、`src/ui_paint/primitives.rs`、`src/main.rs`
- **说明**：
  - 新增第 8 个视图 `ViewMode::AppSources`（设置页行 11）与 SQLite schema v4（`app_scan_sources` 表），支持开关开始菜单/桌面/UWP/`PATH`（深度 0）内置源、管理自定义扫描目录与手动立即重扫。
  - 引入全局 `FocusRegion` 焦点区域（`F6`/`Shift+F6`）、`:focus-visible` 焦点环、`Ctrl+,` 打开设置、`Ctrl+P` 固定、`Ctrl+Arrow` 网格重排、`Shift+F10`/`Menu` 网格右键菜单以及修饰键门控的子视图快捷键（`Ctrl+N`/`Ctrl+R`/`Ctrl+D`）。
  - 调色板满足 WCAG 2.2 AA（文本 ≥ 4.5:1、非文本控件边框/图标/滚动条/选中边界 ≥ 3.0:1），并新增 Windows 高对比度（`SPI_GETHIGHCONTRAST` / `GetSysColor`）自动适配与系统主题变更实时刷新。

---

## 候选调优项（未开工，均可在代码中指认）

- **硬依赖系统 `curl.exe`**：`feed.rs` 与 `download.rs` 均通过 `%SystemRoot%\System32\curl.exe` 子进程取回清单与安装包，依赖 Windows 10 1803+ 自带的 curl；旧系统或 curl 缺失时更新失败（`UpdateStatus::Failed`）。
- **手写 JSON 解析器较脆弱**：`feed.rs` 的 `extract_json_str`/`extract_object_slice` 仅处理有限转义与扁平结构，manifest 字段嵌套或转义扩展时可能解析失败；当前有单测覆盖样例，但格式变更时需同步维护。
- **启用正式 Ed25519 发布签名**：`src/updater/verify.rs` 已内置零依赖纯 Rust Ed25519 验签逻辑，目前 `RELEASE_SIGNING_PUBLIC_KEY` 为 `None`；待在 GitHub Actions 配置 `UPDATE_SIGNING_KEY` 密钥并将对应 32 字节公钥写入 `RELEASE_SIGNING_PUBLIC_KEY` 后即可启用强制签名校验。