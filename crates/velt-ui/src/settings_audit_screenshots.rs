//! Offscreen Direct2D + WIC screenshot generator for visual verification of the
//! redesigned 6-section Settings page (`#[ignore]`d by default).
//!
//! Run manually with:
//! `cargo test -p velt-ui --lib render_settings_audit_screenshots -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_core::{
    GpuAdapterSample, NetworkAdapterSample, PriorityClass, RuleAction, SystemSnapshot,
    SystemSummary, WatchdogRule,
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

pub(crate) struct ComGuard(pub(crate) bool);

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
        let net_rx = (cpu * 96_000.0) as u64;
        let net_tx = (cpu_series[(idx + 7) % cpu_series.len()] * 18_000.0) as u64;
        let snap = SystemSnapshot {
            timestamp_ms: 1_765_000_000_000 + (idx as u64) * 1000,
            summary: SystemSummary {
                cpu_pending: false,
                cpu_source: velt_core::CpuSource::PdhUtility,
                gpu_pending: false,
                process_io_source: velt_core::ProcessIoSource::PhysicalDisk,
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
                net_rx_bytes_per_sec: net_rx,
                net_tx_bytes_per_sec: net_tx,
                cpu_name: "示例处理器 · 16 核心".to_owned(),
                cpu_mhz: 4300,
                cpu_mhz_is_live: true,
                net_adapter_name: "示例以太网适配器".to_owned(),
                net_adapters: vec![NetworkAdapterSample {
                    luid: 17,
                    name: "Ethernet".to_owned(),
                    description: "2.5 Gigabit Ethernet".to_owned(),
                    is_hardware: true,
                    is_default_egress: true,
                    rx_bytes_per_sec: net_rx,
                    tx_bytes_per_sec: net_tx,
                    link_speed_bps: 2_500_000_000,
                }],
                active_net_adapter_luid: None,
                net_link_speed_bps: 2_500_000_000,
                process_net_source: velt_core::ProcessNetSource::Etw,
                process_net_status: velt_core::RateStatus::Ready,
                process_net_exceptions: Default::default(),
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
                gpu_idle_pids: Default::default(),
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
    use crate::pill::{draw_taskbar_capsule_widget, taskbar_dimensions_for_theme};
    use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

    let dpi: u32 = 192; // 2x HiDPI for crisp pixel-level inspection
    let scale = dpi as f32 / 96.0;
    let pad_x = 24.0_f32;
    let pad_y = 18.0_f32;
    let row_gap = 14.0_f32;

    let mut max_w = 0.0_f32;
    let mut total_h = pad_y * 2.0;
    for (idx, cfg) in configs.iter().enumerate() {
        let (w, h) = taskbar_dimensions_for_theme(
            &theme,
            cfg,
            metrics.gpu_pct.is_some(),
            metrics.disk_pct.is_some(),
        );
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
        painter.set_widget_font_scale(cfg.font_scale_pct);
        let (w, h) = taskbar_dimensions_for_theme(
            &theme,
            cfg,
            metrics.gpu_pct.is_some(),
            metrics.disk_pct.is_some(),
        );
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

pub(crate) fn render_frame_to_png_sized(
    wic: &IWICImagingFactory,
    ui: &mut VeltUi,
    state: &AppState,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    render_frame_to_png_at_dpi(wic, ui, state, (width, height), 96, path)
}

fn render_frame_to_png_at_dpi(
    wic: &IWICImagingFactory,
    ui: &mut VeltUi,
    state: &AppState,
    size: (u32, u32),
    dpi: u32,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = size;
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

    ui.paint_offscreen_at_dpi(rt, width, height, dpi, state)?;
    save_wic_bitmap_png(wic, &wic_bmp, width, height, path)
}

#[cfg(feature = "plus")]
#[path = "settings_audit_screenshots/audit_kernel.rs"]
mod audit_kernel;
#[path = "settings_audit_screenshots/audit_new_ui.rs"]
mod audit_new_ui;
#[path = "settings_audit_screenshots/audit_settings.rs"]
mod audit_settings;
#[cfg(all(
    feature = "theme-paper",
    feature = "theme-fluent",
    feature = "theme-neutral"
))]
#[path = "settings_audit_screenshots/audit_showcase.rs"]
mod audit_showcase;
#[path = "settings_audit_screenshots/audit_table_motion.rs"]
mod audit_table_motion;
#[path = "settings_audit_screenshots/audit_taskbar_and_runtime.rs"]
mod audit_taskbar_and_runtime;
#[path = "settings_audit_screenshots/audit_users.rs"]
mod audit_users;
#[path = "settings_audit_screenshots/audit_wave3_and_webview.rs"]
mod audit_wave3_and_webview;
