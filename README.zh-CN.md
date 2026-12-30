<div align="center">

[English](README.md) | **简体中文**

<br>

<img src="assets/velt-icon.svg" alt="Velt 图标" width="76" height="76">

# Velt

**基于 Rust 与 Direct2D 构建的原生 Windows 任务管理器，内置三套 1:1 主题、桌面/任务栏监控组件，以及可选的 Velt+ 旗舰版。**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Velt?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20Direct2D-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[下载 v0.4.1](https://github.com/XingLingQAQ/Velt/releases/latest) · [界面预览](#界面预览) · [版本与主题](#版本与主题) · [Velt+](#velt-能力) · [使用指南](docs/user-guide.md) · [从源码构建](#从源码构建)

</div>

<p align="center">
  <img src="docs/showcase/zh-CN/01-processes-light.png" alt="Velt 进程视图 (v0.4.0)" width="100%">
</p>

## 简介

Velt 是一款零外部运行时依赖的 Windows 原生任务管理器，使用纯 Rust 编写并直接通过 Direct2D 与 DirectWrite 渲染。它集进程管理、多显卡与性能监控、内存清理、文件占用与端口排查、可定制桌面浮窗与任务栏状态栏于一体。界面采用“一套核心代码 + 多主题独立目录”的架构，内置 **Velt Paper（极简纯白/深色 + Cobalt Blue）**、**WinUI 3 / Fluent**、**Neutral（极简灰）** 三套主题，支持编译期裁剪与 Velt+ 运行时实时切换。

## 核心特性

- **中英双语界面**：首次启动跟随 Windows 系统语言，支持应用内即时切换简体中文与 English，覆盖全部页面、菜单与提示。
- **三套像素级主题**：Velt Paper（极简纯白/深色 + Cobalt Blue `--peak`）、WinUI 3 / Fluent（Mica 风格分层表面、分组左侧导航、Fluent 组件）、Neutral（极简灰平面卡片、描边控件、紧凑导航）。三套主题均完整覆盖浅色/深色模式下的所有页面、弹窗、桌面浮窗与任务栏状态栏。
- **进程管理与深度洞察**：普通模式（按应用聚合）与专业模式（平铺/进程树）自由切换；内置 WebView2 宿主归属、运行时语义标签（Node.js、Python、Java、WSL、Chromium）、效率模式（EcoQoS）、CPU 相关性与优先级、结束进程树、等待链死锁分析，以及线程 / 句柄与端口 / 模块检查器。进程列表支持**无焦点直接键入定位**（输入 `ko` 即可定位 `ko` 开头进程）及 `*` / `?` 通配符搜索。
- **性能与多 GPU / 核显监控**：60 秒实时曲线覆盖 CPU（总体与逻辑处理器矩阵）、内存组成、物理磁盘（含 NVMe/ATA SMART）、分网卡吞吐、多独立显卡与核显引擎、NPU，以及 24 小时至 30 天历史趋势与热力图。
- **可定制桌面浮窗与任务栏状态栏**：提供 4 种浮窗形态（紧凑胶囊、扩展卡片、微缩条、环形仪）与任务栏无缝嵌合（紧凑单行 / 双行微排 / 分区双段），支持字号缩放、左/中/右停靠、**多显示器任务栏选择**、指标显隐与拖拽排序、同步的网速上下行排布、材质/密度/不透明度调节，并自动避让任务栏自定义工具栏。
- **内存清理与进程看门狗**：查看物理内存、提交内存、系统文件缓存与内核池；支持手动、全局快捷键、阈值与定时周期清理，覆盖 6 项清理目标；支持自定义看门狗规则与异常告警。
- **文件占用与监听端口排查**：基于 Windows Restart Manager 定位占用文件/目录的进程；按端口、协议、状态实时过滤监听端点，按应用分组、刷新 DNS 或导出 CSV。
- **系统集成与安全更新**：支持 IFEO 接管默认任务管理器、计划任务管理员免 UAC 自启、`Esc` 关闭窗口、首次启动引导，以及 SHA-256 校验的一键应用内更新。

## 版本与主题

Velt 通过 Cargo Features 精确控制每个版本的编译内容：

| 版本 / 主题 | Feature | 内容 |
| :--- | :--- | :--- |
| **Velt Paper** | `theme-paper`（默认） | 单主题：极简纯白/深色 + Cobalt Blue `--peak`；顶部导航栏 |
| **Velt Fluent** | `theme-fluent` | 单主题：WinUI 3 / Fluent 2，可折叠左侧导航、32px 顶栏按钮、组件全套主题化 |
| **Velt Neutral** | `theme-neutral` | 单主题：极简灰平面卡片、描边控件、可折叠左侧导航 |
| **Velt+** | `plus` | 全部三套主题 + 运行时主题切换器与切肤幕布动画 + 全部 Plus 能力 |

- 单主题产物只编入当前主题代码，设置页自动隐藏主题切换器。
- Fluent 与 Neutral 的左侧导航支持折叠为图标栏，并持久化展开/紧凑状态（`sidebar_state`），重启后保持。
- 主题、侧栏状态、任务栏显示器选择、浮窗/任务栏样式等配置统一保存在 `%APPDATA%\Velt\settings.json`。

### Velt+ 能力

Velt+ 是带完整主题系统与底层能力的旗舰版，而非简单增加一个杂烩页：

- **主题系统**：在设置页实时切换 Velt Paper / Fluent / Neutral，带切肤幕布动画与浮窗/任务栏过渡动画，支持浅色/深色/跟随系统与窗口材质联动。
- **独立「内核」页（第 8 个主导航 Tab）**：
  - **实时 ETW 诊断**：一键启停（带 30s Watchdog 自动超时保护），可切换 DPC/ISR 延迟、进程 IO 与缺页、进程生命周期视图；
  - **驱动与内存池审计**：已加载内核驱动（全部 / 未签名 / 第三方 / 微软过滤）、Pool Tag 增量对比与 Big Pool 大块分配。
- **深度进程控制**：PPL / WinTcb 受保护进程微标；句柄与端口行内 hover **强关句柄**（二次确认）；Token 特权切换；运行身份选择（当前用户 / 管理员 / SYSTEM / TrustedInstaller）；「完成后通知我…」快捷跳转离开告警规则。
- **原生硬件传感器**：CPU 温度、功耗、风扇/电压与 GPU 厂商传感器（NVML / ADL2 / IGCL）接入性能详情与浮窗/任务栏读数；可选安装经 SHA-256 校验的 **PawnIO** 驱动。
- **内嵌 VeltService**：提权服务直接编入 `velt.exe`，**不再需要或依赖外部 `velt-service.exe`**。设置页可一键安装/启动/卸载，并显示特权管道与只读管道实时状态；旧服务注册会在安装时自动停止并迁移到内嵌模式。Velt+ 更新后启动会自动检测并更新已安装的旧服务，无需手动重装。
- **深度内存清单控制**：解锁 Standby / Low-Priority Standby / Modified / Combine 开关，联动 448 格内存场扫描动画与清理日志。
- **离开模式与完成告警**：空闲检测、进程退出 / 低负载 / 高温 / 高内存规则、8 种 Webhook 预设（DPAPI 加密密钥 + 测试推送）与触发后电源动作（无 / 锁屏 / 睡眠 / 休眠 / 关机）。
- **Velt+ 首次引导**：新增「驱动与提权服务」步骤，介绍 PawnIO 与 VeltService 并可一键安装，同时始终提供「跳过 / 稍后在设置中安装」。

## 界面预览

### 三套主题

同一套核心代码提供三套可独立编译的界面主题；Velt+ 可在设置中实时切换。下图从左到右依次为 **Velt Paper**、**WinUI 3 / Fluent** 与 **Neutral（极简灰）**：

| Velt Paper | WinUI 3 / Fluent | Neutral（极简灰） |
| :---: | :---: | :---: |
| ![Velt Paper 进程页 (v0.4.0)](docs/showcase/zh-CN/themes/paper-processes-light.png) | ![WinUI 3 / Fluent 进程页 (v0.4.0)](docs/showcase/zh-CN/themes/fluent-processes-light.png) | ![Neutral 极简灰进程页 (v0.4.0)](docs/showcase/zh-CN/themes/neutral-processes-light.png) |

### 性能与多 GPU 监控

实时 CPU 利用率与内核态曲线、逻辑处理器矩阵切换，以及独立显卡与核显多引擎监控。

<p align="center">
  <img src="docs/showcase/zh-CN/02-performance-light.png" alt="Velt 性能视图 (v0.4.0)" width="100%">
</p>

### 内存清理

实时物理/提交内存分布、系统缓存与内核池状态、安全/强力预设以及阈值与定时自动清理。

<p align="center">
  <img src="docs/showcase/zh-CN/03-memory-cleaner-light.png" alt="Velt 内存清理 (v0.4.0)" width="100%">
</p>

### 文件占用与端口排查

按端口、协议或状态实时筛选 TCP / UDP 监听端点，直接查看详情或结束占用进程，并可切换至文件锁定排查。

<p align="center">
  <img src="docs/showcase/zh-CN/04-hunter-ports-light.png" alt="Velt 占用与端口视图 (v0.4.0)" width="100%">
</p>

### 桌面浮窗与拖拽指标排序

自定义表面材质、尺寸密度、背景不透明度、同步的网速上下行排布，并通过拖拽手柄自由调整指标顺序与显隐。

<p align="center">
  <img src="docs/showcase/zh-CN/05-settings-widgets-light.png" alt="Velt 浮窗设置与拖拽指标编辑器 (v0.4.0)" width="100%">
</p>

### 深色模式与系统设置

默认运行权限、管理员免 UAC 自启、IFEO 默认任务管理器接管、配置备份，以及 Velt+ 的驱动与内嵌 VeltService 管理。

<p align="center">
  <img src="docs/showcase/zh-CN/06-settings-system-dark.png" alt="Velt 深色模式系统设置 (v0.4.0)" width="100%">
</p>

### Velt+ 内核页

Velt+ 独有的内核诊断页：顶部一句话结论与“重新统计 / 导出 / 开始或暂停追踪”操作，延迟页展示近 60 秒 DPC 延迟时间轴、500 μs 警戒线、驱动 / 进程峰值排行与实时 ETW 事件流，并支持驱动审计与内核内存分析。

<p align="center">
  <img src="docs/showcase/zh-CN/08-kernel-plus-light.png" alt="Velt+ 内核页 (v0.4.0)" width="100%">
</p>

### 桌面浮窗胶囊（浅色 & 深色）

高 DPI 锐利渲染的四种悬浮形态（紧凑胶囊 / 扩展卡片 / 微缩条 / 环形仪），实时展示 CPU、内存、网速与 GPU 负载等信息。

<p align="center">
  <img src="docs/showcase/zh-CN/07-floating-pill.png" alt="Velt 四种浮窗形态（浅色与深色）(v0.4.0)" width="520">
</p>
## 性能基准

测试环境：Windows Server 2025（Intel Xeon Gold 6148 16C / 15.62 GB RAM），基于轻量单主题版本测得。完整测试方法与原始数据见 [docs/showcase/BENCHMARK.md](docs/showcase/BENCHMARK.md)。

| 指标 | Velt | Windows 任务管理器 |
| :--- | :---: | :---: |
| 可执行文件体积（单主题核心版） | **约 1.0 MB**（x64 1.00 MB / ARM64 883 KB） | 5.30 MB |
| 冷启动耗时（3 次中位数） | **146.8 ms** | 1,935.9 ms |
| 窗口打开稳态私有内存 / 工作集 | **28.25 MB / 61.50 MB** | 53.70 MB / 128.29 MB |
| 最小化至托盘 5 秒后总工作集 | **7.85 MB** | 144.69 MB |
| 10 秒空闲 CPU 平均占用 | **1.36%** | 5.14% |

## 下载与安装

前往 [GitHub Releases](https://github.com/XingLingQAQ/Velt/releases/latest) 获取最新 **`v0.4.1`** 版本。每个版本均提供 **Windows x64 / ARM64** 的 **安装包（含卸载程序与任务管理器替换向导）** 和 **单文件便携版**。

### 选哪个版本？

| 需求 | 推荐版本 | 文件名标识 |
| :--- | :--- | :--- |
| 三套主题实时切换、内核页与全部 Velt+ 能力 | **Velt+** | `-plus` |
| 只要极简纯白 / 深色 + Cobalt Blue 主题，追求最小体积 | **Velt Paper** | `-paper` |
| 只要 WinUI 3 / Fluent 2 界面 | **Velt Fluent** | `-fluent` |
| 只要极简灰 Neutral 界面 | **Velt Neutral** | `-neutral` |

文件名格式：`velt-v0.4.1-{x64|arm64}-{paper|fluent|neutral|plus}.exe`（便携版）或 `velt-v0.4.1-{x64|arm64}-{paper|fluent|neutral|plus}-setup.exe`（安装版）。

### v0.4.1 下载文件一览

| 版本 | x64 安装版 | x64 便携版 | ARM64 安装版 | ARM64 便携版 |
| :--- | :--- | :--- | :--- | :--- |
| **Velt Paper** | `velt-v0.4.1-x64-paper-setup.exe` | `velt-v0.4.1-x64-paper.exe` | `velt-v0.4.1-arm64-paper-setup.exe` | `velt-v0.4.1-arm64-paper.exe` |
| **Velt Fluent** | `velt-v0.4.1-x64-fluent-setup.exe` | `velt-v0.4.1-x64-fluent.exe` | `velt-v0.4.1-arm64-fluent-setup.exe` | `velt-v0.4.1-arm64-fluent.exe` |
| **Velt Neutral** | `velt-v0.4.1-x64-neutral-setup.exe` | `velt-v0.4.1-x64-neutral.exe` | `velt-v0.4.1-arm64-neutral-setup.exe` | `velt-v0.4.1-arm64-neutral.exe` |
| **Velt+** | `velt-v0.4.1-x64-plus-setup.exe` | `velt-v0.4.1-x64-plus.exe` | `velt-v0.4.1-arm64-plus-setup.exe` | `velt-v0.4.1-arm64-plus.exe` |

- `SHA256SUMS.txt`：以上全部 16 个 exe 的 SHA-256 校验清单。

> **系统要求**：Windows 10 (1809+) 或 Windows 11，支持 x64 与 ARM64，无需 WebView2、.NET 或其他运行库。

Velt+ 版本可直接下载上面的 `-plus` 文件；也可从源码以 `--features plus` 或 `scripts/build-themes.ps1 -All` 构建；旗舰版可执行文件内置 VeltService，单文件即可使用全部能力。
### 命令行参数

| 参数 | 行为 |
| :--- | :--- |
| `--minimized` | 静默启动至系统托盘 |
| `--tab <0-8>` | 启动后直接打开指定页面索引：`0` 进程、`1` 性能、`2` 启动应用、`3` 用户、`4` 服务、`5` 占用与端口、`6` 内存清理、`7` 设置、`8` 内核（仅 Velt+） |
| `--no-elevate` | 本次启动跳过默认管理员提权提示 |
| `--recover-taskmgr` | 移除 IFEO 默认任务管理器替换（必须单独使用） |
| `--set-ifeo on\|off` | 由安装器/命令行启用或关闭 IFEO 替换（必须单独使用） |
| `--help` | 显示命令行帮助对话框 |
| `--service-install [--start]` | 仅 Velt+：安装/更新内嵌 VeltService 服务注册，并可立即启动（需管理员） |
| `--service-uninstall` | 仅 Velt+：停止并卸载内嵌 VeltService 服务注册 |
| `--service-status` | 仅 Velt+：查询 VeltService 服务状态 |
| `--service-console` | 仅 Velt+：前台调试运行内嵌命名管道服务 |
| `--service` | SCM 内部入口（`"velt.exe" --service`），无需手动调用 |

## 常用快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Ctrl+K` | 打开指令面板 |
| `Ctrl+F` | 聚焦搜索/过滤框 |
| `Ctrl+1` – `Ctrl+7` | 快速切换标签页（Velt+ 的 `Ctrl+8` 打开内核页） |
| 无输入焦点时直接输入字母 | 在进程页定位下一个以该前缀开头的进程（输入 `ko` 定位 `ko` 开头进程） |
| `Ctrl+,` | 打开设置 |
| 按住 `Ctrl` | 临时冻结进程列表排序，方便精准点击 |
| `F5` | 立即强制刷新采样 |
| `Delete` | 结束选中进程（带安全确认） |
| `Esc` | 关闭当前浮层/抽屉/过滤；可选关闭窗口（`esc_closes_window`，默认开启） |

## 从源码构建

需要在 Windows 环境中安装 Rust 工具链（Edition 2024）与 MSVC 构建工具。

```powershell
git clone https://github.com/XingLingQAQ/Velt.git
cd Velt

# 默认单主题版本（Velt Paper）
cargo build --release --bin velt

# 其余单主题版本（仅编入当前主题）
cargo check --bin velt --no-default-features --features theme-fluent
cargo check --bin velt --no-default-features --features theme-neutral

# Velt+（三套主题 + 主题切换器 + 全部 Plus 能力 + 内嵌 VeltService）
cargo build --release --bin velt --features plus

# 一键构建全部版本到独立输出目录
./scripts/build-themes.ps1 -All
# -> dist/velt-paper/velt.exe、dist/velt-fluent/velt.exe、
#    dist/velt-neutral/velt.exe、dist/velt-plus/velt.exe
```

构建脚本参数：`-Theme paper|fluent|neutral`、`-All`、`-Plus`、`-Check`、`-Debug`。每个版本使用独立 target 目录，避免 Cargo feature 合并把其他主题或 Plus 能力带入单主题产物。

运行测试：

```powershell
cargo test -p velt-core -- --test-threads=4
cargo test -p velt-state -- --test-threads=4
cargo test -p velt-win32 --lib -- --test-threads=1
cargo test -p velt-ui --lib --features plus -- --test-threads=4
cargo test -p velt-app -- --test-threads=4
cargo test -p velt-app --features plus -- --test-threads=4
```

## 项目架构

Velt 采用六 Crate Cargo 工作区结构，隔离底层采样、状态投影、Direct2D 渲染、应用外壳与安装程序：

```text
crates/
├── velt-core   # NT/Win32 采样、配置、i18n、更新器，plus/（ETW、内核审计、传感器、IPC、离开告警、内存清单、进程电源）
├── velt-state  # 快照状态仓、进程分组/树形投影、历史记录、搜索通配符与异常检测引擎
├── velt-win32  # 无边框窗口、DPI、托盘、任务栏停靠/UIA、多显示器任务栏查询、全局热键
├── velt-ui     # Direct2D/DirectWrite 渲染器、themes/{velt_paper,fluent,neutral}、页面、浮窗与任务栏组件
├── velt-app    # 应用主循环、后台工作线程、命令行与引导、内嵌 VeltService（src/service.rs）
└── velt-setup  # 原生 Fluent 安装/卸载程序（LZMS 压缩负载与 IFEO 生命周期）
```

热帧渲染通过 `ThemeStyle` / `ThemeTokens` 静态分派，避免每帧堆分配；Plus 界面全部位于 `#[cfg(feature = "plus")]` 门控下，`velt-ui/src/plus/` 不依赖仅特定主题编译的模块。

详细架构、主题系统、Feature Matrix 与内嵌服务说明见 [docs/architecture.md](docs/architecture.md)。

## 文档与社区

- [架构文档](docs/architecture.md) — Crate 地图、主题系统、Feature Matrix、内嵌 VeltService 与验证命令
- [使用指南](docs/user-guide.md) — 功能详解、主题、Velt+、规则、快捷键与服务管理
- [Issue 排查记录](docs/issue-audit.md) — 最新 GitHub Issue 核对结果、根因、修复与测试证据
- [性能基准报告](docs/showcase/BENCHMARK.md) — 完整测试方法与原始数据
- [Bug 审查报告](docs/bug-audit.md) / [代码质量审计报告](docs/code-quality-audit.md) — 历史审计快照
- [贡献指南](CONTRIBUTING.md) — 开发环境配置与 PR 规范
- 社区交流：[LINUX DO](https://linux.do)

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。