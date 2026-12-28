# Velt 代码质量深度审计报告

> **历史文档说明（2026-12-27 后续更新）**：本报告基于当时 7 个 crate（含独立 `velt-service`）的静态快照，保留原文以记录审计过程。后续 `crates/velt-service` 已删除并内嵌为 `crates/velt-app/src/service.rs`（6 个 crate），主题目录扩展为 `themes/{velt_paper,fluent,neutral}` 并加入 `plus` 门控；现行架构见 [architecture.md](architecture.md)，最新 GitHub Issue 修复见 [issue-audit.md](issue-audit.md)。

> 审计对象：`D:\Project\Velt`（分支 `feat/new-ui`，当前未提交工作区）  
> 审计时间：2026-12-27 15:02（以当前磁盘快照为准，行号可能随后续修改漂移）  
> 审计范围：`crates/` 下 7 个 crate 的全部 156 个 `.rs` 文件，共 159,323 行  
> 审计基准：`CONTRIBUTING.md` 工程规范、`rustfmt.toml`、Rust API Guidelines、Rustonomicon `SAFETY` 约定  
> 工作内容：仅做静态审查与工具检查，**未修改任何源代码**

---

## 1. 执行摘要

### 1.1 总体判断

Velt 的**功能基线是健康的**：分层方向（core / state / win32 / ui / app）清楚，`velt-state` 保持纯 Rust，零警告编译和测试基线可以保持，`SAFETY` 注释覆盖率总体较高。  
但当前工作区存在明显的**可维护性风险**，主要集中在：

1. **两个上帝对象**：`VeltUi`（372 个字段）和 `VeltApp`（76 个字段）分别坐落在 13,080 行和 9,747 行的单文件中。
2. **Feature 条件编译穿透业务层**：约 314 行 `feature = "plus"` 分布在 3 个 crate；`MetricMask` 甚至随 Feature 在 `u8` / `u16` 间切换。
3. **主题隔离不完整**：Neutral 直接导入 Fluent 的 `kit`、`widgets`、`pages`、`tokens`，并复用 `self.fluent.page_tab`。
4. **展示层动作反向污染应用层**：`UiAction` 有约 305 个变体，其中至少 49 个是 Fluent / Neutral / Plus 的展示细节，应用层 Action 处理函数中充斥着 `cfg` 空分支和 `let _ =`。
5. **超长函数集中**：3,950 个函数中，240 个超过 100 行，85 个超过 200 行，34 个超过 400 行，9 个超过 800 行；最长 `draw_performance_tab` 1,700 行。
6. **注释规范存在“数量够但质量参差”**：约 3,958 行注释、1,226 条 `SAFETY` 注释，但仍有 31 个文件缺模块文档，14 个 `unsafe` 块未通过 Clippy 的 `undocumented_unsafe_blocks` 检查，并存在多处 Velt+ 改动后未同步的“3-step / 3-dot”过时注释。
7. **本地化体系分裂**：3 个同名 `tr()` 帮助函数参数顺序相反；`velt-ui` 非测试代码中仍有 896 个含中文的字符串字面量，并且全仓有 53 处直接比较 `current_lang()`。
8. **工程门禁未落地**：`cargo fmt --all --check` 失败（55 个文件、672 个 diff hunk）；`CONTRIBUTING.md` 要求的 Clippy 命令在 `velt-core` 即失败。
9. **无用/遗留代码**：33 个 `pub` / `pub(crate)` 函数在工作区内零引用；38 处 `#[allow(dead_code)]`；兼容别名（`leak.rs`、`theme.rs` 门面）仍作为主路径；CPU 频率计算保留旧包装函数 `compute_live_mhz`（仅旧测试引用）。
10. **未完成/占位实现**：PawnIO `PawnIoSession` 的 `open/load_module/execute` 整套 API 已实现但工作区零调用，`query_hardware_sensors` 只探测状态并读取 AMD/Intel GPU，与 UI「解锁 CPU 温度/功耗/风扇」文案不匹配；生产 UI 中存在 56 处占位 `let _ = …`、`metric_total_into` 等返回空值的桩算法，以及 12 个被 `#[ignore]` 的手工/真机测试。

### 1.2 风险评级

| 维度 | 风险级别 | 说明 |
|---|---|---|
| 架构耦合 | **高** | 上帝对象、Feature 条件编译渗透、主题反向依赖 |
| 注释规范 | **中高** | SAFETY 有缺口、过时注释、语言混杂、公共 API 文档不足 |
| 可读性 | **高** | 大量数百至上千行函数、布尔参数、`allow` 压制、空桩 |
| 工具门禁 | **高** | `rustfmt --check` 与 `CONTRIBUTING.md` 的 Clippy 命令当前均不通过 |
| 运行时正确性风险 | **低—中** | 生产路径 `unwrap/expect` 很少（仅 `app/main.rs` 收尾线程 slot 2 处），未发现遗留 TODO/FIXME |

### 1.3 核心量化指标

| 指标 | 数值 | 备注 |
|---|---:|---|
| `.rs` 文件 | 156 | `crates/` 全部源文件（含测试模块） |
| 总行数 | 159,323 | 含空行与测试 |
| 扫描函数数 | 3,950 | 含测试函数，花括号匹配近似统计 |
| >100 行函数 | 240（6.1%） | — |
| >200 行函数 | 85 | — |
| >400 行函数 | 34 | — |
| >800 行函数 | 9 | — |
| 最长函数 | 1,700 行 | `velt-ui/src/tabs/performance.rs::draw_performance_tab` |
| `VeltUi` 字段数 | 372 | `velt-ui/src/lib.rs:1015` |
| `VeltApp` 字段数 | 76 | `velt-app/src/main.rs:1198` |
| `VeltSettings` 字段数 | 69 | `velt-core/src/settings.rs:753` |
| `UiAction` 变体数 | ~305 | `velt-ui/src/lib.rs:335–677` |
| `feature = "plus"` 出现 | 314 行 | core 40 / ui 188 / app 86 |
| 主题 Feature 条件行 | 120 行 | ui 107 / app 13 |
| `unsafe` 标记 | 1,239 | 近似的 `unsafe {` / `unsafe fn` 计数 |
| `// SAFETY:` 注释 | 1,226 | 总量接近，但仍有缺口 |
| 缺就近 SAFETY 的 unsafe | 18（启发式） | Clippy 对 `velt-core` 报 14 处 |
| `#[allow(dead_code)]` | 38 | 包含旧路径与未用 token |
| `#[allow(clippy::too_many_arguments)]` | 42 | `components/widgets.rs` 11、`pill.rs` 7、`lib.rs` 6 |
| 行注释总量 | 3,958 | `//` / `///` / `//!` 行 |
| 缺模块文档 `//!` 的文件 | 31 / 156（19.9%） | 部分为测试辅助文件 |
| 公共 API 带 `///` 比例 | 439 / 1,384（31.7%） | 启发式统计，含 `pub` 项 |
| 非测试 UI 内中文字符串字面量 | 896 | 主要分布在 Plus/Fluent 页面 |
| `current_lang() ==` 比较 | 53 处 | 12 个文件 |
| `cargo fmt --all --check` | 失败 | 55 个文件、672 个 diff hunk |
| `CONTRIBUTING.md` Clippy 命令 | 失败 | `velt-core`：14 个未注释 unsafe + 1 个 collapsible_if |
| 零引用 `pub` / `pub(crate)` 函数 | 33 | 工作区内仅定义、无调用点 |
| 占位 `let _ = var/tuple/const` 语句 | 56 | 生产代码，排除测试/截图；疑似未完成/原型遗留 |
| `#[ignore]` 测试 | 12 | 4 个真机探针 + 8 个手工截图生成器 |
| 空函数体 | 77 | 73 个 Win32 EventSink 默认回调；4 个包括 cfg 空桩与有意的对比度 no-op |
| 生产 `unreachable!()` | 6 | 另 12 处在测试模块内，不计入运行时风险 |

---

## 2. 仓库架构与边界现状

### 2.1 依赖方向

```text
velt-core（Windows 底层遥测、进程/服务/网络控制、i18n、settings）
   ▲
   ├── velt-state（纯 Rust 状态/历史/树构建，0 windows 依赖、0 unsafe）
   ├── velt-win32（窗口壳、DPI、IME、托盘、Pill 窗口、弹出菜单；依赖 core）
   └── velt-ui（Taffy 布局、Direct2D/DirectWrite、三主题页面）
          ▲
          └── velt-app（主程序编排：core + state + win32 + ui）
velt-service（仅 Plus；依赖 velt-core/plus）
velt-setup（独立安装器，不依赖 Velt workspace crates）
```

### 2.2 各 crate 量化画像

> 说明：统计范围为 `crates/<crate>` 下所有 `.rs` 文件（含测试模块）；函数数来自花括号扫描器；`pub` 文档率是“定义前 6 行内出现 `///`”的启发式统计，适用于横向趋势判断，不等同 rustdoc 完整覆盖率。

| Crate | 文件数 | 行数 | 函数数 | 公共项（带 ///） | 注释行 | unsafe / SAFETY | 缺就近 SAFETY | plus cfg | theme cfg | dead_code / too_many_args |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `velt-core` | 54 | 49,208 | 1,506 | 593（269，45%） | 1,740 | 719 / 711 | 13（Clippy 报 14） | 40 | 0 | 0 / 1 |
| `velt-state` | 8 | 9,279 | 355 | 179（37，21%） | 153 | 0 / 0 | 0 | 0 | 0 | 0 / 0 |
| `velt-win32` | 5 | 7,564 | 335 | 96（19，20%） | 295 | 198 / 197 | 0 | 0 | 0 | 0 / 0 |
| `velt-ui` | 64 | 69,275 | 1,215 | 451（111，25%） | 1,411 | 205 / 200 | 5 | 188 | 107 | 37 / 41 |
| `velt-app` | 12 | 17,933 | 336 | 7（1，14%） | 189 | 20 / 20 | 0 | 86 | 13 | 0 / 0 |
| `velt-setup` | 12 | 5,377 | 183 | 58（2，3%） | 136 | 77 / 77 | 0 | 0 | 0 | 0 / 0 |
| `velt-service` | 1 | 687 | 20 | 0 | 34 | 20 / 21 | 0 | 0 | 0 | 0 / 0 |
| **合计** | **156** | **159,323** | **3,950** | **1,384（439，32%）** | **3,958** | **1,239 / 1,226** | **18** | **314** | **120** | **37 / 42** |

### 2.3 架构边界符合度

| 规范（CONTRIBUTING） | 现状 | 结论 |
|---|---|---|
| `velt-core`：Windows 遥测/控制，不做 UI / Win32 窗口 | 无 `velt-ui` 依赖；含 183 处 `windows::*` 引用（NT/PDH/ETW/WinHTTP/Registry/Threading/Com 等） | **基本符合**；但底层 FFI 面很宽，安全审计成本高 |
| `velt-state`：纯 Rust、无 Win32 | `windows` 引用 0，`unsafe` 0 | **完全符合，可作为示范层** |
| `velt-win32`：窗口壳/DPI/IME/托盘/菜单 | 依赖 `velt-core` 的 `HotkeyConfig` 与 i18n 字符串 | **符合但存在逆向耦合**（平台壳依赖 core i18n） |
| `velt-ui`：Taffy + Direct2D/DirectWrite | 不依赖 `velt-win32`；主要用于 Direct2D/DirectWrite，`WindowsAndMessaging` 只在 `lib.rs` 测试段、`painter.rs` 少量客户区查询和 smoke tests | **方向上符合**；测试代码与业务混在 `lib.rs` 底部 |
| `velt-app`：桌面二进制编排 | 直接匹配大量主题/Plus `UiAction`，读写 `ui.plus.*`、`ui.settings_category` | **应用层被 UI 细节侵入** |

---

## 3. 耦合问题深度分析

### CP-01（高）上帝对象与单文件爆炸

**证据**

- `crates/velt-ui/src/lib.rs`：13,080 行、302 个函数、`VeltUi`（L1015 起）372 个字段；`UiAction`（L335–677）约 305 个变体。
  - `new_with_font_scale`：L1667–2072（406 行），一次性初始化全部页面/动画/弹窗/主题/Plus 字段。
  - `paint_paper_body`：L5916–6454（539 行），进入函数先手动清空 20+ 个每帧字段（L5919–5948）。
  - `draw_header`：L6720–7325（606 行）。
  - `open_context_menu_at`：L5151–5833（683 行）。
  - `tick_animations`：L4627–5120（494 行）。
  - `draw_sidebar`：L6455–6719（265 行），通过 `#[allow(dead_code)]` 保留的旧侧栏实现，仍按旧 7 项导航布局，未包含 `Kernel`。
  - 19 个 `impl VeltUi` 块分布在 lib、tabs、themes、accessibility、onboarding、overlay_navigation 等约 15 个文件中；“页面模块”并不是独立组件，而是往同一个 `VeltUi` 上挂方法。
- `crates/velt-app/src/main.rs`：9,747 行、233 个函数；`VeltApp`（L1198–1291）76 个字段；测试模块从 L6729 开始，约 3,000 行。
  - `on_key_down`：L4506–5219（714 行）。
  - `on_snapshot_ready`：L5325–5928（604 行）。
  - `start_workers`：L1556–1945（390 行）。
- `crates/velt-core/src/settings.rs`：3,165 行、99 个函数；`VeltSettings`（L753–826）69 个扁平字段。

**影响**

- 任意新页面/新特性都需要修改 `VeltUi` 字段表和多个大函数；新增每帧状态若漏掉 `paint_paper_body` 的初始清理，容易残留脏帧。
- `VeltApp` 同时拥有窗口宿主、Pill、Worker、DPI、更新、托盘、设置落盘与测试，职责边界难以通过阅读确认。
- 测试与源码同文件尾部，文件导航和 diff 审查成本高。

**建议**

1. 将 `VeltUi` 拆为 `UiState` 组合结构：
   - `PageState`（各页滚动/选中/展开/筛选）
   - `FrameScratch`（每帧 `hit_regions`、`dbl_regions`、文本 scratch、clip 区等）
   - `ShellState`（header/sidebar/nav/tab animation）
   - `OverlayState`（弹窗、右键菜单、toast、导览）
   - `ThemeState`（theme/curtain/style picker）
   - `PlusState`（已有 `PlusUiState`，继续边界化）
2. 将 `paint_paper_body` 拆为 `begin_frame()` + `layout_shell()` + `dispatch_page()` 三段，避免字段清理与业务绘制混写。
3. `main.rs` 拆分为 `window_host.rs`、`pill_host.rs`、`worker_host.rs`、`settings_sync.rs`、`update.rs`；测试迁至 `src/tests/` 或独立集成测试。
4. 删除旧 `draw_sidebar` 或迁入历史提交；不要让 dead code 与现役导航并存。

---

### CP-02（高）`plus` 条件编译渗透到核心数据模型与公共 UI

**证据**

- 全仓 `feature = "plus"` 314 行：`velt-core` 40、`velt-ui` 188、`velt-app` 86。
- `crates/velt-core/src/settings.rs:22–25`：
  ```rust
  #[cfg(feature = "plus")]
  pub type MetricMask = u16;
  #[cfg(not(feature = "plus"))]
  pub type MetricMask = u8;
  ```
- 同文件 L27–77：`METRIC_POWER` / `METRIC_FAN`、`METRIC_ALL_MASK`、`FLOATING_SUPPORTED_METRICS`、`TASKBAR_SUPPORTED_METRICS`、`WIDGET_METRIC_COUNT` 全部各写两套 cfg 分支。
- 同文件 L158–171：`WidgetMetric` 的 `Power` / `Fan` 变体被 `#[cfg(feature = "plus")]` 门控，导致：
  - UI 中所有 `WidgetMetric` 穷尽匹配需要按 Feature 适配；
  - 普通版与 Plus 版序列化/持久化 schema 可接受的值集合不同；
  - 测试中出现大量 `#[cfg(feature = "plus")]` 断言行（如 `settings.rs` 测试段的 Power/Fan 分支）。
- 条件编译产生空桩和哑变量：
  - `crates/velt-ui/src/tabs/processes.rs:3344` 非 Plus 版空 `draw_drawer_privileges`；L3348 起才是真实实现。
  - `crates/velt-app/src/actions/process.rs:413–422`、`:492` 使用 `let _ = (pid, created);` / `let _ = all;` / `let _ = bit;` 抑制未使用警告。
  - `crates/velt-app/src/actions/settings.rs:1690–1715` 对 Fluent/Neutral 动作整段 cfg 空转。
- 全仓 `#[cfg(feature = "plus")]` 数量最多的文件：`lib.rs` 73、`main.rs` 72、`core/settings.rs` 36、`pill.rs` 33、`tabs/processes.rs` 18。

**影响**

- 一个“产品版本能力差异”被编码成类型宽度差异和枚举集合差异，跨 crate 接口和测试被迫随 Feature 分裂；后续新增指标（例如显卡功耗、风扇）会继续复制大量 cfg。
- 单主题 / Plus 构建组合多，回归矩阵指数级增长（目前已经有默认、fluent、neutral、plus 等多项检查）。

**建议**

1. **保持数据模型稳定**：`MetricMask` 固定 `u16`（或新type `MetricBits(u16)`），`WidgetMetric` 永远包含全部变体；是否显示/支持由 `Capabilities` 运行时或静态常量表决定。
2. 若必须编译期裁剪，把 `cfg` 集中到 `velt-core/src/edition.rs` 和 `velt-ui/src/capabilities.rs`，业务 UI 通过 `Capabilities::POWER_SENSOR` 之类的 const 读取；禁止在 300+ 个业务位置散落 `cfg`。
3. 将持久化 schema 与产品能力解耦：普通版读到 `power`/`fan` 等未知字段时应保留/安全降级，而不是模型层面不存在该变体。
4. 用 `const fn`/枚举匹配替代空桩函数；至少把非 Plus 的 `draw_drawer_privileges` 存根从共享 UI 路径中移除。

---

### CP-03（高）Neutral 主题反向依赖 Fluent 实现，主题隔离未真正成立

**证据**

- `crates/velt-ui/src/themes/mod.rs:28–31`：注释写明 Fluent 模块为 Neutral 复用；`#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))] pub mod fluent;`。
- Neutral 多处直接导入 Fluent 内部模块：
  - `themes/neutral/frame.rs:6` → `crate::themes::fluent::kit`
  - `themes/neutral/pages.rs:5` → `crate::themes::fluent::pages`
  - `themes/neutral/performance.rs:8–11` → `fluent::graph`、`fluent::kit`、`fluent::pages::performance`、`fluent::tokens::RADIUS_XL`
  - `themes/neutral/processes.rs:8` → `fluent::kit`
  - `themes/neutral/settings.rs:6` → `fluent::kit`
  - `themes/neutral/state.rs:4` → `fluent::tokens::cubic_bezier`
  - `themes/neutral/widgets.rs:12–13` → `fluent::kit`、`fluent::widgets`
- `crates/velt-ui/src/lib.rs:2098–2104`：Neutral 切换 Tab 时写入 `self.fluent.page_tab = tab.nav_index() as u8;`，即 Neutral 借用 Fluent 的页面过渡状态字段。
- Neutral 的 `pages.rs` 分发直接调用 `pages::startup::draw`、`pages::users::draw`、`pages::services::draw`、`pages::ports::draw`、`pages::memory::draw`（全部来自 Fluent）。

**影响**

- Fluent 的 `kit` / `widgets` / `tokens` 任一签名或绘制语义变化都会破坏 Neutral；两个主题的视觉回归测试无法独立演进。
- Cargo Feature 组合 `theme-neutral` 必须顺带编译 Fluent 模块，违背“主题独立目录”的构建裁剪目标之一（虽然能编过，但依赖图并非真正独立）。
- 主题状态字段共享造成页面动画状态可能串用。

**建议**

1. 抽出 `themes/winui_common/` 或 `themes/fluent_kit/`：纯工具（`alpha`、`mix`、图标 `Icon`、字体常量 `NSM`、贝塞尔、基础输入控件），不包含 Fluent 页面和 Fluent 专属 token。
2. Fluent 与 Neutral 都依赖 common；**禁止 `themes/neutral` 引用 `crate::themes::fluent`**，可加 CI grep / dylint 规则。
3. Neutral 使用独立 `NeutralState`；如果共享状态字段，则提炼为 `SharedPageTransient`，而不是复用 `self.fluent`。

---

### CP-04（高）展示层 Action 反向侵入应用层，硬编码 UI 导航状态

**证据**

- `crates/velt-ui/src/lib.rs:335–677` 的 `UiAction` 约 305 个变体中，带主题/版本前缀的变体至少 49 个：
  - `Fluent*` 8 个（如 `FluentSettingsCat` L466）
  - `Neutral*` 10 个（如 `NeutralToggleChecked` L421）
  - `Plus*` 31 个（如 `PlusArmForceClose` L660）
- 应用层按 UI 实现细节分支：
  - `crates/velt-app/src/actions/process.rs:413–505`：`NeutralToggleChecked`、`NeutralSetAllChecked`、`NeutralClearChecked`、`NeutralBatchEfficiency`、`NeutralBatchEnd`、`NeutralToggleColumn`、`NeutralOpenColumnsMenu` 等动作直接操作 `ui.neutral_*`，非 Neutral 构建用 `let _ = ...` 吞掉参数。
  - `crates/velt-app/src/actions/settings.rs:1690–1715`：把 `FluentToggleNav`、`FluentCloseOverlayNav`、`FluentServiceView`、`FluentPortsScope`、`FluentSettingsCat` 等统一转发到 `ui.apply_fluent_action(action)`；非 Fluent/Neutral 构建 cfg 掉整块逻辑。
  - `crates/velt-app/src/actions/plus.rs:2256` 硬编码 `ui.settings_category = 3;`；L2262 再派发 `UiAction::FluentSettingsCat(3)`。数字 `3` 表示“监控与规则”分类，但没有任何具名常量或枚举保护。
  - `crates/velt-app/src/main.rs:2873–2874`、`:3889–3892` 直接判断 `ActiveTab::Kernel | ActiveTab::Performance | ActiveTab::Settings` 决定 Plus 刷新；`main.rs:1614–1622` 处理 `DrawerTab::Privileges` 时写死缓存查询分支。
- `crates/velt-app/src/actions/settings.rs` 的 `handle` 单函数 L382–1719（1,338 行）；`actions/plus.rs::handle` L1304–2309（1,006 行）；`actions/process.rs::handle` L175–1021（847 行）。

**影响**

- 新增一个主题页签或改一个设置分类布局，需要同时修改 `velt-ui` 的动作枚举、`velt-app` 的分发器、设置分类数字，以及多个主题的按钮绘制。
- 数字索引 `3` 与 `FluentSettingsCat(3)` 属于典型的“跨层隐式协议”，页面重排时容易出现跳错分类。
- `handle` 函数超过千行，分支上下文难追踪，且大量分支被 cfg 条件切成近空操作。

**建议**

1. 将 `UiAction` 按领域拆分：`AppAction`（启动/终止/刷新/设置变更）+ `UiNavigation`（仅 UI 内部）+ `ThemeInteraction`（仅 UI 内部）；应用层只接收领域命令。
2. “打开设置页并聚焦离开告警规则”：定义 `SettingsTarget::Monitoring` 枚举或 `const SETTINGS_CAT_MONITORING: usize`，由 UI 提供单一映射函数，禁止应用层写 `3`。
3. 每个 `actions/*.rs::handle` 按动作类别拆为多函数（如 `handle_process_control`、`handle_process_view`、`handle_settings_appearance`），match 只做路由。

---

### CP-05（中高）导航枚举与状态枚举的条件编译不一致

**证据**

- `crates/velt-ui/src/lib.rs:63–127`：
  - `ActiveTab` 的 `Kernel` 变体仅在 `#[cfg(feature = "plus")]` 存在。
  - `nav_index()`：`Processes=0 ... Settings=7, Kernel=8`。
  - `from_nav_index(idx)`：手写查找表 `1..=8`，默认回退 `Processes`。
  - Paper 顶栏另有 `primary_tabs` / `primary_tab_count` 的 `cfg(plus)` 8 项数组；`draw_sidebar` 仍是旧 7 项逻辑（L6553 起）。
- `velt-state/src/lib.rs:90`：`DrawerTab::Privileges` 是无条件变体，于是非 Plus 构建必须在 `tabs/processes.rs:3344` 提供空桩。
- `crates/velt-ui/src/themes/neutral/frame.rs`、`fluent/frame.rs` 与 `lib.rs`、测试分别维护自己的导航项数组和 `cfg(plus)` 注入。
- 涉及导航数量/索引的测试被动态化：`lib.rs:10390` 附近 `max_idx = if cfg!(feature = "plus") { 8 } else { 7 }`；`lib.rs:11964` 测试名仍是 `drawer_three_tabs_hit_test_and_reset_scroll_on_switch`（实际 4/5 个）；`settings_audit_screenshots.rs` 中也按 cfg 断言 9/8。

**影响**

- `ActiveTab` 的索引同时承担“视觉顺序”“页面 ID”“动画槽位”三种语义；`Settings=7` 与 `Kernel=8` 和顶部主 Tab 数组下标（Kernel 放在 `primary_tabs[7]`）并不一致，实际绘制依赖不同分支各自映射。
- `from_nav_index` 的默认回退是 `Processes`，未来新增/重排页面时错误会以静默跳错页形式出现。

**建议**

- 引入稳定 `PageId`（序号仅用于序列化）与独立导航布局表；视觉顺序由布局表生成，`from_nav_index` 删除或由表反查。
- 导航项由 `const NAV_ITEMS: &[NavItem]` 定义，主题各自读取同一份可见性表（含 `requires_plus` / `requires_theme` 字段），减少每个主题单独写一份数组。

---

### CP-06（中高）Windows FFI 分散在多个 crate，边界不够单一

**证据**

- `windows` 引用分布（近似）：`velt-core` 183、`velt-win32` 51、`velt-ui` 64、`velt-app` 21、`velt-service` 4。
- `unsafe` 标记分布：`velt-core` 719、`velt-win32` 198、`velt-ui` 205、`velt-setup` 77、`velt-app` 20、`velt-service` 20。
- `velt-core` 覆盖的 Win32 命名空间包含 `System::Threading`(22)、`System::Registry`(10)、`Storage::FileSystem`(9)、`System::SystemInformation`(8)、`UI::WindowsAndMessaging`(5)、`System::Diagnostics`(5)、`System::LibraryLoader`(5)、`Networking::WinHttp`(5)、`UI::Shell`(4)、`Security::Cryptography`(3)、`Security::Authorization`(3)、`NetworkManagement::IpHelper`(3) 等。
- 同名概念的双文件：`crates/velt-ui/src/pill.rs`（3,996 行，绘制）与 `crates/velt-win32/src/pill.rs`（2,480 行，窗口管理和 dock），职责由注释可辨，但文件命名和跨 crate 接口成本高。
- `velt-app/src/main.rs` 生产路径仍有少量直接 Win32 查询（如 L72 `GetDpiForWindow`、L2380 `IsWindowVisible`，以及 HWND/WPARAM/LPARAM 类型），其余多在测试模块。

**影响**

- 绑定 `windows` crate 与 `unsafe` 的成本分散在多个 crate，新增平台能力时难以判断应该放到哪里；安全审查需要跨 crate 搜索。
- `velt-core` 既负责高层的进程/服务领域逻辑，又直接维护大量 Win32 handle/COM/PDH/ETW/WinHTTP 细节，单 crate 49k 行、719 个 unsafe 标记导致变更风险集中。

**建议**

1. 保持 `velt-state` 纯 Rust 的现状。
2. 新建或明确 `velt-platform`（可先由 `velt-win32` 扩展）作为唯一 Win32 调用封装层；`velt-core` 子模块通过窄接口（`ProcessApi`、`RegistryApi`、`HttpApi` 等）调用，禁止业务逻辑直接写 `unsafe`。
3. 为 `unsafe` 模块建立审查清单和 owner；把 Win32 类型/句柄全部收敛为 `OwnedHandle` / RAII 封装。

---

### CP-07（高）本地化体系分裂：3 个 `tr()`、参数顺序相反、896 个内联中文字面量

**证据**

1. 三个同名翻译辅助函数，参数顺序不一致：
   - `crates/velt-ui/src/plus/pages.rs:15`：`pub(crate) fn tr(en: &'static str, zh: &'static str)`
   - `crates/velt-ui/src/themes/fluent/kit.rs:104`：`pub fn tr(zh: &'static str, en: &'static str)`
   - `crates/velt-ui/src/themes/style_picker.rs:20`：`fn tr(zh: &'static str, en: &'static str)`
   - 风险：在 `plus/pages.rs` 中调用 `tr("English", "中文")`，但复制到 Fluent/Neutral 后若按 `tr(zh, en)` 习惯会直接中英颠倒，编译器完全无法发现。
   - `plus/pages.rs` 当前约 196 处 `tr(` 调用。
2. `crates/velt-ui` 非测试代码中存在 **896 个含中文字符串字面量**，主要分布：
   - `plus/pages.rs` 197
   - `themes/fluent/pages/settings.rs` 193
   - `themes/fluent/pages/performance.rs` 46
   - `themes/fluent/pages/memory.rs` 44
   - `themes/neutral/processes.rs` 37
   - `lib.rs` 35、`tabs/processes.rs` 32、`onboarding.rs` 18、`accessibility.rs` 18 等
3. 核心已有 `velt-core/src/i18n/{mod.rs, zh_cn.rs, en_us.rs}`（结构体字段级英中对照，约 1,800 行/语言），但 UI 仍大量直接写 `if en { "..." } else { "..." }` 或 `current_lang() == ...`；全仓 `current_lang() ==` 出现 53 次，分布在 12 个文件（`tabs/processes.rs` 9、`lib.rs` 7、`actions/plus.rs` 6、`themes/neutral/frame.rs` 4 等）。

**影响**

- 文案一致性、语言切换和可测试性都依赖开发者手动保持对称；新增 Plus 功能时 UI 侧字符串没有进入核心 i18n 结构体，无法通过类型系统校验 en/zh 是否完整。
- `tr()` 参数顺序相反是高风险可读性陷阱，属于应优先修复的低成本问题。
- 搜索某个英文/中文文案是否存在于多个位置变得困难，容易复制出不同翻译。

**建议**

1. 立即把三个 `tr` 统一为显式命名，例如 `tr_en_zh(en, zh)`，或统一参数顺序并加 doc comment；禁止同名不同序。
2. 将 UI 专属字符串迁入 `velt-ui/src/i18n.rs` 的资源结构或 `velt-core::i18n` 扩展表；短期至少用宏/函数统一为 `tr(key)`，由单一资源表提供中英。
3. CI 增加检查：禁止 `velt-ui` 渲染代码直接包含中文字面量（允许白名单：测试、字体/翻译资源文件）。

---

### CP-08（中高）设置模型和核心 i18n 扁平膨胀

**证据**

- `crates/velt-core/src/settings.rs`：3,165 行、99 个函数；`VeltSettings` 69 个扁平字段（L753–826），涵盖内存清理、浮窗、任务栏、托盘、热键、监控阈值、更新策略、主题、字体、Plus 设置等所有子系统。
- 同文件同时包含手写 JSON 解析（`extract_token`、`parse_settings_json` 等）和序列化（`serialize_settings`），并且字段校验散落在解析代码中（例如 L1995 的 `theme_id` 嵌套 if，直接被 Clippy 报 `collapsible_if`）。
- i18n：`crates/velt-core/src/i18n/en_us.rs` 与 `zh_cn.rs` 各约 1,800 行，`i18n/mod.rs` 2,289 行，包含 3 套/多结构体字段；同时 UI 仍有 896 个内联中文字面量（见 CP-07）。

**影响**

- 任意设置变更需同时改结构体、默认值、解析、序列化、测试和 UI；耦合范围大。
- 扁平字段之间没有类型边界，容易出现“浮窗设置影响任务栏”或默认值重复初始化。
- i18n 字段多且长，靠结构体保证英中字段齐全是优点，但 UI 绕过结构体使该保证失效。

**建议**

- 将 `VeltSettings` 拆成嵌套域结构（保留原有 JSON 兼容层）：
  `MonitorSettings`、`PillSettings`、`TaskbarSettings`、`TraySettings`、`HotkeySettings`、`AppearanceSettings`、`UpdateSettings`、`PlusSettings`。
- 手写 JSON 解析迁移至小 schema 或保留但按子结构体拆分验证；每个字段的默认值与序列化测试表驱动化。
- 复用核心 i18n 结构体约束 UI 文案（见 CP-07）。

---

### CP-09（中）测试与实现细节强耦合

**证据**

- 测试体量：`velt-state/src/tests.rs` 3,399 行；`velt-ui/src/allocation_tests.rs` 2,330 行；`velt-ui/src/settings_audit_screenshots.rs` 2,002 行；`velt-ui/src/lib.rs` 底部 `mod tests` 约 3,600 行；`velt-app/src/main.rs` 底部 `mod tests` 约 3,000 行。
- `allocation_tests.rs` / `settings_audit_screenshots.rs` 直接访问 `ui.list_scroll`、`hit_regions`、`metric_order_card`、`settings_row_bounds` 等内部字段，并像素级断言布局几何；`settings_audit_screenshots.rs:1902` 还定义了一个 15 元组数组，被 Clippy 报 `type_complexity`。
- `lib.rs:11964` 等测试名称/注释停留在旧页签数量，说明测试与 UI 演进同步成本高。

**影响**

- 拆分 `VeltUi`、调整字段可见性或重构绘制函数会大面积改动测试，阻碍结构治理。
- 测试文件超过 2,000 行后，失败定位成本高；尺寸与内部状态耦合还可能导致测试“锁定实现细节”而非行为。

**建议**

- 将零分配测试保留为独立 crate/模块，只依赖公共渲染入口与 `assert_warmed_no_alloc`；几何断言改为“可点击区域/语义结果”测试，减少对内部缓存字段的直接访问。
- 大测试文件按页面拆分为 `tests/processes.rs`、`tests/settings.rs`、`tests/memory.rs` 等。

---

## 4. 注释与文档规范审计

### 4.1 做得好的部分

- 7 个 crate 入口均有 `//!` 模块说明，且描述了职责边界（如 `velt-state` 的纯 Rust 定位、`velt-service` 的 LocalSystem 服务定位）。
- `// SAFETY:` 总量 1,226 条，与 unsafe 标记总量 1,239 接近；大部分 Win32/内存/COM 调用都有就近安全说明。
- 全仓没有遗留 `TODO` / `FIXME`；唯一匹配 “HACK” 的是描述绘图“no circle-mask hack”的普通注释词。
- 生产路径 panics 很少：`velt-ui` 生产路径无 `unwrap/expect`；`velt-app/src/main.rs` 仅 L1330 / L1358 两处对内部 `Mutex<Option<Job>>` slot 的 `.unwrap()`（持有前刚放入 `Some(job)`，但在线程 panic 或未来改动下仍是假设）。
- 核心 i18n 的结构体字段由 Rust 编译器约束英中字段齐全（优点，但被 UI 内联字面量绕过）。

### 4.2 注释问题清单

#### CM-01（高）Velt+ 改造后遗留的过时注释/文案

| 文件:行 | 当前内容 | 问题 |
|---|---|---|
| `crates/velt-ui/src/onboarding.rs:1` | `//! First-run 3-step minimalist onboarding wizard modal.` | Plus 版已有第 4 步“驱动与提权服务” |
| `crates/velt-ui/src/onboarding.rs:15` | `/// Opens the 3-step onboarding modal at Step 1.` | 同上 |
| `crates/velt-ui/src/onboarding.rs:254` | `// Center: 3-dot progress bar + step indicator` | Plus 为 4 点进度条 |
| `crates/velt-core/src/i18n/mod.rs:2185` | `/// UI strings for the 3-step first-run onboarding wizard.` | 应为“多步/3 或 4 步” |
| `crates/velt-core/src/i18n/en_us.rs:1797` | `"Re-open the 3-step quick setup wizard anytime"` | 设置页展示文案对 Plus 版本错误 |
| `crates/velt-core/src/i18n/zh_cn.rs:1797` | `"随时重新打开 3 步快速配置向导"` | 同上 |
| `crates/velt-ui/src/allocation_tests.rs:1164` | `// Horizontal hardware strip fits all 7 tabs ...` | 原 7 项指标/标签数量已增加，需复核 |
| `crates/velt-ui/src/lib.rs:11964` | `fn drawer_three_tabs_hit_test_and_reset_scroll_on_switch()` | 当前抽屉为 4/5 个页签，函数名误导 |
| `crates/velt-ui/src/tabs/settings.rs:835 等` | `// Page 0: 外观与排版 (Screenshot 1 + Follow System)` | 以截图编号/页序绑定代码，原型重排后易过期 |

**建议**：所有数量改为由常量生成或使用“多步/多页签”的模糊描述；测试名改为 `drawer_tabs_hit_test_and_reset_scroll_on_switch`；中文文案同步修正为“快速配置向导”或按版本拼接步骤数。

#### CM-02（中）中英文注释混杂

- 全仓注释以英文为主，但 `crates/velt-ui/src/tabs/settings.rs` 存在 14 处中文注释与约 70 处英文注释混排：
  - L835 `// Page 0: 外观与排版 (Screenshot 1 + Follow System)`
  - L1191 `// Page 1: 桌面浮窗 (Screenshots 2, 3, 4, 5, 6)`
  - L2325 `// Page 2: 状态栏与托盘 (Screenshot 7)`
  - L2632 `// Page 3: 监控与自动化 (Screenshots 8 & 9)`
  - L2734 `// Lightning bolt (平衡办公)`、L2747 `// Terminal prompt >_ (开发者深度监控)`、L2756 `// Gamepad (游戏免打扰)`
  - L3280 `// Page 4: 快捷键与交互 (Screenshot 10)`、L3473 `// Page 5: 系统与配置 (Screenshot 11)`
- 代码中 `// Page N` + `Screenshot N` 混合标识使检索和文档生成困难。

**建议**：代码注释统一一种语言（结合仓库现状建议英文）；中文仅保留在用户可见文案资源及必要术语表。设计来源统一放模块顶部 `//!` 或 issue/PR 链接，禁止逐函数写截图编号。

#### CM-03（高）缺失/不符合位置的 SAFETY 注释

`CONTRIBUTING.md` 规定每个 unsafe 块必须**紧邻前置** `// SAFETY:`。按 `cargo clippy --workspace --all-targets -- -W clippy::undocumented_unsafe_blocks -D warnings` 实测，仅 `velt-core` 就失败，共 **14 个未注释 unsafe 块**：

| 文件 | 行号 |
|---|---|
| `crates/velt-core/src/cpu.rs` | 1262、3653、3695 |
| `crates/velt-core/src/lib.rs` | 1614 |
| `crates/velt-core/src/plus/sensors.rs` | 1253、1256、1266、1287、1296、1298、1304、1330、1353、1362 |

补充启发式扫描（检查 `unsafe {` / `unsafe fn` 前 3 行）还发现 4 个测试/辅助位置：

- `crates/velt-core/src/gpu.rs:195`：`unsafe fn com_release(obj: *mut ComObject)`（内部 unsafe fn 亦无 `# Safety` 说明）
- `crates/velt-ui/src/allocation_tests.rs:33`：`unsafe fn realloc(...)`
- `crates/velt-ui/src/themes/fluent/smoke_tests.rs:11`、`:182`
- `crates/velt-ui/src/themes/neutral/smoke_tests.rs:30`、`:31`

**建议**：
- 按 `CONTRIBUTING.md` 的 4 条检查项逐条补齐（指针非空/对齐/长度、句柄所有权、`cbSize`/缓冲区长度、extern 回调生命周期）。
- 对内部 unsafe fn 在函数上方写 `/// # Safety` 文档；测试中的 unsafe 也至少写一行注释说明测试资源生命周期。
- CI 启用 `-W clippy::undocumented_unsafe_blocks -D warnings` 作为硬门禁。

#### CM-04（中高）模块文档覆盖不足

- 156 个 `.rs` 文件中 31 个缺少 `//!` 模块说明（约 20%）。
- 缺文档的生产/关键模块包括：
  - `velt-core/src/`: `icon.rs`、`lock.rs`、`peb.rs`、`ports.rs`、`registry.rs`、`trust.rs`、`window_ops.rs`
  - `velt-app/src/`: `worker.rs`、`actions/hunter.rs`、`actions/memory.rs`、`actions/navigation.rs`、`actions/process.rs`、`actions/services.rs`、`actions/settings.rs`
  - `velt-setup/src/`: `config.rs`、`ops.rs`、`painter.rs`、`payload.rs`、`ui.rs`
  - `velt-setup/`: `payload_codec.rs`、`build.rs`；`velt-app/build.rs`
  - 其余主要为测试模块（`core/*/tests.rs`、`state/tests.rs`、`ui/allocation_tests.rs` 等）。
- 对照规范：“Every crate entry and key module starts with a concise `//!` summary of its responsibility and boundaries.” 当前 `actions/*.rs` 和 `velt-setup` 多个模块不符合。

**建议**：优先给生产关键模块补 3–8 行 `//!`：职责、输入输出、线程/句柄约束、与其他 crate 边界；测试模块可不强制，但大测试文件应说明覆盖目标。

#### CM-05（中）公共 API 文档偏低

| Crate | `pub` 项数 | 带 `///`（启发式） | 比例 |
|---|---:|---:|---:|
| `velt-core` | 593 | 269 | 45% |
| `velt-state` | 179 | 37 | 21% |
| `velt-win32` | 96 | 19 | 20% |
| `velt-ui` | 451 | 111 | 25% |
| `velt-app` | 7 | 1 | 14% |
| `velt-setup` | 58 | 2 | 3% |
| `velt-service` | 0 | 0 | — |
| **合计** | **1,384** | **439** | **32%** |

优先缺失内容：
- 单位/坐标系（DIP vs 像素、DPI 缩放约定）
- 位标志语义（`MetricMask` / `MonitorMetrics` 的 bit 与 Feature 关系）
- 错误边界（`CoreError` 变体的可恢复性）
- 句柄/线程归属、滚动与动画不变量（`VeltUi`、`Painter`）。

**建议**：遵守“Public API Docs：说明 what + 非显然 invariants/failure boundaries，不要给显然私有代码加废话”的现有原则；先补 core/state/ui 的公共入口、错误类型、数据模型和窗口/渲染接口。

#### CM-06（低—中）注释与低价值信息

- `tabs/settings.rs` 大量 `Screenshot N` 注释（见 CM-02），属于设计过程信息，代码演进后易失真。
- `crates/velt-ui/src/themes/curtain.rs:452` 有 `fn _accent_unused(_: AccentColor) {}` 空函数占位，既非文档也无功能，应删除。
- 一些注释描述实现步骤而非不变量（如 `lib.rs` 每帧清理字段区、`draw_*` 前的分节注释），可保留简短分区，但建议把不变量/陷阱提炼到函数 doc（例如“此函数每帧清空 hit_regions，调用前不得引用上一帧 rect”）。
- 正面示例：`velt-app/src/worker.rs` 的 `QueryWorker` 文档“One running query and one replaceable pending query; never joins on the UI thread.”简洁且说明边界，可作为模板。

---

## 5. 可读性审计

### 5.1 超大函数 Top 27（花括号近似扫描）

| 行数 | 位置 | 函数 |
|---:|---|---|
| 1700 | `velt-ui/src/tabs/performance.rs:979-2678` | `draw_performance_tab` |
| 1338 | `velt-app/src/actions/settings.rs:382-1719` | `handle` |
| 1272 | `velt-ui/src/tabs/processes.rs:1321-2592` | `draw_process_list` |
| 1182 | `velt-ui/src/tabs/hunter.rs:128-1309` | `draw_hunter_tab` |
| 1049 | `velt-ui/src/themes/neutral/processes.rs:175-1223` | `draw` |
| 1006 | `velt-app/src/actions/plus.rs:1304-2309` | `handle` |
| 925 | `velt-ui/src/tabs/users.rs:186-1110` | `draw_users_tab` |
| 924 | `velt-ui/src/pill.rs:1044-1967` | `draw_floating_pill_widget` |
| 847 | `velt-app/src/actions/process.rs:175-1021` | `handle` |
| 797 | `velt-ui/src/tabs/memory_cleaner.rs:62-858` | `draw_memory_cleaner_tab` |
| 767 | `velt-ui/src/tabs/history.rs:188-954` | `draw_history_unified` |
| 718 | `velt-ui/src/themes/fluent/pages/processes.rs:85-802` | `draw` |
| 714 | `velt-app/src/main.rs:4506-5219` | `on_key_down` |
| 689 | `velt-ui/src/accessibility.rs:510-1198` | `accessible_tree` |
| 683 | `velt-ui/src/lib.rs:5151-5833` | `open_context_menu_at` |
| 606 | `velt-ui/src/lib.rs:6720-7325` | `draw_header` |
| 604 | `velt-app/src/main.rs:5325-5928` | `on_snapshot_ready` |
| 604 | `velt-ui/src/pill.rs:2345-2948` | `draw_taskbar_capsule_widget` |
| 600 | `velt-win32/src/lib.rs:2434-3033` | `wnd_proc` |
| 598 | `velt-ui/src/tabs/settings.rs:3540-4137` | `draw_system_config_page` |
| 572 | `velt-ui/src/tabs/services.rs:23-594` | `draw_services_tab` |
| 528 | `velt-ui/src/tabs/startup.rs:98-625` | `draw_startup_tab` |
| 520 | `velt-app/src/actions/services.rs:15-534` | `handle` |
| 502 | `velt-app/src/actions/navigation.rs:176-677` | `handle` |
| 494 | `velt-ui/src/lib.rs:4627-5120` | `tick_animations` |
| 492 | `velt-ui/src/plus/pages.rs:596-1087` | `draw_kernel_etw` |
| 485 | `velt-ui/src/themes/fluent/pages/ports.rs:85-569` | `draw` |

> 注：`draw_sidebar` 实际为 `lib.rs:6455–6719`（265 行），未进入前 27 表；`plus/pages.rs` 当前总长 2,363 行，其中 `draw_kernel_etw` 492 行、`draw_kernel_audit` 442 行、`draw_away_section` 326 行。

**函数规模分布**

| Crate | 函数数 | >100 行 | >400 行 | 最长行数 | 平均行数 |
|---|---:|---:|---:|---:|---:|
| `velt-app` | 336 | 29 | 7 | 1,338 | 49.0 |
| `velt-core` | 1,506 | 54 | 1 | 406 | 23.9 |
| `velt-service` | 20 | 2 | 0 | 102 | 29.4 |
| `velt-setup` | 183 | 4 | 0 | 219 | 21.1 |
| `velt-state` | 355 | 8 | 0 | 250 | 22.1 |
| `velt-ui` | 1,215 | 132 | 25 | 1,700 | 51.3 |
| `velt-win32` | 335 | 11 | 1 | 600 | 19.5 |
| **合计** | **3,950** | **240** | **34** | **1,700** | — |

> 这些数字包含测试函数；但 UI 绘制与 Action 路由中的超长函数主要集中在生产代码。

**可读性影响**：单个 `draw_*` 同时承担布局计算、颜色选择、文本格式化、命中区注册、动画过渡和状态修改；`handle` 同时包含几十种动作分支。阅读者必须持有整个函数上下文才能判断一处命中区或颜色变化，评审 diff 时也很难确认副作用。

**建议**：
- 建立“渲染函数 ≤ 200 行、动作 handler ≤ 150 行（新增代码）”的软门禁；对现有超长函数按“布局 / 绘制 / 命中区 / 文本格式化”拆纯函数或子视图结构体。
- `draw_performance_tab` 优先按 `CPU / GPU / 磁盘 / 网络 / 内存 / 图表` 拆子模块；`handle` 按动作域拆。
- 将每帧临时字段清理集中到 `FrameScratch::reset()`，减少 `paint_paper_body` 的手动复位队列。

### 5.2 布尔参数与超长参数列表

- `crates/velt-ui/src/lib.rs:9059`：
  ```rust
  pub(crate) fn draw_outline_btn(
      &mut self, rect: Rect, label: &str, active: bool, danger: bool, action: UiAction)
  ```
  调用点常写成 `draw_outline_btn(r, label, false, false, ...)`，两个布尔值无法自解释。
- `lib.rs:9109` `draw_outline_btn_inner` 增加 `allow_hover: bool`、`alpha: f32` 等参数。
- 全仓 **42 处** `#[allow(clippy::too_many_arguments)]`：
  - `velt-ui/src/components/widgets.rs` 11 处
  - `velt-ui/src/pill.rs` 7 处
  - `velt-ui/src/lib.rs` 6 处
  - `velt-ui/src/painter.rs` 5 处
  - `velt-ui/src/themes/neutral/widgets.rs` 3 处
  - 其余 10 处分布在 `tabs/settings.rs`、`fluent/widgets.rs`、`core/process.rs`、`onboarding.rs` 等。
- 此外部分函数签名超过 100 字符：`pill.rs:907`、`plus/pages.rs:135/184`、`style_picker.rs:167`、`fluent/widgets.rs:266`、`neutral/frame.rs:88` 等。

**建议**：
- 用语义枚举/结构体替换布尔位，如：
  - `ButtonTone::{Neutral, Active, Danger}`
  - `ButtonOptions { allow_hover: bool, alpha: f32 }`
  - 绘制函数接收 `&ButtonStyle` 或 `DrawCtx`。
- 对 `#[allow(clippy::too_many_arguments)]` 做逐项清理：11 个 `components/widgets.rs` 参数簇尤其适合用 builder/context 结构体收口。

### 5.3 死代码、空桩与 `let _` 抑制

- 全仓 38 处 `#[allow(dead_code)]`，代表性位置：
  - `velt-ui/src/lib.rs:6453` → `draw_sidebar`（旧导航实现，见 CP-01）
  - `velt-ui/src/themes/curtain.rs:452` → `fn _accent_unused(_: AccentColor) {}`
  - `velt-ui/src/themes/neutral/tokens.rs` 7 处、`fluent/tokens.rs` 4 处未用 token
  - `velt-ui/src/components/table.rs` 5 处未使用辅助结构/函数
  - `velt-ui/src/lib.rs:1567` 的 `COLHDR_H` 常量等
- 条件编译空桩：
  - `velt-ui/src/tabs/processes.rs:3344`：`pub(crate) fn draw_drawer_privileges(&mut self, _r: Rect, _row: &ProcessRow) {}`
  - `velt-app/src/actions/process.rs:414/421/492`：`let _ = (pid, created);` / `let _ = all;` / `let _ = bit;`
  - Fluent/Neutral 动作在 `actions/settings.rs:1703–1714` 的 `cfg` 空转。

**建议**：
- `allow(dead_code)` 需要逐项登记“保留原因 + 删除条件”，否则纳入季度清理；无引用的旧 UI 实现直接删除。
- 把能力裁剪从函数体内 `cfg` 上移到模块注册/动作表，减少参数吞弃代码。

### 5.4 魔法数字、硬编码布局与隐式索引

- `crates/velt-app/src/actions/plus.rs:2256 / 2262`：`settings_category = 3`、`FluentSettingsCat(3)` 映射“监控与规则”，无具名常量。
- UI 布局中大量非 token 化尺寸：
  - `velt-ui/src/plus/pages.rs:1626–1628` 基础设施卡片布局中的 `let stack = w < 720.0;` / `let ch = 178.0;`，以及按钮高度/间距 `30.0`、`12.0`、`16.0` 等；
  - `velt-ui/src/onboarding.rs` 行高 `76.0`、卡片偏移 `114.0`、`footer_h = 62.0`；
  - `lib.rs`/`tabs/*.rs` 大量 `Rect::new(x, y, ...)` 常量。
- 顶部主 Tab 顺序与 `ActiveTab::nav_index()` 两套索引：`lib.rs:6841–6866` 的 `primary_tabs` 数组与 `ActiveTab::nav_index()` 人工对齐；`nav_index` 的 `Settings=7` / `Kernel=8` 与 `primary_tabs[7]` 放 `Kernel` 不一致。
- `themes/fluent/frame.rs`、`themes/neutral/frame.rs` 各自维护导航项表，未来新增页面需要多点同步。

**建议**：
- 设置分类用 `SettingsCategory` 枚举或具名 `pub const SETTINGS_CATEGORY_MONITORING: usize = 3;`，禁止文字数字。
- 布局建立 `LayoutSpec`/`const` 表（至少行高、padding、卡片高度），主题 token 体系从“颜色/圆角”扩展到“间距/尺寸”。
- 导航使用统一 `NAV_ITEMS` 数据表，由主题读取，不再手写下标。

### 5.5 格式化与 Clippy 门禁结果

#### `cargo fmt --all --check`

- **失败**：55 个文件存在格式差异，672 个 diff hunk。
- 典型差异（示例）：
  - `crates/velt-app/src/actions/mod.rs:370` 多余尾部空行；
  - `crates/velt-app/src/actions/navigation.rs:1` import 分组顺序；
  - 大量 `#[cfg]` 位置、长表达式换行、空白差异。
- `rustfmt.toml` 规定 `max_width = 100`；实际有效源码中超过 100 字符的行 686 / 159,323（0.43%），多为长字符串/测试夹具（如 `en_us.rs:579` 259 字符、`tabs/settings.rs:798` 231 字符、`tabs/settings.rs:816` 210 字符）。主要问题不是行长，而是仓库整体未执行 rustfmt 格式化。

#### `cargo clippy --workspace --all-targets -- -W clippy::undocumented_unsafe_blocks -D warnings`

- **失败**（exit 101）：`velt-core` 阻断（lib 13 errors，lib test 15 errors）：
  - 14 × `unsafe block missing a safety comment`（位置见 CM-03）
  - 1 × `this if statement can be collapsed`（`velt-core/src/settings.rs:1995`）
- 由于在 `velt-core` 阶段失败，后续 crate 的 Clippy 检查未完成；这解释了为什么虽然 `cargo check` 0 warnings，规范中的 Clippy 门禁实际不可用。

#### `cargo clippy --workspace --all-targets -- -A clippy::undocumented_unsafe_blocks`

- 跳过未注释 unsafe 后可通过，但仍产生 **13 个唯一警告**（core 1 + ui 12）：

| 类别 | 位置 |
|---|---|
| `collapsible_if` | `velt-core/src/settings.rs:1995` |
| `if_same_then_else` | `velt-ui/src/tabs/hunter.rs:899,930`；`tabs/settings.rs:3360` |
| `needless_range_loop` | `velt-ui/src/tabs/processes.rs:3086`；`tabs/history.rs:763` |
| `unnecessary_cast` | `velt-ui/src/tabs/processes.rs:2396,3066` |
| `needless_lifetimes` | `velt-ui/src/tabs/startup.rs:67` |
| `useless_conversion` | `velt-ui/src/settings_audit_screenshots.rs:1874,1882` |
| `type_complexity` | `velt-ui/src/settings_audit_screenshots.rs:1902` |

**建议**：
- 把格式化作为一个**独立提交**先落地（避免与业务重构混在一起），之后 CI 启用 `cargo fmt --all --check`。
- 先修 14 个 Clippy 阻断错误，再启用完整 pre-commit 命令；对 `if_same_then_else` 这类暴露“占位/重复分支”的警告逐个修复，不要简单 `#[allow]`。

### 5.6 测试组织可读性

- `velt-ui/src/lib.rs` 与 `velt-app/src/main.rs` 的 `mod tests` 内嵌在 1.3 万/9.7 千行文件底部，增加文件长度并让 IDE 符号搜索混合源码与测试。
- `settings_audit_screenshots.rs`、`allocation_tests.rs` 超过 2,000 行，内部直接访问 `ui` 的布局缓存；`settings_audit_screenshots.rs` 还承担截图导出等辅助职责。
- 测试中的过时命名/注释（CM-01）会降低阅读信任度。
- 建议把截图基线/零分配专项测试放独立模块或 crate 的 `tests/`，按 subsystem 拆分，公共辅助提取到 `test_support`。

---

## 6. 文件热度榜（Top 25）

| 行数 | 函数数 | plus cfg 行 | unsafe | allow 数 | 文件 |
|---:|---:|---:|---:|---:|---|
| 13,080 | 302 | 73 | 46 | 13 | `crates/velt-ui/src/lib.rs` |
| 9,747 | 233 | 72 | 17 | 0 | `crates/velt-app/src/main.rs` |
| 4,572 | 27 | 18 | 0 | 0 | `crates/velt-ui/src/tabs/processes.rs` |
| 4,243 | 51 | 11 | 0 | 3 | `crates/velt-ui/src/tabs/settings.rs` |
| 3,996 | 66 | 33 | 4 | 12 | `crates/velt-ui/src/pill.rs` |
| 3,918 | 212 | 0 | 113 | 1 | `crates/velt-win32/src/lib.rs` |
| 3,859 | 105 | 0 | 77 | 5 | `crates/velt-ui/src/painter.rs` |
| 3,859 | 39 | 1 | 0 | 1 | `crates/velt-ui/src/tabs/performance.rs` |
| 3,762 | 73 | 0 | 45 | 0 | `crates/velt-core/src/cpu.rs` |
| 3,454 | 73 | 0 | 59 | 0 | `crates/velt-core/src/gpu.rs` |
| 3,399 | 102 | 0 | 0 | 0 | `crates/velt-state/src/tests.rs` |
| 3,165 | 99 | 36 | 2 | 0 | `crates/velt-core/src/settings.rs` |
| 2,615 | 40 | 1 | 1 | 0 | `crates/velt-app/src/actions/plus.rs` |
| 2,480 | 88 | 0 | 53 | 0 | `crates/velt-win32/src/pill.rs` |
| 2,471 | 99 | 0 | 0 | 0 | `crates/velt-state/src/lib.rs` |
| 2,363 | 36 | 0 | 0 | 0 | `crates/velt-ui/src/plus/pages.rs` |
| 2,330 | 38 | 3 | 16 | 0 | `crates/velt-ui/src/allocation_tests.rs` |
| 2,289 | 19 | 0 | 1 | 0 | `crates/velt-core/src/i18n/mod.rs` |
| 2,168 | 74 | 0 | 33 | 0 | `crates/velt-core/src/plus/ipc.rs` |
| 2,098 | 27 | 0 | 2 | 0 | `crates/velt-app/src/actions/settings.rs` |
| 2,093 | 41 | 5 | 0 | 0 | `crates/velt-ui/src/themes/fluent/pages/settings.rs` |
| 2,002 | 17 | 4 | 27 | 0 | `crates/velt-ui/src/settings_audit_screenshots.rs` |
| 1,990 | 84 | 0 | 76 | 1 | `crates/velt-core/src/process.rs` |
| 1,800 | 0 | 0 | 0 | 0 | `crates/velt-core/src/i18n/zh_cn.rs` |
| 1,800 | 0 | 0 | 0 | 0 | `crates/velt-core/src/i18n/en_us.rs` |

---

## 7. 补充审计：算法遗留、无用代码与未完成实现

> 本节是对前文“耦合 / 注释 / 可读性”审查的追加专项：通过全仓标识符引用统计、空函数/占位语句扫描、`#[ignore]` 扫描和兼容层走读，区分“应删除的遗留代码”与“必须保留的兼容代码”。  
> 统一口径：零引用 = 全仓 156 个 `.rs` 文件中，该标识符只出现在定义本身（包括 `pub use` 导出但无调用）。公共库 API 可能被外部依赖使用，但本仓库是应用 workspace，未在工作区内调用的 `pub` 项默认进入清理候选。

### 7.1 算法遗留与重复实现

#### AL-01（高）PawnIO 执行会话整套 API 未接入传感器采集链路

证据：

- `crates/velt-core/src/plus/sensors.rs:338–449` 定义了 `PawnIoSession`、`open()`（L348）、`load_module()`（L393）、`execute()`（L406）及 `Drop` 实现，包含 C ABI 符号解析、模块加载、执行和句柄关闭逻辑。
- `crates/velt-core/src/plus/mod.rs:47` 将 `PawnIoSession` 再导出为公共 API。
- 全仓引用统计：`PawnIoSession` 只在 `plus/mod.rs` 导出、`sensors.rs` 定义/实现出现；`load_module` 全仓仅 1 次（定义本身）；没有任何调用点。
- 当前硬件传感器入口 `crates/velt-core/src/plus/sensors.rs:935–944`：
  ```rust
  pub fn query_hardware_sensors() -> HardwareSensorSnapshot {
      let pawnio = probe_pawnio_status();
      let mut vendor_gpus = query_amd_adl2_sensors();
      vendor_gpus.extend(query_intel_igcl_sensors());
      vendor_gpus.truncate(MAX_VENDOR_GPUS);
      HardwareSensorSnapshot { pawnio, vendor_gpus }
  }
  ```
  只做 PawnIO 状态探测（是否安装/服务注册/签名验证），实际数值只来 AMD ADL2 与 Intel IGCL 两家 GPU 传感器；没有 PawnIO 模块 `.bin` 资源、没有 `execute("...")`，也没有 CPU/主板温度/功耗/风扇读数。
- 但引导页与设置页向用户承诺：
  - `crates/velt-ui/src/onboarding.rs:623–630`：「Installed & verified: CPU temperature, power and fan sensors unlocked. / 解锁 CPU 温度、功耗与风扇等原生传感器」；L656 按钮动作是 `PlusInstallPawnIo`，安装后不再执行任何读取。
  - `crates/velt-ui/src/plus/pages.rs:1749`：「用于读取 CPU 温度、功耗与主板传感器」。

影响：这是**未完成的功能实现**，不是简单死代码。用户安装并校验 PawnIO 后看不到任何 CPU 温度/功耗/风扇数据，且 `PawnIoSession` 的 unsafe C ABI 代码长期不执行、没有集成测试，安全性与正确性都无法验证。

建议：二选一并明确收口：
1. **接通实现**：内置经签名的模块字节（或从已校验的模块目录加载），实现 `query_cpu_sensors` / `query_motherboard_sensors`，将结果填入 `HardwareSensorSnapshot`；为 `PawnIoSession::open/load_module/execute/drop` 增加集成测试（无驱动时优雅返回 `NotInstalled`）；同步更新 UI 文案。
2. **暂时下线**：若本版本不交付 CPU 传感器，删除 `PawnIoSession` 公开导出和 338–449 行未用 unsafe 会话代码，并把 UI 文案改为只描述“驱动状态探测 / 预留”，不要承诺解锁传感器。

#### AL-02（中高）CPU 频率算法保留旧包装函数，仅被旧测试引用

- 现代码路径使用 `compute_live_mhz_checked`：`crates/velt-core/src/cpu.rs:1948`，实际调用点在 `cpu.rs:1461`（`read_per_processor_perf_mhz` 中），返回 `(u32, bool)`，能区分无效输入。
- 旧包装 `crates/velt-core/src/cpu.rs:1964`：
  ```rust
  pub(crate) fn compute_live_mhz(base_mhz: u32, perf_percent: f64) -> u32 {
      compute_live_mhz_checked(base_mhz, perf_percent).0
  }
  ```
  生产路径不再调用；唯一引用是 `crates/velt-core/src/tests.rs:416–422` 的 7 条老断言。
- 建议：将 `tests.rs:416–422` 迁移到 `compute_live_mhz_checked`（断言 `.0` 与 `.1` 有效性），删除旧包装；若外部有依赖再保留并加 `#[deprecated]` 与迁移说明。

#### AL-03（中高）CPU 频率多级 fallback 混杂，缺少统一优先级入口文档

- `crates/velt-core/src/cpu.rs` 当前 3,762 行、73 个函数、45 个 unsafe 标记；包含多套频率/利用率来源：PPM 分布（`parse_ppm_distribution` L471、`compute_ppm_effective_mhz` L513）、`resolve_cpu_frequency` L626、per-processor PDH（`read_per_processor_perf_mhz` L1326、`read_total_perf_mhz` L1436）、PDH 报告频率（`read_pdh_reported_freq_mhz` L1469）、注册表基准频率（`read_from_registry` L1984）以及 `sample`（L1499）内的回退/滞回状态机。
- 历史修复以测试名体现：`issue34_*`、`issue37_*`、`issue38_*` 等约 8 个回归测试；常量 `PDH_FALLBACK_THRESHOLD`（L773）/`PDH_RECOVERY_THRESHOLD`（L905）与 `add_total_counter_with_fallback`（L1031）交叠。没有一份统一的“数据源优先级与何时回退/恢复”的算法说明，阅读者难以判断哪些分支是 Windows 11 兼容所必需、哪些是旧版本遗留。
- 建议：在 `cpu.rs` 模块顶部补一张优先级表（PPM → per-processor PDH → total PDH → PDH reported freq → registry/base × fallback 状态机），标出每个 fallback 的存在原因和对应 issue/测试；把可独立验证的纯函数（PPM 解析、频率解析、hysteresis 跌代）从 `CpuCollector::sample` 拆出，降低 500+ 行 `sample` 的算法负担。

#### AL-04（中）兼容层仍在主路径，旧命名/旧入口迁移未完成

1. `Leak*` 命名兼容层：
   - `crates/velt-state/src/leak.rs:1–5`：「Compatibility names for the unified instance-scoped anomaly detector.」，把 `Anomaly*` 重导出为 `LeakAlert/LeakDetector/LeakKind`。
   - 该别名并未只留在边缘：`crates/velt-state/src/lib.rs:954–955` 仍用 `pub leak_detector: LeakDetector`、`pub leak_filter_only: bool`；L1033–1037 `leak_alerts()` / `leak_alert_for()`；L1116 `toggle_leak_filter()`；`anomaly_tests.rs:273–285` 仍使用 `leak_filter_only/leak_alerts`。
   - UI 仍有 `HistoryAnomalyEvent`/`HistoryAnomalyKind` 别名（`lib.rs:26`）及 `HistoryAnomalyEvent` 字段（`velt-ui/src/lib.rs:1192`）。
   - 建议：内部字段/方法统一改回 `anomaly_*`，`leak.rs` 仅保留为临时 `#[deprecated]` 兼容 shim（或删除），`HistoryAnomaly*` 两步迁移到统一命名。
2. Theme 门面迁移未收尾：
   - `crates/velt-ui/src/theme.rs:1–7` 已声明为 compatibility facade，所有定义位于 `crate::themes`；全仓仍有 59 个文件、约 960 处以 `theme::` 路径导入/引用。
   - 建议：新代码统一 `crate::themes::*`，为 `theme.rs` 加 `#[deprecated]` 或限定一个版本内完成批量替换，避免两套路径长期并存。

#### AL-05（低—中）确认为有意兼容、不应误删的遗留代码

以下内容属于真实旧版本/外部数据兼容，不应作为“死代码”清理，建议保留并放到清晰命名空间或文档中：

| 位置 | 内容 | 建议 |
|---|---|---|
| `velt-core/src/autostart_task.rs:34` | `LEGACY_ARGUMENTS = "--no-elevate"` | 保留；注释说明旧注册表/任务参数兼容 |
| `velt-core/src/ifeo.rs:24` | `IFEO_LEGACY_ARGS`（`--from-taskmgr`） | 保留；只识别旧参数 |
| `velt-core/src/history.rs:17–22` | `VERSION_V1`、`RECORD_BYTES_V1` 与 V1 解码测试 L838 | 保留；在 history 模块文档中列出 V1/V2 格式 |
| `velt-core/src/settings.rs:943` | `migrate_legacy_data_dir`（`Pulse` 数据目录迁移） | 保留；加迁移完成态/失败日志测试 |
| `velt-core/src/settings.rs:479–518`、`fixed.rs:168–178`、`velt-state/src/csv.rs:60–66` | `ByteUnit::Legacy` 与旧 MB/MB/s CSV 格式 | 保留；明确 CSV 导出格式稳定性契约 |
| `velt-core/src/settings.rs:1694`、`2598`、`2692` 等 | 旧版设置 JSON 字段/旧 dock 设置迁移与测试 | 保留；统一归入 `settings::compat` 或单独文档章节 |

### 7.2 无用代码与低引用公共 API

#### 7.2.1 工作区内零调用的 `pub` / `pub(crate)` 函数（33 个）

> 统计方式：全仓按完整标识符统计出现次数，排除定义本身后为 0；包含 `pub use` 再导出但没有任何调用/传参引用的函数。若项目对外承诺了 Rust 库 API，可保留并添加 `///` + 迁移说明；否则建议删除。

| Crate | 函数（定义位置） | 可能用途/判断 |
|---|---|---|
| `velt-core` | `is_plus_edition`（`lib.rs:137`） | 旧版 Plus 判断入口，现由 `edition_is_plus`/`app_brand_name` 取代；删除或让后者复用 |
| `velt-core` | `from_bit`（`settings.rs:203`） | 旧 `WidgetMetric` 位反查；现无调用，疑似设置排序重构遗留 |
| `velt-core` | `move_up` / `move_down`（`settings.rs:297/301`） | 旧全量移动 API，现用 `move_up_within` / `move_down_within`；删除 |
| `velt-core` | `is_service_available`（`plus/ipc.rs:1525`） | 可能被 `probe_service_status`/`Ping` 的新路径取代；无调用 |
| `velt-core` | `load_module`（`plus/sensors.rs:393`） | 属于零调用 `PawnIoSession`（见 AL-01） |
| `velt-state` | `leak_alert_for`（`lib.rs:1037`） | 旧 leak API；可用 `anomaly` 查询替代 |
| `velt-state` | `is_process_watched`（`lib.rs:1098`） | 无调用，疑似旧 UI 过滤路径遗留 |
| `velt-state` | `clear_net_history`（`lib.rs:1254`） | 无调用，疑似历史清空功能残留 |
| `velt-ui` | `step_animation`（`components/scroll.rs:145`） | 无调用；旧滚动动画 helper |
| `velt-ui` | `insert_char`（`components/text_input.rs:121`） | 无调用；文本输入 helper 可能被直接字段操作取代 |
| `velt-ui` | `draw_pill_badge`（`components/widgets.rs:188`） | 无调用；旧浮窗徽标绘制 |
| `velt-ui` | `draw_card`（`components/widgets.rs:53`） | 无调用；旧卡片 helper（当前各主题用主题专用 card） |
| `velt-ui` | `toggle_software_render`（`lib.rs:2667`） | 无调用；旧软件渲染切换入口，实际设置走 `SetRenderPreference`？ |
| `velt-ui` | `draw_dashed_rect`（`painter.rs:1814`） | 无调用；旧绘图辅助 |
| `velt-ui` | `format_pill_rate`（`pill.rs:3213`） | 无调用；旧速率格式化（当前用 `Fixed` 缓冲） |
| `velt-ui` | `taskbar_compact_segments`（`pill.rs:589`） | 无调用；旧任务栏布局算法 |
| `velt-ui` | `row_bg`（`themes/fluent/kit.rs:1292`） | 无调用；Fluent 旧行背景 helper |
| `velt-ui` | `mix_alpha`（`themes/fluent/kit.rs:143`） | 无调用；颜色混合 helper |
| `velt-ui` | `progress_bar`（`themes/fluent/kit.rs:1434`） | 无调用；旧进度条控件 |
| `velt-ui` | `clamp_f`（`themes/fluent/kit.rs:1475`） | 无调用；可由 `f32::clamp` 替代 |
| `velt-ui` | `ease_out_soft`（`themes/fluent/tokens.rs:180`） | 已有 `#[allow(dead_code)]`，token/动画函数未使用 |
| `velt-ui` | `row_dividers`（`themes/mod.rs:117`） | 无调用；`ThemeStyle::row_dividers` 设计 token 未接入 |
| `velt-ui` | `metric_soft`（`themes/mod.rs:714`） | 无调用；主题颜色 helper 未接入 |
| `velt-ui` | `draw_static_headers`（`components/table.rs:61`） | `#[allow(dead_code)]`；旧表格头部绘制 |
| `velt-ui` | `draw_row_shell`（`components/table.rs:98`） | `#[allow(dead_code)]`；旧表格行壳 |
| `velt-ui` | `begin_virtual_table`（`lib.rs:2846`） | `#[allow(dead_code)]`；旧虚拟表绘制入口 |
| `velt-ui` | `format_net_pair_into`（`lib.rs:9438`） | `#[allow(dead_code)]`；旧网络速率对格式化 |
| `velt-win32` | `copy_to_clipboard`（`lib.rs:985`） | 全仓无调用；App 层已有自己的复制实现 |
| `velt-win32` | `read_from_clipboard`（`lib.rs:1069`） | 全仓无调用；同上 |
| `velt-win32` | `trigger_existing_instance_update_check`（`lib.rs:1185`） | 无调用；疑似旧 IPC 更新检查入口 |
| `velt-win32` | `relaunch_elevated`（`lib.rs:1356`） | 无调用；当前提权走 `run_elevated_exe_and_wait`（plus actions） |
| `velt-win32` | `end_window_spy_at_cursor`（`lib.rs:2118`） | 无调用；旧窗口定位器清理函数 |

#### 7.2.2 `#[allow(dead_code)]` 与空函数体

- 38 处 `#[allow(dead_code)]`：分布在 `neutral/tokens.rs` 7、`lib.rs` 6、`fluent/kit.rs` 6、`components/table.rs` 5、`fluent/tokens.rs` 4、`components/widgets.rs` 2、`shell_layout.rs` 1、`curtain.rs` 1、`graph.rs` 1、`mod.rs` 1、`style_picker.rs` 1 等。典型：
  - `themes/neutral/tokens.rs:22–28`、`37`：未用的 `RADIUS_TAB_TRACK` / `RADIUS_TAB` / `RADIUS_SMALL` / `RADIUS_TOAST` / `GUTTER`；L57/66 未用 `curtain`/`sheet` 颜色函数。
  - `themes/fluent/tokens.rs:144–180`：`PAGE_HEADER_MIN_H`、`PAGE_PAD_X`、`DECEL_CURVE`、`ease_out_soft`。
  - `lib.rs:1567` 的 `COLHDR_H`、L2846 `begin_virtual_table`、L6455 `draw_sidebar`。
- 空函数体全仓 77 个，需要区分：
  - 73 个是 `velt-win32` 的 EventSink 默认回调（如 `lib.rs:225–265` 的 `on_capture_lost` 等、`lib.rs:3103–3117`、`3479–3518`，`pill.rs:59–73`），属于 trait 默认空实现，**不是未完成**。
  - 真正需要处理的是 4 个非 Win32 空函数：
    1. `crates/velt-ui/src/tabs/processes.rs:3344` — 非 Plus 的 `draw_drawer_privileges` 空桩；
    2. `crates/velt-ui/src/themes/curtain.rs:452` — `_accent_unused` 无意义占位；
    3. `crates/velt-ui/src/themes/fluent/tokens.rs:129` — `adjust_contrast` 有意 no-op（注释已说明）；
    4. `crates/velt-ui/src/themes/neutral/tokens.rs:174` — 同上，注释说明 Neutral 不做对比度钳制。后两者可保持，但建议用 `#[inline] const fn` 或注释明确“契约 no-op”。

### 7.3 未完成代码与占位实现

#### UN-01（高）Fluent/Neutral 页面存在 56 处占位 `let _ = …`

统计口径：生产代码中匹配 `let _ = (变量/元组/常量);` 的独立占位语句（排除测试/截图模块、排除有真实副作用的 `tx.send`/格式结果丢弃）。

| 文件 | 数量 | 典型位置 |
|---|---:|---|
| `velt-ui/src/themes/fluent/pages/performance.rs` | 10 | L32 `let _ = ui;`、L108 `let _ = (ui, fmt);`、L222 `let _ = content_h;`、L375 `let _ = fb;`、L418/419 `let _ = RADIUS_XL; let _ = Icon::Info;`、L541 `let _ = fmt_buf;`、L686 `let _ = BASE_MED;`、L759 `let _ = metric_total_into;` |
| `velt-ui/src/themes/fluent/pages/settings.rs` | 8 | L242 `let _ = (inner_w, q);`、L400 `let _ = half;`、L486 `let _ = state;`、L635 `let _ = y;`、L682 `let _ = inner_w;`、L945 `let _ = stage_title;`、L1132 `let _ = state;`、L1215 `let _ = SECTION;` |
| `velt-ui/src/themes/curtain.rs` | 6 | L245 `let _ = settle;`、L327/328 `let _ = cover; let _ = switched;`、L359 `let _ = total;`、L382 `let _ = cover;`、L439 `let _ = total;` |
| `velt-ui/src/themes/neutral/widgets.rs` | 4 | L109 `let _ = t;`、L319 `let _ = clean_r;`、L575 `let _ = cy;`、L741 `let _ = (scale, draw_clean_btn, NSM_SEMI);` |
| `velt-ui/src/themes/neutral/performance.rs` | 3 | L88 `let _ = (ui, state, m, fmt_buf);`、L325 `let _ = peak_val;`、L559 |
| `velt-ui/src/themes/fluent/pages/processes.rs` | 3 | L169 `let _ = det_w;`、L801 `let _ = BASE_MED;` |
| `velt-ui/src/themes/fluent/pages/memory.rs` | 3 | L284 `let _ = preset_lbl;`、L301 `let _ = next_preset;`、L508 `let _ = RADIUS_XL;` |
| `velt-app/src/actions/process.rs` | 3 | L414 `let _ = (pid, created);`、L421 `let _ = all;`、L492 `let _ = bit;`（非 Neutral 构建） |
| `velt-win32/src/lib.rs` | 2 | 其余零散分布在以下文件共 14 处 |

其余 14 处各 1 个，分布文件：`themes/fluent/frame.rs`、`themes/fluent/pages/ports.rs`、`tabs/performance.rs`、`themes/style_picker.rs`、`themes/fluent/pages/startup.rs`、`themes/fluent/widgets.rs`、`themes/mod.rs`、`themes/neutral/frame.rs`、`onboarding.rs`、`themes/neutral/processes.rs`、`themes/neutral/settings.rs`、`themes/neutral/tokens.rs`、`actions/settings.rs`、`themes/fluent/graph.rs`。

重点可疑实现：

1. `crates/velt-ui/src/themes/fluent/pages/performance.rs:108–119`：
   ```rust
   fn metric_total_into(ui: &VeltUi, state: &AppState, m: PerfMetric, fmt: &mut String) -> &'static str {
       let _ = (ui, fmt);
       match m {
           PerfMetric::Cpu => if state.latest.is_some() { "" } else { "—" },
           _ => "",
       }
   }
   ```
   该函数丢弃了 UI 与输出缓冲参数，只对 CPU 返回空串或破折号，其他指标全部返回空字符串；L759 甚至写 `let _ = metric_total_into;` 丢弃函数引用。推测是 Fluent 性能页“总览指标”算法未完成/被原型简化后留下的桩。
2. `metric_model`（`themes/fluent/pages/performance.rs:31–45`）也 `let _ = ui;` 并只检查 `state.latest` 的 CPU 名称，与函数名暗示的模型数据选择不符。
3. `themes/curtain.rs` 的 `settle`、`cover`、`switched`、`total` 等若为旧切换幕布动画计算变量，应在重构时删除或接入动画；目前计算丢弃属于“半成品动画路径”。
4. `onboarding.rs:322` 的 `let _ = ss;`：`ss` 是 `ui_settings` i18n 引用，说明该函数曾计划使用设置文案但未接入。

建议：按文件清理 `let _ =`；若变量无用途删除其计算，若代表未接完的功能（如 `metric_total_into`、`settle/cover`）建任务明确实现或删除，并把占位语句作为 CI 禁止项（只允许带注释的 `let _ = tx.send(...)` 这类有意忽略）。

#### UN-02（中）条件编译空桩与哑参数

- `crates/velt-ui/src/tabs/processes.rs:3344`：非 Plus 空实现 `draw_drawer_privileges`。
- `crates/velt-app/src/actions/process.rs:414/421/492`：`let _ = (pid, created);`、`let _ = all;`、`let _ = bit;` 吞掉 Neutral 动作参数（非 Neutral 构建）。
- `crates/velt-app/src/actions/settings.rs:1708`：`let _ = action;` 吞掉 Fluent/Neutral 动作。
- `crates/velt-ui/src/themes/curtain.rs:452`：`fn _accent_unused(_: AccentColor) {}`。
- 另有 3 个 `UiAction::Focus*` 在 action 分发器中为空 arm：`actions/navigation.rs:638`（`FocusRuleMemory`）、`actions/settings.rs:384`（`FocusCustomAccentInput`）、`actions/settings.rs:538`（`FocusSettingsSearch`）。这些动作在 `main.rs:4291–4303` 已先映射为 `FocusedInput`，空 arm 故意避免二次处理；建议在 arm 内写注释或改为 `EarlyReturn` 语义，避免被误认为遗漏实现。

#### UN-03（中）12 个 `#[ignore]` 测试的覆盖与原因不完整

| 类型 | 位置 | 说明 |
|---|---|---|
| 真机探针 | `velt-core/src/disk_info.rs:1365`、`memory.rs:785`、`telemetry_tests.rs:213`、`updater.rs:1294` | 需要真实磁盘/内存状态/6 秒采样/GitHub WinHTTP，CI 默认不跑 |
| 手工截图生成器 | `velt-ui/src/settings_audit_screenshots.rs:231,312,527,692,1147,1268,1541,1782` | 8 个 `#[ignore]`，其中 `render_webview2_host_screenshots`（L1541）只有 `#[ignore]`、没有原因字符串 |
| 缺失运行时验证 | 上述真机探针 | `PawnIoSession`、新版传感器/ETW 实际数值、WinHTTP 下载均无默认执行的集成测试；与 UI 承诺能力相关 |

建议：
- 给 L1541 补 `#[ignore = "..."]` 原因，并统一手工截图测试命名/输出目录约定。
- 为 PawnIO/传感器/ETW 增加“驱动缺失/服务缺失时的优雅降级”默认启用测试；真机测试保留 ignored，但在发布前脚本中显式运行。

### 7.4 补充注释问题（遗留/未完成语境）

在 4.2 的基础上补充：

- `velt-core/src/plus/sensors.rs:2` 注释称「Optional third-party officially signed PawnIO auto-detection & safe module runner」，暗示模块执行器可用；但实际无调用（AL-01），注释会误导读者以为功能已接通。
- `velt-core/src/fixed.rs:166–178` 明确写 `legacy MiB ...`，`settings.rs:943` 等为兼容代码；这些是有意 legacy，不是坏味道，但应对应 docs 的兼容年限/删除条件。当前注释没有说明“何时可删除”或对应版本。
- `velt-ui/src/themes/curtain.rs:102` 等仍描述旧帧退场逻辑，而函数内多处丢弃 `settle/cover/switched/total`，注释与实现可能不一致，建议补注释说明这些变量为何弃用或删除。
- `velt-core/src/plus/sensors.rs` 的 `PawnIoSession` 文档为「Safe RAII session handle for executing signed PawnIO .bin modules when the user has installed official third-party signed PawnIO.」——API 本身完整，但未接主流程，属于“已写文档未交付行为”。
- 无 `TODO`/`FIXME` 不代表没有未完成项：本项目的未完成项主要体现为 `let _ =` 占位、`#[allow(dead_code)]`、`#[ignore]` 与空桩，建议统一使用 `// TODO(owner, issue):` 或 issue 编号，避免下一位维护者误判为稳定代码。

### 7.5 补充整改优先级

| 优先级 | 动作 | 目标文件 |
|---|---|---|
| P0 | 决定 PawnIO 功能：接通 CPU 传感器模块执行，或下线 `PawnIoSession` 并修正 UI 文案 | `core/plus/sensors.rs`、`core/plus/mod.rs`、`ui/onboarding.rs`、`ui/plus/pages.rs` |
| P0 | 清理 33 个零引用公共函数（删除或标注外部契约/弃用） | 见 7.2.1 表 |
| P0 | 删除旧 CPU 频率包装 `compute_live_mhz`，测试迁至 `compute_live_mhz_checked` | `core/cpu.rs`、`core/tests.rs` |
| P0 | 清理 56 处占位 `let _ =` 中明显无意义项；修 `metric_total_into`/`metric_model` 桩 | Fluent/Neutral pages、`curtain.rs`、`actions/process.rs` |
| P1 | `Leak*` → `Anomaly*` 内部命名迁移；`HistoryAnomaly*` 别名收口；`theme.rs` 门面迁移计划 | `state/lib.rs`、`anomaly*.rs`、`state/leak.rs`、`ui/theme.rs` |
| P1 | 澄清兼容代码边界并加文档/测试（ByteUnit Legacy、CSV MiB、Pulse 迁移、autostart/IFEO 旧参数） | `core/settings.rs`、`fixed.rs`、`history.rs`、`autostart_task.rs`、`ifeo.rs`、`state/csv.rs` |
| P1 | 补 `#[ignore]` 原因与发布前真机验证脚本；为传感器缺失降级增加默认测试 | `settings_audit_screenshots.rs`、`sensors.rs`、`disk_info.rs`、`telemetry_tests.rs` |
| P2 | 为 CPU 频率来源建立优先级文档，并把纯算法函数从 `CpuCollector::sample` 拆分 | `core/cpu.rs` |

---

## 8. 改进路线图

### Phase 0：工具与低风险清理（建议 1–2 天）

| 编号 | 动作 | 涉及文件 | 风险 | 验证 |
|---|---|---|---|---|
| P0-1 | 单独执行 `cargo fmt --all` 并提交（独立 commit，不混业务） | 55 个文件 | 低（无逻辑变化） | `cargo fmt --all --check` |
| P0-2 | 补 `velt-core` 14 处 SAFETY 注释；修 `settings.rs:1995` collapsible_if；补 `gpu.rs:195` / UI smoke tests 说明 | `core/{cpu,lib,plus/sensors,gpu,settings}.rs`、UI smoke tests | 低 | `cargo clippy --workspace --all-targets -- -W clippy::undocumented_unsafe_blocks -D warnings` |
| P0-3 | 统一三个 `tr()` 的参数顺序/命名；修复 3-step/3-dot/7 tabs 过时文案和测试名 | `plus/pages.rs`、`fluent/kit.rs`、`style_picker.rs`、`i18n/*`、`onboarding.rs`、`lib.rs` 测试 | 低 | `rg 'tr\\('` 人工抽查 + UI 测试 |
| P0-4 | 设置分类魔法数字 `3` 替换为具名常量/枚举；`FluentSettingsCat(3)` 改为显式目标 | `actions/plus.rs`、`tabs/settings.rs`、`themes/fluent/pages/settings.rs` | 低 | 设置跳转测试 |
| P0-5 | 删除 `_accent_unused` 等明显无效占位；清理旧 `draw_sidebar` 前先确认无调用 | `themes/curtain.rs`、`lib.rs` 等 | 低 | `cargo check` 各矩阵 |

### Phase 1：可读性治理（建议 1–2 周）

| 编号 | 动作 | 收益 | 风险 |
|---|---|---|---|
| P1-1 | 拆分超长渲染函数：`draw_performance_tab`（1700）、`draw_process_list`（1272）、`draw_hunter_tab`（1182）、`draw_users_tab`（925）、`draw_floating_pill_widget`（924）、`draw_kernel_etw/audit` 等 | 显著降低单函数认知负担，便于 1:1 视觉对齐验证 | 中（像素回归风险，需截图/布局测试护航） |
| P1-2 | 拆分 Action handler：`actions/settings.rs::handle`（1338）、`actions/plus.rs::handle`（1006）、`actions/process.rs::handle`（847）、`actions/navigation.rs::handle`（502） | 降低动作路由耦合、便于按领域测试 | 中 |
| P1-3 | `draw_outline_btn` / `_inner` / `draw_primary_btn_inner` 布尔参数改为样式枚举/上下文结构；逐步清 42 处 `too_many_arguments` | 调用点自解释，减少参数顺序错误 | 中（全 UI 调用点多） |
| P1-4 | 31 个缺 `//!` 文件补模块文档；优先 `actions/*`、`velt-setup`、`core` 关键模块；公共 API 补单位/边界/invariant | 新成员可快速理解模块边界 | 低 |
| P1-5 | 删除/清理 38 处 `dead_code` 与空桩；把 cfg 空转从函数体内移到模块边界 | 减少阅读噪音 | 低—中 |
| P1-6 | 将 `lib.rs` / `main.rs` 内嵌测试迁至独立 `tests` 文件/目录，截图与零分配测试按页面拆分 | 缩短主文件、加快定位 | 低（需保持测试覆盖） |

### Phase 2：结构解耦（建议 1–2 个迭代）

| 编号 | 动作 | 关键设计 |
|---|---|---|
| P2-1 | 拆分 `VeltUi` 372 字段 | 引入 `FrameScratch` / `PageState` / `OverlayState` / `ThemeState`；`impl VeltUi` 分布按子结构迁移 |
| P2-2 | 拆分 `UiAction` 与 App Action | `AppAction`（业务命令）与 `UiAction`（展示交互）分层；应用层不再处理 `NeutralToggleChecked` 等主题按钮语义 |
| P2-3 | 解耦 `plus` 与核心数据模型 | 稳定 `MetricMask = u16`、`WidgetMetric` 全量；新增 `Capabilities`/`Edition` 适配层；移除业务函数内 300+ cfg |
| P2-4 | 主题公共层 | 新建 `themes/winui_common`；禁止 Neutral 引用 Fluent；独立 `NeutralState` |
| P2-5 | 统一 i18n | UI 文案迁入资源结构/表；清除 896 个内联中文字面量与 53 处 `current_lang()` 直判 |
| P2-6 | 设置分区模型 | 将 69 字段 `VeltSettings` 拆域结构，保持 JSON 兼容；手写解析拆子模块 |
| P2-7 | 平台边界收敛 | `velt-core` 的 Win32 调用按子系统收敛到安全封装，逐步将 UI/App 的平台查询收回 `velt-win32` |

### Phase 3：持续门禁（防回退）

建议在 CI 中固定以下检查（可按阶段启用）：

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -W clippy::undocumented_unsafe_blocks -D warnings`
3. `cargo check` / `cargo test` 全 Feature 矩阵（沿用现有脚本）
4. 结构边界检查：
   - `velt-state` 禁止出现 `windows`/`unsafe`
   - `themes/neutral` 禁止出现 `themes::fluent`
   - `velt-ui` 测试代码外禁止新增裸 `WindowsAndMessaging` / 窗口生命周期调用
5. 代码规模与规范：
   - 禁止新增 `#[allow(dead_code)]`（需带 `// reason:` 及清理期限）
   - 单函数超过 300 行需评审豁免（可先对 UI 核心文件做 warning）
   - 模块文档检查：`crates/*/src/**/*.rs` 前 10 行必须含 `//!`（测试辅助可白名单）
   - 公共 `pub` 项必须带 `///`（至少对 core/state/ui 公共 API）
   - 文案 lint：`velt-ui` 非资源文件禁止新增含中文字符串字面量

---

## 9. 附录

### 附录 A：审计方法与复现命令

```powershell
# 文件/行/函数统计：crates/**/*.rs，排除 target
# 格式化检查
cargo fmt --all --check

# 规范要求的 Clippy 检查（当前会失败）
cargo clippy --workspace --all-targets -- -W clippy::undocumented_unsafe_blocks -D warnings

# 排除 undocumented_unsafe_blocks 收集其余 lint
cargo clippy --workspace --all-targets -- -A clippy::undocumented_unsafe_blocks
```

统计口径说明：

- 行数使用逐文件 `Get-Content` 统计，包含空行和测试模块；总行数 159,323。
- 函数数量与最长函数通过花括号匹配近似扫描（忽略字符串/注释），包含测试函数；UI/闭包密集处可能有 1–2 行边界误差，用于趋势和 Sorting，不替代 rust-analyzer。
- 公共 API 文档率：`pub`（不含 `pub(crate)`）的 `fn/struct/enum/trait/type` 定义，向前 6 行内出现 `///` 视为有文档；宏、字段、trait impl 未计入。
- “缺就近 SAFETY”采用两种口径：
  1. `cargo clippy ... undocumented_unsafe_blocks` 的精确结果（`velt-core` 14 处）；
  2. 前 3 行未出现 `SAFETY` 的启发式扫描（全仓 18 处，包含 `unsafe fn` 和测试辅助块）。
- 中文字符串字面量统计排除测试/截图文件，按含 CJK 字符的双引号字符串匹配，包含格式化模板和翻译调用实参。

### 附录 B：缺少 `//!` 模块文档的 31 个文件

- `crates/velt-app/`：`build.rs`、`src/worker.rs`、`src/actions/hunter.rs`、`src/actions/memory.rs`、`src/actions/navigation.rs`、`src/actions/process.rs`、`src/actions/services.rs`、`src/actions/settings.rs`
- `crates/velt-core/src/`：`icon.rs`、`lock.rs`、`peb.rs`、`ports.rs`、`registry.rs`、`tests.rs`、`trust.rs`、`window_ops.rs`、`ifeo/tests.rs`、`net/tests.rs`、`nt/tests.rs`、`ports/tests.rs`、`process/tests.rs`、`startup/tests.rs`
- `crates/velt-setup/`：`build.rs`、`payload_codec.rs`、`src/config.rs`、`src/ops.rs`、`src/painter.rs`、`src/payload.rs`、`src/ui.rs`
- `crates/velt-state/src/`：`tests.rs`
- `crates/velt-ui/src/`：`allocation_tests.rs`
- `crates/velt-app/build.rs`（计入 app 行）

> 计数：app 8 + core 14（含 6 个 tests）+ setup 7 + state 1 + ui 1 = 31。  
> 备注：`actions` 目录中 `mod.rs` 已有模块说明，以上缺文档主要集中在具体 action 文件。

### 附录 C：Clippy 警告完整位置（关闭 undocumented_unsafe 后）

- `velt-core/src/settings.rs:1995` — `collapsible_if`
- `velt-ui/src/tabs/hunter.rs:899,930` — `if_same_then_else`（两个分支均为 `62.0`）
- `velt-ui/src/tabs/processes.rs:2396,3066` — `unnecessary_cast`（`f32 as f32`）
- `velt-ui/src/tabs/processes.rs:3086` — `needless_range_loop`
- `velt-ui/src/tabs/history.rs:763` — `needless_range_loop`
- `velt-ui/src/tabs/settings.rs:3360` — `if_same_then_else`（两个分支均返回 `&t.text_1`）
- `velt-ui/src/tabs/startup.rs:67` — `needless_lifetimes`
- `velt-ui/src/settings_audit_screenshots.rs:1874,1882` — `useless_conversion`（`"LISTEN".into()`）
- `velt-ui/src/settings_audit_screenshots.rs:1902` — `type_complexity`（15 元组数组）

### 附录 D：注释语言抽样统计（按文件前 15）

| 文件 | 英文注释行 | 中文注释行 |
|---|---:|---:|
| `velt-win32/src/lib.rs` | 161 | 0 |
| `velt-ui/src/lib.rs` | 153 | 0 |
| `velt-core/src/cpu.rs` | 131 | 0 |
| `velt-ui/src/painter.rs` | 126 | 0 |
| `velt-core/src/plus/process_power.rs` | 121 | 0 |
| `velt-app/src/main.rs` | 99 | 0 |
| `velt-core/src/gpu.rs` | 96 | 0 |
| `velt-core/src/process.rs` | 90 | 0 |
| `velt-core/src/plus/sensors.rs` | 82 | 0 |
| `velt-core/src/plus/away_alerts.rs` | 81 | 0 |
| `velt-core/src/plus/ipc.rs` | 81 | 0 |
| `velt-win32/src/pill.rs` | 81 | 0 |
| `velt-ui/src/tabs/settings.rs` | 70 | 14 |
| `velt-core/src/i18n/mod.rs` | 69 | 0 |
| `velt-state/src/tests.rs` | 68 | 0 |

### 附录 E：本次审查基线声明

- 本次审查未运行修改性命令，没有修改 `stash@{0}`、`promo/` 或任何源代码。
- `cargo fmt --all --check` 与 Clippy 仅做检查；产生的 `target/clippy*.err`、`target/clippy*.out`、`target/cp*.log` 等均为 `target/` 下临时诊断日志（已在 `.gitignore` 范围内）。
- 本报告只覆盖当前磁盘快照；在执行 Phase 0/1 前建议重新运行附录 A 命令确认行号与指标未发生漂移。
---

## 10. 2026-12-27 晚间补充审计（三主题一致性修复、原版 Logo 与输入框解耦后）

> 审计对象：`D:\Project\Velt`（`feat/new-ui` 未提交工作区，含三主题 UI 一致性修复、`assets/velt-icon.svg` 统一 Logo、文本输入组件重构）。  
> 审计口径：延续本报告第 3、4、5、7 节，**只覆盖非 bug 类的注释/文档、可维护性、死代码与耦合问题**；不重复登记 `bug-audit.md` 中的运行时缺陷。  
> 快照指标：`crates/` 下 157 个 `.rs` 文件、161,578 行；`velt-ui/src/lib.rs` 12,375 行；`velt-app/src/main.rs` 9,670 行；`components/text_input.rs` 781 行；`brand_icon.rs` 524 行。

### 10.1 新修改代码的注释与文档补充审查

#### 已在本轮顺手修正的注释/文档问题

| 位置 | 原问题 | 处理结果 |
|---|---|---|
| `crates/velt-ui/src/onboarding.rs:1,15,58,266` | Velt+ 已有第 4 步，模块文档、构造注释和进度点注释仍写 `3-step` / `3-dot` | 改为按实际 `ONBOARDING_STEP_COUNT`（标准 3 步 / Plus 4 步）描述，移除硬编码数量 |
| `crates/velt-core/src/i18n/mod.rs`、`en_us.rs`、`zh_cn.rs` | 重新打开引导的说明仍写“3-step / 3 步” | 改为“quick setup wizard / 快速配置向导”，不再与 Plus 步数冲突 |
| `crates/velt-ui/src/lib.rs` 测试 | `drawer_three_tabs_hit_test_and_reset_scroll_on_switch` 名称停留在旧抽屉页签数 | 重命名为 `drawer_tabs_hit_test_and_reset_scroll_on_switch` |
| `crates/velt-ui/src/tabs/settings.rs` | 6 处分区注释使用中文 + `Page N` + `Screenshot N`；行内图标注释中英混排 | 统一为英文功能分区注释，删除易失效的截图编号 |
| `crates/velt-ui/src/themes/curtain.rs` | `#[allow(dead_code)] fn _accent_unused(_: AccentColor) {}` 占位函数 | 删除函数及不再使用的 `AccentColor` 导入 |
| `crates/velt-ui/src/lib.rs` 旧侧栏 | `draw_sidebar` / `draw_nav_button` 为 `#[allow(dead_code)]` 旧实现，仍按旧导航布局维护 | 连同仅被其使用的 `SidebarNav::version/architecture/version_divider` 一并删除；`sidebar_icon_rect` 仅保留为 `#[cfg(test)]` 辅助 |
| `crates/velt-app/src/worker.rs`、`actions/{hunter,memory,navigation,process,services,settings}.rs`、`velt-ui/src/allocation_tests.rs` | 缺模块级 `//!` 说明 | 补充职责/边界说明；`velt-ui` 与 `velt-app` 模块现已全部带 `//!` |
| `crates/velt-ui/src/brand_icon.rs`、`components/text_input.rs`、`painter.rs::draw_velt_logo` | 新增文件/公共入口需要文档 | 新模块顶部均写明职责边界；原版图标说明其源为 `assets/velt-icon.svg`，输入组件写明不依赖 `VeltUi`/`AppState`/Direct2D/UiAction |

#### 补充审查结论（新修改与遗留注释）

| 编号 | 结论 | 证据/说明 |
|---|---|---|
| CM-07（低） | 新代码注释总体符合规范 | `brand_icon.rs` 标明资源来源与像素输出；`text_input.rs` 标明纯状态组件边界；本轮新增 host 方法对 selection/drag/clipboard 有 doc comment；全仓无新增 `TODO`/`FIXME`/`HACK` |
| CM-08（已解决，见 §11） | 原记录 39 处 UI 中文行注释已全部翻译为英文 | 当前 `rg "//.*[一-龥]" crates/velt-ui/src` 为 0；用户可见中文字符串未动 |
| CM-09（已解决，见 §11） | 原 23 个缺 `//!` 的文件已全部补齐模块文档 | 当前 `crates/**/*.rs` 扫描无缺少 `//!` 的文件 |
| CM-10（core 已解决，见 §11） | `velt-core` SAFETY 注释与 Clippy 阻断已补齐；公共 API `///` 文档率仍需后续补充 | `cargo clippy -p velt-core --features plus -- -W clippy::undocumented_unsafe_blocks -D warnings` 通过 |
| CM-11（低） | 已清理的过时标记复查 | `rg "3-step|3-dot|three tabs|drawer_three|Screenshot [0-9]|Page [0-9]:|_accent_unused"` 在 `crates/` 下已无命中 |

### 10.2 全代码耦合审查与输入框前端解耦

#### 问题定位：输入框不是“单选失效”，而是“组件状态宿主耦合”

修改前的输入实现把“组件状态”和“宿主业务字段”混在 `VeltUi` 内：

- 只有 `Search` 拥有 `search_caret`/`search_sel_anchor`；`RuleInput`、`RuleMemory`、`SettingsSearch`、`HunterFile`、`HunterPort`、`RunInput`、`PlusWebhookUrl`、`PlusRuleTarget`、Palette 等只直接对 `String` 做 `push`/`pop`，没有独立 caret。
- `text_selected_all` 是一个全局布尔值，所有输入共享；切换或全选一个输入会污染其他输入。
- `VeltUi` 内 6 个编辑入口（`clear_focused_text`、`pop_char_focused_text`、`pop_word_focused_text`、`insert_str_focused_text`、`insert_char_focused_text`、`move_search_caret`）各自按 `FocusedInput` 写大段 match，编辑逻辑重复且只对 `Search` 使用选区。
- 鼠标拖选入口只有 `start_search_drag`/`update_search_drag`；`on_mouse_down` 只对搜索框启动拖拽；`widgets::draw_text_with_caret_sel` 只在 `Search` 分支传入 `search_state`，其余输入绘制时忽略更新后的 caret/选区。
- `main.rs` 的按键处理也按输入类型复制多块 `Delete`/方向键分支，剪贴板复制/剪切只对 `Search` 生效。

这导致实际行为回归：**在非搜索输入里打字后，鼠标拖选/双击选中不会生效；已有选区时继续输入不会替换选区；在全选一个输入后切到另一个输入，`text_selected_all` 仍可能保持；方向键/Home/End/Delete 对多数输入不起作用。**

#### 解耦后的组件分层

1. **纯组件状态层**：`crates/velt-ui/src/components/text_input.rs`
   - `FocusedInput`：逻辑焦点枚举；
   - `InputSlot`：11 个固定存储槽（含 `Palette` 和两个 Plus 输入，避免 cfg 改变槽位索引）；
   - `TextField`：单输入独立的 caret、selection anchor、select-all、drag 状态与编辑/拖选/移动/十六进制过滤算法；
   - `TextInputManager`：按槽位持有独立的 `TextField`，不再有任何“全输入共享 selection”字段；
   - 该文件不依赖 `VeltUi`、`AppState`、`velt-core` 业务模块、Direct2D/DirectWrite 或 `UiAction`，只做纯状态与文本边界运算。
2. **宿主适配层**：`crates/velt-ui/src/lib.rs` 的 `VeltUi`
   - `TextInputLayout` 记录每个槽位当前帧的点击矩形、文本起点/宽度与字体；
   - `edit_active_text` 统一处理所有文本修改，输入框的 caret/selection 状态由 `TextInputManager` 根据当前焦点路由，不再为每个输入维护一套编辑分支；
   - `draw_input_text` 把 slots 状态、overflow、IME 位置交给共享绘制组件；`TextInputSpec` 新增显式 `input: InputSlot`，所有调用方（Paper、Fluent/Neutral `kit::text_box`、设置、Hunter、Plus、Palette、Run 弹窗）都通过同一个组件绘制；
   - 通用鼠标入口：`start_text_input_drag` / `update_text_input_drag` / `stop_text_input_drag` / `double_click_text_input`，覆盖所有输入并自动遵守 overlay/modal 优先级；`start_search_drag` 保留为兼容包装；
   - 通用键盘/剪贴板入口：`move_focused_caret`、`delete_forward_focused_text`、`select_all_focused_text`、`focused_text_selection`、`cut_focused_selection`。
3. **事件层**：`crates/velt-app/src/main.rs`
   - `on_mouse_move` / `on_mouse_up` / `on_mouse_down` / `on_mouse_double_click` 改为调用通用拖拽 API；
   - `handle_text_caret_key` 统一处理方向键、Home/End、Delete、Shift 选区与上下键清除选区；
   - `Ctrl+A`、`Ctrl+C`、`Ctrl+X`、`Ctrl+V` 对全部输入生效，失败时保留选区（与既有剪贴板测试契约一致）。
4. **绘制组件**：`components/widgets.rs::draw_text_with_caret_sel`
   - 移除 `text_selected_all` 全局入参和 `search_state: Option<...>` 特例；
   - 每个槽位独立 `overflow` cell，按 caret 维持可视区并绘制选区、caret、IME 锚点。

#### 仍存在的耦合（如实登记，未宣称全部解完）

| 编号 | 现状 | 影响/后续 |
|---|---|---|
| CP-01（部分整改） | 输入 host 适配已迁至 `input_host.rs`；`VeltUi` 仍是大型单体控制器，巨型 `draw_*` 仍留在 `lib.rs` | 后续继续按 `PageState / OverlayState / FrameScratch` 拆字段并拆分 `draw_*` |
| CP-03（已整改，见 §11） | Neutral 已无 `themes::fluent` 引用；共用实现迁至 `themes/shared`，Fluent 仅保留 frame/state | 共享页面仍通过 `VeltUi.fluent` 保存页面局部状态，待拆通用页面状态字段 |
| CP-04（未变） | `UiAction` 仍有主题/Plus 展示细节变体，`actions/*.rs::handle` 仍大而全 | 尚未拆 `AppAction`/`UiAction` 分层；后续按领域拆 handler |
| CP-02（未变） | `feature = "plus"` 继续渗透业务层 | 输入槽位设计已避免因 Plus cfg 改变 `InputSlot` 索引；数据模型 `MetricMask`/`WidgetMetric` 仍待治理 |
| CP-07（部分整改） | `velt_core::i18n::choose(zh, en)` 统一本地化实现；Velt+ 改为显式 `tr_en_zh(en, zh)` | UI 内联中文字符串迁移到 i18n 资源仍需独立迭代 |
| CP-09（未变） | 测试仍与 `VeltUi` 内部字段强耦合 | 本轮新增测试通过公共输入 API 断言行为（`typed_rule_input_supports_mouse_selection_and_replacement`），但 `lib.rs`/`main.rs` 内嵌测试未拆分 |

### 10.3 本轮验证

- `cargo check --bin velt --no-default-features --features theme-paper|theme-fluent|theme-neutral`：全部通过，0 warning；
- `cargo check --bin velt --features plus`：通过，0 warning；
- `cargo test -p velt-ui --lib --features plus -- --test-threads=4`：**166 passed / 0 failed / 8 ignored**（新增 1 个输入回归测试，输入组件单测扩充至 5 个）；
- `cargo test -p velt-app --features plus -- --test-threads=4`：**84 passed / 0 failed**；
- `cargo test -p velt-core --features plus -- --test-threads=4`：**365 passed / 0 failed / 4 ignored**；
- 剩余优先级与第 8 节 Phase 1/2 一致：优先 `VeltUi` 拆分、`UiAction` 分层、主题公共层、core/setup 缺文档与 SAFETY 门禁。
---

## 11. 按审查内容整改结果（2026-12-27 深夜）

> 本节记录按 §4–§10 非 bug 项实际落地的修改、验证结果与仍未完成的结构性残留；未虚报已解完的耦合项。

### 11.1 已修复项

| 类别 | 原审计项 | 本轮处理 |
|---|---|---|
| 注释/文档 | CM-08 UI 中文行注释 39 处 | 全部翻译为英文；`rg "//.*[一-龥]" crates/velt-ui/src` 为 0；用户可见中文字符串未动 |
| 注释/文档 | CM-09 23 个文件缺 `//!` | `velt-app`/`velt-core`/`velt-setup`/`velt-state` 等全部补齐模块文档；全仓 `.rs` 扫描无缺 `//!` 文件 |
| 注释/文档 | CM-10 core `SAFETY` / Clippy 阻断 | `cpu.rs`、`gpu.rs`、`lib.rs`、`plus/etw_diag.rs`、`plus/sensors.rs` 补齐 `SAFETY`/`# Safety` 说明；`cargo clippy -p velt-core --features plus -- -W clippy::undocumented_unsafe_blocks -D warnings` 通过 |
| Clippy（core/UI 部分） | 嵌套 `if`、重复分支、冗余转换、`needless_range_loop`（部分）、复杂元组类型、生命周期等 | 修复 `settings.rs`、`sensors.rs`、`plus/pages.rs`、`brand_icon.rs`、`tabs/{hunter,processes,settings,startup}.rs`、`lib.rs` 已登记的告警；core 门禁通过 |
| 占位实现 | UI 4 处 `let _ = (...)` / 占位 `metric_total_into` | 全部删除；`rg "let _ = \(" crates/velt-ui/src` 为 0 |
| 死代码 | UI 零引用函数/结构 | 删除 `scroll::step_animation`、`widgets::{draw_card,draw_pill_badge,draw_kv}`、`table` 旧虚拟行/表头辅助、`painter::draw_dashed_rect`、`pill::{taskbar_compact_segments,format_pill_rate}`、`lib.rs` 的 `toggle_software_render`/`begin_virtual_table`/`format_net_pair_into`/`draw_primary_btn`/`draw_kv` 包装、`COLHDR_H`、`fluent/kit` 的 `mix_alpha/row_bg/progress_bar/clamp_f`、`tokens::ease_out_soft`、`themes/mod.rs::{row_dividers,metric_soft}`、`fluent/graph::_unused`、`style_picker/picker_width` 的无效 allow；`SegmentStyle::Subtle` 一并移除 |
| 死代码 | win32/state/core 零引用公共函数 | 删除 `copy_to_clipboard`、`read_from_clipboard`、`trigger_existing_instance_update_check`、`relaunch_elevated`、`end_window_spy_at_cursor`、`leak_alert_for`、`is_process_watched`、`clear_net_history`、`WidgetMetricOrder::{move_up,move_down}` 包装 |
| 结构解耦 CP-03 | Neutral 反向依赖 `themes::fluent` | 新建 `themes/shared/{kit,widgets,graph,tokens,pages,toast}` 承载 Fluent/Neutral 共用实现；Fluent 只保留 `frame`/`state`；`themes/neutral/**` 对 `themes::fluent` 的引用为 0；共享性能页的 Fluent 主体按 `theme-fluent` 条件编译 |
| 结构解耦 CP-01 | 输入 host 适配留在 `lib.rs` | 全部输入适配方法（约 300 行）迁到 `input_host.rs`，`lib.rs` 仅保留字段与调用点；纯组件 `components/text_input.rs` 边界不变 |
| 结构解耦 CP-04 | 设置分类魔法数字 3 | 新增 `tabs::settings::SETTINGS_CAT_*` 常量；`lib.rs::reveal_process_rules`、`FluentState::settings_cat`、Fluent/Neutral 设置页与分组匹配使用具名常量 |
| 结构解耦 CP-07 | `tr()` 三套参数顺序不一致 | 在 `velt_core::i18n` 新增 `choose(zh, en)`；`shared::kit::tr` 与 `style_picker::tr` 委托它；Velt+ `plus/pages.rs` 改名为 `tr_en_zh(en, zh)` 并更新 195 处调用 |
| 状态死字段 | `FluentState::page_tab` 只写不读 | 删除字段、初始化、赋值及 Neutral 切换页签时的写入 |
| 三主题行为 | Fluent/Neutral 标题栏额外命令面板按钮使直接搜索被覆盖 | 移除两主题标题栏重复的 `OpenPalette` 工具按钮，保证标题栏搜索框专注直接过滤（Fluent 冒烟测试恢复通过） |

### 11.2 本轮验证

- 主题库检查（`cargo check -p velt-ui --lib --no-default-features --features theme-paper|theme-fluent|theme-neutral|theme-all`）：全部通过，0 warning；
- 可执行文件检查（`cargo check --bin velt`，paper/fluent/neutral 单主题与 `--features plus`）：全部通过；
- `cargo test -p velt-ui --lib --no-default-features --features "theme-all,plus" -- --test-threads=4`：**175 passed / 0 failed / 8 ignored**；
- `cargo test -p velt-app --features plus -- --test-threads=4`：**84 passed / 0 failed**；
- `cargo test -p velt-core --features plus -- --test-threads=4`：**365 passed / 0 failed / 4 ignored**；
- `cargo test -p velt-core --no-default-features -- --test-threads=4`：**327 passed / 0 failed / 4 ignored**；
- `cargo clippy -p velt-core --features plus -- -W clippy::undocumented_unsafe_blocks -D warnings`：通过；
- `cargo clippy --workspace --all-targets`：**0 warning**；
- `cargo clippy -p velt-ui --no-default-features --features "theme-all,plus" --lib --tests`：**0 warning**；
- `cargo clippy -p velt-app --no-default-features --features "theme-all,plus"`：**0 warning**；
- `cargo fmt --all --check`：通过。

### 11.3 仍未完成/明确残留（后续迭代）

| 项 | 现状 |
|---|---|
| CP-01（其余） | `VeltUi` 仍是巨型单例，大量 `draw_*` / 布局 / Action 命中逻辑仍在 `lib.rs`；输入 host 适配已外移，Fluent 导航动作处理已抽到 `themes/fluent/actions.rs`。建议按 `PageState / OverlayState / FrameScratch` 继续拆字段与绘制模块 |
| CP-02（部分） | `MetricMask` 已固定为 `u16` 以稳定跨 feature 类型；`WidgetMetric` 变体/能力常量与 UI 分支仍受 `plus` 条件编译影响，完整运行时能力表迁移待后续迭代 |
| CP-04（部分） | Velt+ 动作中的硬编码 `FluentSettingsCat(3)` 已移除并复用 `reveal_process_rules()`；主题专用动作分支已按 feature 整体门控，去掉 `let _ = action/pid/bit` 空桩；`UiAction` 仍未拆为 `AppAction` / `ThemeInteraction`，巨大 `handle` 尚未按领域拆分 |
| CP-07（剩余） | 已新增 `velt_core::i18n::is_en()` 并替换 16 个文件中的重复语言比较；UI 内联中文字符串字面量仍大量存在，尚未全量迁入 `velt_core::i18n` 资源 |
| CP-09 | `lib.rs` / `main.rs` 内嵌大测试与 `VeltUi` 内部字段强耦合未拆分 |
| CP-05/06/08 | 导航枚举/状态枚举条件编译不一致、Win32 FFI 分散、设置模型与 i18n 模块扁平膨胀未在本轮处理 |
| 公共 API 文档 | 公共 `pub` API 的 `///` 文档覆盖率仍偏低，按原报告 CM-03/CM-05 后续补充 |
| 残余 `allow(dead_code)` | 仅剩少量主题状态/共享 Fluent/Neutral 条件编译字段与 `FilterPillStyle`/`Icon` 等历史枚举：`shared::{tokens,widgets}` 用 `cfg_attr(not(feature="theme-fluent"))` 限定，Fluent/Neutral `state` 仅在对应特征组合下允许死字段 |
### 11.4 2026-12-28 继续整改增量

- **静态门禁清零**：修复剩余 UI Clippy 风格告警（`too_many_arguments` 以局部 `allow` 标注、重复 `if` 分支合并、`needless_range_loop` 改迭代器、测试辅助类型改为类型别名、`div_ceil`/`push` 等）；修复 app 的 `ProtectionWorker` 复杂类型与 `starts_with` 告警；修复 win32 测试的 `single_range_in_vec` 告警。最终 `cargo clippy --workspace --all-targets`、`cargo clippy -p velt-ui --no-default-features --features "theme-all,plus" --lib --tests`、`cargo clippy -p velt-app --no-default-features --features "theme-all,plus"` 均为 0 warning。
- **格式化门禁**：执行 `cargo fmt --all`，`cargo fmt --all --check` 通过。
- **动作边界继续收敛**：`apply_fluent_action` 从 `themes/fluent/frame.rs` 抽到 `themes/fluent/actions.rs`（`any(theme-fluent, theme-neutral)` 编译），使 Neutral 构建无需编译 Fluent 渲染 frame 也能处理 `UiAction::Fluent*`；删除 `plus.rs` 中重复且硬编码的 `FluentSettingsCat(3)`；`actions/process.rs` 的 `Neutral*` 分支与 `actions/settings.rs` 的 `Fluent*` 分支改为整体 `#[cfg]` 门控，删除 `let _ = action/pid/bit` 空桩。
- **模型宽度稳定**：`velt_core::settings::MetricMask` 固定为 `u16`，普通版与 Plus 版跨 crate 类型签名不再随 feature 改变（`plus` 能力常量与变体仍保留编译期裁剪，见 §11.3 CP-02）。
- **语言判断集中**：`velt_core::i18n` 新增 `is_en()`，UI/app 共 16 个文件改用该辅助函数；`shared::kit::is_en()` 委托它。
- **空桩清理**：移除 `tabs/processes.rs` 非 Plus 下的空 `draw_drawer_privileges` 存根，由调用侧按 `cfg(feature = "plus")` 显式分派。
- **验证**：上述 `cargo fmt --all --check`、workspace Clippy、四个 `cargo check --bin velt` 组合通过；`velt-ui`（`theme-all,plus`）175 passed / 8 ignored、`velt-app`（plus）84 passed、`velt-core`（plus）365 passed / 4 ignored、`velt-core`（非 plus）327 passed / 4 ignored。
### 11.5 2026-12-28 继续拆分（根模块与测试体量收敛）

- **`velt-ui/src/lib.rs`**：11,699 行 → **4,453 行**。
  - 单元测试整体迁至 `lib_tests.rs`（`#[path = "lib_tests.rs"] mod tests;`，3,408 行），保持为 crate 根子模块，测试仍可用 `super::*` 访问内部字段，不需要把私有字段改为 `pub`。
  - 纯格式化/布局/数值辅助迁至 `ui_util.rs`（235 行，无 `VeltUi`/`AppState`/`UiAction` 依赖）。
  - `UiAction` / `DoubleClickAction` 枚举迁至 `ui_action.rs`（355 行），lib 根通过 `pub use` 保持原有路径兼容。
  - 模态框与右键菜单绘制迁至 `dialogs.rs`（1,104 行）；标题栏/更新弹窗/窗口按钮绘制迁至 `header.rs`（1,004 行）；动画推进迁至 `animations.rs`（485 行）；右键菜单目标解析与打开迁至 `context_menu.rs`（681 行）。
- **`velt-app/src/main.rs`**：9,690 行 → **4,217 行**。
  - `WindowHandler for VeltApp` 实现迁至 `window_handler.rs`（2,511 行）。
  - 单元测试整体迁至 `tests.rs`（2,952 行），仍为二进制 crate 根的子模块，保留原有 `super::*` 访问方式。
- **验证**：`cargo fmt --all --check` 通过；`cargo clippy --workspace --all-targets` 0 warning；`velt-ui`（`theme-all,plus`）175 passed / 8 ignored；`velt-app`（plus）84 passed。
- **后续状态**：本项列出的剩余拆分已在 §11.6 全部完成。
### 11.6 2026-12-28 全部拆分完成

- **`velt-ui/src/lib.rs`：1,627 行**（本轮从 4,453 行继续拆分）：
  - `ui_ctor.rs`（416，构造与默认状态初始化）、`ui_state_ops.rs`（386，标签/历史/启动项/服务/会话/进程数据同步）、`ui_shell.rs`（232，窗口壳/主题/语言/资源生命周期）、`ui_feedback.rs`（576，toast/右键菜单状态/确认框/悬停反馈）、`scroll_ops.rs`（611，滚动/缩放拖拽/指标排序拖拽/列分隔线）、`paint.rs`（236，顶层绘制入口与 Paper 主题绘制）、`ui_misc.rs`（493，清理动画/折叠组/滚动文本/页头/命令面板建议）。
  - 早先拆分保留：`ui_util.rs`、`ui_action.rs`、`dialogs.rs`、`header.rs`、`animations.rs`、`context_menu.rs`、`input_host.rs`。
  - `lib.rs` 现在只保留公共类型、`VeltUi` 字段定义、少量纯辅助与模块声明。
- **`velt-app/src/main.rs`：2,126 行**（本轮从 4,217 行继续拆分）：
  - `pill_handler.rs`（411，`PillHandler for AppPillHandler`）、`app_ctor.rs`（191，构造与环境初始化）、`app_widgets.rs`（395，更新检查/浮窗与任务栏生命周期）、`app_tasks.rs`（229，后台任务/内存清理/热键）、`app_runtime.rs`（626，运行时刷新/采集器/页签/详情与锁检查/主题同步）、`app_input.rs`（351，命令面板执行/剪贴板/输入按键）。
  - 早先拆分保留：`window_handler.rs`（2,511，`WindowHandler for VeltApp`）。
- **测试文件拆分**：
  - `lib_tests.rs`（81 行，仅保留前两组测试、公共导入与 `rects_overlap` 辅助）拆出 `lib_tests/{history_and_tabs,shell_and_settings,startup_and_drawer,sidebar_and_headers,context_menu_and_misc}.rs`；
  - `velt-app/src/tests.rs`（176 行，仅保留共享窗口/输入辅助、`find_action`、`synthetic_detail`）拆出 `tests/{isolated_input,isolated_options,lifecycle,detail_and_ui}.rs`；
  - `allocation_tests.rs`（146 行，仅保留计数分配器与渲染辅助）拆出 `allocation_tests/{allocation_settings,allocation_history_and_widgets,allocation_frames}.rs`；
  - `settings_audit_screenshots.rs`（426 行，仅保留状态构造/WIC 保存/尺寸渲染辅助）拆出 `settings_audit_screenshots/{audit_settings,audit_taskbar_and_runtime,audit_wave3_and_webview,audit_new_ui}.rs`。
- **验证**：`cargo fmt --all --check` 通过；`cargo clippy --workspace --all-targets` 0 warning；`velt-ui`（`theme-all,plus`）**175 passed / 8 ignored**；`velt-app`（plus）**84 passed**。
- **说明**：本轮完成了 §11.5 登记的全部拆分目标；项目内其他历史大文件（如 `tabs/processes.rs`、`tabs/settings.rs`、`pill.rs`、`actions/settings.rs` 等）仍可后续按业务域继续拆分，不属于本次已登记目标的未完成项。

### 11.7 2026-12-28 内嵌测试模块继续外移

- 将 11 个生产文件中内嵌的 `#[cfg(test)] mod tests` 整体抽出到同目录独立 `*_tests.rs`，父文件只保留 `#[cfg(test)] #[path = "..."] mod tests;` 声明：
  - `velt-ui/src/pill.rs` → `pill_tests.rs`；`velt-ui/src/tabs/performance.rs` → `tabs/performance_tests.rs`；`velt-ui/src/painter.rs` → `painter_tests.rs`；`velt-ui/src/accessibility.rs` → `accessibility_tests.rs`；
  - `velt-core/src/cpu.rs` → `cpu_tests.rs`；`velt-core/src/gpu.rs` → `gpu_tests.rs`；`velt-core/src/settings.rs` → `settings_tests.rs`；`velt-core/src/plus/ipc.rs` → `plus/ipc_tests.rs`；
  - `velt-win32/src/lib.rs` → `lib_tests.rs`；`velt-win32/src/pill.rs` → `pill_tests.rs`；
  - `velt-app/src/actions/settings.rs` → `actions/settings_tests.rs`。
- 修正 `pill_tests.rs` 抽取时的旧模块边界：删除残留的闭合 `}`，补回被误删的 `taskbar_40dip_height_with_scaled_font_avoids_unnecessary_constrained_fallback` 与 `pill_temp_formatter_shows_dash_when_missing_instead_of_fake_value` 函数闭合花括号；其余测试文件路径均按相对父模块正确解析。
- **拆分后行数**：`pill.rs` 3,516、`tabs/performance.rs` 3,742、`velt-win32/src/lib.rs` 3,060、`painter.rs` 3,199、`cpu.rs` 2,042、`gpu.rs` 2,271、`settings.rs` 2,165、`velt-win32/src/pill.rs` 1,760、`plus/ipc.rs` 1,969、`actions/settings.rs` 1,835、`accessibility.rs` 1,323。
- **验证**：`cargo check --workspace --all-targets`、`cargo fmt --all --check`、`cargo clippy --workspace --all-targets`（0 warning）均通过；`velt-ui`（`theme-all,plus`）**175 passed / 8 ignored**；`velt-app`（plus）**84 passed**；`velt-core`（plus）**365 passed / 4 ignored**。
