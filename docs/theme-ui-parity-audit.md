# Velt 三主题 UI 功能 / 行为一致性审查

> 审查日期：2026-12-27  
> 仓库：`D:\Project\Velt`（`feat/new-ui` 未提交工作区）  
> 范围：`Velt Paper`、`Fluent`、`Neutral` 三套主题的壳层、页面实现、共享状态与动作分发。  
> 说明：本次为静态审查，未修改任何源码；下文路径均相对 `crates/velt-ui/src/`（app 侧另注）。
>
> **后续状态（2026-12-27 晚间）**：本报告列出的三主题功能/行为差异已完成两轮修复并验证（三主题单构建与 `plus` 构建 0 warning，相关回归测试全部通过，未提交 commit）。同一轮更新中还把三主题左上角项目图标统一为 `assets/velt-icon.svg` 原版图标，并将全部文本输入收口到独立组件 `components/text_input.rs`（支持各输入独立选区、拖选/双击、键盘导航与剪贴板）。实现边界与仍待治理的耦合项见 `architecture.md` §9 与 `code-quality-audit.md` §10。

## 结论速览

三套主题并不是同一套页面的不同皮肤，而是**三套并行实现**：

- **Paper**：`lib.rs::paint_paper_body` + `tabs/*.rs`，功能最全。
- **Fluent**：`themes/fluent/frame.rs` + `themes/fluent/pages/*.rs`，一套缩减版实现。
- **Neutral**：`themes/neutral/frame.rs` + `themes/neutral/{processes,performance,settings}.rs`，其余管理页直接复用 Fluent 页面。

因此差异集中为三类：**Paper 有而另外两套没有**、**Fluent 独有而 Paper/Neutral 没有**、**共享状态被某一主题的独有控件锁死**。

严重度：`P0` 功能不可用/明显数据缺失；`P1` 重要能力或交互缺失；`P2` 边缘不一致。

---

## P0：必须先处理

### 1. 窄窗口下 Fluent / Neutral 的内存清理页没有“清理”按钮

- Fluent / Neutral 共用 `themes/fluent/pages/memory.rs`：
  - `:139` `let btns_w = if content_w >= 760.0 { 204.0 } else { 0.0 };`
  - `:214-245` 只有在 `btns_w > 0.0` 时才绘制并注册 `UiAction::CleanMemoryCustom`。
  - `:236` 是全文件唯一的 `CleanMemoryCustom` 入口。
- 结果：内容宽度 < 760 时（Fluent 窗口约 < 808px；Neutral 因侧栏占宽约 < 890px），页面完全没有一键清理动作。
- 对照 Paper：`tabs/memory_cleaner.rs:651` 始终注册 `CleanMemoryCustom`。
- 影响：窗口缩窄后用户只能依赖未配置的全局热键，否则无法执行清理。

### 2. 管理页列表硬上限：服务 96、端口 160、用户会话 64，静默截断

Fluent / Neutral 共用以下页面，Paper 使用无上限的 `Vec`：

| 页面 | Fluent/Neutral 截断点 | 后果 |
|---|---|---|
| 服务 | `themes/fluent/pages/services.rs:163` `indices = [0usize; 96]`，`:165-179` 达到 96 直接 `break` | Windows 常见 200+ 服务，第 96 个之后的服务在筛选/搜索里完全不可见 |
| 端口 | `themes/fluent/pages/ports.rs:186` `indices = [0usize; 160]`，`:210-236` 达到 160 放弃 | 端口多的机器后段端口消失 |
| 用户会话 | `themes/fluent/pages/users.rs:19` `MAX_CARDS = 64`，`:178-181` `users.len().min(MAX_CARDS)` | 64 个会话之后不渲染（含搜索后结果） |

- 对照 Paper：`tabs/services.rs:52-71`（动态 `cached_svc_indices`）、`tabs/hunter.rs:48-68`、`tabs/users.rs:72+` 均无固定截断。
- 注意：`services` 的 `indices` 是“过滤后计数”，达到 96 直接停止遍历，所以即使搜索某个靠后的服务也搜不到。

### 3. 共享状态被 Paper 独有控件锁死，切到 Fluent/Neutral 后无法恢复

以下状态全部存放在共享的 `AppState` / `VeltUi` 上，但**只有 Paper 提供开关**：

| 状态 | Paper 入口 | Fluent / Neutral 现状 |
|---|---|---|
| `state.paused`（全局暂停采样） | `tabs/processes.rs:850`、`:884` `TogglePause`；处理见 `velt-app/src/actions/navigation.rs:338-341` | 两个主题都没有暂停/恢复按钮 |
| `state.mode == ViewMode::Pro` | `tabs/processes.rs:1212-1219` 分段按钮 `SetMode` | Fluent 在 `themes/fluent/pages/processes.rs:93`、`:714` 使用 `pro` 分支，但没有切换入口；Neutral 在 `themes/neutral/processes.rs:754` 使用 `mode` |
| `state.tree_view` | `tabs/processes.rs:2794` `ToggleTreeView`（列菜单内） | Fluent/Neutral 双击分支判断 `state.tree_view`，但没有开关 |
| `state.leak_filter_only` | `tabs/processes.rs:1146-1180`（`ToggleLeakFilter`）、`:2850-2870` 列菜单 | 没有入口；`ClearSearch` 只清 `search_query`（`actions/navigation.rs:639-646`），`NeutralClearFilters` 也只清 `search_query` + `filter`（`actions/process.rs:507-513`），**都不清 `leak_filter_only`** |

典型复现路径：

1. Paper 下暂停采样 / 切到 Pro / 打开“只看异常” / 打开树视图；
2. 在设置里切到 Fluent 或 Neutral；
3. 采样停住、列表仍是 Pro 布局/树展开/异常过滤，但界面上没有任何控件能恢复，只能切回 Paper。

附带同类问题：

- `active_metric == PerfMetric::History`（Paper 独有）切换主题后不会被归一化：Fluent/Neutral 渲染时本地回退成 CPU（`themes/fluent/pages/performance.rs:119-124`、`themes/neutral/performance.rs:194-199`），但 `sync_history_subscription` 仍按 `active_metric == History` 持续订阅历史（`velt-app/src/main.rs:2968-2981`）。
- `ui.perf_compact` 在 Paper Performance 页开启后切换主题不会被清除：`lib.rs:5933-5938` 只在切换 Tab 或 `History` 时复位，Fluent/Neutral 的绘制忽略它，形成隐藏状态。

---

## P1：重要能力缺失 / 交互不一致

### 4. 进程页：Fluent / Neutral 缺少大量 Paper 能力，Neutral 连分组折叠都没有

Paper 独有（`tabs/processes.rs`）：

- 异常横幅及 查看详情 / 静音 / 忽略 / 关闭：`:347-492`，动作 `RevealAnomaly` / `MuteAnomaly` / `IgnoreAnomalyProgram` / `DismissAnomalyBanner`
- 泄漏筛选按钮：`:1146-1180`
- 实时暂停/继续：`:850`、`:884`
- 查看菜单：列开关、树视图、运行新任务、重启资源管理器、导出 CSV、只看异常：`:2758-2891`
- 表头右键 `ContextTarget::ProcessHeader`（选列 / 重置列）：`:1767-1773`
- 选中进程底部操作条（检查器 / 效率模式 / 挂起恢复 / 结束任务 / 结束进程树）：`:967-1044`
- 列拖拽调宽 + `Status/GPU/Disk/Net/Threads` + `EXTRA_PROC_COLS` 额外列：`:1265-1320`、`:2540`、`:2594`

Fluent / Neutral 现状：

- 两者都**完全没有**异常横幅/静音/忽略/只看异常、CSV 导出、重启资源管理器、暂停采样、右上角查看菜单。
- Fluent 有分类折叠（`themes/fluent/pages/processes.rs:493-519`），但 Neutral 直接跳过所有分类头（`themes/neutral/processes.rs:612-625`，`:712-715` `category_header.is_some() => continue`），因此 Neutral 无分类分组、无折叠。
- Neutral 顶部只有 `Details` 与 `Run new task`（`themes/neutral/processes.rs:190-256`），没有主操作区的“结束任务 / 效率模式”按钮；只能靠右键菜单。
- Neutral 每行的 `⋯` 尾部按钮看起来是操作菜单，但 `:983-1004` 只注册了 `SelectProcess`，点击只是选中行。

### 5. Fluent 的“⋯”列选择器是无效控件；三主题列配置能力各不相同

- Fluent 顶部 `⋯` 按钮：`themes/fluent/pages/processes.rs:184-197` → `UiAction::OpenColPicker`。
- 弹窗 `lib.rs:8327-8368` 切换 `show_col_status/gpu/disk/net/threads` 与 `proc_extra_cols`。
- 但 Fluent 进程列表固定只渲染 `Cpu/Memory/Disk/Net/Gpu`（`:292-329`），**从未读取 `show_col_*` / `proc_extra_cols`**（全 `themes/` 目录 grep 为 0 命中）；只有 Paper 在 `tabs/processes.rs:2540` 调用 `draw_extra_proc_cells` 并读取 `show_col_*`。
- Neutral 的“列”按钮只切换 5 个主指标列（`themes/neutral/processes.rs:272-291`、`:1101-1190`），没有额外列/状态列，也不能拖拽调宽。
- Paper 右键表头还能 `OpenColPicker` / `ResetProcCols`（`lib.rs:5264-5281`）；Fluent/Neutral 未注册 `ContextTarget::ProcessHeader`。

### 6. Fluent 设置页缺失整套监控/规则/引导/更新能力

Paper 与 Neutral 共用完整设置实现（Neutral 由 `themes/neutral/settings.rs:121-135` 调用 Paper 的 `draw_*_page`）；Fluent 是另一套缩减实现（`themes/fluent/pages/settings.rs`）。

Fluent 缺少：

- 监控预设三卡片（平衡/开发/游戏）：Paper `tabs/settings.rs:2698-2782`（`ApplyMonitorPreset`）
- 看门狗规则编辑器：
  - Paper 有进程输入框、动作切换（效率/低于/内存告警）、内存阈值输入：`tabs/settings.rs:3030-3174`（`FocusRuleInput` / `CycleRuleAction` / `FocusRuleMemory`）
  - Fluent 只有列表 + 新增默认规则 / 删除 / 开关：`themes/fluent/pages/settings.rs:2192-2281`，无法编辑规则模式、动作或阈值
- 已忽略泄漏进程列表与恢复：Paper `tabs/settings.rs:3266-3325`（`RestoreLeakIgnored` / `RestoreAllLeakIgnored`）
- 默认启动页选择：Paper `tabs/settings.rs:3443-3457`（`CycleDefaultTab`）
- 重新运行初始化引导：Paper `tabs/settings.rs:3792-3808`（`OpenOnboarding`）
- 完整更新中心：Paper `tabs/settings.rs:3830-4180`（最近检查时间、立即安装 `InstallUpdate`、打开发布页 `OpenReleasePage`、跳过版本 `SkipUpdateVersion`）；Fluent 只有“关于”里的 `CheckForUpdates`（`themes/fluent/pages/settings.rs:2742-2781`）

### 7. 设置项三主题各有独占开关，反之也缺项

Fluent 独有、Paper/Neutral 没有任何 UI 入口的 3 个设置：

- `esc_closes_window`：`themes/fluent/pages/settings.rs:2459-2464`（默认 `true`，`lib.rs:1756`）
- `trim_on_tray_hide`：`themes/fluent/pages/settings.rs:2471-2476`（默认 `true`，`lib.rs:1798`）
- `taskbar_display_auto_hide_fullscreen`：`themes/fluent/pages/settings.rs:2037-2050`（默认 `true`，`lib.rs:1786`）

用户在 Fluent 里改过以后切到 Paper/Neutral，这些值继续生效但在设置里找不到、改不回。

反向，Fluent 还多出两个与“更新策略”三段控件重复的开关：

- `ToggleAutoCheckUpdate` / `ToggleAutoUpdate`：`themes/fluent/pages/settings.rs:2651-2661`，与同一分类里的 `SetUpdateStrategy` 分段（`:2635-2649`）操作同一组字段；Paper/Neutral 只有策略分段（`tabs/settings.rs:4150-4179`）。

### 8. “添加看门狗规则 / 完成通知”跳转在 Fluent/Neutral 失效

- 右键进程“添加看门狗规则”：`velt-app/src/actions/process.rs:869-893` 仅调用 `ui.reveal_process_rules()`。
- `reveal_process_rules`（`lib.rs:2991-2995`）设置的是 `ui.settings_category = 3` 和 `ui.settings_reveal_rules = true`；后者只在 Paper 的 `tabs/settings.rs:222` 被消费并滚动到规则输入框。
- Fluent 设置页实际读 `ui.fluent.settings_cat`（`themes/fluent/pages/settings.rs:133`、`themes/fluent/frame.rs:53-70`），完全不看 `settings_category`：结果停留在 Settings 首页或上次打开的分类。
- Neutral 设置页读 `ui.settings_category`（`themes/neutral/settings.rs:103`），所以能到“监控与规则”，但从不消费 `settings_reveal_rules`，不会滚动到规则编辑器；预填的 `rule_input` 与焦点在屏幕外。
- 类似：`PlusNotifyWhenDone`（`velt-app/src/actions/plus.rs:2455-2466`）依赖 `reveal_process_rules` + `FluentSettingsCat(3)`，Fluent 可到监控页但不会滚到“离开/完成告警”区，Neutral 不会消费 reveal 标志。

### 9. 性能页能力严重不齐，且有“假控件”

Paper 独有（`tabs/performance.rs`）：

- NPU 指标（`:1098-1119` 等，硬件支持时）
- 历史记录 `PerfMetric::History`（`:1159`、`:1930`）
- CPU 核心点击选中（`:532` `SelectCpuCore`）、网格/列表切换（`:1763`、`:2058` `SetCpuGrid`）
- 多磁盘切换 + SMART 健康面板/刷新（`:2073-2181` `SelectDisk` / `SetDiskViewSmart` / `RefreshDiskSmart`）
- 多网卡切换 + 刷新 DNS（`:2199-2266` `SelectNetAdapter` / `FlushDnsCache`）
- 多 GPU 选择（`:2295` `SelectGpu`）
- 性能紧凑视图：顶栏按钮（`lib.rs:6798-6809`、`:6884-7048`）+ 图表双击 `DoubleClickAction::TogglePerfCompact`（`tabs/performance.rs:1711`、`:3239`）

Fluent / Neutral 现状：

- 指标固定为 5 个：CPU / Memory / Disk / Network / GPU（`themes/fluent/pages/performance.rs:11-17`、`themes/neutral/performance.rs:17-23`），没有 NPU、History、设备切换、SMART、CPU 核心图、紧凑模式。
- 顶栏的时间范围分段（60 秒 / 24 小时 / 7 天 / 30 天）传的是 `UiAction::None`：`themes/fluent/pages/performance.rs:140-145`、`themes/neutral/performance.rs:216-220`，看起来可点但完全不生效。
- Neutral 额外绘制了一张 30 天热力图（`:482-555`，数据为合成的 hash 值）；Paper 只在 History 模式下有 30 天热力图。
- Neutral 悬浮读数缺单位：`:392-399` 对内存/磁盘直接写 `{v:.1}`；Fluent 同位置会写 `%`/`MB/s`（`themes/fluent/pages/performance.rs:350-357`）。

### 10. 管理页（启动 / 用户 / 服务 / 占用与端口）Paper 能力缺失在 Fluent+Neutral

以下页面 Fluent 与 Neutral 共用 Fluent 版本，除样式外功能完全一样；Paper 为独立实现。

**启动应用**

- Paper 独有：开机时间预估时间线（`tabs/startup.rs:109-350`、`:494-527`）、导出 CSV（`:200-213`）、右键菜单（`:605-616`；菜单项 `lib.rs:5717-5788`：打开位置 / 复制名称 / 复制行 / 复制命令行 / 启用停用 / 删除）。
- Fluent/Neutral 没有 `rclick_regions`，所以“打开位置、复制命令行、复制行”等完全不可达。
- Fluent/Neutral 没有空状态（`themes/fluent/pages/startup.rs:118-191` 只循环渲染）。

**服务**

- Paper 独有：导出 CSV（`tabs/services.rs:166-174`）、右键菜单（`:570-580`；菜单项 `lib.rs:5665-5716`：复制名称 / 复制行 / 删除服务）、把“需留意”服务排在最前（`:64-71`）、每行 hover 内联的启动/停止/重启按钮（`:489-568`）。
- Fluent/Neutral 改为“先选中行 + 顶栏三段按钮”（`themes/fluent/pages/services.rs:50-124`），没有右键菜单、没有删除服务/复制服务入口、没有告警置顶。
- 交互细节：Fluent 在 `StartPending/StopPending` 时禁用按钮（`:102-123`）；Paper 只要非 Running 就显示启动按钮（`tabs/services.rs:489-567`，含过渡态）。

**用户**

- Paper 独有：会话右键菜单（`tabs/users.rs:859-863`；`lib.rs:5790-5807` 断开 / 注销）、同名进程分组展开（`tabs/users.rs:913-915` `ToggleExpandUserGroup`）。
- Fluent/Neutral 展开了只显示“前 8 个按内存排序的进程”（`themes/fluent/pages/users.rs:331-416`），没有同名分组；断开/注销只有展开后底栏按钮（`:418-462`），无右键。

**占用与端口**

- Paper 独有：快捷端口按钮（`tabs/hunter.rs:674-834`，80/443/3000/5173/8080/5432/6379）、按应用分组（`:851-872`、`:1090`）、协议 + 状态两套筛选（`:918-950`）、端口右键菜单（`:1269-1278`；菜单项 `lib.rs:5808-5870`：定位/复制名称/复制行/复制本地地址/结束占用进程）。
- Fluent/Neutral 的端口页（`themes/fluent/pages/ports.rs`）改成 scope（全部范围/对外开放/仅本机）+ 协议循环下拉（`:140-166`）、空闲端口提示（`:200-252`），但**没有**快捷端口、状态筛选、按应用分组、右键菜单；只有行内“结束程序”按钮（`:423-435`）。

### 11. Fluent 页面（以及 Neutral 复用的 Fluent 页面）未裁剪 hit 区域

- 共享裁剪工具：`lib.rs:3720-3728` → `components/scroll.rs:239+`。
- Paper 所有滚动列表都调用 `clip_regions_since`：例如 `tabs/processes.rs:2585`、`tabs/startup.rs:624`、`tabs/services.rs:585-590`、`tabs/users.rs:1102`、`tabs/hunter.rs:661/1296`、`tabs/settings.rs:317`。
- Neutral 自绘的进程/设置页也调用了：`themes/neutral/processes.rs:1038`、`themes/neutral/settings.rs:245`。
- **Fluent 的所有页面均未调用**：`themes/fluent/pages/processes.rs`、`startup.rs`、`services.rs`、`ports.rs`、`users.rs`、`settings.rs` 中没有 `clip_regions_since`。
- 结果：在滚动视口中，被粘性表头遮住或在视口外的行/按钮仍保留可点击区域，可能点穿表头或点中已滚出卡片外的元素；Neutral 的启动/用户/服务/端口/内存页复用 Fluent 实现，同样受影响。

### 12. 启动项受保护仍显示删除按钮

- Fluent/Neutral：`themes/fluent/pages/startup.rs:186-188` 只要 hover 就显示删除按钮，没有 `is_protected_startup_item` 判断。
- Paper：`tabs/startup.rs:551-552` 用 `!velt_core::is_protected_startup_item(item)` 隐藏删除。
- 点击后才会被 `velt-app/src/actions/services.rs:94-100` 拦截并弹 toast，属于“假可点”。

---

## P2：口径 / 入口 / 状态一致性

### 13. “高占用”筛选计数三主题口径不同，且和真实过滤规则不一致

- 真实过滤规则：`velt-state/src/lib.rs:1698-1700` → `cpu_percent >= 3.0 || memory_bytes >= 512 MB`。
- Paper 计数：`tabs/processes.rs:1071-1074` → `cpu >= 3.0 || private_working_set >= 512 MB`（基本一致）。
- Fluent 计数：`themes/fluent/pages/processes.rs:216-219` → **`cpu >= 25.0 || memory > 512 MB`**（CPU 阈值错了 8 倍）。
- Neutral 计数：`themes/neutral/processes.rs:476-480` 使用 `load_unit(Cpu) > 0.35` / `load_unit(Mem) > 0.65`（按 `:65-77` 换算约为 CPU > 2.1%、内存 > 730 MB）。
- 另：Fluent 统计 App/Background/System 用 `row.category`，状态过滤用 `row.group`（`velt-state/src/lib.rs:1693-1696`），计数也可能和实际列表不一致。

### 14. 壳层入口差异

| 能力 | Paper | Fluent | Neutral |
|---|---|---|---|
| 顶栏明暗快捷切换 | `lib.rs:7106-7166`（`r.w >= 620`） | `themes/fluent/frame.rs:386-395`（`w >= 720`） | **无**：`themes/neutral/frame.rs:314-335` 只有 run/spy/pin |
| 命令面板入口 | 搜索框内 `Ctrl+K` 按钮 `lib.rs:7289-7323` | 无（仅全局快捷键） | 无（仅全局快捷键） |
| LivePulse 顶栏读数 | `lib.rs:7211-7261` | 无 | 无 |
| 性能紧凑模式按钮 | 有 | 无 | 无 |
| 标题栏工具显隐阈值 | 620 / 650 / 680 | 720 / 680 / 640 / 600（`frame.rs:386-410`） | 860 / 800 / 750（`frame.rs:317-335`） |
| 无侧栏宽度时的品牌 Logo | 始终显示 `lib.rs:6816+` | `nav_w >= 40` 才显示（`frame.rs:287-311`），<720 无 | `nav_w > 0.5`（`frame.rs:151-153`），<720 无 |

全局 `Ctrl+K` 在 `velt-app/src/main.rs:4965-4979` 仍生效，但 Fluent/Neutral 没有任何可见或可点击入口；Neutral 连顶栏明暗切换都没有。

### 15. 设置分类点击行为不一致

- Neutral 点击分类会先 `ui.settings_search.clear()` 再切换（`velt-app/src/actions/settings.rs:1701-1706`）。
- Paper 点击分类走 `JumpSettingsSection`（`velt-app/src/actions/navigation.rs:360-364`）只 `set_settings_category`，不清搜索；搜索框有内容时点分类，分类高亮变了但右侧仍是搜索结果。

### 16. 次级筛选 / 分类状态在主题间分裂

- 服务筛选：Paper `ui.service_filter`，Fluent/Neutral `ui.fluent.service_view`（`themes/fluent/pages/services.rs:128`），互不同步。
- 端口筛选：Paper `port_proto_filter` / `port_state_filter`，Fluent/Neutral `ui.fluent.ports_scope` / `ports_proto`（`themes/fluent/pages/ports.rs:147-148`）。
- 设置分类：Paper/Neutral `ui.settings_category`，Fluent `ui.fluent.settings_cat`。
- 结果：切主题后筛选/所在分类静默回到另一套状态，容易以为设置或过滤被重置。

### 17. 其他低风险不一致

- 内存清理页的热键提示条只存在于 Paper（`tabs/memory_cleaner.rs:125-132`）；Fluent/Neutral 不显示已绑定的 `memory_clean_hotkey`。
- 启动项“预计耗时 / 睡眠后可用时间”的滚动数字与时间线只存在于 Paper（`tabs/startup.rs:152-198`）。
- Paper 的进程 `View` 菜单有“运行新任务 / 重启资源管理器 / 导出 CSV”等，Fluent/Neutral 没有对应菜单；三者入口分布不同。
- Neutral 性能页的 30 天热力图完全由 hash 合成（`themes/neutral/performance.rs:535-553`），Paper 的同类图只出现在 History，Fluent 没有。
- Neutral 进程卡片行尾 `⋯` 按钮不打开菜单，只触发选中（`themes/neutral/processes.rs:983-1004`）。

---

## 建议修复优先级

1. **先修 P0**：内存清理窄窗按钮、管理页固定数组上限、共享状态锁死（切主题时复位 `paused/Pro/tree_view/leak_filter_only/perf_compact` 并归一化 `active_metric`）。
2. **统一交互层**：把 `ContextTarget::Startup/Service/UserSession/HunterPort` 的 `rclick_regions` 与 `clip_regions_since` 补进 Fluent/Neutral 页面；把 `SetMode/ToggleTreeView/TogglePause/ToggleLeakFilter` 等入口按主题补齐或彻底从共享状态移除。
3. **统一设置**：Fluent 的规则编辑/监控预设/忽略名单/默认标签/引导/更新中心，以及 Paper/Neutral 缺失的三个布尔开关，需在同一套设置数据模型上补齐 UI 或删除字段；修掉 `reveal_process_rules` 对 Fluent/Neutral 的失效。
4. **统一性能页能力**：NPU / History / 设备选择 / SMART / 紧凑模式要么三套都实现，要么把 Fluent/Neutral 的假分段控件去掉并收回 Paper 独有入口。
5. **收尾口径**：高占用计数复用 `velt-state` 的过滤函数；列配置统一到同一个 `show_col_* / proc_extra_cols` 渲染实现；补齐空态与保护项判断。