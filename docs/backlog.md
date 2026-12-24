# 待办 Issue 清单（Backlog）

以下 6 条条目均已在本次迭代中落地实现，保留作为变更记录与后续调优索引。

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
