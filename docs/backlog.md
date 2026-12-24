# 待办 Issue 清单（Backlog）

以下条目用于仓库接入远程 Git 托管后直接拆分为独立 Issue。所有条目均超出 `0.1.0` 最小可用范围，当前代码未实现对应功能。

---

## 1. 计算器即时结果行

- **标题**：`feat(search): add inline calculator instant result row`
- **背景**：用户在启动器中输入四则运算表达式（如 `(12+8)*3`）时，可直接展示计算结果并回车复制，减少切出到计算器应用的步骤。
- **范围**：
  - 新增纯 Rust 表达式解析器（支持 `+`、`-`、`*`、`/`、`%`、括号与小数，禁止 `eval` 或拉起外部进程）。
  - 在 `search` 阶段识别合法表达式并注入置顶结果行（或新增 `ResultSource` 枚举分支）。
  - 回车将结果写入剪贴板并显示 Toast 提示，不记录无效中间表达式到搜索历史。
- **验收标准**：
  - 合法表达式返回精确/合理小数格式结果，除零或语法错误静默跳过（不干扰普通文件搜索）。
  - 覆盖运算符优先级、括号嵌套、负数、除零及非表达式输入的单元测试。

## 2. Windows 系统设置快捷项

- **标题**：`feat(search): add built-in Windows Settings quick items`
- **背景**：用户常通过启动器直达显示、蓝牙、网络、声音、应用卸载等 `ms-settings:` 页面。
- **范围**：
  - 维护静态清单（中文名称、英文/拼音关键字、`ms-settings:<page>` URI）。
  - `win_shell::open_target` 通过 `ShellExecuteW` 打开 `ms-settings:` URI（确认不触发异常类型标签）。
  - 纳入搜索结果排序，权重低于用户固定 `Shortcut`，与 `InstalledApp` 并列或紧随其后。
- **验收标准**：
  - 输入「网络」「显示」「bluetooth」等词可命中对应设置项。
  - 在 `ui_paint` 中为设置项提供统一回退图标（无需逐项提取 `.exe`）。

## 3. 运行 / 命令模式

- **标题**：`feat(launcher): add Run / command mode prefix`
- **背景**：类似系统 Run 对话框，允许通过特定前缀（如 `>` 或 `$`）直接执行命令、打开环境变量路径或调用终端。
- **范围**：
  - 在 `ui_state` 解析命令模式前缀并切换提示文案。
  - 支持直接运行可执行路径与常见命令，可选提供「以管理员身份运行」快捷动作。
  - 对空命令或不存在的目标给出就地错误提示，不崩溃也不自动隐藏窗口。
- **验收标准**：
  - 普通搜索与命令模式边界清晰，退格删除前缀后平滑回到 `SearchList`/`Grid`。
  - 增加前缀解析与空输入边界的单元测试。

## 4. 自定义图标选择器

- **标题**：`feat(ui): add custom icon picker for shortcuts`
- **背景**：`shortcuts` 表与 `Shortcut` 结构体已预留 `icon_path: Option<String>` 字段，但界面尚无修改入口。
- **范围**：
  - 在网格右键菜单或快捷方式编辑入口中提供「更换图标」操作。
  - 复用 `win_shell::pick_file_dialog` 支持选择 `.ico`、`.exe`、`.dll` 文件（后续可扩展为提取多图标索引）。
  - 通过 `Database::update_shortcut` 持久化 `icon_path`，并在 `main` 图标缓存中按新路径加载。
- **验收标准**：
  - 更换图标后重启应用仍保留自定义图标。
  - 指定的图标文件被移动或删除时自动回退到默认目标图标或类别徽章。

## 5. 网格拖拽重排

- **标题**：`feat(ui): implement drag-to-reorder on shortcut grid`
- **背景**：`Database::reorder_shortcuts(&[i64])` 已在 `src/db.rs` 中实现并测通，但 `Grid` 视图尚未接入鼠标拖拽交互。
- **范围**：
  - 在 `ui_state` 增加拖拽状态（起始索引、当前悬停槽位、拖拽位移阈值以区分点击与拖拽）。
  - 在 `ui_paint` 绘制被拖拽项的视觉反馈与目标插入位置指示线。
  - 释放鼠标后更新内存顺序并调用 `Database::reorder_shortcuts` 持久化。
- **验收标准**：
  - 短距离点击仍触发打开动作，超过阈值才进入拖拽。
  - 不可将项拖到 `+ 添加` 槽位之后导致越界，重启后顺序与拖拽结果一致。

## 6. 使用频率与最近使用时间排序调优

- **标题**：`feat(search): tune ranking weights using use_count and last_used`
- **背景**：当前固定快捷方式已结合 `use_count` 与 `match_score` 排序，但 `last_used` 时间衰减尚未参与评分，长期未用的旧高频项可能持续压过近期常用项。
- **范围**：
  - 在 `src/search.rs` 中设计可单测的综合评分函数，纳入 `match_score`、对数缩放的 `use_count` 与基于 `last_used` 的简单时间衰减因子。
  - 保持严格层级：`Shortcut > InstalledApp > Everything` 不被频率权重破坏。
- **验收标准**：
  - 提供多组排序基准单元测试（同前缀高频 vs 低频、近期使用 vs 久未使用、精确匹配 vs 模糊匹配）。
  - 任意 `use_count` / `last_used` 组合下不会产生整数溢出。
