<div align="center">

[English](README.md) | **简体中文**

<br>

<img src="assets/velt-icon.svg" alt="Velt 图标" width="76" height="76">

# Velt

**基于 Rust 与 Direct2D 构建的轻量级 Windows 原生任务管理器，体积仅约 1 MB。**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Velt?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20Direct2D-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[下载 v0.3.4](https://github.com/XingLingQAQ/Velt/releases/latest) · [界面预览](#界面预览) · [性能基准](#性能基准) · [使用指南](docs/user-guide.md) · [从源码构建](#从源码构建)

</div>

<p align="center">
  <img src="docs/showcase/zh-CN/01-processes-light.png" alt="Velt 进程视图 (v0.3.2)" width="100%">
</p>

## 简介

Velt 是一款零外部运行时依赖的 Windows 原生任务管理器，使用纯 Rust 编写并直接通过 Direct2D 与 DirectWrite 渲染。冷启动约 147 ms，单文件便携版体积仅约 1 MB（同时提供原生安装程序），集进程管理、多显卡与性能监控、内存清理、文件占用与端口排查，以及可定制桌面浮窗与任务栏状态栏于一体。

## 核心特性

- **中英双语界面**：首次启动自动跟随 Windows 系统语言，支持在应用内即时切换简体中文与 English，覆盖全部页面、菜单与提示文案。
- **进程管理与深度洞察**：支持 **普通模式**（按应用聚合 CPU / GPU / 内存）与 **专业模式**（平铺或进程树）自由切换；内置 WebView2 宿主归属识别、运行时语义标签（Node.js、Python、Java、WSL、Chromium）、效率模式（Eco Mode）、CPU 相关性与优先级调整、结束进程树、等待链死锁分析，以及内联线程 / 句柄与端口 / 模块检查器。
- **性能与多 GPU / 核显监控**：提供 60 秒实时曲线，涵盖 CPU（总体利用率与每逻辑处理器矩阵）、内存组成、物理磁盘（含 NVMe / ATA SMART 健康检测）、分网卡实时吞吐、多独立显卡与核显引擎（3D、Copy、视频编解码、显存、温度、功耗）、NPU，以及 24 小时至 30 天历史趋势与热力图。
- **可定制桌面浮窗与任务栏状态栏**：提供 4 种桌面浮窗形态（紧凑胶囊、扩展卡片、微缩条、环形仪）及任务栏无缝嵌合模式；支持 **拖拽排序与显隐编辑器** 自定义指标顺序（`CPU`、`MEM`、`NET`、`GPU`、`NPU`、`TEMP`），支持浮窗与任务栏同步的 **上传在上 / 下载在上** 双行网速排布，以及材质、密度与不透明度调节。
- **内存清理与进程看门狗**：直观展示物理内存、提交内存、系统文件缓存与内核池占用；支持一键手动、全局快捷键、高占用阈值与定时周期清理，覆盖 6 项细粒度 Windows 清理目标；支持自定义 CPU / 内存看门狗规则与异常告警。
- **文件占用与监听端口排查**：基于 Windows Restart Manager 快速定位锁定文件或目录的进程；支持按端口号、协议（TCP / UDP）与状态实时过滤本机监听端点、按应用分组、一键刷新 DNS 或导出 CSV。
- **系统集成与安全更新**：支持通过 IFEO 设为默认任务管理器（接管 `Ctrl+Shift+Esc` 与任务栏右键菜单）、通过计划任务实现管理员免 UAC 开机自启、首次启动 3 步初始化引导，以及 **SHA-256 校验的一键应用内更新**（支持 `启动时检查`、`自动更新`、`仅手动检查`）。

## 界面预览

### 性能与多 GPU 监控
实时 CPU 利用率与内核态曲线、逻辑处理器矩阵切换，以及独立显卡与核显多引擎监控。

<p align="center">
  <img src="docs/showcase/zh-CN/02-performance-light.png" alt="Velt 性能视图 (v0.3.2)" width="100%">
</p>

### 内存清理
实时物理/提交内存分布、系统缓存与内核池状态、安全/强力预设以及阈值与定时自动清理。

<p align="center">
  <img src="docs/showcase/zh-CN/03-memory-cleaner-light.png" alt="Velt 内存清理 (v0.3.2)" width="100%">
</p>

### 文件占用与端口排查
按端口、协议或状态实时筛选 TCP / UDP 监听端点，直接查看详情或结束占用进程，并可切换至文件锁定排查。

<p align="center">
  <img src="docs/showcase/zh-CN/04-hunter-ports-light.png" alt="Velt 占用与端口视图 (v0.3.2)" width="100%">
</p>

### 桌面浮窗与拖拽指标排序
自定义表面材质、尺寸密度、背景不透明度、同步的网速上下行排布，并通过拖拽手柄自由调整指标顺序与显隐。

<p align="center">
  <img src="docs/showcase/zh-CN/05-settings-widgets-light.png" alt="Velt 浮窗设置与拖拽指标编辑器 (v0.3.2)" width="100%">
</p>

### 深色模式、IFEO 与更新中心
默认运行权限、管理员免 UAC 自启、IFEO 默认任务管理器接管、JSON 配置导入导出与 SHA-256 校验更新中心。

<p align="center">
  <img src="docs/showcase/zh-CN/06-settings-system-dark.png" alt="Velt 深色模式系统设置与更新中心 (v0.3.2)" width="100%">
</p>

### 桌面浮窗胶囊（浅色 & 深色）
高 DPI 锐利渲染的紧凑悬浮胶囊，实时展示 CPU、内存、双行网速、GPU 负载与一键内存清理入口。

<p align="center">
  <img src="docs/showcase/zh-CN/07-floating-pill.png" alt="Velt 浅色与深色悬浮胶囊 (v0.3.2)" width="460">
</p>

## 性能基准

测试环境：Windows Server 2025（Intel Xeon Gold 6148 16C / 15.62 GB RAM）。完整测试方法与原始数据见 [docs/showcase/BENCHMARK.md](docs/showcase/BENCHMARK.md)。

| 指标 | Velt | Windows 任务管理器 |
| :--- | :---: | :---: |
| 可执行文件体积（零外部依赖） | **约 1.0 MB**（x64 1.00 MB / ARM64 883 KB） | 5.30 MB |
| 冷启动耗时（3 次中位数） | **146.8 ms** | 1,935.9 ms |
| 窗口打开稳态私有内存 / 工作集 | **28.25 MB / 61.50 MB** | 53.70 MB / 128.29 MB |
| 最小化至托盘 5 秒后总工作集 | **7.85 MB** | 144.69 MB |
| 10 秒空闲 CPU 平均占用 | **1.36%** | 5.14% |

## 下载与安装

前往 [GitHub Releases](https://github.com/XingLingQAQ/Velt/releases/latest) 获取最新 **`v0.3.4`** 版本：

| 安装包 / 便携版 | 架构 | 说明 |
| :--- | :---: | :--- |
| `velt-v0.3.4-x64-setup.exe` | Windows x64 | 原生安装程序，支持开始菜单快捷方式、可选 IFEO 与自启配置 |
| `velt-v0.3.4-arm64-setup.exe` | Windows ARM64 | 适用于 ARM64 Windows 设备的原生安装程序 |
| `velt-v0.3.4-x64.exe` | Windows x64 | 单文件便携版，双击即用，无需安装 |
| `velt-v0.3.4-arm64.exe` | Windows ARM64 | 单文件 ARM64 便携版 |
| `SHA256SUMS.txt` | 全部 | 官方发布文件 SHA-256 校验清单 |

> **系统要求**：Windows 10 (1809+) 或 Windows 11，支持 x64 与 ARM64，无需 WebView2、.NET 或其他运行库。

### 命令行参数

| 参数 | 行为 |
| :--- | :--- |
| `--minimized` / `--tray` | 静默启动至系统托盘 |
| `--tab <name>` | 启动后直接打开指定页面（`processes`、`performance`、`startup`、`users`、`services`、`hunter`、`memory`、`settings`） |

## 常用快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Ctrl+K` / `Ctrl+F` | 聚焦搜索框 / 打开指令面板 |
| `Ctrl+1` – `Ctrl+7` | 快速切换监控与工具标签页 |
| `Ctrl+,` | 打开设置 |
| 按住 `Ctrl` | 临时冻结进程列表排序，方便精准点击 |
| `F5` | 立即强制刷新采样 |
| `Delete` | 结束选中进程（带安全确认） |
| `Esc` | 关闭当前浮层、清空搜索过滤或收起详情抽屉 |

## 从源码构建

需要在 Windows 环境中安装 Rust 工具链（Edition 2024）与 MSVC 构建工具。

```powershell
git clone https://github.com/XingLingQAQ/Velt.git
cd Velt

# 编译 Release 版本
cargo build --release -p velt-app

# 运行完整工作区测试套件
cargo test --workspace -- --test-threads=1
```

## 项目架构

Velt 采用六 Crate Cargo 工作区结构，清晰隔离底层 Win32 采样、状态投影、Direct2D 渲染与安装程序逻辑：

```text
crates/
├── velt-core   # NT/Win32 采样（CPU、ETW、GPU/NPU、SMART、端口、文件锁）、i18n、配置与更新器
├── velt-state  # 无锁快照状态、进程分组/树形投影、历史记录与异常检测引擎
├── velt-win32  # Win32 窗口、DPI 缩放、托盘图标、任务栏嵌合（UIA）与全局快捷键
├── velt-ui     # 纯 Direct2D + DirectWrite 渲染器、排版引擎、各功能页与浮窗组件
├── velt-app    # 应用主循环、后台工作线程调度、命令行参数与初始化引导
└── velt-setup  # 原生 Fluent 风格安装/卸载程序（LZMS 压缩负载与 IFEO 生命周期管理）
```

## 文档与社区

- [使用指南](docs/user-guide.md) — 功能详解、看门狗规则与快捷键说明
- [性能基准报告](docs/showcase/BENCHMARK.md) — 完整测试方法与原始数据
- [贡献指南](CONTRIBUTING.md) — 开发环境配置与 PR 规范
- 社区交流：[LINUX DO](https://linux.do)

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
