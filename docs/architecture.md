# Velt 架构与主题系统

本文说明当前工作区的代码结构、主题/版本 Feature Matrix、Velt+ 能力边界、内嵌 VeltService 设计与本地验证方式。

## 1. 工作区结构

仓库为六 Crate Cargo Workspace（`resolver = "2"`，Rust Edition 2024）：

```text
crates/
├── velt-core   # Windows 采样与系统操作、配置持久化、i18n、更新器、plus 后端模块
├── velt-state  # 纯 Rust 快照状态仓、进程分组/树投影、历史记录、搜索过滤、异常引擎
├── velt-win32  # 无边框 Win32 窗口、Per-Monitor V2 DPI、托盘、UIA 任务栏停靠、全局热键
├── velt-ui     # Direct2D/DirectWrite 渲染、主题目录、页面、浮窗、任务栏组件、弹窗
├── velt-app    # 桌面入口、消息循环、后台 worker、CLI/引导、内嵌 VeltService
└── velt-setup  # 原生 Fluent 安装/卸载程序（LZMS 负载与 IFEO 生命周期）
```

> 旧版独立的 `crates/velt-service` 已删除，其 Windows 服务实现统一迁入
> `crates/velt-app/src/service.rs`，Velt+ 不再依赖或分发 `velt-service.exe`。

### 关键依赖方向

- `velt-core` 不依赖 UI 与窗口代码；`plus` 后端模块只在 `--features plus` 时编译。
- `velt-state` 不调用 Win32，便于单元测试与零分配帧验证。
- `velt-win32` 负责系统边界：窗口、托盘、任务栏几何/停靠、全局热键、显示器枚举。
- `velt-ui` 使用 `ThemeStyle` / `ThemeTokens` 静态分发，不持有业务状态机；所有主题共用同一套业务 Page/State/Action。
- `velt-app` 负责把 Win32 事件、后台数据、UI Action 与设置持久化连接起来。

## 2. 主题目录与静态分发

```text
crates/velt-ui/src/themes/
├── mod.rs          # ThemeId / ThemeStyle / ThemeTokens / ThemeBackdrop
├── curtain.rs      # Velt+ 运行时主题切换幕布动画
├── style_picker.rs # 主题选择器样式
├── velt_paper/     # Paper：极简纯白/深色 + Cobalt Blue
├── fluent/         # WinUI 3 / Fluent 2：Mica 分层、分组导航、Fluent 组件与页面
└── neutral/        # Neutral：极简灰平面卡片、描边控件、紧凑导航与设置页
```

- **Theme 抽象**：`ThemeTokens` 保存背景层级、卡片、边框、文字层级、强调色/`--peak`、语义色、圆角、阴影与字体参数；`ThemeStyle` 提供 `ThemeBackdrop`（纯色 / Mica / Flat）等能力查询。
- **零热帧堆分配**：渲染路径与主题查询使用 `enum` 静态分发、`Copy` 颜色/尺寸和 `&'static` 数据，不引入 `String`/`Vec`/`Box<dyn ...>`。`allocation_tests` 与 `warmed_frames_do_not_allocate_rust_heap_storage` 覆盖热帧零分配约束。
- **业务复用**：三套主题共用进程、性能、启动项、用户、服务、占用与端口、内存清理、设置、内核（Plus）等页面数据与交互 Action；主题只负责视觉/布局差异。
- **主题切换动画**：Velt+ 开启 `theme-switcher` 后，`begin_theme_switch` 驱动切肤幕布；浮窗与任务栏通过 `WidgetThemeTransition` 同步过渡（Fluent 中心展开、Neutral 自下而上、Paper 横向）。
- **侧栏折叠持久化**：Fluent / Neutral 左侧导航支持展开/图标栏切换；`settings.json` 的 `sidebar_state`（`0` 自动、`1` 展开、`2` 紧凑）在用户切换时写回，启动时恢复。Paper 为顶部横向导航，无左侧栏。

### 新增主题约定

1. 在 `themes/<name>/` 独立目录实现 tokens/frame/pages/widgets；
2. 在 `velt-ui` 与 `velt-app` 的 `Cargo.toml` 注册 `theme-<name>` feature，并加入 `theme-all`；
3. 在 `ThemeId` / `ThemeStyle` / `ThemeTokens` 增加对应分支；
4. 设置页通过 `#[cfg(feature = "theme-switcher")]` 决定是否显示切换器；
5. 保证单主题、全部主题、Plus 三种组合均 0 errors / 0 warnings；
6. 为所有页面、弹窗、浮窗（Compact/Card/Micro/Ring）与任务栏（CompactSingle/DualRow/SplitDual/竖向）补回归测试。

## 3. Feature Matrix

`crates/velt-app/Cargo.toml`：

```toml
default = ["theme-paper"]
theme-paper = ["velt-ui/theme-paper"]
theme-fluent = ["velt-ui/theme-fluent"]
theme-neutral = ["velt-ui/theme-neutral"]
theme-switcher = ["velt-ui/theme-switcher"]
theme-all = ["theme-paper", "theme-fluent", "theme-neutral", "theme-switcher"]
plus = ["theme-all", "velt-core/plus", "velt-ui/plus"]
```

其他 crate：

- `velt-core/Cargo.toml`：`plus = []`
- `velt-ui/Cargo.toml`：`plus = ["velt-core/plus"]`，主题 feature 控制各自模块编译
- 未启用任何 `theme-*` feature 时 `velt-ui` 通过 `compile_error!` 给出明确错误

| 组合 | 编译内容 |
| :--- | :--- |
| 默认 / `--no-default-features --features theme-paper` | 仅 Paper 主题，无主题切换器，无 Plus |
| `--features theme-fluent` | 仅启用 Fluent 主题（Neutral 构建按源码 cfg 复用部分 Fluent kit 模块，不启用 Fluent 专属页面与主题特性） |
| `--features theme-neutral` | 仅 Neutral 主题 |
| `--features theme-all` | 三套主题 + 切换器，不含 Plus 后端 |
| `--features plus` | 三套主题 + 切换器 + 全部 Plus 后端/UI/服务/驱动引导 |

## 4. Velt+ 能力分布

| 能力 | 代码位置（主） | 说明 |
| :--- | :--- | :--- |
| ETW 实时诊断 / 驱动与内核池审计 | `velt-core/src/plus/{etw_diag,kernel_audit}.rs`、`velt-ui/src/plus/pages.rs`、`velt-app/src/actions/plus.rs` | 独立 `kernel` Tab，含子标签、30s Watchdog、驱动过滤、Pool Tag 对比、Big Pool |
| 离开模式 / Webhook 告警 / 电源动作 | `velt-core/src/plus/away_alerts.rs`、设置页 Plus 分组 | 规则持久化、DPAPI 密钥、8 种预设、测试推送、触发动作 |
| 原生传感器 / PawnIO | `velt-core/src/plus/sensors.rs`、`velt-ui/src/onboarding.rs`、`velt-app/src/actions/plus.rs` | CPU/GPU 原生封装，PawnIO 下载+SHA-256 校验安装 |
| 深度内存清单 | `velt-core/src/plus/memory_list.rs`、`velt-ui/src/tabs/memory_cleaner.rs` | Standby/Modified/Combine 等控制开关与内存场扫描联动 |
| 进程提权/保护 | `velt-app/src/actions/plus.rs`、`crates/velt-ui/src/plus/`、三主题进程页 | PPL/WinTcb 微标、强关句柄、Token 特权、运行身份、完成后通知入口 |
| 内嵌 VeltService | `crates/velt-app/src/service.rs`、`velt-core/src/plus/ipc.rs` | 主程序同时是 GUI 与服务宿主 |
| 主题切换器与切肤动画 | `velt-ui/src/themes/{curtain,style_picker}.rs`、`velt-ui/src/tabs/settings.rs` | 仅 `theme-switcher`（`plus` 或 `theme-all`）编译 |

### UI/Plus 依赖约束

- `velt-ui/src/plus/` 不得依赖仅在 `theme-fluent` 下编译的模块；跨主题的 Plus 页面通过 `VeltUi` 公共接口与当前 `Theme` 渲染。
- 三主题的 Plus 页面/弹窗/图标逻辑分别在各主题目录内实现或通过公共组件实现，避免单主题构建缺符号。

## 5. 内嵌 VeltService

`crates/velt-app/src/service.rs` 将原先独立的 `velt-service` 合并进 `velt.exe`：

- 解析入口位于 `main()` 最前，命中 `--service*` 后直接进入服务 CLI，不进行设置加载、单实例锁、DPI 或 GUI 初始化。
- 服务注册路径格式：

  ```text
  "C:\Path\To\velt.exe" --service
  ```

- 支持的参数：

  | 参数 | 作用 |
  | :--- | :--- |
  | `--service` | SCM 调用的服务入口 |
  | `--service-console` | 前台调试运行双命名管道服务器 |
  | `--service-install [--start]` | 创建/更新服务注册（LocalSystem、AutoStart），并可立即启动 |
  | `--service-uninstall` | 停止并删除服务注册 |
  | `--service-status` | 查询 SCM 状态 |
  | `--service-help` | 显示帮助 |

- **旧注册迁移**：若系统已存在旧 `VeltService` 注册指向 `velt-service.exe`，`--service-install --start` 会先停止旧服务、等待退出、用 `ChangeServiceConfigW` 改为 `"velt.exe" --service`，再启动新实例。
- **启动自动更新**：Velt+ 启动时会在后台比对已安装服务的注册路径、运行中服务启动时捕获的二进制指纹（`QueryServiceBuild` IPC）与当前 `velt.exe`。若检测到旧注册路径或旧构建，会自动调用提权助手执行 `--service-install [--start]` 并验证新服务指纹；仅在已安装服务过期时触发一次 UAC，不会在未安装服务时擅自安装。`QueryServiceBuild` 仅为只读请求且保持旧版 `Pong` 协议不变，兼容旧客户端。
- 两个本地 Named Pipe：
  - 特权管道：`\\.\pipe\VeltPlusServiceV1`（`LocalSystem` + `BUILTIN\Administrators`）
  - 只读管道：`\\.\pipe\VeltPlusServiceReadOnlyV1`（交互用户只读查询）
- 设置页安装/卸载通过 `run_elevated_exe_and_wait` 启动当前 `velt.exe` 的 `--service-install --start` / `--service-uninstall`，并轮询命名管道验证结果。
- 安装器与构建脚本不再构建或复制 `velt-service.exe`；`scripts/build-themes.ps1` 的 Velt+ 输出只包含 `dist/velt-plus/velt.exe`。

## 6. 任务栏与浮窗几何

- **浮窗**：尺寸按 `theme` + `PillDisplayConfig` 通过 `pill_dimensions_for_theme` 静态分派；主题专属尺寸函数位于 `themes/fluent/widgets.rs`、`themes/neutral/widgets.rs`，Paper 保持原固定尺寸基线。
- **任务栏**：`taskbar_dimensions_for_theme` 适配三套主题的单行/双行/分区双段与竖向布局；UIA 缓存 + `ToolbarWindow32` 自定义工具栏识别共同生成占用区间。
- **多显示器**：`TaskbarTarget::resolve` 按窗口类查找任务栏。编号 0 始终保留给主任务栏，副屏按屏幕坐标从 1 开始编号。副屏编号失效时临时回退主屏，不覆盖 `taskbar_display_monitor`；主任务栏暂缺时不将副屏挪到 0。每次布局从同一窗口取得方向、DPI 和停靠区域。
- **切窗与重绘**：`TaskbarTopmostGuard` 监听前台窗口和 Explorer 鼠标捕获变化，只在读数被目标任务栏盖住时调整相对层级。隐藏读数或退出时释放监听。Direct2D 绘制失败后，在 `EndPaint` 之后请求一次补绘，直到成功绘制才允许再次重试。
- **自定义工具栏/窄槽**：无 UIA 结果时使用工具栏占用/空占用几何；若所有空闲槽均小于 48px，降级使用最宽 ≥24px 槽位，避免状态栏直接消失。

## 7. 最近 Issue 修复落点

| Issue | 关键落点 |
| :--- | :--- |
| #43 | `settings.rs::sidebar_state`、`VeltUi::{set_sidebar_state, sidebar_state}`、`actions/settings.rs::FluentToggleNav` |
| #42 | `main.rs::type_select_process`、`velt-state::row_matches_filter`（`*` / `?` 通配符） |
| #41 | `taskbar_display_monitor`、`pill.rs` 多显示器查询函数、三主题任务栏设置行 |
| #40 | `pill.rs::taskbar_toolbar_intervals`、几何回退与窄槽降级 |
| #39 | `velt-win32/src/lib.rs` `WM_GETMINMAXINFO` / `WM_NCCALCSIZE` 工作区裁剪（既有修复，本轮复核确认） |
| #14 | ESC 关闭、内存清理全局热键、最大化统一 `SC_MAXIMIZE`（既有修复确认）；跨进程热键列表查询仍依赖驱动 |

详细逐条核对见 [issue-audit.md](issue-audit.md)。

## 8. 构建与验证

### 4 套必需编译检查

```powershell
cargo check --bin velt
cargo check -p velt-app --bin velt --no-default-features --features theme-fluent
cargo check -p velt-app --bin velt --no-default-features --features theme-neutral
cargo check -p velt-app --bin velt --features plus
```

### 测试

```powershell
cargo test -p velt-core -- --test-threads=4
cargo test -p velt-state -- --test-threads=4
cargo test -p velt-win32 --lib -- --test-threads=1
cargo test -p velt-ui --lib --features plus -- --test-threads=4
cargo test -p velt-app -- --test-threads=4
cargo test -p velt-app --features plus -- --test-threads=4
```

### 一键构建脚本

```powershell
./scripts/build-themes.ps1 -Theme fluent
./scripts/build-themes.ps1 -Plus
./scripts/build-themes.ps1 -All
```

输出目录：

- `dist/velt-paper/velt.exe`
- `dist/velt-fluent/velt.exe`
- `dist/velt-neutral/velt.exe`
- `dist/velt-plus/velt.exe`

脚本使用独立 `target/theme-*` / `target/velt-plus` 目录，避免 feature 合并污染。
## 9. 组件层与输入框边界（2026-12-27 更新）

本轮在保持三主题视觉/行为一致的前提下，将文本输入从 `VeltUi` 的零散字段与按输入复制的 match 分支中抽离为独立组件，并补上原版应用图标的统一渲染。

### 9.1 目录与职责

```text
crates/velt-ui/src/
├── components/
│   ├── mod.rs          # 组件导出
│   ├── scroll.rs       # 滚动/水平滚动状态与滚动条绘制
│   ├── table.rs        # 表格内联行操作绘制辅助
│   ├── widgets.rs      # 无状态控件绘制（按钮、卡片、开关、文本内容等）
│   └── text_input.rs   # 纯文本输入状态机（不依赖 VeltUi/AppState/Direct2D/UiAction）
├── brand_icon.rs       # 嵌入 assets/velt-icon.svg 并栅格化为 RGBA
├── input_host.rs       # VeltUi 与纯输入组件之间的宿主适配（布局、拖选、编辑路由）
├── ui_util.rs          # 纯格式化 / 布局 / 数值辅助（不依赖 VeltUi/AppState/UiAction）
├── ui_action.rs        # UiAction / DoubleClickAction 交互动作枚举
├── ui_ctor.rs          # VeltUi 构造与默认状态初始化
├── ui_state_ops.rs     # VeltUi 页签/历史/启动项/服务/会话/进程数据同步
├── ui_shell.rs         # VeltUi 窗口壳/主题/语言/资源生命周期
├── ui_feedback.rs      # VeltUi toast/右键菜单状态/确认框/悬停反馈
├── scroll_ops.rs       # VeltUi 滚动/缩放拖拽/指标排序拖拽/列分隔线
├── paint.rs            # VeltUi 顶层绘制入口与 Paper 主题绘制
├── ui_misc.rs          # VeltUi 清理动画/折叠组/滚动文本/页头/命令面板建议
├── dialogs.rs          # 模态框、命令面板、右键菜单绘制（impl VeltUi）
├── header.rs           # 标题栏、更新弹窗、窗口控制按钮绘制（impl VeltUi）
├── animations.rs       # 主题过渡、滑块、弹层/菜单淡入与定时器推进（impl VeltUi）
├── context_menu.rs     # 右键菜单目标解析与打开（impl VeltUi）
├── lib_tests.rs        # lib.rs 单元测试入口（子模块位于 lib_tests/）
├── pill_tests.rs       # pill.rs 单元测试（从生产模块外移）
├── painter_tests.rs    # painter.rs 单元测试（从生产模块外移）
├── accessibility_tests.rs # accessibility.rs 单元测试（从生产模块外移）
├── themes/
│   └── shared/         # Fluent/Neutral 共用 kit、widgets、graph、tokens、管理页与 toast
└── lib.rs              # VeltUi 公共类型、字段定义、纯辅助与模块声明
```

### 9.2 文本输入组件契约

- **`FocusedInput`**：逻辑焦点（Search / RuleInput / RuleMemory / CustomAccent / SettingsSearch / HunterFile / HunterPort / RunInput / Plus*）。
- **`InputSlot`**：固定 11 槽存储索引（包含 `Palette`；Plus 槽位在非 Plus 构建中也保留，避免 cfg 改变索引）；`FocusedInput::slot()` 做映射。
- **`TextField`**：单输入独立状态：
  - `caret`（支持 `CARET_END` 哨兵，首次编辑/同步时夹到文本末端）、`sel_anchor`、`selected_all`、`dragging`；
  - 统一编辑 API：`insert_str/insert_char/pop_char/pop_word/delete_forward/delete_selection/move_caret/insert_hex_*`；
  - 统一鼠标 API：`begin_drag/drag_to/end_drag`；拖选跨 UTF-8 边界安全，单击无位移时收起为 caret。
- **`TextInputManager`**：按 `InputSlot` 持有独立 `TextField`；`focus(slot)` 清空其他槽位的选区与拖拽并重置目标 caret，`dragging_slot()` 供鼠标移动路由使用。
- **不依赖底层功能**：`components/text_input.rs` 只依赖标准库和 `FocusedInput` 自身定义，不引用 `VeltUi`、`AppState`、`velt-core` 业务模块、Direct2D/DirectWrite 或 `UiAction`；组件测试在无窗口环境下即可验证编辑、拖选、UTF-8 边界和槽位隔离。

### 9.3 宿主适配层（`input_host.rs` + `VeltUi`）

输入框的宿主适配方法已从 `lib.rs` 外移到独立子模块 `input_host.rs`（同为一个 `impl VeltUi` 块），`lib.rs` 只保留字段声明、绘制编排和业务动作分发。

- 字段：`text_inputs: TextInputManager`、`text_input_layouts: [TextInputLayout; InputSlot::COUNT]`、`text_input_overflow: [Cell<f32>; InputSlot::COUNT]`；每帧绘制开始清空 layout 表。
- 绘制：`TextInputSpec` 显式携带 `input: InputSlot`；`draw_text_input` 注册当前帧点击矩形/文本区域，再由 `draw_input_text` 把对应槽位状态交给 `widgets::draw_text_with_caret_sel`。Paper 顶栏搜索、Fluent/Neutral `kit::text_box`、设置页、Hunter、Plus 输入、Palette、Run 弹窗统一走这一路径。
- 编辑：`edit_active_text` 根据 `palette_open`/`focused_input` 解析活动槽位并路由到对应 `String`，编辑后统一处理滚动复位、Palette 选中复位、Plus Webhook 保存状态标记。
- 鼠标：`start_text_input_drag/update_text_input_drag/stop_text_input_drag/double_click_text_input` 对所有注册输入生效；`allowed_text_input_slot` 保证 Palette 只接收 Palette 槽、Run 弹窗只接收 RunInput 槽、其他 overlay/menu 打开时不穿透到底层输入；`start_search_drag` 保留兼容入口。
- 键盘与剪贴板：`move_focused_caret/delete_forward_focused_text/select_all_focused_text/focused_text_selection/cut_focused_selection/delete_selected_focused_text` 统一服务全部输入；`main.rs::handle_text_caret_key` 统一处理方向键/Home/End/Delete/Shift 选区。
- 绘制内容：移除 `text_selected_all` 与 `search_state` 特例，`draw_text_with_caret_sel` 始终按槽位绘制光标、选区、横向 overflow 和 IME 锚点。

### 9.4 原版应用图标

- Fluent 标题栏和 Neutral 侧栏通过 `Painter::draw_velt_logo` 共用 Direct2D 位图缓存。`brand_icon.rs` 嵌入 `assets/velt-icon.svg`，首次使用时栅格化为 128×128 RGBA，不引入 `resvg` 或 `usvg`。
- Paper 顶栏由 `draw_paper_wordmark` 绘制。图标、名称和版本标签属于窗口拖动区，不注册点击动作或绘制悬停底色。`PaperMark` 只在收到新采样时推进四柱波峰，按当前帧柱高平滑交接强调色。波峰是品牌动效，不代表资源占用排名；实际数据以指标卡和表格为准。

### 9.5 其他组件的边界现状

| 组件模块 | 不依赖 | 仍依赖 | 说明 |
|---|---|---|---|
| `components/scroll.rs` | VeltUi/AppState/Win32/core | `Painter`/`Theme`、`HitRegion` 等 UI 类型 | 纯状态+绘制，可由测试直接驱动 |
| `components/table.rs` | VeltUi/AppState/core | `Painter`/`Theme`、`UiAction`/`HitRegion` | 需要后续将 `UiAction` 从组件层抽象为泛型回调/路由 key，才算完全脱离动作枚举 |
| `components/widgets.rs` | VeltUi/AppState/core | `Painter`/`Theme`、`UiAction`/`HitRegion` | 同上；文本内容绘制已改为按槽位状态入参，不再依赖搜索专用字段 |
| `components/text_input.rs` | 全部宿主/渲染/动作类型 | 无（仅 std + 自身枚举） | 本轮重点解耦对象 |

主题层的公共边界已在本轮进一步收紧：

- `themes/neutral/**` 不再出现任何 `themes::fluent` 引用；Neutral 与 Fluent 共用的 `kit`、`widgets`、`graph`、`tokens`、管理页（`memory` / `ports` / `services` / `startup` / `users`）以及 toast 已迁至 `themes/shared/**`，由两边直接组合；
- Fluent 专属的 `frame` 仅在 `theme-fluent` 下编译；`themes/fluent/actions.rs` 承载 `apply_fluent_action`，在 `theme-fluent` 或 `theme-neutral` 下均可编译，因此 Neutral 构建无需编译 Fluent frame 也能处理导航动作；`processes` / `settings` 页面与 Fluent 性能页主体按 `theme-fluent` 条件编译；
- 本地化辅助统一为 `velt_core::i18n::choose(zh, en)` 与 `velt_core::i18n::is_en()`；共享主题 `tr(zh, en)`、`style_picker::tr` 与 `shared::kit::is_en` 均委托核心实现；Velt+ `plus/pages.rs` 的辅助函数改名为 `tr_en_zh(en, zh)`，消除参数顺序歧义；
- 设置分类索引 3 改为 `tabs::settings::SETTINGS_CAT_MONITORING`（其余分类常量在 Neutral 设置分组中使用）。

仍待治理的全局耦合（详见 `code-quality-audit.md` §10–§11）：`VeltUi` 仍为单体控制器（宿主字段与大量 `draw_*` 仍在 `lib.rs`）、`UiAction` 仍混有主题展示细节、`feature = "plus"` 仍渗透业务层、共享页面仍通过 `VeltUi.fluent` 保存页面局部状态（未拆为通用页面状态）。