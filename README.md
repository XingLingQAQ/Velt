<div align="center">

**English** | [简体中文](README.zh-CN.md)

<br>

<img src="assets/velt-icon.svg" alt="Velt icon" width="76" height="76">

# Velt

**A fast, native Windows Task Manager built with Rust and Direct2D — with three 1:1 themes, desktop/taskbar telemetry widgets, and an optional Velt+ flagship edition.**

[![Release](https://img.shields.io/github/v/release/XingLingQAQ/Velt?style=flat-square&color=111827)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%26%20ARM64)-0078D4?style=flat-square)](https://github.com/XingLingQAQ/Velt/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024%20%2B%20Direct2D-DEA584?style=flat-square)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-16A34A?style=flat-square)](LICENSE)

[Download v0.4.2](https://github.com/XingLingQAQ/Velt/releases/latest) · [Screenshots](#screenshots) · [Editions & Themes](#editions--themes) · [Velt+](#velt-capabilities) · [User Guide](docs/user-guide.md) · [Build from Source](#build-from-source)

</div>

<p align="center">
  <img src="docs/showcase/en/01-processes-light.png" alt="Velt Processes View (v0.4.0)" width="100%">
</p>

## Overview

Velt is a lightweight, zero-dependency Windows Task Manager replacement written in pure Rust and rendered directly with Direct2D and DirectWrite. It combines real-time process, GPU, memory, disk, and network diagnostics with customizable desktop and taskbar telemetry widgets. The UI is implemented as one shared core with three independent theme directories — **Velt Paper**, **WinUI 3 / Fluent**, and **Neutral** — selected at compile time or, in **Velt+**, switched live at runtime.

## Key Features

- **Bilingual UI (English & Simplified Chinese)**: Follows your Windows display language automatically on first launch, with instant in-app switching across all views, menus, and tooltips.
- **Three Pixel-Accurate Themes**: Velt Paper (minimal white/dark with Cobalt Blue), WinUI 3 / Fluent (Mica-like layered surface, grouped left navigation, Fluent widgets), and Neutral (greyscale flat sheet, bordered cards, compact navigation). Every page, dialog, floating pill, and taskbar widget is themed for both light and dark modes.
- **Process Management & Deep Inspection**: Switch between **Simple** (grouped apps with aggregated CPU/GPU/memory) and **Pro** (flat or hierarchical process tree) views. Includes WebView2 host-app attribution, semantic runtime tags, Efficiency (Eco) Mode, CPU affinity & priority controls, process-tree termination, wait-chain deadlock analysis, and Threads / Handles & Ports / Modules inspectors. Type directly in the process list to locate a process by image-name prefix, and use `*` / `?` wildcards in search.
- **Performance & Multi-GPU / iGPU Monitoring**: 60-second graphs for CPU (overall and per-logical-processor grid), Memory composition, Physical Disks (with NVMe/ATA SMART health), per-adapter Network throughput, Multi-GPU & iGPU engines, NPU, plus 24-hour to 30-day resource history and heatmaps.
- **Customizable Floating Pill & Taskbar Readout**: Four floating overlay styles (Compact, Card, Micro, Ring) or a docked Windows taskbar readout with Compact Single, Dual Row, and Split Dual layouts, font scaling, left/center/right alignment, and multi-monitor taskbar selection. Supports drag-to-reorder metrics, synced Upload/Download ordering, theme-aware rendering and switching animations, and automatic avoidance of custom taskbar toolbars.
- **Memory Cleaner & Process Watchdog**: Inspect physical, committed, file cache, and kernel pool memory. Reclaim memory manually, via hotkey, threshold, or schedule across six cleanup targets; create watchdog rules and anomaly alerts for CPU spikes, memory leaks, or handle growth.
- **File Locks & Listening Ports**: Identify processes locking files or folders via Windows Restart Manager, filter TCP/UDP listening ports (`:8080`, `TCP`, `UDP`), group listeners by app, flush DNS, and export CSV.
- **System Integration & Verified Updates**: Optional IFEO Task Manager replacement (`Ctrl+Shift+Esc` and taskbar context menu), zero-UAC elevated autostart via Task Scheduler, `Esc` window-close support, cold-start onboarding, and SHA-256 verified in-app updates.

## Editions & Themes

Velt uses Cargo features to compile only what an edition needs:

| Edition / Theme | Feature | Contents |
| :--- | :--- | :--- |
| **Velt Paper** | `theme-paper` (default) | Single theme: minimal light/dark + Cobalt Blue `--peak`; top navigation bar |
| **Velt Fluent** | `theme-fluent` | Single theme: WinUI 3 / Fluent 2, left navigation with collapse, 32px title tools, themed widgets |
| **Velt Neutral** | `theme-neutral` | Single theme: Neutral greyscale, flat sheet, bordered cards, collapsible left navigation |
| **Velt+** | `plus` | All three themes + runtime theme switcher with switch curtain animation + all Plus capabilities |

- Single-theme builds contain **only** their theme code and hide the theme switcher automatically.
- Fluent and Neutral support collapsing the left navigation to icon-only mode; the expanded/compact choice is persisted (`sidebar_state`) across launches.
- Theme, sidebar state, taskbar monitor, widget layouts, and all other preferences are stored in `settings.json` under `%APPDATA%\Velt\`.

### Velt+ Capabilities

Velt+ is a flagship edition, not a single extra tab. Enabling `plus` unlocks:

- **Theme Switcher**: Live switching between Velt Paper, Fluent, and Neutral with a synchronized theme-switch curtain, floating-pill/taskbar transition animation, light/dark/system mode, and Backdrop/Mica-linked window materials.
- **Kernel Tab (`kernel`)**: Dedicated 8th navigation tab with themed sub-tabs:
  - **Live ETW Diagnostics** with one-click start/stop and 30s watchdog, switching between DPC/ISR latency, process I/O & page faults, and process lifecycle views;
  - **Driver & Kernel Pool Audit**: loaded kernel drivers (all / unsigned / third-party / Microsoft filters), Pool Tag delta comparison, and Big Pool allocations.
- **Deep Process Controls**: `PPL` / `WinTcb` protected-process badges, per-handle **Force Close** with confirmation (via the embedded service), Token Privilege toggling, launch identity selection (Current User / Administrator / SYSTEM / TrustedInstaller), and a **Notify me when finished…** shortcut that jumps to away-alert rule configuration.
- **Native Hardware Sensors**: CPU temperature/power/fan/voltage and GPU vendor sensors (NVML / ADL2 / IGCL), wired into Performance details and widget readouts. Optional **PawnIO** driver install with SHA-256 verification.
- **Embedded VeltService**: Privileged diagnostics and actions run through `VeltService`, which is now built directly into `velt.exe` — there is **no separate `velt-service.exe`** to ship or depend on. Install/start/uninstall from Settings, with live privileged/read-only Named Pipe status. On Velt+ startup the app automatically detects and updates an installed service from an older build (one UAC confirmation when elevation is needed).
- **Deep Memory List Controls**: Standby, Low-Priority Standby, Modified Page List, and Combine Pages switches integrated with the 448-cell memory scan animation and cleanup logs.
- **Away Mode & Completion Alerts**: Idle detection, process-exit / low-load / high-temperature / high-memory rules, 8 Webhook presets with DPAPI-encrypted secrets and test delivery, plus post-trigger power actions (none / lock / sleep / hibernate / shutdown).
- **Velt+ Onboarding**: Adds a "Drivers & Privileged Service" step explaining PawnIO and VeltService with install buttons and an immediately available Skip button.

## Screenshots

### Three Themes

One shared core ships with three independently compilable themes; **Velt+** can switch between them live in Settings. From left to right: **Velt Paper**, **WinUI 3 / Fluent**, and **Neutral**:

| Velt Paper | WinUI 3 / Fluent | Neutral |
| :---: | :---: | :---: |
| ![Velt Paper Processes View (v0.4.0)](docs/showcase/en/themes/paper-processes-light.png) | ![WinUI 3 / Fluent Processes View (v0.4.0)](docs/showcase/en/themes/fluent-processes-light.png) | ![Neutral Processes View (v0.4.0)](docs/showcase/en/themes/neutral-processes-light.png) |

### Performance & Multi-GPU

Real-time CPU utilization with kernel-time overlay, per-logical-processor toggle, and dedicated + integrated GPU monitoring.

<p align="center">
  <img src="docs/showcase/en/02-performance-light.png" alt="Velt Performance View (v0.4.0)" width="100%">
</p>

### Memory Cleaner

Live physical/committed memory breakdown, kernel pools, Safe/Deep cleanup presets, and automatic threshold or periodic cleanup.

<p align="center">
  <img src="docs/showcase/en/03-memory-cleaner-light.png" alt="Velt Memory Cleaner (v0.4.0)" width="100%">
</p>

### File Locks & Listening Ports

Filter listening TCP/UDP endpoints by port, protocol, or state, inspect owning processes, or switch to File Locks to unlock busy files.

<p align="center">
  <img src="docs/showcase/en/04-hunter-ports-light.png" alt="Velt Locks and Ports (v0.4.0)" width="100%">
</p>

### Widget Customization & Drag-to-Reorder Metric Editor

Configure surface material, density, opacity, synced Upload/Download network speed order, and drag-to-reorder metrics for both the Floating Overlay and Taskbar Widget.

<p align="center">
  <img src="docs/showcase/en/05-settings-widgets-light.png" alt="Velt Floating Overlay and Drag-to-Reorder Metric Editor (v0.4.0)" width="100%">
</p>

### Dark Mode & System Settings

Default run privileges, zero-UAC elevated autostart, IFEO Task Manager replacement, settings backup, and Velt+ driver / embedded VeltService management.

<p align="center">
  <img src="docs/showcase/en/06-settings-system-dark.png" alt="Velt Dark Mode System Settings (v0.4.0)" width="100%">
</p>

### Velt+ Kernel Tab

Velt+ exclusive kernel diagnostics page: one-line verdict with Recollect / Export / Start or Pause tracing, a 60-second DPC latency timeline with a 500 μs threshold line, driver / process peak rankings, live ETW events, driver audit, and kernel memory analysis.

<p align="center">
  <img src="docs/showcase/en/08-kernel-plus-light.png" alt="Velt+ Kernel Tab (v0.4.0)" width="100%">
</p>

### Floating Overlay (Light & Dark)

Four high-DPI floating styles (Compact, Card, Micro, Ring) with live CPU, memory, network, and GPU telemetry.

<p align="center">
  <img src="docs/showcase/en/07-floating-pill.png" alt="Velt Floating Overlay Styles in Light and Dark (v0.4.0)" width="520">
</p>
## Benchmarks

Measured on Windows Server 2025 (Intel Xeon Gold 6148 16C / 15.62 GB RAM) with the lightweight single-theme build. Full methodology and raw logs are available in [docs/showcase/BENCHMARK.md](docs/showcase/BENCHMARK.md).

| Metric | Velt | Windows Task Manager |
| :--- | :---: | :---: |
| Executable size (core single-theme build) | **~1.0 MB** (x64 1.00 MB / ARM64 883 KB) | 5.30 MB |
| Cold start time (median of 3 runs) | **146.8 ms** | 1,935.9 ms |
| Open-window steady private memory / working set | **28.25 MB / 61.50 MB** | 53.70 MB / 128.29 MB |
| Working set 5s after minimizing to tray | **7.85 MB** | 144.69 MB |
| 10s idle CPU average | **1.36%** | 5.14% |

## Download & Install

Grab the latest **`v0.4.2`** release from [GitHub Releases](https://github.com/XingLingQAQ/Velt/releases/latest). Every edition is available for **Windows x64 / ARM64** as an **installer (with uninstaller and Task Manager replacement wizard)** and as a **single-file portable executable**.

### Which edition should I pick?

| Need | Edition | Filename suffix |
| :--- | :--- | :--- |
| Live theme switching, Kernel tab, and every Velt+ capability | **Velt+** | `-plus` |
| Minimal white/dark + Cobalt Blue theme in the smallest binary | **Velt Paper** | `-paper` |
| WinUI 3 / Fluent 2 interface only | **Velt Fluent** | `-fluent` |
| Neutral greyscale interface only | **Velt Neutral** | `-neutral` |

Filename format: `velt-v0.4.2-{x64|arm64}-{paper|fluent|neutral|plus}.exe` (portable) or `velt-v0.4.2-{x64|arm64}-{paper|fluent|neutral|plus}-setup.exe` (installer).

### v0.4.2 Release Assets

| Edition | x64 Installer | x64 Portable | ARM64 Installer | ARM64 Portable |
| :--- | :--- | :--- | :--- | :--- |
| **Velt Paper** | `velt-v0.4.2-x64-paper-setup.exe` | `velt-v0.4.2-x64-paper.exe` | `velt-v0.4.2-arm64-paper-setup.exe` | `velt-v0.4.2-arm64-paper.exe` |
| **Velt Fluent** | `velt-v0.4.2-x64-fluent-setup.exe` | `velt-v0.4.2-x64-fluent.exe` | `velt-v0.4.2-arm64-fluent-setup.exe` | `velt-v0.4.2-arm64-fluent.exe` |
| **Velt Neutral** | `velt-v0.4.2-x64-neutral-setup.exe` | `velt-v0.4.2-x64-neutral.exe` | `velt-v0.4.2-arm64-neutral-setup.exe` | `velt-v0.4.2-arm64-neutral.exe` |
| **Velt+** | `velt-v0.4.2-x64-plus-setup.exe` | `velt-v0.4.2-x64-plus.exe` | `velt-v0.4.2-arm64-plus-setup.exe` | `velt-v0.4.2-arm64-plus.exe` |

- `SHA256SUMS.txt` — SHA-256 checksums for all 16 release executables above.

> **System Requirements**: Windows 10 (1809+) or Windows 11, x64 or ARM64. No WebView2, .NET, or external runtime required.

Velt+ can be downloaded directly as the `-plus` assets above; it can also be built from source with `--features plus` or `scripts/build-themes.ps1 -All`. The flagship executable is fully self-contained including the embedded VeltService.
### Command-Line Options

| Flag | Behavior |
| :--- | :--- |
| `--minimized` | Start silently in the system tray |
| `--tab <0-8>` | Open directly to a tab index: `0` Processes, `1` Performance, `2` Startup, `3` Users, `4` Services, `5` Hunters, `6` Memory Cleaner, `7` Settings, `8` Kernel (Velt+ only) |
| `--no-elevate` | Skip the startup elevation prompt for this launch |
| `--recover-taskmgr` | Remove the IFEO Task Manager replacement (must be used alone) |
| `--set-ifeo on\|off` | Enable/disable IFEO replacement from the installer/CLI (must be used alone) |
| `--help` | Show the CLI help dialog |
| `--service-install [--start]` | Velt+ only: install/update the embedded VeltService registration and optionally start it (requires Administrator) |
| `--service-uninstall` | Velt+ only: stop and remove the embedded VeltService registration |
| `--service-status` | Velt+ only: query VeltService SCM status |
| `--service-console` | Velt+ only: run the embedded Named Pipe servers in foreground for debugging |
| `--service` | Internal SCM entry point (`"velt.exe" --service`); not intended for manual launch |

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+K` | Open command palette |
| `Ctrl+F` | Focus search / filter field |
| `Ctrl+1` – `Ctrl+7` | Switch tabs (`Ctrl+8` opens the Velt+ Kernel tab) |
| Type letters (no input focused) | Locate the next process whose image name starts with the typed prefix on the Processes page |
| `Ctrl+,` | Open Settings |
| Hold `Ctrl` | Freeze process list sorting while inspecting rows |
| `F5` | Force immediate refresh |
| `Delete` | End selected process (with confirmation) |
| `Esc` | Close active overlay / drawer / filter; optionally close the window (`esc_closes_window`, enabled by default) |

## Build from Source

Requires the Rust toolchain (Edition 2024) on Windows with the MSVC build tools.

```powershell
git clone https://github.com/XingLingQAQ/Velt.git
cd Velt

# Default single-theme build (Velt Paper)
cargo build --release --bin velt

# Other single-theme builds (only that theme is compiled in)
cargo check --bin velt --no-default-features --features theme-fluent
cargo check --bin velt --no-default-features --features theme-neutral

# Velt+ (all three themes + theme switcher + all Plus capabilities + embedded service)
cargo build --release --bin velt --features plus

# Build every edition into its own dist folder
./scripts/build-themes.ps1 -All
# -> dist/velt-paper/velt.exe, dist/velt-fluent/velt.exe,
#    dist/velt-neutral/velt.exe, dist/velt-plus/velt.exe
```

Build script options: `-Theme paper|fluent|neutral`, `-All`, `-Plus`, `-Check`, `-Debug`. Each edition uses its own target directory so Cargo feature unification never leaks another theme into a single-theme build.

Run the tests:

```powershell
cargo test -p velt-core -- --test-threads=4
cargo test -p velt-state -- --test-threads=4
cargo test -p velt-win32 --lib -- --test-threads=1
cargo test -p velt-ui --lib --features plus -- --test-threads=4
cargo test -p velt-app -- --test-threads=4
cargo test -p velt-app --features plus -- --test-threads=4
```

## Architecture

Velt is organized as a six-crate Cargo workspace with strict separation between Win32 telemetry, state projection, Direct2D rendering, application shell, and installer packaging:

```text
crates/
├── velt-core   # NT/Win32 telemetry, settings, i18n, updater, plus/ (ETW, kernel audit, sensors, IPC, away alerts, memory lists, process power)
├── velt-state  # Snapshot state store, process grouping/tree projection, history, search/wildcards, anomaly engine
├── velt-win32  # Borderless window shell, DPI, tray, taskbar docking/UIA, multi-monitor taskbar helpers, hotkeys
├── velt-ui     # Direct2D/DirectWrite renderer, themes/{velt_paper,fluent,neutral}, pages, floating pill & widgets
├── velt-app    # App shell, event loop, workers, CLI & onboarding, embedded VeltService (src/service.rs)
└── velt-setup  # Native Fluent installer/uninstaller with LZMS payload & IFEO lifecycle
```

The rendering path is statically dispatched through `ThemeStyle` / `ThemeTokens` and keeps hot frames free of per-frame heap allocations. All feature-gated Plus UI lives under `#[cfg(feature = "plus")]`, with `velt-ui/src/plus/` independent of theme-only modules.

See [docs/architecture.md](docs/architecture.md) for the themes, feature matrix, embedded service, and architecture details.

## Documentation & Community

- [Architecture](docs/architecture.md) — crate map, theme system, feature matrix, embedded VeltService, and verification commands
- [User Guide](docs/user-guide.md) — detailed walkthrough of features, themes, Velt+, rules, shortcuts, and service management
- [Issue Audit](docs/issue-audit.md) — latest GitHub issue verification, root causes, fixes, and test evidence
- [Benchmark Report](docs/showcase/BENCHMARK.md) — measurement methodology and raw numbers
- [Bug Audit](docs/bug-audit.md) / [Code Quality Audit](docs/code-quality-audit.md) — historical audit reports
- [Contributing](CONTRIBUTING.md) — development setup and pull request guidelines
- Community discussion: [LINUX DO](https://linux.do)

## License

Released under the [MIT License](LICENSE).