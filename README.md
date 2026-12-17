<div align="center">

**English** | [简体中文](README.zh-CN.md)

<br>

<img src="assets/velt-icon.svg" alt="Velt icon" width="76" height="76">

# Velt

**A fast, ~1 MB native Windows Task Manager built with Rust and Direct2D.**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Velt?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20Direct2D-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[Download v0.3.4](https://github.com/XingLingQAQ/Velt/releases/latest) · [Screenshots](#screenshots) · [Benchmarks](#benchmarks) · [User Guide](docs/user-guide.md) · [Build from Source](#build-from-source)

</div>

<p align="center">
  <img src="docs/showcase/en/01-processes-light.png" alt="Velt Processes View (v0.3.2)" width="100%">
</p>

## Overview

Velt is a lightweight, zero-dependency Windows Task Manager replacement written in pure Rust and rendered directly with Direct2D and DirectWrite. It starts in ~147 ms, ships as a ~1 MB standalone executable (or native installer), and combines real-time process, GPU, memory, and network diagnostics with customizable desktop and taskbar telemetry widgets.

## Key Features

- **Bilingual UI (English & Simplified Chinese)**: Follows your Windows display language automatically on first launch, with instant in-app switching between English and Simplified Chinese across all views, menus, and tooltips.
- **Process Management & Deep Inspection**: Switch between **Simple** (grouped apps with aggregated CPU/GPU/memory) and **Pro** (flat or hierarchical process tree) views. Includes WebView2 host-app attribution, semantic runtime tags (Node.js, Python, Java, WSL, Chromium), Efficiency (Eco) Mode, CPU affinity & priority controls, process-tree termination, wait-chain deadlock analysis, and an inline Threads / Handles & Ports / Modules inspector.
- **Performance & Multi-GPU / iGPU Monitoring**: Real-time 60-second graphs for CPU (overall and per-logical-processor grid), Memory composition, Physical Disks (with NVMe/ATA SMART health), per-adapter Network throughput, Multi-GPU & iGPU engines (3D, Copy, Video Encode/Decode, VRAM, temperature, power), NPU, plus 24-hour to 30-day resource history and heatmaps.
- **Customizable Floating Pill & Taskbar Widget**: Keep live telemetry visible in four floating overlay styles (Compact, Card, Micro, Ring) or docked directly in the Windows taskbar. Reorder and toggle metrics (`CPU`, `MEM`, `NET`, `GPU`, `NPU`, `TEMP`) with the **drag-to-reorder metric editor**, choose **Upload Top / Download Top** dual-line network speed ordering synced across overlay and taskbar, and adjust surface material, density, and opacity.
- **Memory Cleaner & Process Watchdog**: Inspect physical, committed, file cache, and kernel pool memory at a glance. Reclaim memory manually, via hotkey, by threshold, or on a schedule across six granular Windows cleanup targets. Create custom watchdog rules and anomaly alerts for sustained CPU spikes, memory leaks, or handle growth.
- **File Locks & Listening Ports**: Identify processes locking any file or folder via Windows Restart Manager, search active TCP/UDP listening ports (`:8080`, `TCP`, `UDP`), group listeners by app, flush DNS, or export results to CSV.
- **System Integration & Verified Updates**: Optionally replace Windows Task Manager via IFEO (`Ctrl+Shift+Esc` and taskbar context menu), configure zero-UAC elevated autostart via Task Scheduler, walk through the 3-step Setup Guide on first run, and stay current with **SHA-256 verified one-click in-app updates** (`On Startup`, `Auto Update`, or `Manual Only`).

## Screenshots

### Performance & Multi-GPU
Real-time CPU utilization with kernel-time overlay, per-logical-processor toggle, and dedicated + integrated GPU monitoring.

<p align="center">
  <img src="docs/showcase/en/02-performance-light.png" alt="Velt Performance View (v0.3.2)" width="100%">
</p>

### Memory Cleaner
Live physical/committed memory breakdown, kernel pools, Safe/Deep cleanup presets, and automatic threshold or periodic cleanup.

<p align="center">
  <img src="docs/showcase/en/03-memory-cleaner-light.png" alt="Velt Memory Cleaner (v0.3.2)" width="100%">
</p>

### File Locks & Listening Ports
Filter listening TCP/UDP endpoints by port, protocol, or state, inspect owning processes, or switch to File Locks to unlock busy files.

<p align="center">
  <img src="docs/showcase/en/04-hunter-ports-light.png" alt="Velt Locks and Ports (v0.3.2)" width="100%">
</p>

### Widget Customization & Drag-to-Reorder Metric Editor
Configure surface material, density, opacity, synced Upload/Download network speed order, and drag-to-reorder metrics for both the Floating Overlay and Taskbar Widget.

<p align="center">
  <img src="docs/showcase/en/05-settings-widgets-light.png" alt="Velt Floating Overlay and Drag-to-Reorder Metric Editor (v0.3.2)" width="100%">
</p>

### Dark Mode, IFEO & Verified Update Center
System privileges, zero-UAC Task Scheduler autostart, IFEO default Task Manager toggle, JSON settings backup, and SHA-256 verified in-app updates.

<p align="center">
  <img src="docs/showcase/en/06-settings-system-dark.png" alt="Velt Dark Mode System Settings and Update Center (v0.3.2)" width="100%">
</p>

### Floating Pill (Light & Dark)
Crisp high-DPI desktop capsules with live CPU, memory, dual-line network speed, GPU load, and one-click memory cleanup.

<p align="center">
  <img src="docs/showcase/en/07-floating-pill.png" alt="Velt Floating Pill Light and Dark Capsules (v0.3.2)" width="460">
</p>

## Benchmarks

Measured on Windows Server 2025 (Intel Xeon Gold 6148 16C / 15.62 GB RAM). Full methodology and raw logs are available in [docs/showcase/BENCHMARK.md](docs/showcase/BENCHMARK.md).

| Metric | Velt | Windows Task Manager |
| :--- | :---: | :---: |
| Executable size (zero external dependencies) | **~1.0 MB** (x64 1.00 MB / ARM64 883 KB) | 5.30 MB |
| Cold start time (median of 3 runs) | **146.8 ms** | 1,935.9 ms |
| Open-window steady private memory / working set | **28.25 MB / 61.50 MB** | 53.70 MB / 128.29 MB |
| Working set 5s after minimizing to tray | **7.85 MB** | 144.69 MB |
| 10s idle CPU average | **1.36%** | 5.14% |

## Download & Install

Grab the latest **`v0.3.4`** release from [GitHub Releases](https://github.com/XingLingQAQ/Velt/releases/latest):

| Package | Architecture | Description |
| :--- | :---: | :--- |
| `velt-v0.3.4-x64-setup.exe` | Windows x64 | Native installer with Start Menu shortcut, optional IFEO & autostart |
| `velt-v0.3.4-arm64-setup.exe` | Windows ARM64 | Native installer for ARM64 Windows devices |
| `velt-v0.3.4-x64.exe` | Windows x64 | Single-file portable executable, zero installation required |
| `velt-v0.3.4-arm64.exe` | Windows ARM64 | Single-file portable executable for ARM64 |
| `SHA256SUMS.txt` | All | SHA-256 checksums for release verification |

> **System Requirements**: Windows 10 (1809+) or Windows 11, x64 or ARM64. No WebView2, .NET, or external runtime required.

### Command-Line Options

| Flag | Behavior |
| :--- | :--- |
| `--minimized` / `--tray` | Start silently in the system tray |
| `--tab <name>` | Open directly to a tab (`processes`, `performance`, `startup`, `users`, `services`, `hunter`, `memory`, `settings`) |

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+K` / `Ctrl+F` | Focus search bar / open command palette |
| `Ctrl+1` – `Ctrl+7` | Switch between monitoring and utility tabs |
| `Ctrl+,` | Open Settings |
| `Ctrl` (hold) | Freeze process list sorting while inspecting rows |
| `F5` | Force immediate refresh |
| `Delete` | End selected process (with confirmation) |
| `Esc` | Close active overlay, search filter, or drawer |

## Build from Source

Requires the Rust toolchain (Edition 2024) on Windows with the MSVC build tools.

```powershell
git clone https://github.com/XingLingQAQ/Velt.git
cd Velt

# Build release binary
cargo build --release -p velt-app

# Run the full workspace test suite
cargo test --workspace -- --test-threads=1
```

## Architecture

Velt is organized as a six-crate Cargo workspace with strict separation between Win32 telemetry, application state, Direct2D rendering, and installer packaging:

```text
crates/
├── velt-core   # NT/Win32 telemetry (CPU, ETW, GPU/NPU, SMART, ports, locks), i18n, settings, updater
├── velt-state  # Lock-free snapshot state, process grouping/tree projection, history & anomaly engine
├── velt-win32  # Win32 windowing, DPI scaling, tray icon, taskbar docking (UIA), global hotkeys
├── velt-ui     # Pure Direct2D + DirectWrite renderer, layout engine, tabs, floating pill & widgets
├── velt-app    # Application shell, event loop, worker orchestration, CLI & onboarding
└── velt-setup  # Native Fluent-styled installer/uninstaller with LZMS payload & IFEO lifecycle
```

## Documentation & Community

- [User Guide](docs/user-guide.md) — detailed walkthrough of features, rules, and shortcuts
- [Benchmark Report](docs/showcase/BENCHMARK.md) — measurement methodology and raw numbers
- [Contributing](CONTRIBUTING.md) — development setup and pull request guidelines
- Community discussion: [LINUX DO](https://linux.do)

## License

Released under the [MIT License](LICENSE).
