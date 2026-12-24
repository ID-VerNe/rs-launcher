# 待办 Issue 清单（Backlog）

第 1–6 条为早期迭代已落地项，第 7–9 条为近期迭代（截至 2026-12-24 已核对代码）新完成项。全部条目保留作为变更记录与后续调优索引。文末「候选调优项」为当前代码中可指认的待改进点，均未开工。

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
  - `download.rs` 下载至 `updates\` 目录，清单含 `sha256` 时校验（不符即删除），`.part` → 最终 `.exe` 原子改名，`cleanup_old_downloads` 清理残留。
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
  - 默认写入 `HKCU\...\Run` 自启动项（`Flags: uninsdeletevalue`）。注意 `AppSettings::default()` 的 `autostart` 为 `false`（`src/model.rs`），但应用启动时会以注册表实际状态覆盖该设置（`src/main.rs` 的 `settings.autostart = is_autostart_enabled(APP_NAME)`），故安装后应用内开关显示为开启，两者运行时一致。
  - 捆绑 portable 版 `launcher.exe` 与 `Everything.exe`（含 License 与 `onlyifdoesntexist` 的 `Everything.ini`），安装后可选立即启动，支持 `/AUTORELAUNCH` 参数静默重启。

---

## 候选调优项（未开工，均可在代码中指认）

- **清单缺失 sha256 时跳过校验**：`feed.rs::parse_manifest` 将 `installer_sha256` 解析为 `Option`，`download.rs::download_and_verify` 仅在 `Some` 时校验。若 Release 的 `update.json` 漏写 sha256，安装包将不经校验直接落盘。可考虑将 sha256 设为必填，或在缺失时于 UI 明示「未校验」。
- **硬依赖系统 `curl.exe`**：`feed.rs` 与 `download.rs` 均通过 `curl.exe` 子进程取回清单与安装包，依赖 Windows 10 1803+ 自带的 curl；旧系统或 curl 缺失时更新静默失败（仅 `UpdateStatus::Failed`）。
- **手写 JSON 解析器较脆弱**：`feed.rs` 的 `extract_json_str`/`extract_object_slice` 仅处理有限转义与扁平结构，manifest 字段嵌套或转义扩展时可能解析失败；当前有单测覆盖样例，但格式变更时需同步维护。