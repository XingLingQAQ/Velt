# Velt Bug 审查报告（两轮深度审查）

> **历史文档说明（2026-12-27 后续更新）**：本报告是当时 7 crate 快照（含独立 `velt-service`）的历史审查记录，保留原文以便追溯。后续已将 `velt-service` 合并进 `velt-app/src/service.rs`，当前项目为 6 个 crate，`cargo check -p velt-service` 等旧命令不再适用；最新 GitHub Issue 排查、修复与验证结果见 [issue-audit.md](issue-audit.md)，当前架构见 [architecture.md](architecture.md)。

> 审计对象：`D:\Project\Velt`（分支 `feat/new-ui`，未提交工作区）  
> 审查日期：2026-12-27  
> 审查范围：全部 7 个 crate（`velt-core`、`velt-state`、`velt-win32`、`velt-ui`、`velt-app`、`velt-setup`、`velt-service`），重点覆盖 Velt+ 新功能与三主题 UI  
> 审查方式：全量静态走读 + 数据流追踪 + 持久化路径核对 + 既有测试基线对照；**未修改源代码**  
> 说明：本报告分两轮独立排查，第一轮偏核心逻辑/持久化/Plus 数据流，第二轮偏 UI 交互/布局/渲染/跨主题边界，并在最后列出复核后排除的误报。

---

## 0. 审查结论与优先级总览

共确认 **15 项问题**（4 项高优先级、6 项中优先级、5 项低/边界优先级），主要集中在 Velt+ 新增的告警配置、PawnIO 传感器链路、进程抽屉交互与设置页布局。

| 编号 | 级别 | 区域 | 问题摘要 | 位置 |
|---|---|---|---|---|
| BUG-01 | **高** | 持久化 | `ProcessExit` 告警规则完全不保存，也不加载；重启后“完成后通知我”规则丢失 | `velt-app/src/actions/plus.rs:2480,2537` |
| BUG-02 | **高** | 功能未完成 | `PawnIoSession` 整套执行 API 零调用；`query_hardware_sensors` 不读 CPU/主板传感器，与引导页/设置页承诺不符 | `velt-core/src/plus/sensors.rs:338,935`；`onboarding.rs:623` |
| BUG-03 | **高** | 交互状态 | 确认“强关句柄”后未清除 `pending_force_close`，二次确认状态残留 | `velt-app/src/actions/plus.rs:1758,2241` |
| BUG-04 | 中 | 持久化 | Webhook URL 输入后仅按 Enter/执行其他动作才保存，失焦/关闭窗口会丢失 | `velt-app/src/actions/plus.rs:1447–1474` |
| BUG-05 | 中 | 状态语义 | 深度内存清单“开关”失败后仍保持开启；关闭开关不执行任何撤销/重置 | `actions/plus.rs:2265–2300`；`plus/pages.rs:2309–2363` |
| BUG-06 | 中 | 告警算法 | 高温告警仅读取 `summary.gpus[].temp_celsius`，忽略 AMD/Intel 原生传感器温度 | `actions/plus.rs:1176–1181` |
| BUG-07 | 中 | 多 GPU/传感器 | Pill 与传感器条始终取 `vendor_gpus.first()`，未匹配主 GPU；NVIDIA-only 时传感器条无数据 | `main.rs:5806–5819`；`plus/pages.rs:2186` |
| BUG-08 | 中 | 功能覆盖 | PPL/WinTcb 徽标只在 Paper 列表的当前选中进程和抽屉头部显示，Fluent/Neutral 列表无徽标 | `tabs/processes.rs:2087–2091,3017`；`main.rs:5530` |
| BUG-09 | **高** | 交互不可达 | 触发后电源动作 5 个选项永远只能渲染前 2 个，Sleep/Hibernate/Shutdown 无法选择 | `velt-ui/src/plus/pages.rs:2021,2033–2055` |
| BUG-10 | 中 | 规则列表 | 引擎最多允许 32 条告警规则，UI 只显示/管理前 12 条，其余不可见、不可删除 | `actions/plus.rs:282`；`plus/pages.rs:2068–2090` |
| BUG-11 | 低—中 | 渲染性能 | Plus 设置页每帧多次堆分配（`clone`/`to_owned`/`collect`），违反热帧零分配约束 | `plus/pages.rs:1949,1972,2023,2090` |
| BUG-12 | 低—中 | 窄窗布局 | Fluent/Neutral 最小窗口 720 下，离开告警卡片状态文本与输入框重叠，深度内存条部分按钮被 `break` 隐藏 | `plus/pages.rs:1840,1933,1975,2331` |
| BUG-13 | 低 | 本地化 | Plus 动作层/状态区约 14 处硬编码英文提示，中文界面下显示英文 | `actions/plus.rs:298,1338,1572,1629...` |
| BUG-14 | 低 | 跨主题状态 | “完成后通知”未清空设置搜索词；无条件派发 `FluentSettingsCat(3)` 污染 Paper/Neutral 的 Fluent 状态 | `actions/plus.rs:2254–2262`；`fluent/frame.rs:55–63` |
| BUG-15 | 低 | 定时刷新策略 | 传感器刷新用 `elapsed_secs % 3 == 0` 取模，500ms 采样会在同秒重复触发，2s 采样可能漏触发 | `actions/plus.rs:1143–1164` |

---

## 1. 第一轮：核心逻辑、持久化与 Velt+ 数据流

### BUG-01（高，持久化数据丢失）`ProcessExit` 告警规则不持久化

**位置**

- 保存：`crates/velt-app/src/actions/plus.rs:2407–2485`，关键分支 `L2480`：
  ```rust
  AlertRuleKind::ProcessExit { .. } => {}
  ```
- 加载：`crates/velt-app/src/actions/plus.rs:2488–2595`，规则类型解析 `L2537–2582` 只处理 `"low_load"`、`"high_temp"`、`"high_mem"`，没有 `"process_exit"` 分支。

**根因**

`save_plus_alerts_config` 逐条写出规则时，`ProcessExit` 分支是空实现，既没有写 `pid`、`expected_create_time`、`process_name`，也没有写规则行；即使手工补写，`load_plus_alerts_config` 的 `match parts[2]` 也会直接 `continue` 丢弃未知类型。此外加载逻辑只把 `LowLoad` 标记为 `one_shot`（L2591），`ProcessExit` 本应同样 `one_shot = true`（新建路径见 L1667–1668）。

**影响/复现**

1. 进程页右键某进程 →「完成后通知我…」→ 设置页自动带入进程名；
2. 点击「添加规则」，进程退出后正常触发；
3. 关闭并重新打开 Velt；
4. 设置页「已配置规则」中该规则消失，且进程退出不再通知/不执行配置的电源动作。

这直接影响「离开模式与完成告警」核心功能。

**修复建议**

- 为 `ProcessExit` 设计稳定序列化格式，例如：
  `rule=<id>|<enabled>|process_exit|<pid>|<expected_create_time>|<process_name>|<post_action>`
- 加载时恢复 `AlertRuleKind::ProcessExit`，`one_shot = true`，并校验 `process_name` 中不包含分隔符 `|`/换行；对旧坏数据忽略即可。
- 增加 round-trip 单元测试：保存全部 4 种规则 → 重新加载 → 断言规则数量、`kind`、`one_shot`、`post_action` 一致。

---

### BUG-02（高，功能未接线）PawnIO 会话执行链路未接入，UI 承诺与实际能力不符

**位置**

- `crates/velt-core/src/plus/sensors.rs:338–449`：`PawnIoSession`、`open()`（L348）、`load_module()`（L393）、`execute()`（L406）、`Drop` 实现。
- `crates/velt-core/src/plus/mod.rs:47`：将 `PawnIoSession` 作为公共 API 再导出。
- `crates/velt-core/src/plus/sensors.rs:935–944`：
  ```rust
  pub fn query_hardware_sensors() -> HardwareSensorSnapshot {
      let pawnio = probe_pawnio_status();
      let mut vendor_gpus = query_amd_adl2_sensors();
      vendor_gpus.extend(query_intel_igcl_sensors());
      vendor_gpus.truncate(MAX_VENDOR_GPUS);
      HardwareSensorSnapshot { pawnio, vendor_gpus }
  }
  ```
- UI 承诺：
  - `crates/velt-ui/src/onboarding.rs:623–630,656`：安装 PawnIO 后宣称「CPU temperature, power and fan sensors unlocked / 解锁 CPU 温度、功耗与风扇等原生传感器」。
  - `crates/velt-ui/src/plus/pages.rs:1749`：「用于读取 CPU 温度、功耗与主板传感器」。

**根因**

全仓检索 `PawnIoSession` 仅出现在定义文件和 `plus/mod.rs` 导出；`load_module` 仅 1 次引用（即定义本身），没有任何调用点。`query_hardware_sensors` 只调用 `probe_pawnio_status()` 做状态探测，数值采集只有 AMD ADL2 与 Intel IGCL 的 GPU 传感器；没有内置 PawnIO 模块、没有调用 `load_module/execute`，也没有 CPU/主板/风扇数据采集实现。同时 `probe_pawnio_status` 在每轮传感器刷新中都会重新校验并打开/关闭驱动，未实际利用已经实现的会话能力。

**影响**

- 用户完成 PawnIO 安装并通过 SHA-256 校验后，界面仍无 CPU 温度/功耗/风扇数据；属于可见的功能未完成。
- `PawnIoSession` 内 4 个 `unsafe` C ABI 符号转换/调用没有任何调用路径，长期不执行、无集成测试掩护。

**修复建议**

二选一，并在版本说明与 UI 文案中保持一致：

1. **接通**：内置或正确定位已签名 PawnIO `.bin` 模块，实现 CPU/主板传感器读取并写入 `HardwareSensorSnapshot`；为 `open/load_module/execute/drop` 增加无驱动降级测试与真机 sanity 测试。
2. **暂时下线**：移除 `PawnIoSession` 公共导出与 338–449 行未用 unsafe 实现；把 UI 文案改为「检测 PawnIO 驱动状态（传感器模块执行尚未启用）」，不再承诺解锁 CPU 传感器。

**验证**

- 未安装 PawnIO：打开性能页 / 引导页应稳定显示降级提示且不崩溃；
- 安装 PawnIO 后：`query_hardware_sensors` 返回的 CPU 温度/功耗/风扇字段必须非空（或明确标明该平台不支持）；
- 对 `PawnIoSession` 增加至少一个无驱动错误路径测试与一个 mock/模块加载测试。

---

### BUG-03（高，UI 状态残留）确认“强关句柄”后未清除二次确认状态

**位置**

- 武装状态写入：`crates/velt-app/src/actions/plus.rs:2221–2234`（`PlusArmForceClose` 设置 `ui.plus.pending_force_close = Some(...)`）。
- 确认处理：`crates/velt-app/src/actions/plus.rs:1758–1812`（`PlusForceCloseHandle`），只有校验失败/启动后台任务，全程没有清除 `pending_force_close`。
- 唯一清除位置：`crates/velt-app/src/actions/plus.rs:2239–2241`（`PlusCancelForceClose`），以及 UI 文件 `tabs/processes.rs:4363` 只读取、不写回。

**根因**

确认按钮完成后缺少状态机收尾。`pending_force_close` 仍保留原句柄的 `(pid, create_time, handle_value, object_address, object_type_index)`；即使后台任务成功关闭句柄，UI 仍按旧状态渲染「取消 / 确认强关」。

**影响/复现**

1. 进程抽屉 → 句柄页 → hover 某句柄 →「强关」→ 进入确认态；
2. 点击「确认强关」后台任务执行，toast 提示成功/失败；
3. 若该句柄行仍在刷新前存在，按钮仍显示「取消 / 确认强关」；再次点击会重复提交同一关闭请求；若刷新后句柄消失，`pending_force_close` 仍留在内存里，直至用户手动取消或关闭应用。

**修复建议**

- 在 `PlusForceCloseHandle` 分支入口先 `ui.plus.pending_force_close = None;`（或在成功/失败结束的 `poll` 回调里按 job 关联清除），确保确认后立即退出确认态。
- 后台任务失败时也应退出确认态并提示错误，不应保留“确认”按钮。
- 增加状态机测试：`Arm → Confirm` 后 `pending_force_close.is_none()`；`Arm → Cancel` 后也为 `None`。

---

### BUG-04（中，持久化丢失）Webhook URL 输入后失焦不保存

**位置**

- 保存入口全仓只有 `crates/velt-app/src/actions/plus.rs` 内 7 处调用：
  - `L1447`（切换离开模式）
  - `L1460`（设置空闲阈值）
  - `L1467`（选择 Webhook 预设）
  - `L1474`（测试推送）
  - `L1701`（添加规则）
  - `L1743`（切换规则）
  - `L1755`（删除规则）
- URL 输入框动作：`crates/velt-app/src/actions/plus.rs:1472–1474`：
  ```rust
  UiAction::PlusFocusWebhookUrl | UiAction::PlusFocusRuleTarget => {
      Some(DispatchFlow::Continue)
  }
  ```
  只聚焦，不保存；失焦/清空焦点/关闭窗口路径没有 `save_plus_alerts_config`。
- 输入框的 Enter 映射到 `UiAction::PlusTestWebhook`（`crates/velt-app/src/main.rs:5051`），因此只有按 Enter 触发测试推送时才会顺带保存。

**影响/复现**

1. 设置页填写 Webhook URL；
2. 不按 Enter，直接点击其他页面或关闭 Velt；
3. 重新启动后 URL 为空，需重新填写（且 DPAPI 密文尚未写入磁盘）。
4. 用户以为已保存，但 `webhook_url_saved` 仍为 `false`（仅在 `save_plus_alerts_config` 成功写入并 DPAPI 加密后置位，`L2485`）。

**修复建议**

- 在 `FocusedInput::PlusWebhookUrl` 失去焦点（切换焦点/关闭设置页/窗口失活/退出）时调用 `save_plus_alerts_config`；或对输入做防抖持久化。
- UI 若存在「已保存/未保存」指示，应在输入变化时立即显示未保存状态，保存后清除。
- 增加测试：输入 URL → 切换到其他分类 → 重新加载配置应能恢复 URL。

---

### BUG-05（中，状态语义错误）深度内存清单“开关”失败不回滚、关闭不生效

**位置**

- 动作处理：`crates/velt-app/src/actions/plus.rs:2265–2300`。
- UI 绘制：`crates/velt-ui/src/plus/pages.rs:2309–2363`。

**根因/代码**

```rust
UiAction::PlusMemoryListCommand(code) => {
    ...
    let enabled_now = if let Some(ui) = &mut app.ui {
        let next = !ui.plus.memory_switches[idx];
        ui.plus.memory_switches[idx] = next;
        next
    } else { false };
    if enabled_now {
        // 异步执行 execute_memory_list_command
        app.run_task(move || {
            match execute_memory_list_command(cmd) {
                Ok(()) => "...completed",
                Err(e) => format!("...failed: {e}"),
            }
        });
    }
}
```

- 打开时立刻发起清理命令，状态立即置为 `true`；
- 命令失败仅返回 toast 字符串，不会把 `memory_switches[idx]` 改回 `false`；
- 再次点击只是把开关置为 `false`，**不执行**任何撤销/恢复动作；该开关既不是持久设置，也不是可逆开关；
- `memory_switches` 仅在 `PlusUiState::default()` 初始化为 `[false; 4]`，重启后全部丢失。

**影响**

- 无管理员权限/无 VeltService/系统拒绝时，按钮仍高亮为“开启”，误导用户以为深度清理已生效；
- 界面语义像“过滤器开关”，实际是“一次性执行命令”；用户点击第二次期待撤销时无任何反馈；
- 自动化/截图评审无法从状态判断命令是否真正成功。

**修复建议**

- 改为明确的「执行」按钮 + 运行中/成功/失败状态（失败自动复位或显示错误态），不要将一次性命令伪装成持久开关；
- 若必须保留开关：成功后保持开启、失败回滚为 `false`，并提供「关闭/停止」的明确语义和配置持久化；
- 为 `PlusMemoryListCommand` 增加失败回滚单元测试（构造返回 `AccessDenied` 的 mock 命令）。

---

### BUG-06（中，告警算法遗漏数据源）高温告警忽略 AMD/Intel 原生传感器

**位置**

- `crates/velt-app/src/actions/plus.rs:1176–1181`：
  ```rust
  let max_temp_celsius = snap.summary.gpus
      .iter()
      .filter_map(|g| g.temp_celsius)
      .map(|t| t.min(i32::MAX as u32) as i32)
      .max();
  ```
- 原生传感器数据在这里（`velt-core/src/plus/sensors.rs:935–944`、`HardwareSensorSnapshot.vendor_gpus`），其中 `temperature_celsius`、`hotspot_celsius` 已采集，但 `tick_plus` 构造 `AlertTelemetrySample.max_temp_celsius` 时完全未使用 `ui.plus.hardware_sensors`。

**根因**

核心 `SystemSnapshot.summary.gpus[].temp_celsius` 主要来自 NVML（NVIDIA）路径；AMD ADL2 / Intel IGCL 的温度只存在于 `plus::sensors::HardwareSensorSnapshot.vendor_gpus`（`sensors.rs:568-568` / `756` 返回类型）。`tick_plus` 没有合并这部分温度，导致在这些平台上 `max_temp_celsius = None`。

**影响**

- 在无 NVML（非 NVIDIA 或驱动未暴露温度）的机器上，配置「高温（High temp）」告警规则后永远不会触发；
- 与设置页显示的 GPU 温度可能不一致（UI 传感器条显示 ADL2/IGCL 温度，但告警引擎看不到）。

**修复建议**

- 在 `tick_plus` 合并 `app.ui.plus.hardware_sensors` 中所有 `vendor_gpus` 的 `temperature_celsius`（以及未来 PawnIO CPU 温度）后取最大值；
- 注意单位/合法性过滤（负值、>150°C 过滤）；
- 增加单测构造 `summary.gpu.temp=None` + `vendor_gpu.temp=85`，断言告警规则触发。

---

### BUG-07（中，多 GPU 错配）Pill/传感器条始终使用第一块 vendor GPU，不匹配主 GPU

**位置**

- `crates/velt-app/src/main.rs:5806–5819`：
  ```rust
  let vendor_gpu = self.ui.as_ref()
      .and_then(|u| u.plus.hardware_sensors.as_ref())
      .and_then(|s| s.vendor_gpus.first());
  ...
  st.temp_celsius = Some(t);
  st.power_watts = Some(w as f32 / 1000.0);
  st.fan_rpm = vendor_gpu.and_then(|g| g.fan_rpm);
  ```
- `crates/velt-ui/src/plus/pages.rs:2186`：`if let Some(g) = snap.vendor_gpus.first()`。
- `crates/velt-app/src/actions/plus.rs:996–1015`（传感器轮询结果覆盖 pill）：同样取 `hw.vendor_gpus.first()`。
- `crates/velt-core/src/plus/sensors.rs:935–944`：`vendor_gpus` 先追加 AMD ADL2、再追加 Intel IGCL；NVIDIA 不在该列表（NVML 在 `gpu.rs` 中走另一条路径）。

**问题**

`VendorGpuSensorReading` 带 `adapter_index`、`pci_bus/device/function`、`name` 字段（`sensors.rs:105–122`），但消费端完全不匹配，直接取 `.first()`：

1. 混合显卡机器（AMD 核显 + NVIDIA 独显）：`vendor_gpus.first()` 可能是 AMD 核显，而 `summary.gpus.first()` 主 GPU 可能是 NVIDIA 独显，Pill 会显示核显的温度/功耗/风扇，主 GPU 数据错配；
2. 多块 AMD/Intel GPU：顺序取决于枚举，无法保证对应主适配器；
3. NVIDIA-only 机器：`vendor_gpus` 为空，`draw_sensor_strip` 走 `cx <= r.x + 20` 分支显示「暂无原生传感器数据」，但 `summary.gpus[].temp_celsius` 可能有 NVML 温度，UI 误报无数据。

**修复建议**

- 以 `summary.gpus` 的主 GPU（PCI 位置或适配器索引）去匹配 `HardwareSensorSnapshot.vendor_gpus` 的 `pci_bus/device/function` 或 `adapter_index`；
- 无匹配时回退 `summary.gpu`（NVML）温度，仅当都缺失时显示「—/无传感器」；
- 多 GPU 场景传感器条可显示主 GPU 名称或按主 GPU 选择，避免错配。

---

### BUG-08（中，需求覆盖不足）PPL/WinTcb 徽标只覆盖 Paper 列表当前选中进程与抽屉头部

**位置**

- 数据采集：`crates/velt-app/src/main.rs:1605–1609` — 每次抽屉详情 worker 查询时调用 `query_process_protection_prefer_service`；结果只在 `main.rs:5530–5534` 写入 `ui.selected_protection`，且需满足 `active_tab == Processes && drawer_open` 等条件（`main.rs:5508–5512`）。
- Paper 列表徽标：`crates/velt-ui/src/tabs/processes.rs:2087–2091` — 只对 `row.pid/create_time == selected_protection` 的行绘制，即**只有当前选中的那一个进程**可能显示；
- 抽屉头部徽标：`tabs/processes.rs:3017–3021` — 读 `selected_protection`；
- Fluent/Neutral 进程页无任何 `protection_badge` / `selected_protection` 引用（`themes/fluent/pages/processes.rs`、`themes/neutral/processes.rs` 均无）。

**影响**

- 需求是「受保护进程在列表与抽屉头部显示轻量 PPL / WinTcb 微标」；当前实现中：
  1. 列表里其他受保护进程（如未选中的 `smss.exe`、`csrss.exe`）不显示徽标；
  2. 关闭抽屉或未选中时 `selected_protection` 为空/过期，列表看不到保护标识；
  3. Fluent 与 Neutral 主题的进程列表完全没有此徽标（仅 Paper 主题绘制），三主题功能不一致。
- 性能方面：如果未来改为所有进程逐个 `OpenProcess` 查保护信息会很慢，应规划批量/按需查询。

**修复建议**

- 若需求要求全列表显示：在进程快照或后台 worker 中批量获取受保护进程信息（至少对系统进程/高权限进程按需查询），建立 `HashMap<(pid, create_time), ProcessProtectionInfo>` 缓存，供 Paper/Fluent/Neutral 列表共用；
- 若只要求选中进程：把当前行为作为明确降级并在 UI 文案/验收中说明，同时补 Fluent/Neutral 选中行与抽屉徽标渲染；
- 把 `selected_protection` 的读取逻辑收敛为主题共享 helper，避免三个主题各自重复漏写。

---

## 2. 第二轮：UI 交互、布局、性能与跨主题边界

### BUG-09（高，交互不可达）触发后电源动作只有前 2 个可渲染，后 3 个永远不可选

**位置**

`crates/velt-ui/src/plus/pages.rs:2021–2055`（`draw_away_section` 新增规则卡片）：

```rust
let target_w = (inner_w - 110.0 - 122.0).max(100.0);
let target_r = Rect::new(c2.x + pad, ry, target_w, 30.0);
...
let actions = [
    (PostAlertAction::None, tr("None", "无")),
    (PostAlertAction::LockWorkstation, tr("Lock", "锁屏")),
    (PostAlertAction::Sleep, tr("Sleep", "睡眠")),
    (PostAlertAction::Hibernate, tr("Hibernate", "休眠")),
    (PostAlertAction::Shutdown, tr("Shutdown", "关机")),
];
let mut ax = target_r.x + target_r.w + 8.0;
for (act, label) in actions {
    let aw = 42.0_f32;
    if ax + aw > c2.x + c2.w - pad - 108.0 {
        break;
    }
    chip(ui, Rect::new(ax, ry + 2.0, aw, 26.0), label, ..., UiAction::PlusSelectPostAction(act));
    ax += aw + 3.0;
}
let add_r = Rect::new(c2.x + c2.w - pad - 100.0, ry, 100.0, 30.0);
```

**静态几何证明**

- 正常宽度下（`target_w > 100`）：
  - `target_r.x = c2.x + 16`
  - `target_r.w = inner_w - 232 = (c2.w - 32) - 232 = c2.w - 264`
  - 起始 `ax = c2.x + 16 + c2.w - 264 + 8 = c2.x + c2.w - 240`
  - 右边界 `limit = c2.x + c2.w - 16 - 108 = c2.x + c2.w - 124`
  - 可用宽度恒为 `limit - ax = 116px`
- 每个 chip 占 `42 + 3 = 45px`，可放 `floor(116/45) = 2` 个；第 3 个 `ax = limit - 26 + 42 = limit + 16 > limit`，触发 `break`。
- 因此「None（无）」和「Lock（锁屏）」可见；**Sleep（睡眠）、Hibernate（休眠）、Shutdown（关机）永远被丢弃**，即使用户把窗口拉得再宽也一样（公式中宽度抵消）。

**影响**

- 用户永远无法配置「告警触发后睡眠/休眠/关机」，`PostAlertAction` 对应后端能力完全不可达；
- `PlusSelectPostAction` 对 3 个值永远不会被 UI 发出。

**修复建议**

- 将 5 个动作 chip 放到单独一行（或支持换行流式布局），不要与 URL/目标输入框硬挤同一行；
- 或使用下拉/分段选择器展示全部 5 项，并在规则卡片中展示当前选中项；
- 增加 UI 几何测试：在 720/1240 宽度下断言 5 个 `PlusSelectPostAction` 的 hit region 均存在且互不重叠。

---

### BUG-10（中，规则不可管理）告警规则上限 32，UI 只渲染前 12 条

**位置**

- 规则上限：`crates/velt-app/src/actions/plus.rs:282`：`const MAX_ALERT_RULES: usize = 32;`，校验在 `L1551`。
- UI 截断：
  - `crates/velt-ui/src/plus/pages.rs:2068–2069`：`let rule_rows = rules_len.min(12) as f32;`
  - `L2090`：`let rules: Vec<_> = ui.plus.alert_rules.iter().take(12).cloned().collect();`
  - 卡片高度按最多 12 行计算（`c3_h = 54 + rule_rows.max(1)*34`）。

**影响/复现**

1. 连续添加 13 条以上规则（系统允许到 32 条，每次 `PlusAddAlertRule` 都会成功保存）；
2. 第 13 条起在「已配置规则」卡片中不显示；
3. 用户无法查看/切换/删除第 13–32 条，除非重启或手工改配置文件；同时 `draw_away_section` 的 `estimate_detail_h` 高度也只按可见 12 条核算，后续卡片/滚动布局可能与真实规则数不一致。

**修复建议**

- 规则列表改为支持全部 `MAX_ALERT_RULES` 的循环（列表本身已随页面滚动，不需要截断），或增加内部滚动/分页并显示总数 `12 / 32`；
- 若出于性能要截断，必须把 `MAX_ALERT_RULES` 同步降到 12 或提供管理入口，不能出现“可创建但不可管理”的状态；
- 增加 32 条规则时 UI hit region 完整性与高度估算测试。

---

### BUG-11（低—中，热帧零分配违规）Plus 设置页每帧产生堆分配

**位置** `crates/velt-ui/src/plus/pages.rs`（`draw_away_section`）：

| 行号 | 代码 | 每帧分配 |
|---|---|---|
| `1949` | `let url_text = ui.plus.webhook_url.clone();` | `String` 堆分配 + 拷贝 |
| `1972` | `let status_owned = status.to_owned();` | `String` 堆分配 |
| `2023` | `let target_text = ui.plus.rule_draft_target.clone();` | `String` 堆分配 |
| `2090` | `let rules: Vec<_> = ui.plus.alert_rules.iter().take(12).cloned().collect();` | `Vec<AlertRule>` + 每条规则内 `String` 拷贝（N 次分配） |

**根因**

渲染函数为了绕开 `&mut ui` 与借用字段冲突，直接克隆输入文本、状态文本和规则列表。该页面属于 `active_tab == Settings` 的热帧路径，每次重绘/动画 tick 都会重复分配；违反项目 `CONTRIBUTING.md`「Low Allocations / hot render paths free of per-frame heap allocations」与既有热帧零分配测试目标。当前 `allocation_tests.rs` 的零分配测试未覆盖 Plus 设置页（否则会直接失败）。

**修复建议**

- 参照现有 `std::mem::take` 恢复模式（如 `draw_kernel` 对 `fmt_buf` 的做法）或拆分借用：`webhook_url` 和 `rule_draft_target` 先 `take()` 出来渲染，再写回；状态文本直接用 `&str` 传入局部 `copy`/painter；规则列表通过索引读取，或在渲染前构造固定容量栈缓冲/借用切片，避免 `Vec` 克隆。
- 在 `allocation_tests.rs` 增加 `#[cfg(feature = "plus")]` 的 Settings category 3（告警）渲染零分配断言，防止回归。

---

### BUG-12（低—中，窄窗布局）Fluent/Neutral 720 宽下离开告警卡片内容重叠，深度内存开关被截断

**位置**

- 离开告警卡片：
  - `crates/velt-ui/src/plus/pages.rs:1840`：`let card1_h = 236.0;`
  - `L1924–1948`：Webhook 8 个 preset chip 流式换行；
  - `L1948`：URL 输入框 `let url_r = Rect::new(ix, iy, input_w, 30.0);`
  - `L1975`：状态文本固定画在 `c1.y + card1_h - 24.0`（即卡片 y+212..228）。
- 深度内存条：
  - `crates/velt-ui/src/plus/pages.rs:2328–2331`：
    ```rust
    let mut cx = r.x + 150.0;
    ...
    if cx + bw > r.x + r.w - 10.0 { break; }
    ```
    无换行、直接丢弃放不下的项。

**静态几何推算**

- Fluent/Neutral 窗口最小宽度 `min_width = 720`（`velt-win32/src/lib.rs:202`），左侧导航宽 232，设置页内容区约 `720 - 232 - 48 = 440`，`inner_w = 440 - 32 = 408`；
- Webhook preset 8 个项最小宽度 `56 * 8 + 4 * 7 = 476 > 408`，必然换成 2 行：`iy` 从 `c1.y + 128` 变为 `c1.y + 156`，循环结束后 `iy += 30` → URL 输入框 y 为 `c1.y + 186`，高度 30，底部到 `c1.y + 216`；状态文本从 `c1.y + 212` 开始，**与输入框重叠 4px**，且更窄时可能溢出卡片底边；
- 深度内存条 4 个按钮中文最小宽度合计约 `70 + 92 + 70 + 70 + 3*6 = 320px`，起始 x 为 `r.x + 150`，在 `r.w=440` 时可用约 280px，第 3/4 项会被 `break` 直接不绘制 —— 「已修改页/合并页面」等在窄窗不可见、不可点击。

**修复建议**

- `draw_away_section` 按实际内容计算卡片高度（preset 行数、状态行），或用两列布局；状态文本改为跟随输入框下方布局，不要固定贴卡片底部；在 `estimate_detail_h` 与 Fluent `estimate_detail_h` 同步动态高度。
- 深度内存条改为流式换行或放入 `ScrollArea`/弹性横排，不允许静默 `break` 丢弃功能项；
- 增加 720×480（尤其 Fluent/Neutral）设置 category 3 + MemoryCleaner 的 hit region 完整性测试。

---

### BUG-13（低，本地化不一致）Plus 动作层大量硬编码英文错误/状态文案

**位置** `crates/velt-app/src/actions/plus.rs` 至少 14 处直接写英文（未走 `i18n::strings()`/`is_en` 分支）：

- `L298, L339, L344, L1477`：`"Notification worker is unavailable."`
- `L865`：`"Audit worker thread is unavailable."`
- `L1338, L1365`：`"ETW worker thread is unavailable."`
- `L1434`：`"Alert delivery worker is unavailable."`
- `L1490`：`"Please enter a webhook URL first."`
- `L1520`：`"Sending test notification..."`
- `L1572`：`"Please enter a target process or threshold."`
- `L1629`：`"Invalid CPU % threshold (0-100)."`
- `L1642`：`"Invalid temperature °C threshold."`
- `L1654`：`"Invalid memory % threshold (1-100)."`
- 此外 `poll_plus_workers` 中 Webhook 结果文案（`L1037–1046`：`HTTP ...`, `Webhook error...`, `Power action: ...`）以及 `PlusForceCloseHandle`/`PlusToggleProcessPrivilege` 的 toast（`L1762–1765`, `L1813–1816`）也无条件英文。

**影响**

- 中文界面下 Plus 告警/内核/Webhook 操作提示出现英文，与产品其余界面不一致；
- 也与 `velt-ui/src/plus/pages.rs` 的 `tr(en, zh)` 机制不统一，后续翻译容易遗漏。

**修复建议**

- 将这些用户可见字符串移入 `velt-core/src/i18n/{en_us,zh_cn}.rs`（新增 `plus` 子结构）或至少使用已有 `is_en` 模式；后端错误消息保持英文用于日志，UI toast 做本地化。

---

### BUG-14（低，跨主题/导航状态）完成后通知跳转未清理搜索且污染 Fluent 状态

**位置**

- `crates/velt-app/src/actions/plus.rs:2245–2262`（`PlusNotifyWhenDone`）：
  ```rust
  let _ = super::dispatch(app, hwnd, &UiAction::SelectTab(ActiveTab::Settings));
  if let Some(ui) = &mut app.ui {
      ui.settings_category = 3;
      ui.plus.rule_draft_kind = PlusRuleDraftKind::ProcessExit;
      if let Some(name) = name { ui.plus.rule_draft_target = name; }
  }
  let _ = super::dispatch(app, hwnd, &UiAction::FluentSettingsCat(3));
  ```
- `crates/velt-ui/src/themes/fluent/frame.rs:55–63`：`apply_fluent_action` 的 `FluentSettingsCat(idx)` 无视当前主题，直接写 `self.fluent.settings_cat = Some((*idx).min(5))`。

**问题**

1. `PlusNotifyWhenDone` 未清空 `ui.settings_search`；若用户在设置页残留了搜索词，`SelectTab(Settings)` 后 Paper/Neutral/Fluent 设置页仍显示筛选结果，不会进入「监控与自动化」的离开告警区域，用户找不到刚带入的规则输入。
2. `plus` 构建启用 `theme-all`，当前主题可能是 Paper 或 Neutral，但 `FluentSettingsCat(3)` 仍被派发并修改 `ui.fluent.settings_cat = Some(3)`；之后用户再切到 Fluent 主题会直接落到监控分类而不是设置首页（异常残留状态）。
3. `SelectTab(Settings)` 与 `FluentSettingsCat(3)` 两次 dispatch 均可能重置 `list_scroll`，行为依赖执行顺序；建议收敛为单一 UI 动作 `OpenSettingsTarget(SettingsTarget::AwayAlerts)`。

**修复建议**

- 在跳转前清空 `settings_search`，仅当当前主题需要时调用对应主题的分类动作；
- 将“打开设置并定位到某功能区”作为 UI 层统一 API，不向 App 层暴露 Fluent/Neutral/Paper 各自的分类 action；同时把 `FluentSettingsCat` 从通用 action 分发层移出（见代码质量报告 CP-04）。

---

### BUG-15（低，定时刷新策略）传感器刷新使用 `elapsed_secs % 3 == 0`，存在同秒重复触发/漏触发

**位置**

- `crates/velt-app/src/actions/plus.rs:1143–1164`：
  ```rust
  let now_secs = app.plus_start_instant.elapsed().as_secs();
  if cfg!(feature = "plus") && now_secs.is_multiple_of(3) {
      ...
      if ui_needs_hw { trigger_sensors_refresh(app); }
  }
  ```
- `ui_needs_hw` 在 `active_tab == Performance | Settings` 且窗口可见时恒为 true（`L1153–1160`），不受当前 `hardware_sensors` 是否存在限制；只在 `sensors_loading` 为 true 时跳过。

**问题**

- `tick_plus` 由快照回调触发（`main.rs:5684`），默认采样间隔可配置为 500ms/1000ms/2000ms；当采样间隔为 500ms 或快照到达抖动时，同一 `elapsed.as_secs()` 整数秒可能触发两次 `trigger_sensors_refresh`（一次完成并清 `sensors_loading` 后，同秒下一次快照再次触发）；
- 2,000ms 采样间隔时，秒数序列可能只在 0、6、12…命中 3 的倍数，实际刷新周期变 6 秒；
- 该策略用“秒数取模”代替“距离上次刷新 ≥3s”的明确节流，行为不稳定。

**修复建议**

- 在 `VeltApp` 保存 `last_sensor_refresh: Instant`，用 `now.duration_since(last) >= 3s && !sensors_loading` 判断；或在 `poll_plus_workers` 结果返回时安排下一次刷新，不依赖快照秒数取模。

---

## 3. 第二轮复核中排除的疑似问题（避免误报）

| 疑似问题 | 复核结论 |
|---|---|
| `tabs/performance.rs:1669` 的 `PerfMetric::History => unreachable!()` | 安全：`L1159–1166` 对 `History` 提前绘制历史面板并 `return`，不会走到卡片 stats 匹配 |
| `components/widgets.rs:354` `FilterPillStyle::TrackChip { .. } => unreachable!()` | 安全：外层 match 已先排除 `TrackChip` 分支，进入内层时只可能是 `InkCapsule`/`AccentCapsule` |
| `velt-win32` 中大量空函数（`on_capture_lost` 等） | 属于 `EventSink` 默认回调实现，正常设计，不是未完成代码 |
| `draw_sidebar` 仍是旧 7 项导航、无 `Kernel` | 当前是 `#[allow(dead_code)]` 死代码，不参与运行时；已在代码质量报告建议删除，不计为运行时 bug |
| `compute_live_mhz` 旧函数 | 生产路径不调用，仅旧测试使用；属于算法遗留/清理项（见代码质量报告 AL-02），不造成当前功能错误 |
| `PawnIoSession` 的 unsafe 调用无测试 | 因为没有调用链；归入 BUG-02（功能未接线），不是独立内存安全 bug |
| `wait_chain` 并发崩溃 | 前序已通过 `WCT_QUERY_LOCK` 串行化修复，当前 Plus 核心测试 359 passed |
| `FilterPillStyle`/`PerfMetric` 等测试内 `unreachable!()` | 仅位于测试模块或受外层条件保护，不计入生产 panic 风险 |

---

## 4. 两轮审查后的修复顺序建议

1. **立即修复（数据/功能正确性）**
   - BUG-01：`ProcessExit` 规则序列化/反序列化 round-trip；
   - BUG-03：确认强关后清除 `pending_force_close`；
   - BUG-04：Webhook URL 失焦/退出保存；
   - BUG-02：PawnIO 实现或下线（避免 UI 虚假承诺）；
   - BUG-09：补齐/放宽电源动作选择布局。
2. **本轮迭代修复（交互/告警可靠性）**
   - BUG-06 / BUG-07 / BUG-08：合并多源传感器温度、按主 GPU 匹配、补齐三主题 PPL 徽标；
   - BUG-05 / BUG-10：修正内存开关状态机、规则列表覆盖全部 32 条。
3. **收口优化（性能/边界/文案）**
   - BUG-11：消除 Plus 设置页每帧分配并加入 Plus 零分配测试；
   - BUG-12：Fluent/Neutral 720 宽布局动态测高与深度内存条换行；
   - BUG-13 / BUG-14 / BUG-15：本地化、统一设置跳转、节流传感器刷新。

### 建议立即补充的回归测试

- `alert_rules_round_trip_preserves_process_exit_and_post_actions`
- `force_close_confirm_clears_pending_confirmation`
- `away_rule_builder_exposes_all_five_post_actions_at_min_width`
- `alert_rule_list_renders_all_supported_rules`
- `plus_settings_rendering_is_zero_allocation_after_warmup`
- `webhook_url_persists_on_focus_loss_and_restart`
- `high_temp_alert_uses_vendor_gpu_sensor_temperature`
- `pill_uses_primary_gpu_vendor_sensor_in_hybrid_machines`

---

## 5. 审查边界说明

- 原审查阶段只做只读排查、未修改源码；以上“代码级确认”均基于当时磁盘快照和具体行号，后续修复见第 6 节。
- BUG-12 的窄窗重叠来自静态几何计算（720 最小窗口 + Fluent/Neutral 侧栏宽度）；建议修复前后在 720×480@96 DPI 下各截一张设置页/内存页截图确认。
- 少数涉及具体 Windows 驱动/硬件的行为（PawnIO、ADL2/IGCL、NVML、ETW）在无对应硬件/驱动环境下只能静态确认调用链与数据来源，建议在真机发布验证脚本中覆盖。

---

## 6. 修复记录（2026-12-27）

本次已由 MainAgent 直接完成修复，未派子 Agent；所有修改均保留在当前未提交工作区，未执行 commit/push，未触碰 `stash@{0}` 与 `promo/`。

| 编号 | 状态 | 修复摘要 |
|---|---|---|
| BUG-01 | 已修复 | `ProcessExit` 规则加入保存/加载格式（`process_exit|pid|create_time|0|post_action|name`，`splitn(8)` 保留含 `|` 的进程名），加载恢复 `one_shot = true`；新增往返单测 |
| BUG-02 | 已修复 | 移除未接入且无调用点的 `PawnIoSession` 死代码/导出与未用 unsafe 常量；引导页、设置页和传感器条文案改为“驱动状态检测 / GPU 传感器由 NVML、ADL2、IGCL 提供，当前不内置 CPU/主板模块”，消除能力虚假承诺 |
| BUG-03 | 已修复 | `PlusForceCloseHandle` 入口先清空 `pending_force_close`（含参数校验失败与后台任务路径）；子 Agent 首次修复后由 MainAgent 复核保留 |
| BUG-04 | 已修复 | 点击任意 UI 动作导致焦点离开 Webhook 输入框时保存；Esc 退出输入时保存；窗口关闭请求时保存；不再只依赖 Enter/测试按钮 |
| BUG-05 | 已修复 | 将误导性的持久开关改为一次性执行状态 `memory_running: [bool; 4]`；运行中禁点，成功/失败/线程启动失败均清除运行态；新增 `MemoryCommandDoneGuard` 处理 panic 收尾，不再出现失败后仍亮起或“关闭无动作” |
| BUG-06 | 已修复 | 高温告警在汇总 GPU 温度之外合并 `HardwareSensorSnapshot.vendor_gpus` 的 edge/hotspot 温度（0–150°C 过滤）；厂商传感器可触发高温规则 |
| BUG-07 | 已修复 | `GpuAdapterSample` 增加 PCI 地址字段；新增 `GpuSensorSummary::resolve` / `matching_vendor_gpu_for_adapter` 按 PCI 或 vendor_id 匹配主 GPU，NVIDIA 回退 NVML 汇总值，混合显卡不再错拿第一块 AMD/Intel 显卡 |
| BUG-08 | 已修复 | 新增后台 `protection_worker` 每 5 秒扫描活跃进程保护级别缓存到 `VeltUi::protection_cache`；Paper 列表全部受保护进程、Paper 抽屉、Fluent 列表和 Neutral 列表均绘制 PPL/WinTcb 徽标（按精确 `(pid, create_time)` 匹配） |
| BUG-09 | 已修复 | 规则卡片的 5 个触发后动作改为独立行流式 chip，宽度自适应并支持换行；新增布局测试断言 5 个动作均存在 |
| BUG-10 | 已修复 | 移除 `take(12)`/`min(12)`，规则卡高度与渲染按实际规则数量计算，全部 32 条规则可滚动管理；测试覆盖 32 条规则 |
| BUG-11 | 已修复 | `draw_away_section` 去掉 `webhook_url.clone`、`status.to_owned`、`rule_draft_target.clone`、规则 `Vec` 克隆，改用 `std::mem::take` 归还/借用；Plus 设置页热帧零分配测试通过 |
| BUG-12 | 已修复 | 告警卡片按 preset 行数与动作行数动态计算高度；URL/状态文本不再重叠；动作 chip 支持换行；`draw_memory_list_strip` 支持窄宽换行并由调用方按实际高度分配滚动空间（Paper/Fluent/Neutral 高度估算同步） |
| BUG-13 | 已修复 | Plus 动作层、告警/ETW/传感器/Webhook/强关句柄/特权提示改为 `plus_tr` / 中英文分支，中文界面不再出现大量英文 toast |
| BUG-14 | 已修复 | “完成后通知我”先清空 `settings_search`，使用 `reveal_process_rules` 统一跳转，仅 Fluent/Neutral 调用 `FluentSettingsCat(3)`；`apply_fluent_action` 自身也增加主题守卫避免污染跨主题状态 |
| BUG-15 | 已修复 | 传感器刷新改为 `last_sensor_refresh + 3s 节流`，移除 `elapsed_secs % 3 == 0` 同秒重复/漏触发问题 |
| BUG-16（修复中新增） | 已修复 | Paper 设置页的离开告警区原先被错误嵌套在 `if leak_detection_enabled && !leak_ignored_processes.is_empty()` 内的 `draw_ignored_process_settings`，导致默认空忽略列表时整个“离开模式与完成告警”不可见；已上移至 `draw_monitoring_page` 无条件渲染 |
| BUG-17（修复中新增） | 已修复 | 根工作区构建单主题时 `velt-service` 的 `velt-core/plus` 会通过工作区特性合并开启 `WidgetMetric::Power/Fan`，而 `velt-ui` 未开 `plus`，导致 `themes/fluent/widgets.rs` 非穷尽匹配编译失败；已为 Fluent widget 匹配增加非 plus 兜底跳过扩展指标，根级 `theme-fluent`/`theme-neutral`/`theme-all` 构建均通过 |

### 本次新增/更新的回归测试

- `velt-app`: `actions::plus::tests::alert_rule_config_round_trips_process_exit_and_all_post_actions`
- `velt-core`: `plus::sensors::tests::gpu_sensor_summary_matches_primary_vendor_by_pci_and_preserves_nvml_telemetry`、`gpu_sensor_summary_picks_intel_vendor_without_pci_metadata`
- `velt-ui`: `allocation_tests::plus_away_section_exposes_all_post_actions_and_32_rules_without_allocating`（验证 5 个电源动作、32 条规则可管理、热帧零分配）
- 既有 `settings_pages_reflow_and_scroll_without_allocating_or_overlapping` 继续覆盖 Plus 设置页热帧零分配与多分辨率布局

### 验证结果

- `cargo check --bin velt`：通过
- `cargo check --bin velt --no-default-features --features theme-fluent`：通过
- `cargo check --bin velt --no-default-features --features theme-neutral`：通过
- `cargo check --bin velt --features theme-all`：通过
- `cargo check --bin velt --features plus`：通过
- `cargo check -p velt-service`：通过
- `cargo test -p velt-core --features plus -- --test-threads=4`：362 passed, 4 ignored
- `cargo test -p velt-ui --lib -- --test-threads=4`：161 passed, 8 ignored
- `cargo test -p velt-ui --lib --features plus -- --test-threads=4`：162 passed, 8 ignored
- `cargo test -p velt-app -- --test-threads=4`：75 passed
- `cargo test -p velt-app --features plus -- --test-threads=4`：77 passed