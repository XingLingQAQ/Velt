//! Offscreen Direct2D + WIC screenshot generator for visual verification of the
//! redesigned 6-section Settings page (`#[ignore]`d by default).
//!
//! Run manually with:
//! `cargo test -p velt-ui --lib render_settings_audit_screenshots -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_core::{
    GpuAdapterSample, PriorityClass, RuleAction, SystemSnapshot, SystemSummary, WatchdogRule,
};
use velt_state::AppState;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows_core::PCWSTR;

use crate::pill::PillStyle;
use crate::{ActiveTab, VeltUi};

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 860;
const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Paired with a successful CoInitializeEx call on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn build_realistic_state() -> AppState {
    let mut state = AppState::default();
    let cpu_series = [
        15.0, 17.0, 18.5, 21.0, 19.0, 16.5, 17.5, 20.0, 22.0, 18.0, 17.0, 19.5, 21.5, 19.0, 18.0,
        17.5, 19.0, 20.5, 18.5, 17.0,
    ];
    let total_mem: u64 = 32 * 1024 * 1024 * 1024;
    let used_mem: u64 = 15_215_000_000; // ~14.17 GiB / 44.3%
    for (idx, &cpu) in cpu_series.iter().enumerate() {
        let snap = SystemSnapshot {
            timestamp_ms: 1_765_000_000_000 + (idx as u64) * 1000,
            summary: SystemSummary {
                cpu_pending: false,
                cpu_source: velt_core::CpuSource::PdhUtility,
                gpu_pending: false,
                net_pending_luids: Vec::new(),
                total_cpu_percent: cpu,
                cpu_time_percent: Some(cpu),
                memory_used_bytes: used_mem - (19 - idx as u64) * 96 * 1024 * 1024,
                memory_total_bytes: total_mem,
                memory_committed_bytes: 18_400_000_000,
                memory_commit_limit_bytes: 36_800_000_000,
                memory_compressed_bytes: Some(1_120_000_000),
                memory_compression_status: velt_core::MemoryCompressionStatus::Measured(
                    1_120_000_000,
                ),
                disk_active_available: true,
                disk_throughput_available: true,
                disk_active_percent: 4.5,
                disk_max_active_percent: 4.5,
                disk_total_bytes_per_sec: 12_400_000,
                disks: Vec::new(),
                disk_catalog: None,
                net_rx_bytes_per_sec: 1_887_436, // ~1.8 MB/s
                net_tx_bytes_per_sec: 241_664,   // ~236 KB/s
                cpu_name: "示例处理器 · 16 核心".to_owned(),
                cpu_mhz: 4300,
                cpu_mhz_is_live: true,
                net_adapter_name: "示例以太网适配器".to_owned(),
                net_adapters: Vec::new(),
                active_net_adapter_luid: None,
                net_link_speed_bps: 2_500_000_000,
                process_net_access_denied: false,
                process_net_pending: false,
                process_count: 186,
                thread_count: 2940,
                handle_count: 118_420,
                logical_cpus: 32,
                per_core_cpu: vec![cpu; 32],
                gpu_name: "示例显卡 · 16 GB".to_owned(),
                gpu_vram_total_bytes: 16 * 1024 * 1024 * 1024,
                gpu_vram_used_bytes: 3_600_000_000,
                gpu_shared_vram_used_bytes: 420_000_000,
                gpu_utilization_percent: 14.0,
                gpus: vec![GpuAdapterSample {
                    luid: 1,
                    name: "示例显卡 · 16 GB".to_owned(),
                    vendor_id: 0x10DE,
                    utilization_percent: 14.0,
                    vram_used_bytes: 3_600_000_000,
                    vram_total_bytes: 16 * 1024 * 1024 * 1024,
                    shared_vram_used_bytes: 420_000_000,
                    engine_3d: 14.0,
                    engine_copy: 2.0,
                    engine_video_encode: 0.0,
                    engine_video_decode: 3.0,
                    temp_celsius: Some(51),
                    power_watts: Some(46.0),
                    ..Default::default()
                }],
                gpu_process_engines: Vec::new(),
                npus: Vec::new(),
                self_private_bytes: 28 * 1024 * 1024,
                uptime_secs: 18_540,
                telemetry_pending: false,
                network_status: velt_core::SampleStatus::Ready,
                port_status: velt_core::SampleStatus::Ready,
                pid_rates_pending: Vec::new(),
            },
            processes: Vec::new(),
            ports: Vec::new(),
        };
        state.apply_snapshot(Arc::new(snap));
    }
    state
}

fn build_sample_rules() -> Vec<WatchdogRule> {
    vec![
        WatchdogRule {
            id: 1,
            process_pattern: "chrome.exe".to_owned(),
            action: RuleAction::EcoQoS(true),
            enabled: true,
        },
        WatchdogRule {
            id: 2,
            process_pattern: "Code.exe".to_owned(),
            action: RuleAction::Priority(PriorityClass::AboveNormal),
            enabled: true,
        },
        WatchdogRule {
            id: 3,
            process_pattern: "rust-analyzer.exe".to_owned(),
            action: RuleAction::MemoryAlertMb(4096),
            enabled: true,
        },
    ]
}

fn render_frame_to_png(
    wic: &IWICImagingFactory,
    ui: &mut VeltUi,
    state: &AppState,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    // SAFETY: WIC factory and D2D factory are initialized on this STA thread and live for this call.
    let (wic_bmp, rt) = unsafe {
        let wic_bmp = wic.CreateBitmap(
            WIDTH,
            HEIGHT,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let rt = ui
            .painter
            .d2d_factory()
            .CreateWicBitmapRenderTarget(&wic_bmp, &props)?;
        (wic_bmp, rt)
    };

    ui.paint_offscreen(rt, WIDTH, HEIGHT, state)?;

    let mut wide_path: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: WIC stream, encoder, frame, and bitmap are created on this STA thread and committed in order.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(PCWSTR(wide_path.as_mut_ptr()), GENERIC_WRITE_ACCESS)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("WIC PNG encoder frame");
        frame.Initialize(None)?;
        frame.SetSize(WIDTH, HEIGHT)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(&wic_bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

fn output_dir() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir)
        .join("target")
        .join("settings_audit")
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC visual audit screenshot generator"]
fn render_settings_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());

    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = output_dir();
    std::fs::create_dir_all(&out_dir)?;

    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.active_tab = ActiveTab::Settings;
    ui.tab_fade = 1.0;
    ui.floating_pill_enabled = true;
    ui.rules = build_sample_rules();

    // 01: 外观与排版
    ui.settings_category = 0;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("01_appearance.png"))?;

    // 02-05: 桌面浮窗 (4 styles at top)
    ui.settings_category = 1;
    for (style, filename) in [
        (PillStyle::Compact, "02_float_capsule.png"),
        (PillStyle::Card, "03_float_panel.png"),
        (PillStyle::Micro, "04_float_bar.png"),
        (PillStyle::Ring, "05_float_ring.png"),
    ] {
        ui.floating_pill_style = style as u8;
        ui.list_scroll.reset();
        render_frame_to_png(&wic, &mut ui, &state, &out_dir.join(filename))?;
    }

    // 06: 桌面浮窗 (scrolled down to bottom: 4 cards + surface + metrics + interactions)
    ui.floating_pill_style = PillStyle::Ring as u8;
    let max_scroll = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = max_scroll;
    ui.list_scroll.target = max_scroll;
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("06_float_bottom.png"))?;

    // 07: 状态栏与托盘
    ui.settings_category = 2;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("07_taskbar_tray.png"))?;

    // 08: 监控与自动化 (top)
    ui.settings_category = 3;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("08_monitor_top.png"))?;

    // 09: 监控与自动化 (bottom with Watchdog rules)
    let monitor_max = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = monitor_max;
    ui.list_scroll.target = monitor_max;
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("09_monitor_bottom.png"),
    )?;

    // 10: 快捷键与交互
    ui.settings_category = 4;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("10_hotkeys.png"))?;

    // 11: 系统与配置
    ui.settings_category = 5;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("11_system.png"))?;

    println!("Rendered 11 screenshots to {}", out_dir.display());
    Ok(())
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC round3 audit screenshot generator"]
fn render_round3_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());

    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = output_dir().with_file_name("audit_round3");
    std::fs::create_dir_all(&out_dir)?;

    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.floating_pill_enabled = true;
    ui.rules = build_sample_rules();

    // Compute a Unix timestamp whose local HH:MM:SS is exactly 01:50:42
    let target_hms: i64 = 3600 + 50 * 60 + 42;
    let base_day: i64 = 1_765_497_600; // 2026-12-12 00:00:00 UTC
    let offset = velt_core::local_utc_offset_secs(base_day as u64);
    let last_check_ts = (base_day + target_hms - offset) as u64;

    ui.last_update_check = Some(last_check_ts);
    ui.update_status = crate::UpdateStatus::Available {
        latest_tag: "v0.2.9".to_owned(),
        html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v0.2.9".to_owned(),
        download_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/velt-v0.2.9-x64.exe"
                .to_owned(),
        ),
        sha256sums_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/SHA256SUMS.txt"
                .to_owned(),
        ),
        summary: "优化版本与更新中心及启动自动检测 · 还原轻盈空心侧边栏图标与任务栏胶囊样式"
            .to_owned(),
        asset_size_bytes: Some(5_033_164), // 4.8 MB
        published_at: Some("2026-12-12T01:40:00Z".to_owned()),
        prerelease: Some(false),
        skipped: false,
    };

    // 01: 设置页 系统与配置 (scrolled to bottom so 版本与更新中心 card is in full view)
    ui.active_tab = ActiveTab::Settings;
    ui.settings_category = 5;
    ui.update_popup_visible = false;
    ui.list_scroll.reset();
    // First frame computes scroll bounds, then scroll to bottom
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("01_update_center_available.png"),
    )?;
    let max_scroll = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = max_scroll;
    ui.list_scroll.target = max_scroll;
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("01_update_center_available.png"),
    )?;

    // 02: 主窗口右下角展示「发现 Velt 新版本」弹窗
    ui.active_tab = ActiveTab::Performance;
    ui.update_popup_visible = true;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("02_update_popup.png"))?;

    // 03: 完整展示左侧侧边栏（核验「服务」原样与「占用与端口」「内存清理」「设置」空心细线条）
    ui.active_tab = ActiveTab::Performance;
    ui.update_popup_visible = false;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("03_sidebar_icons.png"))?;

    println!(
        "Rendered 3 round3 audit screenshots to {}",
        out_dir.display()
    );
    Ok(())
}

fn save_wic_bitmap_png(
    wic: &IWICImagingFactory,
    wic_bmp: &windows::Win32::Graphics::Imaging::IWICBitmap,
    width_px: u32,
    height_px: u32,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut wide_path: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: WIC stream, encoder, frame, and bitmap are created on this STA thread and committed in order.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(PCWSTR(wide_path.as_mut_ptr()), GENERIC_WRITE_ACCESS)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("WIC PNG encoder frame");
        frame.Initialize(None)?;
        frame.SetSize(width_px, height_px)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(wic_bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

fn render_taskbar_sheet_png(
    wic: &IWICImagingFactory,
    dark: bool,
    theme: crate::theme::Theme,
    configs: &[crate::pill::TaskbarDisplayConfig],
    metrics: crate::pill::PillMetrics,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::painter::{Painter, Rect};
    use crate::pill::{draw_taskbar_capsule_widget, taskbar_dimensions};
    use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

    let dpi: u32 = 192; // 2x HiDPI for crisp pixel-level inspection
    let scale = dpi as f32 / 96.0;
    let pad_x = 24.0_f32;
    let pad_y = 18.0_f32;
    let row_gap = 14.0_f32;

    let mut max_w = 0.0_f32;
    let mut total_h = pad_y * 2.0;
    for (idx, cfg) in configs.iter().enumerate() {
        let (w, h) = taskbar_dimensions(cfg, metrics.gpu_pct.is_some(), metrics.disk_pct.is_some());
        max_w = max_w.max(w);
        total_h += h;
        if idx > 0 {
            total_h += row_gap;
        }
    }
    let dip_w = (max_w + pad_x * 2.0).ceil();
    let dip_h = total_h.ceil();
    let px_w = (dip_w * scale).round() as u32;
    let px_h = (dip_h * scale).round() as u32;

    let mut painter = Painter::new(dpi, 100)?;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi as f32,
        dpiY: dpi as f32,
        ..Default::default()
    };
    // SAFETY: WIC factory and D2D factory are initialized on this STA thread.
    let (wic_bmp, rt) = unsafe {
        let wic_bmp = wic.CreateBitmap(
            px_w,
            px_h,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let rt = painter
            .d2d_factory()
            .CreateWicBitmapRenderTarget(&wic_bmp, &props)?;
        (wic_bmp, rt)
    };

    let bg = if dark {
        D2D1_COLOR_F {
            r: 0.11,
            g: 0.11,
            b: 0.12,
            a: 1.0,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.945,
            g: 0.953,
            b: 0.965,
            a: 1.0,
        }
    };
    painter.begin_offscreen(rt, px_w, px_h, bg)?;
    let mut text_buf = String::with_capacity(96);
    let mut y = pad_y;
    for cfg in configs {
        let (w, h) = taskbar_dimensions(cfg, metrics.gpu_pct.is_some(), metrics.disk_pct.is_some());
        draw_taskbar_capsule_widget(
            &painter,
            &theme,
            Rect::new(pad_x, y, w, h),
            cfg,
            metrics,
            metrics.cpu_pct.unwrap_or_default(),
            metrics.mem_pct,
            &mut text_buf,
            false,
        );
        y += h + row_gap;
    }
    painter.end_offscreen()?;
    save_wic_bitmap_png(wic, &wic_bmp, px_w, px_h, path)
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC taskbar capsule & Lucide sidebar audit screenshots"]
fn render_taskbar_and_sidebar_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use crate::pill::{PillMetrics, TaskbarDisplayConfig};
    use crate::theme::Theme;
    use velt_core::{METRIC_ALL_MASK, MonitorMetrics, TaskbarLayoutMode};

    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());

    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = output_dir().with_file_name("audit_taskbar");
    std::fs::create_dir_all(&out_dir)?;

    let metrics = PillMetrics {
        cpu_pct: Some(8.0),
        mem_pct: 61.0,
        mem_used_bytes: 19_500_000_000,
        rx_bps: Some(1_887_436), // 1.8M
        tx_bps: Some(241_664),   // 236K
        gpu_pct: Some(14.0),
        npu_pct: None,
        disk_pct: Some(5.0),
        temp_celsius: Some(51),
        cpu_spark: [8.0; 16],
    };

    // 01: Light default (CPU + MEM + NET) across CompactSingle, DualRow, SplitDual at 2x DPI
    render_taskbar_sheet_png(
        &wic,
        false,
        Theme::light(),
        &[
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::DEFAULT_TASKBAR,
                layout_mode: TaskbarLayoutMode::CompactSingle,
                dark_taskbar: false,
                ..Default::default()
            },
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::DEFAULT_TASKBAR,
                layout_mode: TaskbarLayoutMode::DualRow,
                dark_taskbar: false,
                ..Default::default()
            },
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::DEFAULT_TASKBAR,
                layout_mode: TaskbarLayoutMode::SplitDual,
                dark_taskbar: false,
                ..Default::default()
            },
        ],
        metrics,
        &out_dir.join("01_taskbar_capsule_light.png"),
    )?;

    // 02: Light full metrics (CPU + MEM + NET + GPU + DISK + tray preview) at 2x DPI
    render_taskbar_sheet_png(
        &wic,
        false,
        Theme::light(),
        &[
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
                layout_mode: TaskbarLayoutMode::CompactSingle,
                show_tray_preview: true,
                dark_taskbar: false,
                ..Default::default()
            },
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
                layout_mode: TaskbarLayoutMode::SplitDual,
                show_tray_preview: true,
                dark_taskbar: false,
                ..Default::default()
            },
        ],
        metrics,
        &out_dir.join("02_taskbar_capsule_full.png"),
    )?;

    // 03: Dark theme (default + full metrics) at 2x DPI
    render_taskbar_sheet_png(
        &wic,
        true,
        Theme::dark(),
        &[
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::DEFAULT_TASKBAR,
                layout_mode: TaskbarLayoutMode::CompactSingle,
                dark_taskbar: true,
                ..Default::default()
            },
            TaskbarDisplayConfig {
                metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
                layout_mode: TaskbarLayoutMode::CompactSingle,
                show_tray_preview: true,
                dark_taskbar: true,
                ..Default::default()
            },
        ],
        metrics,
        &out_dir.join("03_taskbar_capsule_dark.png"),
    )?;

    // 04: High-res 2x closeup of left sidebar showing VeltLogo + all 8 Lucide 24x24 icons (incl. bottom Settings)
    {
        let dpi: u32 = 192;
        let px_w: u32 = 460; // 230 DIP at 2x
        let px_h: u32 = 1040; // 520 DIP at 2x (includes bottom Settings button)
        let state = build_realistic_state();
        let mut ui = VeltUi::new(dpi)?;
        ui.tab_fade = 1.0;
        ui.active_tab = ActiveTab::Performance;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            ..Default::default()
        };
        // SAFETY: WIC factory and D2D factory are initialized on this STA thread.
        let (wic_bmp, rt) = unsafe {
            let wic_bmp = wic.CreateBitmap(
                px_w,
                px_h,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let rt = ui
                .painter
                .d2d_factory()
                .CreateWicBitmapRenderTarget(&wic_bmp, &props)?;
            (wic_bmp, rt)
        };
        ui.paint_offscreen(rt, px_w / 2, px_h / 2, &state)?;
        save_wic_bitmap_png(
            &wic,
            &wic_bmp,
            px_w,
            px_h,
            &out_dir.join("04_sidebar_lucide.png"),
        )?;
    }

    println!(
        "Rendered 4 taskbar & sidebar audit screenshots to {}",
        out_dir.display()
    );
    Ok(())
}

#[test]
#[ignore = "manual offscreen processes anomaly 1-2-3 screenshot generator"]
fn render_processes_anomaly_123_screenshot() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: COM STA initialization paired with ComGuard drop.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());
    // SAFETY: Standard WIC imaging factory creation on an initialized STA thread.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = std::env::var_os("VELT_AUDIT_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\Project\pulse\target\audit_processes"));
    std::fs::create_dir_all(&out_dir)?;

    let mb: u64 = 1024 * 1024;
    let make_proc = |pid: u32,
                     name: &str,
                     desc: &str,
                     cat: velt_core::ProcessCategory,
                     grp: velt_core::ProcessGroup,
                     cpu: f32,
                     gpu: f32,
                     mem_mb: u64,
                     disk: u64,
                     net: u64,
                     threads: u32,
                     eco: bool,
                     suspended: bool| velt_core::ProcessSample {
        pid,
        ppid: 5104,
        name: name.into(),
        group: grp,
        cpu_percent: cpu,
        private_working_set: mem_mb * mb,
        working_set_size: mem_mb * mb,
        disk_bytes_per_sec: disk,
        net_bps: net,
        threads,
        handles: threads * 24,
        priority_base: 8,
        is_suspended: suspended,
        session_id: 1,
        commit_bytes: (mem_mb + 200) * mb,
        kernel_percent: cpu * 0.28,
        user_percent: cpu * 0.72,
        read_total_bytes: 418 * mb,
        write_total_bytes: 126 * mb,
        create_time: 133_800_000_000_000_000 + i64::from(pid),
        exe_path: Arc::from(format!("C:\\Apps\\{name}")),
        file_description: Arc::from(desc),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("XingLingQAQ"),
        arch: "x64".into(),
        integrity: "中".into(),
        is_efficiency_mode: eco,
        is_hung: false,
        has_visible_window: cat == velt_core::ProcessCategory::App,
        category: cat,
        gpu_percent: gpu,
        context_switches: 1200,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from("1.0.0"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };

    let mut state = build_realistic_state();
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state has summary")
        .summary
        .clone();

    // Feed 95 seconds of snapshots so rust-analyzer.exe and msedge.exe enter Active Memory anomaly.
    for t in 0..=95u64 {
        let ra_mem_mb = 1980 + t * 6;
        let edge_mem_mb = 1580 + t * 5;
        let mut ra = make_proc(
            18204,
            "rust-analyzer.exe",
            "Rust Language Server",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            4.9,
            0.0,
            ra_mem_mb,
            410 * 1024,
            0,
            24,
            false,
            false,
        );
        ra.commit_bytes = ra_mem_mb * mb;

        let mut edge = make_proc(
            9312,
            "msedge.exe",
            "Microsoft Edge",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            3.8,
            4.2,
            edge_mem_mb,
            614 * 1024,
            1126,
            62,
            false,
            false,
        );
        edge.commit_bytes = edge_mem_mb * mb;

        let procs = vec![
            make_proc(
                14820,
                "Code.exe",
                "Visual Studio Code",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                6.4,
                1.8,
                1423,
                1_258_291,
                125_952,
                48,
                false,
                false,
            ),
            ra,
            edge,
            make_proc(
                11208,
                "WeChat.exe",
                "WeChat",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.8,
                0.2,
                486,
                104_448,
                83_968,
                39,
                true,
                false,
            ),
            make_proc(
                20112,
                "velt.exe",
                "Velt Task Manager",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.4,
                0.6,
                24,
                0,
                0,
                9,
                false,
                false,
            ),
            make_proc(
                16440,
                "WindowsTerminal.exe",
                "Windows Terminal",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.3,
                0.4,
                112,
                0,
                0,
                16,
                false,
                false,
            ),
            make_proc(
                7824,
                "node.exe",
                "Node.js Runtime",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                1.2,
                0.0,
                318,
                314_368,
                251_904,
                14,
                false,
                false,
            ),
            make_proc(
                6210,
                "dockerd.exe",
                "Docker Engine",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                0.5,
                0.0,
                214,
                838_656,
                115_712,
                28,
                false,
                false,
            ),
            make_proc(
                4910,
                "SearchHost.exe",
                "Search Host",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                0.0,
                0.0,
                94,
                0,
                0,
                18,
                false,
                true,
            ),
            make_proc(
                1640,
                "dwm.exe",
                "Desktop Window Manager",
                velt_core::ProcessCategory::Windows,
                velt_core::ProcessGroup::System,
                1.1,
                3.8,
                142,
                0,
                0,
                21,
                false,
                false,
            ),
        ];

        state.apply_snapshot(Arc::new(SystemSnapshot {
            timestamp_ms: 1_765_000_020_000 + t * 1000,
            summary: base_summary.clone(),
            processes: procs,
            ports: Vec::new(),
        }));
    }

    let _ = state
        .process_watch
        .toggle_watch("C:\\Apps\\Code.exe", "Code.exe", None, 1_765_000_085);
    let _ = state.process_watch.toggle_watch(
        "C:\\Apps\\rust-analyzer.exe",
        "rust-analyzer.exe",
        None,
        1_765_000_085,
    );
    let _ = state
        .process_watch
        .toggle_watch("C:\\Apps\\velt.exe", "velt.exe", None, 1_765_000_085);
    state.mode = velt_state::ViewMode::Pro;
    state.select_process(14820);

    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.active_tab = ActiveTab::Processes;
    ui.drawer_open = false;
    ui.drawer_progress = 0.0;
    ui.dock_progress = 1.0;

    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("01_processes_anomaly_123.png"),
    )?;
    println!(
        "Rendered 01_processes_anomaly_123.png (alerts={}) to {}",
        state.leak_alerts().len(),
        out_dir.display()
    );
    Ok(())
}

/// Reuse a single UI while changing height, zoom and token state. No desktop
/// capture or system changes: optional PNGs contain solely this test fixture.
#[test]
fn settings_runtime_permissions_geometry_and_sidebar_footer()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{AutostartState, UiAction as A, shell_layout::SidebarNav, theme::Theme};

    let export = std::env::var_os("VELT_SETTINGS_QA_DIR").map(PathBuf::from);
    if let Some(dir) = &export {
        std::fs::create_dir(dir)?;
    }
    // SAFETY: WIC and the render targets stay in this COM apartment.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: Created and released on the same initialized thread.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Settings);
    ui.tab_fade = 1.0;
    ui.launch_at_startup = AutostartState::Disabled;
    for (w, h, dpi, zoom, admin, name) in [
        (1240, 780, 96, 100, false, "normal"),
        (1240, 780, 96, 100, false, "admin-default"),
        (1240, 780, 96, 100, true, "administrator"),
        (720, 480, 96, 110, false, "compact"),
        (850, 410, 144, 110, false, "short-150"),
        (720, 360, 192, 110, false, "short-200"),
        (1240, 780, 96, 95, false, "restored"),
    ] {
        let (pw, ph) = (w * dpi / 96, h * dpi / 96);
        ui.set_dpi(dpi);
        ui.resize(pw, ph, dpi);
        ui.set_font_scale_pct(zoom);
        ui.theme = if admin || dpi == 144 {
            Theme::dark()
        } else {
            Theme::light()
        };
        ui.is_elevated = admin;
        ui.default_run_as_admin = matches!(name, "compact" | "admin-default");
        ui.elevated_autostart = if dpi == 144 {
            AutostartState::Enabled
        } else {
            AutostartState::Disabled
        };
        ui.set_settings_category(5);
        let render = |ui: &mut VeltUi| -> windows_core::Result<_> {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            };
            // SAFETY: Both factories outlive the in-memory bitmap and its surface.
            let (bitmap, target) = unsafe {
                let bitmap =
                    wic.CreateBitmap(pw, ph, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let target = ui
                    .painter
                    .d2d_factory()
                    .CreateWicBitmapRenderTarget(&bitmap, &props)?;
                (bitmap, target)
            };
            ui.painter
                .begin_offscreen(target, pw, ph, ui.theme.surface)?;
            ui.paint_body(&state);
            ui.painter.end_offscreen()?;
            Ok(bitmap)
        };
        let bitmap = render(&mut ui)?;
        if let Some(dir) = &export {
            save_wic_bitmap_png(&wic, &bitmap, pw, ph, &dir.join(format!("{name}.png")))?;
        }
        let nav = SidebarNav::new(ui.height);
        let hit = |r: crate::Rect| ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert_eq!(ui.sidebar_nav_rects.len(), 8);
        let mut bottom = 0.0;
        for &(tab, btn, icon) in &ui.sidebar_nav_rects {
            assert!(btn.y > bottom && icon.y >= btn.y && icon.y + icon.h <= btn.y + btn.h);
            assert_eq!(hit(btn), A::SelectTab(tab));
            if tab == ActiveTab::Settings {
                assert!(bottom < nav.divider && nav.divider < btn.y);
                assert_eq!(ui.nav_indicator_y, Some(btn.y + 7.5));
                assert!(btn.y + btn.h < nav.version_divider);
            }
            bottom = btn.y + btn.h;
        }
        assert!(nav.version().x + nav.version().w < nav.architecture().x);
        for label in [nav.version(), nav.architecture()] {
            assert!(label.y > nav.version_divider && label.y + label.h <= ui.height);
            assert_eq!(hit(label), A::None);
        }
        assert!(ui.list_scroll.viewport.x >= crate::SIDEBAR_W);
        let status = ui.permission_status_rect.expect("visible permission row");
        let mut buttons = ui
            .hit_regions
            .iter()
            .filter(|r| r.action == A::RequestElevation);
        let restart = buttons.next().map(|r| r.rect);
        assert_eq!(restart.is_some(), !admin, "{name}");
        assert!(buttons.next().is_none());
        if let Some(r) = restart {
            assert_eq!(hit(r), A::RequestElevation);
            assert!(status.intersect(r).is_none());
        }
        if h >= 410 {
            for admin_default in [false, true] {
                let action = A::SetDefaultRunAsAdmin(admin_default);
                let pref = ui
                    .hit_regions
                    .iter()
                    .find(|r| r.action == action)
                    .unwrap()
                    .rect;
                assert!(status.y + status.h < pref.y);
                assert!(restart.is_none_or(|r| r.y + r.h < pref.y));
                assert_eq!(hit(pref), action);
                for region in &ui.hit_regions {
                    if matches!(region.action, A::SetAutostartStrategy(_)) {
                        assert!(pref.y + pref.h < region.rect.y);
                    }
                }
            }
        }
        if h >= 480 {
            for strategy in 0..=2 {
                let action = A::SetAutostartStrategy(strategy);
                let policy = ui
                    .hit_regions
                    .iter()
                    .find(|r| r.action == action)
                    .unwrap()
                    .rect;
                assert!(status.y + status.h < policy.y);
                assert!(restart.is_none_or(|r| r.y + r.h < policy.y));
                assert_eq!(hit(policy), action);
            }
        }
        if h == 480 {
            assert_eq!(ui.permission_key(9), Some(A::None));
            ui.scroll_to_edge(true, 0);
            render(&mut ui)?;
            assert!(ui.permission_status_rect.is_none());
            assert!(
                !ui.hit_regions
                    .iter()
                    .any(|r| r.action == A::RequestElevation)
            );
            assert_eq!(ui.permission_key(13), None);
            assert!(ui.permission_focus.is_none());
        }
        if name == "restored" {
            ui.set_settings_category(0);
            ui.settings_search = "运行权限".into();
            render(&mut ui)?;
            assert!(ui.permission_status_rect.is_some());
            assert!(
                ui.hit_regions
                    .iter()
                    .any(|r| r.action == A::RequestElevation)
            );
        }
    }
    Ok(())
}

/// Generate public previews from fixed samples only. Keep diagnostic overlays
/// in their own folder; never take screenshots of a live desktop or process list.
#[test]
#[ignore = "Manual Direct2D showcase export; requires a new VELT_SHOWCASE_OUT_DIR"]
fn render_synthetic_showcase() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        std::env::var_os("VELT_SHOWCASE_OUT_DIR")
            .ok_or("Set VELT_SHOWCASE_OUT_DIR to a new directory")?,
    );
    std::fs::create_dir(&dir)?;
    let diagnostics = dir.join("diagnostics");
    std::fs::create_dir(&diagnostics)?;
    // SAFETY: Each COM initialization is paired with one drop on this test thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: The test thread has an initialized COM apartment.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.active_tab = ActiveTab::Performance;
    // CPU details read the host ISA; memory uses only seeded sample fields.
    ui.active_metric = crate::PerfMetric::Memory;
    ui.theme = crate::theme::Theme::light();
    render_frame_to_png(&wic, &mut ui, &state, &dir.join("memory-light.png"))?;

    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.active_tab = ActiveTab::Settings;
    ui.settings_category = 0;
    ui.theme = crate::theme::Theme::dark();
    render_frame_to_png(&wic, &mut ui, &state, &dir.join("settings-dark.png"))?;

    // Exercise the same modal paint and keyboard paths used by the desktop UI.
    // No action is forwarded to the app or Windows.
    let name: Arc<str> = "示例服务".repeat(80).into();
    ui.open_delete_service_confirm(name.clone());
    render_frame_to_png(&wic, &mut ui, &state, &diagnostics.join("confirmation.png"))?;
    assert!(ui.overlay.pages > 1);
    assert!(matches!(
        ui.overlay_key(13, false),
        Some(crate::UiAction::None)
    ));
    ui.overlay_key(0x22, false);
    assert_eq!(ui.overlay.page, 1);
    ui.overlay_key(9, false);
    render_frame_to_png(&wic, &mut ui, &state, &diagnostics.join("focus.png"))?;
    assert!(matches!(
        ui.overlay_key(13, false),
        Some(crate::UiAction::ConfirmDeleteService(id)) if id == name
    ));
    ui.cancel_delete_confirm();
    let reason = "未找到示例文件。".repeat(100);
    ui.show_toast(reason.clone());
    ui.overlay_key(0x77, false);
    render_frame_to_png(&wic, &mut ui, &state, &diagnostics.join("failure.png"))?;
    assert_eq!(ui.visible_message(), Some(reason.as_str()));
    assert!(ui.overlay.pages > 1);
    Ok(())
}

fn render_frame_to_png_sized(
    wic: &IWICImagingFactory,
    ui: &mut VeltUi,
    state: &AppState,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    // SAFETY: WIC factory and D2D factory are initialized on this STA thread and live for this call.
    let (wic_bmp, rt) = unsafe {
        let wic_bmp = wic.CreateBitmap(
            width,
            height,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let rt = ui
            .painter
            .d2d_factory()
            .CreateWicBitmapRenderTarget(&wic_bmp, &props)?;
        (wic_bmp, rt)
    };

    ui.paint_offscreen(rt, width, height, state)?;

    let mut wide_path: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: WIC stream, encoder, frame, and bitmap are created on this STA thread and committed in order.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(PCWSTR(wide_path.as_mut_ptr()), GENERIC_WRITE_ACCESS)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("WIC PNG encoder frame");
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(&wic_bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC Wave 3 English & Onboarding visual audit"]
fn render_wave3_onboarding_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

    let prev_lang = current_lang();
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());
    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out_dir = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir)
        .join("target")
        .join("wave3_audit");
    std::fs::create_dir_all(&out_dir)?;

    let mb: u64 = 1024 * 1024;
    let make_proc = |pid: u32,
                     name: &str,
                     desc: &str,
                     cat: velt_core::ProcessCategory,
                     grp: velt_core::ProcessGroup,
                     cpu: f32,
                     gpu: f32,
                     mem_mb: u64,
                     disk: u64,
                     net: u64,
                     threads: u32,
                     eco: bool| velt_core::ProcessSample {
        pid,
        ppid: 1000,
        name: name.into(),
        group: grp,
        cpu_percent: cpu,
        private_working_set: mem_mb * mb,
        working_set_size: mem_mb * mb,
        disk_bytes_per_sec: disk,
        net_bps: net,
        threads,
        handles: threads * 18,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: (mem_mb + 120) * mb,
        kernel_percent: cpu * 0.25,
        user_percent: cpu * 0.75,
        read_total_bytes: 200 * mb,
        write_total_bytes: 60 * mb,
        create_time: 133_800_000_000_000_000 + i64::from(pid),
        exe_path: Arc::from(format!("C:\\Apps\\{name}")),
        file_description: Arc::from(desc),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".into(),
        integrity: "Medium".into(),
        is_efficiency_mode: eco,
        is_hung: false,
        has_visible_window: cat == velt_core::ProcessCategory::App,
        category: cat,
        gpu_percent: gpu,
        context_switches: 900,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from("1.0.0"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };

    let mut state = build_realistic_state();
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state")
        .summary
        .clone();
    state.apply_snapshot(Arc::new(SystemSnapshot {
        timestamp_ms: 1_765_000_030_000,
        summary: base_summary,
        processes: vec![
            make_proc(
                4210,
                "Code.exe",
                "Visual Studio Code",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                8.4,
                2.1,
                1480,
                2_400_000,
                128_000,
                42,
                false,
            ),
            make_proc(
                8120,
                "chrome.exe",
                "Google Chrome",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                5.2,
                4.5,
                2140,
                940_000,
                1_420_000,
                56,
                false,
            ),
            make_proc(
                10412,
                "rust-analyzer.exe",
                "Rust Language Server",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                12.6,
                0.0,
                1920,
                4_100_000,
                0,
                24,
                false,
            ),
            make_proc(
                2884,
                "explorer.exe",
                "Windows Explorer",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::System,
                1.1,
                0.8,
                196,
                120_000,
                0,
                74,
                false,
            ),
            make_proc(
                6320,
                "Spotify.exe",
                "Spotify",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.9,
                0.3,
                312,
                0,
                48_000,
                18,
                true,
            ),
        ],
        ports: Vec::new(),
    }));

    const W: u32 = 1280;
    const H: u32 = 800;

    // 1. English main UI - Processes (Light)
    set_current_lang(ResolvedLang::EnUs);
    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.theme = crate::theme::Theme::light();
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    ui.active_tab = ActiveTab::Processes;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("01_en_processes_light.png"),
    )?;

    // 2a. English main UI - Settings Appearance (Language picker, Light)
    ui.active_tab = ActiveTab::Settings;
    ui.set_settings_category(0);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("02a_en_settings_appearance_light.png"),
    )?;

    // 2b. English main UI - Settings System & Config (Re-run Setup Guide, Light)
    ui.set_settings_category(5);
    ui.list_scroll.offset = 240.0;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("02b_en_settings_system_light.png"),
    )?;
    ui.list_scroll.offset = 0.0;

    // 3. Onboarding Step 1 (Simplified Chinese, Light)
    set_current_lang(ResolvedLang::ZhCn);
    ui.active_tab = ActiveTab::Processes;
    ui.theme = crate::theme::Theme::light();
    ui.theme_follow_system = true;
    ui.set_language(Language::Auto, ResolvedLang::ZhCn);
    ui.open_onboarding();
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("03_onboarding_step1_zh_light.png"),
    )?;

    // 4. Onboarding Step 1 (English, Light)
    set_current_lang(ResolvedLang::EnUs);
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    ui.theme_follow_system = false;
    ui.theme = crate::theme::Theme::light();
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("04_onboarding_step1_en_light.png"),
    )?;

    // 5. Onboarding Step 2 (English, Light)
    ui.onboarding_next_step();
    ui.is_elevated = false;
    ui.default_run_as_admin = false;
    ui.ifeo_enabled = false;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("05_onboarding_step2_en_light.png"),
    )?;

    // 6. Onboarding Step 3 (English, Dark)
    ui.onboarding_next_step();
    ui.theme = crate::theme::Theme::dark();
    ui.floating_pill_enabled = true;
    ui.taskbar_display_enabled = false;
    ui.sample_interval_ms = 1000;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("06_onboarding_step3_en_dark.png"),
    )?;

    set_current_lang(prev_lang);
    println!("Rendered Wave 3 audit screenshots to {}", out_dir.display());
    Ok(())
}

#[test]
#[ignore]
fn render_webview2_host_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

    let prev_lang = current_lang();
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());
    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("target")
        .join("webview2_audit");
    std::fs::create_dir_all(&out_dir)?;

    let mb: u64 = 1024 * 1024;
    let make_proc = |pid: u32,
                     ppid: u32,
                     name: &str,
                     desc: &str,
                     exe: &str,
                     cat: velt_core::ProcessCategory,
                     grp: velt_core::ProcessGroup,
                     cpu: f32,
                     mem_mb: u64,
                     role: &str| velt_core::ProcessSample {
        pid,
        ppid,
        name: name.into(),
        group: grp,
        cpu_percent: cpu,
        private_working_set: mem_mb * mb,
        working_set_size: mem_mb * mb,
        disk_bytes_per_sec: 120 * 1024,
        net_bps: 0,
        threads: 18,
        handles: 420,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: (mem_mb + 64) * mb,
        kernel_percent: cpu * 0.25,
        user_percent: cpu * 0.75,
        read_total_bytes: 90 * mb,
        write_total_bytes: 25 * mb,
        create_time: 133_800_000_000_000_000 + i64::from(pid),
        exe_path: Arc::from(exe),
        file_description: Arc::from(desc),
        window_title: String::new(),
        subprocess_role: if role.eq_ignore_ascii_case("Renderer") {
            Some(velt_core::SubprocessRole::Renderer)
        } else {
            None
        },
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".into(),
        integrity: "Medium".into(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: cat == velt_core::ProcessCategory::App,
        category: cat,
        gpu_percent: 0.4,
        context_switches: 400,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from("132.0.2957.115"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };

    let mut procs = vec![
        make_proc(
            1000,
            500,
            "ms-teams.exe",
            "Microsoft Teams",
            r"C:\Program Files\Teams\ms-teams.exe",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            3.2,
            420,
            "",
        ),
        make_proc(
            1001,
            1000,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            2.8,
            310,
            "",
        ),
        make_proc(
            1002,
            1001,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            1.6,
            245,
            "Renderer",
        ),
        make_proc(
            2000,
            500,
            "Notion.exe",
            "Notion",
            r"C:\Apps\Notion\Notion.exe",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            1.8,
            380,
            "",
        ),
        make_proc(
            2001,
            2000,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            1.4,
            195,
            "",
        ),
        make_proc(
            2002,
            2001,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            0.9,
            140,
            "GPU Process",
        ),
        make_proc(
            3001,
            9999,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            0.3,
            85,
            "",
        ),
    ];
    velt_core::resolve_webview_hosts(&mut procs);

    let mut state = build_realistic_state();
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state")
        .summary
        .clone();
    state.apply_snapshot(Arc::new(SystemSnapshot {
        timestamp_ms: 1_765_000_030_000,
        summary: base_summary,
        processes: procs,
        ports: Vec::new(),
    }));
    state.select_process(1001);

    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(crate::RenderPreference::Software);
    ui.active_tab = ActiveTab::Processes;
    ui.drawer_open = true;
    ui.drawer_progress = 1.0;

    // Distinct solid-color 16x16 host icons so icon reuse is visually obvious in PNGs.
    let make_icon = |r: u8, g: u8, b: u8| {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for _ in 0..(16 * 16) {
            rgba.extend_from_slice(&[r, g, b, 0xFF]);
        }
        velt_core::IconPixels {
            width: 16,
            height: 16,
            rgba,
        }
    };
    ui.accept_icon(
        r"C:\Program Files\Teams\ms-teams.exe",
        Some(make_icon(91, 95, 199)),
    );
    ui.accept_icon(r"C:\Apps\Notion\Notion.exe", Some(make_icon(32, 32, 32)));
    ui.accept_icon(
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
        Some(make_icon(0, 140, 215)),
    );

    const W: u32 = 1360;
    const H: u32 = 820;

    set_current_lang(ResolvedLang::ZhCn);
    ui.set_language(Language::ZhCn, ResolvedLang::ZhCn);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("webview2_processes_zh.png"),
    )?;

    set_current_lang(ResolvedLang::EnUs);
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("webview2_processes_en.png"),
    )?;

    set_current_lang(prev_lang);
    println!("Rendered WebView2 screenshots to {}", out_dir.display());
    Ok(())
}
