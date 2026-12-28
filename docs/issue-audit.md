# GitHub Open Issues 排查记录

> 排查日期：2026-12-27
> 仓库：`XingLingQAQ/Velt`，本地路径：`D:\Project\Velt`
> 基准：当前未提交工作区（非旧提交快照）
> 红线遵守：未修改/丢弃 `stash@{0}`，未触碰未跟踪 `promo/`，未执行 `git commit` / `git push`

## 1. Open Issues 总表

排查时仓库共 6 个 open issue：

| Issue | 标题 | 排查结论 | 代码定位与说明 |
| :--- | :--- | :--- | :--- |
| #43 | [Feature Request] Add a collapsible left navigation sidebar | **已修复** | Fluent / Neutral 原已支持侧栏折叠（`themes/{fluent,neutral}/frame.rs` 的 `FluentToggleNav`），但状态仅保存在内存；现通过 `sidebar_state` 持久化并在启动时恢复。Paper 当前版本为顶部横向导航，无左侧栏。 |
| #42 | 进程管理界面是否可以直接输入字符定位进程 | **已修复** | 原只能使用搜索框过滤。现支持无焦点直接键入进程名前缀定位（`main.rs::type_select_process`）并滚动选中；搜索支持 `*` / `?` 通配符（`velt-state`）。完整正则引擎未引入。 |
| #41 | 任务栏状态条可选择在哪个显示器显示，任务栏状态条样式是否可以做成TrafficMonitor的样式 | **部分修复** | 已实现多显示器选择并持久化，停靠/DPI 跟随所选显示器任务栏；现有“双行微排 / 分区双段”提供类似 TrafficMonitor 的双行文本排布，但未新增独立命名的 TrafficMonitor 模板，样式需产品确认。 |
| #40 | 任务栏有自定义工具栏时，任务栏状态条无法显示 | **已修复** | 原任务栏几何只依赖 UIA/旧任务列表且空闲槽 <48px 直接返回 None，自定义工具栏加入后状态栏被隐藏。现识别 `ToolbarWindow32` 占用、无 UIA 数据时回退可用几何、窄槽降级使用最宽 ≥24px 槽位。 |
| #39 | 多显示器界面下，最大化窗口有黑边，黑边会遮住非主要显示器的任务栏及桌面 | **已修复（代码已覆盖）** | `velt-win32/src/lib.rs` 通过 `WM_GETMINMAXINFO` 的 `compute_maximized_minmax` 与 `WM_NCCALCSIZE` 的 `clamp_maximized_client_rect` 按窗口所在显示器工作区裁剪；已有主/副显示器、左上任务栏、非对称分辨率回归测试。 |
| #14 | 老师，有问题反馈 | **部分修复** | 原反馈的双击/按钮最大化不一致、ESC 关闭窗口、内存清理全局热键均已实现（统一 `SC_MAXIMIZE` + 工作区裁剪、`esc_closes_window`、`memory_clean_hotkey`）。评论追加的 OpenArk 式跨进程全局热键列表查询未实现：需要驱动/内核级钩子，owner 已回复需评估。 |

## 2. 本次修复详情

### #43 侧栏折叠状态持久化

**根因**：`FluentState.nav_wide` / `NeutralState.nav_wide` 仅为运行时 `Option<bool>`，未写入设置。

**修复**：
- `crates/velt-core/src/settings.rs`
  - 新增 `VeltSettings.sidebar_state: u8`（默认 `0`）。
  - 序列化/解析 `"sidebar_state"`，限制 `0..=2`（`0` 自动、`1` 展开、`2` 紧凑）。
- `crates/velt-ui/src/lib.rs`
  - 新增 `set_sidebar_state(state)`：同时设置 Fluent / Neutral 的 `nav_wide` 并重置 `nav_init`。
  - 新增 `sidebar_state()`：读取当前主题的显式侧栏状态。
- `crates/velt-app/src/actions/settings.rs`
  - `FluentToggleNav` 执行后写回 `settings.sidebar_state` 并保存。
- `crates/velt-app/src/main.rs`
  - 启动创建 UI 时调用 `ui.set_sidebar_state(settings_copy.sidebar_state)`。

**覆盖**：Velt Paper 无左侧栏（顶部导航）；Fluent / Neutral 与 Velt+ 均生效。

**测试**：
- `settings::tests::sidebar_and_taskbar_monitor_state_clamp_and_round_trip`
- `themes::fluent::smoke_tests::sidebar_state_round_trips_through_fluent_and_neutral_layout`

### #42 进程列表直接键入定位与通配符

**根因**：`main.rs::on_char` 只向聚焦文本框写入字符，没有焦点时丢弃输入；`velt-state::row_matches_filter` 只用 `contains`。

**修复**：
- `crates/velt-app/src/main.rs`
  - 新增 `type_select_process(app, hwnd, ch)`：当处于进程页且无输入焦点/无浮层时累积输入前缀，在 `visible_process_items()` 中按名称前缀不区分大小写匹配，选中并 `ensure_row_visible`；
  - 支持 1.2s 超时重置、单字符重复循环下一个匹配、Backspace 回退；
  - 不修改 `search_query`，不干扰搜索框与 Ctrl+K 面板。
- `crates/velt-state/src/lib.rs`
  - 新增 `wildcard_matches` 与 `process_text_matches`，在搜索包含 `*` 或 `?` 时按通配符匹配名称/描述/窗口标题/子进程角色/WebView 宿主，普通查询保持 `contains`。
- `crates/velt-state/src/tests.rs`
  - 新增 `process_search_supports_glob_wildcards_without_changing_literal_search`。

**覆盖**：输入/状态层三主题与 Plus 共用；未引入 `regex` 依赖。

**测试**：
- `tests::isolated_input_type_to_locate_selects_process_by_name_prefix`

### #40 自定义任务栏工具栏导致状态栏消失

**根因**：
- `query_taskbar_geometry` 依赖 `cached_taskbar_uia_intervals`，UIA 无法枚举自定义工具栏或 UIA/旧任务列表均不可用时返回 `None`；
- `compute_taskbar_dock_layout` 在找不到 ≥48px 空闲槽时返回 `None`，状态栏窗口被隐藏。

**修复**（`crates/velt-win32/src/pill.rs`）：
- 新增 `taskbar_window_class`、`collect_toolbar_rects`、`taskbar_toolbar_intervals`：递归任务栏/ReBar/内容桥下可见 `ToolbarWindow32`，投影到任务栏长轴并合并占用区间；
- `query_taskbar_geometry_for` 不再因 UIA 缺失返回 `None`：将 UIA 结果与工具栏占用合并，缺失时使用空/工具栏占用继续提供几何；
- `compute_taskbar_dock_layout` 在无 ≥48px 槽时降级选最宽 ≥24px 槽位，仍可显示状态栏（缩窄）而非隐藏；
- 回归测试 `pill::tests::custom_toolbar_span_is_reserved_and_crowded_taskbar_still_shows_pill`。

**覆盖**：任务栏窗口几何与三主题任务栏渲染解耦，Paper / Fluent / Neutral 共同受益。

### #41 任务栏显示器选择

**根因**：`query_taskbar_geometry` / `query_taskbar_edge` / `query_taskbar_dpi` 只查 `Shell_TrayWnd`（主任务栏），无设置项。

**修复**：
- `crates/velt-core/src/settings.rs`
  - 新增 `taskbar_display_monitor: u8`（默认 `0` 主显示器，范围 `0..=7`）并序列化/解析。
- `crates/velt-win32/src/pill.rs`
  - 新增 `enum_taskbar_window` 枚举可见 `Shell_TrayWnd` / `Shell_SecondaryTrayWnd`，按主显示器优先、屏幕坐标排序；
  - 新增 `taskbar_monitor_count`、`taskbar_window_for_monitor`、`query_taskbar_edge_on`、`query_taskbar_geometry_on`、`query_taskbar_dpi_on`、`compute_taskbar_dock_plan_on`；
  - 非主显示器使用 `Shell_SecondaryTrayWnd` 的矩形、DPI 与占用区间计算停靠；无效索引回退第一个/主任务栏。
- `crates/velt-app/src/main.rs`
  - `sync_taskbar_display_layout` / `sync_taskbar_rect` / `ensure_taskbar_created` 按 `taskbar_display_monitor` 选择任务栏边、DPI 与停靠计划；
  - 启动与快照同步 `UI.taskbar_display_monitor`、`taskbar_monitor_count`。
- `crates/velt-ui/src/lib.rs`、`actions/mod.rs`、`actions/settings.rs`
  - 新增 `UiAction::SetTaskbarDisplayMonitor(u8)`、`taskbar_display_monitor` / `taskbar_monitor_count` 字段与持久化动作。
- 设置 UI：
  - `crates/velt-ui/src/tabs/settings.rs`（Paper/Neutral）：多显示器时在任务栏状态栏卡片新增“状态栏显示器”分段选择；
  - `crates/velt-ui/src/themes/fluent/pages/settings.rs`：任务栏设置新增“显示器”行，支持 1–4 显示器选项；
  - `crates/velt-core/src/i18n/{mod,zh_cn,en_us}.rs`：新增对应中英文字符串。

**未完成部分**：TrafficMonitor 独立样式模板未新增；“双行微排 / 分区双段”已存在，可作为同类双行排布使用。

**测试相关**：
- `settings::tests::sidebar_and_taskbar_monitor_state_clamp_and_round_trip`（同时覆盖 `taskbar_display_monitor` 往返与越界回退）
- `velt-win32` 全量 lib 测试（46 passed）覆盖任务栏几何/停靠规则。

### #39 多显示器最大化工作区裁剪（复核）

**结论**：当前代码已包含完整工作区裁剪逻辑，不再复现旧版“窗口按整块显示器/虚拟桌面铺开”的问题。

代码证据：
- `crates/velt-win32/src/lib.rs`
  - `compute_maximized_minmax(monitor, work)`：计算相对于显示器的最大化位置与工作区尺寸；
  - `clamp_maximized_client_rect(proposed, work)`：在 `WM_NCCALCSIZE` 中把最大化窗口客户区裁剪到 `mi.rcWork`；
  - `WM_GETMINMAXINFO` 用 `MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)` + `GetMonitorInfoW` 的 `rcMonitor`/`rcWork` 写入 `ptMaxPosition` / `ptMaxSize`；
  - 测试：`maximized_minmax_respects_work_area_on_primary_and_secondary_monitors`、`clamp_maximized_client_rect_trims_invisible_resize_frame`、`center_in_work_area_secondary_monitors`。

### #14 既有反馈与追加需求

**已实现部分**：
- **最大化一致性**：标题栏双击由 DefWindowProc 触发 `SC_MAXIMIZE`，按钮调用 `toggle_maximize_window` 发送 `SC_MAXIMIZE`，两者共用 `WM_GETMINMAXINFO` / `WM_NCCALCSIZE` 裁剪路径，避免“按钮最大化留白”的不一致。
- **ESC = 关闭窗口**：`settings.esc_closes_window` 默认 `true`；`main.rs::on_key_down` 在无更高优先级浮层消费 ESC 时执行关闭流程；设置页可关闭。
- **内存清理全局热键**：`settings.memory_clean_hotkey` 持久化，`hotkey.rs::set_memory_clean_hotkey` 注册，`on_memory_clean_hotkey` 触发清理并按触发器显示托盘通知。

**未实现部分**：
- 评论区追加的 OpenArk「系统热键」跨进程列表查询需要内核驱动或全局键盘钩子/未公开内核结构，当前 Velt 零驱动架构无法仅靠公开 Win32 API 可靠实现；owner 已回复需评估，本轮未引入驱动。

## 3. 未改动的边界与已知取舍

- #42 的通配符仅支持 `*` / `?` 简单 glob；不引入正则引擎与第三方 `regex` 依赖。
- #41 的 TrafficMonitor 样式是开放式设计请求，现有三套任务栏布局（紧凑单行 / 双行微排 / 分区双段）已覆盖单行与双行文本诉求，不擅自新增第四套未确认视觉模板。
- #14 的驱动级热键枚举属于新功能，涉及内核驱动方案与安全边界，需单独设计评审。

## 4. 验证结果（本轮）

编译检查（0 errors / 0 warnings）：

- `cargo check --bin velt`
- `cargo check -p velt-app --bin velt --no-default-features --features theme-fluent`
- `cargo check -p velt-app --bin velt --no-default-features --features theme-neutral`
- `cargo check -p velt-app --bin velt --features plus`

测试：

- `cargo test -p velt-ui --lib --features plus -- --test-threads=4`：162 passed，0 failed，8 ignored
- `cargo test -p velt-core -- --test-threads=4`：327 passed，0 failed，4 ignored
- `cargo test -p velt-state -- --test-threads=4`：140 passed，0 failed
- `cargo test -p velt-win32 --lib -- --test-threads=1`：46 passed，0 failed
- `cargo test -p velt-app --features plus -- --test-threads=4`：83 passed，0 failed
- `cargo test -p velt-app -- --test-threads=4`：76 passed，0 failed

新增回归测试：

- 侧栏状态往返：`sidebar_and_taskbar_monitor_state_clamp_and_round_trip`、`sidebar_state_round_trips_through_fluent_and_neutral_layout`
- 进程键入定位：`isolated_input_type_to_locate_selects_process_by_name_prefix`
- 通配符搜索：`process_search_supports_glob_wildcards_without_changing_literal_search`
- 任务栏自定义工具栏/窄槽：`custom_toolbar_span_is_reserved_and_crowded_taskbar_still_shows_pill`