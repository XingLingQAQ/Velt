//! Taskbar/sidebar, anomaly, runtime permission and synthetic showcase screenshots.

use super::*;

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
        #[cfg(feature = "plus")]
        power_watts: Some(28.0),
        #[cfg(feature = "plus")]
        fan_rpm: Some(1200),
        #[cfg(feature = "plus")]
        fan_percent: Some(42),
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
        ui.paint_offscreen_at_dpi(rt, px_w, px_h, dpi, &state)?;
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

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
#[test]
#[ignore = "Manual native floating widget and taskbar previews in both color modes"]
fn render_styled_widgets_audit() -> Result<(), Box<dyn std::error::Error>> {
    use crate::painter::{Painter, Rect};
    use crate::pill::{
        PillDisplayConfig, PillMetrics, TaskbarDisplayConfig, draw_floating_pill_widget,
        pill_dimensions_for_theme,
    };
    use crate::themes::{Theme, ThemeId, ThemeMode};
    use velt_core::i18n::{ResolvedLang, current_lang, set_current_lang};
    use velt_core::{MonitorMetrics, TaskbarLayoutMode};

    // SAFETY: COM initialization is balanced by ComGuard on this thread.
    let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
    // SAFETY: Standard WIC factory on the COM-initialized thread.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let out_dir = output_dir().with_file_name("audit_widgets");
    std::fs::create_dir_all(&out_dir)?;
    struct RestoreLanguage(ResolvedLang);
    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _restore = RestoreLanguage(current_lang());
    set_current_lang(ResolvedLang::EnUs);
    let mut painter = Painter::new(144, 100)?;
    painter.set_language(velt_core::i18n::ResolvedLang::EnUs);
    let metrics = PillMetrics {
        cpu_pct: Some(23.0),
        mem_pct: 61.0,
        mem_used_bytes: 19_500_000_000,
        rx_bps: Some(1_278_274_300),
        tx_bps: Some(241_664),
        gpu_pct: Some(94.0),
        npu_pct: Some(0.0),
        disk_pct: Some(5.0),
        temp_celsius: Some(82),
        #[cfg(feature = "plus")]
        power_watts: Some(128.0),
        #[cfg(feature = "plus")]
        fan_rpm: Some(3200),
        #[cfg(feature = "plus")]
        fan_percent: Some(82),
        cpu_spark: [
            9.0, 13.0, 22.0, 18.0, 29.0, 30.0, 16.0, 20.0, 25.0, 37.0, 27.0, 23.0, 11.0, 9.0, 12.0,
            23.0,
        ],
    };
    let accent =
        crate::theme::AccentColor::from_u8(velt_core::VeltSettings::default().accent_color);
    for (name, id) in [
        #[cfg(feature = "theme-paper")]
        ("paper", ThemeId::VeltPaper),
        #[cfg(feature = "theme-fluent")]
        ("fluent", ThemeId::Fluent),
        #[cfg(feature = "theme-neutral")]
        ("neutral", ThemeId::Neutral),
    ] {
        for (suffix, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
            let theme = Theme::for_theme(id, mode, accent, None);
            let mut cfgs = [
                PillStyle::Compact,
                PillStyle::Card,
                PillStyle::Micro,
                PillStyle::Ring,
                PillStyle::Card,
                PillStyle::Ring,
                PillStyle::Ring,
            ]
            .map(|style| PillDisplayConfig {
                style,
                ..Default::default()
            });
            cfgs[4].metrics = MonitorMetrics::from_bits(
                velt_core::FLOATING_SUPPORTED_METRICS & !velt_core::METRIC_CPU,
            );
            cfgs[5].metrics = MonitorMetrics::from_bits(velt_core::FLOATING_SUPPORTED_METRICS);
            cfgs[6].metrics = MonitorMetrics::from_bits(velt_core::METRIC_NET);
            let sizes = cfgs.map(|c| pill_dimensions_for_theme(&theme, &c, true, true));
            let max_w = sizes.iter().fold(0.0_f32, |w, s| w.max(s.0));
            let h = sizes.iter().map(|s| s.1 + 18.0).sum::<f32>();
            let px_w = ((max_w + 48.0) * 1.5).ceil() as u32;
            let px_h = ((h + 30.0) * 1.5).ceil() as u32;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 144.0,
                dpiY: 144.0,
                ..Default::default()
            };
            // SAFETY: WIC and Direct2D resources belong to this thread and remain alive during rendering.
            let (bmp, rt) = unsafe {
                let bmp = wic.CreateBitmap(
                    px_w,
                    px_h,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )?;
                let rt = painter
                    .d2d_factory()
                    .CreateWicBitmapRenderTarget(&bmp, &props)?;
                (bmp, rt)
            };
            let desktop = crate::themes::rgb(if mode == ThemeMode::Dark {
                0x242a31
            } else {
                0xeaf0f6
            });
            painter.begin_offscreen(rt, px_w, px_h, desktop)?;
            let mut buf = String::with_capacity(96);
            let mut y = 24.0;
            for (cfg, (w, h)) in cfgs.iter().zip(sizes) {
                let rect = Rect::new(24.0, y, w, h);
                let mut clean = None;
                draw_floating_pill_widget(
                    &painter,
                    &theme,
                    rect,
                    cfg,
                    metrics,
                    23.0,
                    61.0,
                    &mut buf,
                    None,
                    Some(&mut clean),
                );
                if let Some(clean) = clean {
                    assert!(rect.contains(clean.x, clean.y));
                    assert!(rect.contains(clean.x + clean.w - 0.5, clean.y + clean.h - 0.5));
                }
                y += h + 18.0;
            }
            painter.end_offscreen()?;
            save_wic_bitmap_png(
                &wic,
                &bmp,
                px_w,
                px_h,
                &out_dir.join(format!("{name}-floating-{suffix}.png")),
            )?;

            let taskbar = TaskbarDisplayConfig {
                metrics: MonitorMetrics::from_bits(velt_core::TASKBAR_SUPPORTED_METRICS),
                show_tray_preview: true,
                dark_taskbar: mode == ThemeMode::Dark,
                font_scale_pct: 110,
                ..Default::default()
            };
            render_taskbar_sheet_png(
                &wic,
                taskbar.dark_taskbar,
                theme,
                &[
                    taskbar,
                    TaskbarDisplayConfig {
                        layout_mode: TaskbarLayoutMode::DualRow,
                        ..taskbar
                    },
                    TaskbarDisplayConfig {
                        layout_mode: TaskbarLayoutMode::SplitDual,
                        ..taskbar
                    },
                    TaskbarDisplayConfig {
                        vertical: true,
                        metrics: MonitorMetrics::DEFAULT_TASKBAR,
                        ..taskbar
                    },
                ],
                metrics,
                &out_dir.join(format!("{name}-taskbar-{suffix}.png")),
            )?;
        }
    }
    Ok(())
}

#[test]
#[cfg(all(
    feature = "theme-paper",
    feature = "theme-neutral",
    feature = "theme-fluent"
))]
#[ignore = "Manual Direct2D widget timeline sheets at 150% DPI"]
fn render_native_widget_motion_audit() -> Result<(), Box<dyn std::error::Error>> {
    use crate::painter::{FontStyle, Painter, Rect, TextAlign};
    use crate::pill::{
        PillDisplayConfig, PillFace, PillMetrics, PillTransition, TaskbarDisplayConfig,
        TaskbarFace, TaskbarTransition, audit_floating_frame, audit_taskbar_frame,
        taskbar_dimensions_for_theme,
    };
    use crate::themes::{Theme, ThemeId, ThemeMode};
    use std::time::{Duration, Instant};
    use velt_core::{METRIC_CPU, METRIC_DISK, METRIC_GPU, METRIC_MEM, METRIC_NET, MonitorMetrics};

    // SAFETY: WIC and Direct2D targets are created and released on this COM-initialized thread.
    let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
    let wic: IWICImagingFactory =
        // SAFETY: The WIC factory is used and dropped within this apartment.
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let out = output_dir().with_file_name("widget_motion_audit");
    std::fs::create_dir_all(&out)?;
    let mut p = Painter::new(144, 110)?;
    p.set_language(velt_core::i18n::ResolvedLang::EnUs);
    let metrics = PillMetrics {
        cpu_pct: Some(23.0),
        mem_pct: 61.0,
        mem_used_bytes: 19_500_000_000,
        rx_bps: Some(18_400_300),
        tx_bps: Some(241_664),
        gpu_pct: Some(94.0),
        npu_pct: None,
        disk_pct: Some(5.0),
        temp_celsius: None,
        #[cfg(feature = "plus")]
        power_watts: None,
        #[cfg(feature = "plus")]
        fan_rpm: None,
        #[cfg(feature = "plus")]
        fan_percent: None,
        cpu_spark: [
            9.0, 13.0, 22.0, 18.0, 29.0, 30.0, 16.0, 20.0, 25.0, 37.0, 27.0, 23.0, 11.0, 9.0, 12.0,
            23.0,
        ],
    };
    let cfg = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(
            METRIC_CPU | METRIC_MEM | METRIC_NET | METRIC_GPU | METRIC_DISK,
        ),
        layout_mode: velt_core::TaskbarLayoutMode::DualRow,
        font_scale_pct: 110,
        ..Default::default()
    };
    let now = Instant::now();
    let theme = |id, mode| Theme::for_theme(id, mode, Theme::light().accent_color, None);
    let mut buf = String::with_capacity(96);
    for (name, from, to, style_a, style_b, times) in [
        (
            "paper-to-winui",
            theme(ThemeId::VeltPaper, ThemeMode::Light),
            theme(ThemeId::Fluent, ThemeMode::Light),
            PillStyle::Card,
            PillStyle::Card,
            [0, 140, 276, 548, 850, 910],
        ),
        (
            "winui-to-neutral",
            theme(ThemeId::Fluent, ThemeMode::Dark),
            theme(ThemeId::Neutral, ThemeMode::Dark),
            PillStyle::Card,
            PillStyle::Card,
            [0, 85, 260, 470, 645, 810],
        ),
        (
            "neutral-to-paper",
            theme(ThemeId::Neutral, ThemeMode::Light),
            theme(ThemeId::VeltPaper, ThemeMode::Light),
            PillStyle::Card,
            PillStyle::Card,
            [0, 140, 276, 548, 850, 910],
        ),
        (
            "paper-micro-to-ring",
            theme(ThemeId::VeltPaper, ThemeMode::Light),
            theme(ThemeId::VeltPaper, ThemeMode::Light),
            PillStyle::Micro,
            PillStyle::Ring,
            [0, 90, 250, 430, 535, 620],
        ),
        (
            "paper-light-to-dark",
            theme(ThemeId::VeltPaper, ThemeMode::Light),
            theme(ThemeId::VeltPaper, ThemeMode::Dark),
            PillStyle::Compact,
            PillStyle::Compact,
            [0, 30, 60, 90, 120, 160],
        ),
    ] {
        let a = PillFace::new(
            from,
            PillDisplayConfig {
                style: style_a,
                ..Default::default()
            },
            true,
            true,
        );
        let b = PillFace::new(
            to,
            PillDisplayConfig {
                style: style_b,
                ..Default::default()
            },
            true,
            true,
        );
        let pill = PillTransition::new(a, b, None, now, Duration::ZERO);
        let initial_task = TaskbarFace {
            theme: from,
            dark: from.mode == ThemeMode::Dark,
        };
        let final_task = TaskbarFace {
            theme: to,
            dark: to.mode == ThemeMode::Dark,
        };
        let task = (from.id != to.id
            || initial_task.dark != final_task.dark
            || from.accent_color != to.accent_color
            || from.custom_accent_hex != to.custom_accent_hex)
            .then(|| {
                TaskbarTransition::new(
                    initial_task,
                    final_task,
                    None,
                    now + if from.id == to.id {
                        Duration::ZERO
                    } else {
                        Duration::from_millis(60)
                    },
                )
            });
        let (w, h) = pill.canvas_size();
        let task_w = [from, to]
            .into_iter()
            .map(|t| taskbar_dimensions_for_theme(&t, &cfg, true, true).0)
            .fold(0.0_f32, f32::max)
            .ceil();
        let cell_w = w.max(task_w) + 126.0;
        let cell_h = h.max(146.0) + 138.0;
        let (px_w, px_h) = (
            (cell_w * 3.0 * 1.5).ceil() as u32,
            (cell_h * 2.0 * 1.5).ceil() as u32,
        );
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 144.0,
            dpiY: 144.0,
            ..Default::default()
        };
        // SAFETY: bitmap and its render target stay on this COM thread through EndDraw.
        let (bmp, rt) = unsafe {
            let bmp = wic.CreateBitmap(
                px_w,
                px_h,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let rt = p.d2d_factory().CreateWicBitmapRenderTarget(&bmp, &props)?;
            (bmp, rt)
        };
        let dark = from.mode == ThemeMode::Dark;
        let desktop = crate::themes::rgb(if dark { 0x252e38 } else { 0xe0ebf4 });
        let ink = crate::themes::rgb(if dark { 0xf1f5f9 } else { 0x283c50 });
        p.begin_offscreen(rt, px_w, px_h, desktop)?;
        for (i, ms) in times.into_iter().enumerate() {
            let x = i.rem_euclid(3) as f32 * cell_w + 14.0;
            let y = (i / 3) as f32 * cell_h + 14.0;
            let at = now + Duration::from_millis(ms);
            p.draw_text(
                &format!("{ms} ms"),
                Rect::new(x + 1.0, y, 85.0, 22.0),
                FontStyle::Small,
                TextAlign::Left,
                &ink,
            );
            let body = Rect::new(x + w.max(390.0) - w, y + h.max(146.0) - h + 26.0, w, h);
            audit_floating_frame(&p, pill, at, body, metrics, &mut buf);
            let top = y + h.max(146.0) + 36.0;
            audit_taskbar_frame(
                &p,
                (final_task, task),
                at,
                Rect::new(x, top, task_w, 40.0),
                &cfg,
                metrics,
                &mut buf,
            );
            audit_taskbar_frame(
                &p,
                (final_task, task),
                at,
                Rect::new(x, top + 49.0, 154.0, 28.0),
                &cfg,
                metrics,
                &mut buf,
            );
            let vertical = TaskbarDisplayConfig {
                vertical: true,
                ..cfg
            };
            audit_taskbar_frame(
                &p,
                (final_task, task),
                at,
                Rect::new(x + cell_w - 101.0, y + 28.0, 70.0, 188.0),
                &vertical,
                metrics,
                &mut buf,
            );
        }
        p.end_offscreen()?;
        save_wic_bitmap_png(&wic, &bmp, px_w, px_h, &out.join(format!("{name}.png")))?;
    }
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
    use crate::{AutostartState, UiAction as A, theme::Theme};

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
        let hit = |r: crate::Rect| ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5);
        if ui.uses_left_nav() {
            for region in &ui.hit_regions {
                if let A::SelectTab(tab) = region.action {
                    assert_eq!(hit(region.rect), A::SelectTab(tab));
                }
            }
            assert!(ui.list_scroll.viewport.y > 0.0);
        } else {
            assert_eq!(
                ui.sidebar_nav_rects.len(),
                if cfg!(feature = "plus") { 9 } else { 8 }
            );
            let stacked = w < if velt_core::i18n::is_en() { 960 } else { 840 };
            let mut edges = [0.0_f32; 2];
            for &(tab, btn, _) in &ui.sidebar_nav_rects {
                let second = stacked && tab != ActiveTab::Settings;
                let (top, bottom) = if second {
                    (crate::HEADER_H, crate::HEADER_H + 40.)
                } else {
                    (0., crate::HEADER_H)
                };
                let right_edge = &mut edges[usize::from(second)];
                assert!(btn.x >= *right_edge - 0.5 && btn.y >= top && btn.y + btn.h <= bottom);
                assert_eq!(hit(btn), A::SelectTab(tab));
                *right_edge = btn.x + btn.w;
            }
            assert!(ui.list_scroll.viewport.x >= crate::SIDEBAR_W);
        }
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

#[test]
#[ignore = "Manual error-details preview; requires a new VELT_DIAGNOSTICS_OUT_DIR"]
fn render_error_details_previews() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{ResolvedLang, current_lang, set_current_lang};
    let dir = PathBuf::from(
        std::env::var_os("VELT_DIAGNOSTICS_OUT_DIR").ok_or("Set VELT_DIAGNOSTICS_OUT_DIR")?,
    );
    std::fs::create_dir(&dir)?;
    // SAFETY: COM is initialized for this thread and balanced by the guard.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: The test thread has a live COM apartment and requests the WIC factory.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let previous_lang = current_lang();
    let result = (|| {
        for (lang, name, scale) in [
            (ResolvedLang::ZhCn, "zh", 100),
            (ResolvedLang::EnUs, "en", 110),
        ] {
            set_current_lang(lang);
            let state = AppState::default();
            let mut ui = VeltUi::new_with_font_scale(96, scale)?;
            ui.open_onboarding();
            ui.onboarding_step = 1;
            ui.set_ifeo_registration(None);
            let summary = velt_core::i18n::strings().app.settings_taskmgr_denied;
            ui.show_error_details(summary, "IFEO / Task Manager: enable\nRegistry write: Win32 5\nVelt elevated: yes\nRegistry state: unknown (Win32 5)\nVelt 0.4.0 Standard (x86_64)");
            render_frame_to_png_sized(
                &wic,
                &mut ui,
                &state,
                720,
                480,
                &dir.join(format!("{name}-toast.png")),
            )?;
            ui.toggle_message_details();
            render_frame_to_png_sized(
                &wic,
                &mut ui,
                &state,
                720,
                480,
                &dir.join(format!("{name}-details.png")),
            )?;
            assert!(ui.visible_message().unwrap().contains("Win32 5"));
        }
        Ok(())
    })();
    set_current_lang(previous_lang);
    result
}
