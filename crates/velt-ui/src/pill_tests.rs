//! performance/pill helper unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;
use velt_core::METRIC_ALL_MASK;

#[test]
fn npu_missing_and_idle_have_distinct_labels_in_both_layouts() {
    let mut buf = String::with_capacity(16);
    for compact in [true, false] {
        for (sample, expected) in [
            (None, "—"),
            (Some(0.0), "0%"),
            (Some(63.8), "64%"),
            (None, "—"),
            (Some(f32::NAN), "—"),
            (Some(-1.0), "—"),
        ] {
            let label = npu_label(&mut buf, sample, compact);
            assert_eq!(label.trim_start_matches('N').trim(), expected);
        }
    }
}

#[test]
fn isolated_network_pill_distinguishes_idle_and_missing_in_all_units() {
    use velt_core::ByteUnit;
    for unit in [ByteUnit::BinaryIec, ByteUnit::DecimalSi, ByteUnit::Legacy] {
        assert_eq!(PillRate(None, unit).to_string(), "—");
        assert_eq!(PillRate(Some(0), unit).to_string(), "0B");
    }
}

#[test]
fn taskbar_preview_reserves_its_own_slot_in_every_theme() {
    for &id in crate::theme::ThemeId::ALL {
        let theme = Theme::for_theme(id, ThemeMode::Light, Theme::light().accent_color, None);
        for layout_mode in [
            TaskbarLayoutMode::CompactSingle,
            TaskbarLayoutMode::DualRow,
            TaskbarLayoutMode::SplitDual,
        ] {
            for vertical in [false, true] {
                let base = TaskbarDisplayConfig {
                    layout_mode,
                    vertical,
                    ..Default::default()
                };
                let size = |cfg| taskbar_dimensions_for_theme(&theme, &cfg, true, true);
                let (w, h) = size(base);
                let (pw, ph) = size(TaskbarDisplayConfig {
                    show_tray_preview: true,
                    ..base
                });
                assert!(
                    if vertical {
                        pw == w && ph >= h + TASKBAR_TRAY_BADGE_W
                    } else {
                        ph == h && pw >= w + TASKBAR_TRAY_BADGE_W
                    },
                    "{id:?} {layout_mode:?} vertical={vertical}"
                );
                let (cw, ch) = size(TaskbarDisplayConfig {
                    density: WidgetDensity::Compact,
                    ..base
                });
                let (lw, lh) = size(TaskbarDisplayConfig {
                    density: WidgetDensity::Comfortable,
                    ..base
                });
                assert!(if vertical {
                    ch < lh
                } else {
                    cw < lw && ch < lh
                });
            }
        }
    }
}

#[cfg(any(feature = "theme-neutral", feature = "theme-fluent"))]
#[test]
fn widget_missing_samples_are_not_reported_as_zero() {
    use crate::themes::shared::widgets::{Key, net_pair, widget_rate, write_value};
    let mut text = String::new();
    for k in [Key::Cpu, Key::Gpu, Key::Npu, Key::Disk, Key::Temp] {
        write_value(k, &PillMetrics::default(), 43.0, 20.0, &mut text);
        assert_eq!(text, "—");
    }
    let metrics = PillMetrics {
        cpu_pct: Some(0.0),
        rx_bps: Some(0),
        ..Default::default()
    };
    write_value(Key::Cpu, &metrics, 0.0, 20.0, &mut text);
    assert_eq!(text, "0%");
    let rates = net_pair(NetSpeedOrder::UploadTop, &metrics);
    assert_eq!(
        widget_rate(&mut text, rates[0].1, velt_core::ByteUnit::Legacy),
        "—"
    );
    assert_ne!(
        widget_rate(&mut text, rates[1].1, velt_core::ByteUnit::Legacy),
        "—"
    );
}

#[test]
fn pill_rates_follow_byte_unit_setting() {
    use velt_core::ByteUnit;
    assert_eq!(
        PillRate(Some(1_048_576), ByteUnit::BinaryIec).to_string(),
        "1.0Mi"
    );
    assert_eq!(
        PillRate(Some(1_000_000), ByteUnit::DecimalSi).to_string(),
        "1.0M"
    );
    assert_eq!(PillRate(Some(1024), ByteUnit::BinaryIec).to_string(), "1Ki");
    assert_eq!(PillRate(Some(1000), ByteUnit::DecimalSi).to_string(), "1K");
    assert_eq!(PillRate(Some(512), ByteUnit::Legacy).to_string(), "512B");
}

#[test]
fn independent_cpu_and_memory_alert_thresholds() {
    let t = Theme::dark();
    crate::components::widgets::set_alert_thresholds(90, 60);
    assert!(color_eq(
        crate::components::widgets::threshold_cpu_color(&t, 70.0, t.accent),
        t.accent
    ));
    assert!(color_eq(
        crate::components::widgets::threshold_mem_color(&t, 70.0, t.accent),
        t.amber
    ));
    assert!(color_eq(status_dot_color(&t, 70.0, 30.0), t.accent));
    assert!(color_eq(status_dot_color(&t, 30.0, 65.0), t.amber));
    assert!(color_eq(status_dot_color(&t, 30.0, 80.0), t.danger));
    assert!(color_eq(
        crate::components::widgets::threshold_metric_color_for(&t, MetricKind::Cpu, 70.0, t.accent),
        t.accent
    ));
    assert!(color_eq(
        crate::components::widgets::threshold_metric_color_for(
            &t,
            MetricKind::Memory,
            70.0,
            t.accent
        ),
        t.amber
    ));
    crate::components::widgets::set_alert_thresholds(75, 75);
}

#[test]
fn pill_dimensions_vary_across_styles_gpu_and_disk() {
    let mut cfg = PillDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
        ..Default::default()
    };
    let (cw_base, ch) = pill_dimensions(&cfg, false, false);
    assert_eq!(ch, PILL_COMPACT_H);
    let (cw_gpu, _) = pill_dimensions(&cfg, true, false);
    let (cw_both, _) = pill_dimensions(&cfg, true, true);
    assert!(cw_gpu > cw_base);
    assert!(cw_both > cw_gpu);

    cfg.style = PillStyle::Card;
    let (_, card_h) = pill_dimensions(&cfg, true, true);
    assert!(card_h > PILL_CARD_H);
    assert_eq!(
        pill_dimensions(
            &PillDisplayConfig {
                style: PillStyle::Card,
                ..Default::default()
            },
            true,
            true
        )
        .1,
        PILL_CARD_H
    );

    cfg.style = PillStyle::Micro;
    let (mw_base, micro_h) = pill_dimensions(&cfg, false, false);
    let (mw_both, _) = pill_dimensions(&cfg, true, true);
    assert_eq!(micro_h, PILL_MICRO_H);
    assert!(mw_both > mw_base);
}

#[test]
fn status_dot_color_follows_usage_thresholds() {
    let t = Theme::light();
    let normal = status_dot_color(&t, 20.0, 50.0);
    assert_eq!(normal.r, t.accent.r);
    let warn = status_dot_color(&t, 76.0, 50.0);
    assert_eq!(warn.r, t.amber.r);
    let crit = status_dot_color(&t, 40.0, 91.0);
    assert_eq!(crit.r, t.danger.r);
}

#[test]
fn taskbar_dual_row_columns_pack_enabled_metrics_dynamically() {
    // Default DualRow: CPU + MEM + NET => 2 columns: Pair(CPU, MEM) + Net
    let dual_default = TaskbarDisplayConfig {
        layout_mode: TaskbarLayoutMode::DualRow,
        ..Default::default()
    };
    let (cols, n) = taskbar_columns(MonitorMetrics::DEFAULT_TASKBAR, true, true);
    assert_eq!(n, 2);
    assert_eq!(
        cols[0],
        Some(TaskbarColumn::Pair(METRIC_CPU, Some(METRIC_MEM)))
    );
    assert_eq!(cols[1], Some(TaskbarColumn::Net));
    let default_w = taskbar_dimensions(&dual_default, true, true).0;
    assert_eq!(
        default_w,
        TASKBAR_DUAL_LEADING_W
            + TASKBAR_PAIR_COL_W
            + TASKBAR_SEP_W
            + TASKBAR_NET_COL_W
            + TASKBAR_PAD_RIGHT
    );

    // All 5 metrics in default order (CPU, MEM, NET, GPU, DISK) => 3 columns: Pair(CPU, MEM), Net, Pair(GPU, DISK)
    let all_cfg = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
        layout_mode: TaskbarLayoutMode::DualRow,
        ..Default::default()
    };
    let (all_cols, all_n) = taskbar_columns(all_cfg.metrics, true, true);
    assert_eq!(all_n, if cfg!(feature = "plus") { 5 } else { 3 });
    assert_eq!(all_cols[1], Some(TaskbarColumn::Net));
    assert_eq!(
        all_cols[2],
        Some(TaskbarColumn::Pair(METRIC_GPU, Some(METRIC_DISK)))
    );
    let all_w = taskbar_dimensions(&all_cfg, true, true).0;
    assert!(all_w > default_w);

    // Single metric (CPU only) => 1 compact column without trailing whitespace
    let cpu_only = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_CPU),
        layout_mode: TaskbarLayoutMode::DualRow,
        ..Default::default()
    };
    let (one_cols, one_n) = taskbar_columns(cpu_only.metrics, true, true);
    assert_eq!(one_n, 1);
    assert_eq!(one_cols[0], Some(TaskbarColumn::Pair(METRIC_CPU, None)));
    assert_eq!(
        taskbar_dimensions(&cpu_only, true, true),
        (
            TASKBAR_DUAL_LEADING_W + TASKBAR_PAIR_COL_W + TASKBAR_PAD_RIGHT,
            TASKBAR_BAND_H
        )
    );

    // Net only => 1 net column
    let net_only = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_NET),
        layout_mode: TaskbarLayoutMode::DualRow,
        ..Default::default()
    };
    assert_eq!(
        taskbar_dimensions(&net_only, true, true),
        (
            TASKBAR_DUAL_LEADING_W + TASKBAR_NET_COL_W + TASKBAR_PAD_RIGHT,
            TASKBAR_BAND_H
        )
    );

    // Vertical taskbar stays narrow and grows vertically
    let vert_cfg = TaskbarDisplayConfig {
        vertical: true,
        ..all_cfg
    };
    let (vw, vh) = taskbar_dimensions(&vert_cfg, true, true);
    assert_eq!(vw, TASKBAR_VERTICAL_W);
    assert!(vh > vw);
}

#[test]
fn taskbar_all_modes_pack_exact_widths_with_zero_unused_whitespace() {
    // Default mode is CompactSingle (minimalist capsule)
    let default_cfg = TaskbarDisplayConfig::default();
    assert_eq!(default_cfg.layout_mode, TaskbarLayoutMode::CompactSingle);

    // CompactSingle default (CPU + MEM + NET): exact sum of leading + 3 segments + 2 seps + pad_r
    let (w_def, h_def) = taskbar_dimensions(&default_cfg, true, true);
    assert_eq!(h_def, TASKBAR_BAND_H);
    assert_eq!(
        w_def,
        TASKBAR_LEADING_W
            + TASKBAR_BAR_METRIC_W * 2.0
            + TASKBAR_NET_COL_W
            + TASKBAR_SEP_W * 2.0
            + TASKBAR_PAD_RIGHT
    );

    // CompactSingle full (CPU + MEM + NET + GPU + DISK) + tray preview
    let full_cfg = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
        layout_mode: TaskbarLayoutMode::CompactSingle,
        show_tray_preview: true,
        ..Default::default()
    };
    let (w_full, h_full) = taskbar_dimensions(&full_cfg, true, true);
    assert_eq!(h_full, TASKBAR_BAND_H);
    assert_eq!(
        w_full,
        TASKBAR_LEADING_W
            + TASKBAR_BAR_METRIC_W * 2.0
            + TASKBAR_NET_COL_W
            + TASKBAR_STACK_METRIC_W * if cfg!(feature = "plus") { 5.0 } else { 2.0 }
            + TASKBAR_SEP_W * if cfg!(feature = "plus") { 7.0 } else { 4.0 }
            + TASKBAR_SEP_W
            + TASKBAR_TRAY_BADGE_W
            + TASKBAR_PAD_RIGHT
    );

    // SplitDual (CPU + MEM + NET): scalar zone + split gap + net inset pod + right pad
    let split_cfg = TaskbarDisplayConfig {
        metrics: MonitorMetrics::DEFAULT_TASKBAR,
        layout_mode: TaskbarLayoutMode::SplitDual,
        ..Default::default()
    };
    let (w_split, h_split) = taskbar_dimensions(&split_cfg, true, true);
    assert_eq!(h_split, TASKBAR_BAND_H);
    assert_eq!(
        w_split,
        TASKBAR_LEADING_W
            + TASKBAR_BAR_METRIC_W * 2.0
            + TASKBAR_SEP_W
            + TASKBAR_SPLIT_GAP
            + (TASKBAR_NET_COL_W + TASKBAR_SPLIT_POD_PAD_X * 2.0)
            + 8.0
    );

    // SplitDual CPU-only collapses net zone completely (no empty pod whitespace)
    let split_cpu = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_CPU),
        layout_mode: TaskbarLayoutMode::SplitDual,
        ..Default::default()
    };
    let (w_split_cpu, _) = taskbar_dimensions(&split_cpu, true, true);
    assert_eq!(
        w_split_cpu,
        TASKBAR_LEADING_W + TASKBAR_BAR_METRIC_W + TASKBAR_PAD_RIGHT
    );

    // SplitDual NET-only collapses scalar zone completely (no negative or extra gap)
    let split_net = TaskbarDisplayConfig {
        metrics: MonitorMetrics::from_bits(METRIC_NET),
        layout_mode: TaskbarLayoutMode::SplitDual,
        ..Default::default()
    };
    let (w_split_net, _) = taskbar_dimensions(&split_net, true, true);
    assert_eq!(
        w_split_net,
        TASKBAR_LEADING_W + (TASKBAR_NET_COL_W + TASKBAR_SPLIT_POD_PAD_X * 2.0) + 8.0
    );

    // Empty metrics stays compact across all 3 horizontal modes
    for mode in [
        TaskbarLayoutMode::CompactSingle,
        TaskbarLayoutMode::DualRow,
        TaskbarLayoutMode::SplitDual,
    ] {
        let empty_cfg = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(0),
            layout_mode: mode,
            ..Default::default()
        };
        let (ew, eh) = taskbar_dimensions(&empty_cfg, true, true);
        assert_eq!((ew, eh), (68.0, TASKBAR_BAND_H));
    }
}

#[test]
fn taskbar_capsule_labels_and_values_never_truncate_across_dpis() {
    for dpi in [96_u32, 120, 144, 192] {
        let painter = Painter::new(dpi, 100).expect("painter init");
        for label in ["CPU", "MEM", "GPU", "DSK"] {
            let w = painter.measure_text_width(label, FontStyle::Small);
            assert!(
                w <= TASKBAR_LABEL_W,
                "label '{label}' width {w:.2} exceeds TASKBAR_LABEL_W ({TASKBAR_LABEL_W}) at {dpi} DPI"
            );
            assert!(
                w <= TASKBAR_STACK_METRIC_W,
                "label '{label}' width {w:.2} exceeds TASKBAR_STACK_METRIC_W ({TASKBAR_STACK_METRIC_W}) at {dpi} DPI"
            );
        }
        for pct in ["0%", "8%", "61%", "99%", "100%"] {
            let w_mono = painter.measure_text_width(pct, FontStyle::Mono);
            let w_small = painter.measure_text_width(pct, FontStyle::SmallMono);
            assert!(
                w_mono <= TASKBAR_PCT_W,
                "pct '{pct}' Mono width {w_mono:.2} exceeds TASKBAR_PCT_W ({TASKBAR_PCT_W}) at {dpi} DPI"
            );
            assert!(
                w_small <= TASKBAR_PCT_W,
                "pct '{pct}' SmallMono width {w_small:.2} exceeds TASKBAR_PCT_W ({TASKBAR_PCT_W}) at {dpi} DPI"
            );
            assert!(
                w_mono <= TASKBAR_STACK_METRIC_W,
                "pct '{pct}' Mono width {w_mono:.2} exceeds TASKBAR_STACK_METRIC_W ({TASKBAR_STACK_METRIC_W}) at {dpi} DPI"
            );
        }
        for rate in [
            "↓ 0B",
            "↑ 2K",
            "↓ 1.8M",
            "↑ 236K",
            "↓ 999MB",
            "↓ 999.9Mi",
            "↑ 999.9Mi",
        ] {
            let w = painter.measure_text_width(rate, FontStyle::SmallMono);
            assert!(
                w <= TASKBAR_NET_COL_W,
                "rate '{rate}' width {w:.2} exceeds TASKBAR_NET_COL_W ({TASKBAR_NET_COL_W}) at {dpi} DPI"
            );
        }
        const {
            assert!(TASKBAR_LABEL_W + TASKBAR_PCT_W <= TASKBAR_BAR_METRIC_W);
            assert!(TASKBAR_LABEL_W + TASKBAR_PCT_W <= TASKBAR_PAIR_COL_W);
        }
    }
}

#[test]
fn widget_density_labels_and_custom_order_affect_layout_predictably() {
    let base_pill = PillDisplayConfig::default();
    let compact_pill = PillDisplayConfig {
        density: WidgetDensity::Compact,
        ..base_pill
    };
    let comfy_pill = PillDisplayConfig {
        density: WidgetDensity::Comfortable,
        ..base_pill
    };
    let no_labels_pill = PillDisplayConfig {
        show_labels: false,
        ..base_pill
    };
    let (cw, ch) = pill_dimensions(&compact_pill, true, true);
    let (sw, sh) = pill_dimensions(&base_pill, true, true);
    let (lw, lh) = pill_dimensions(&comfy_pill, true, true);
    let (nlw, nlh) = pill_dimensions(&no_labels_pill, true, true);
    assert!(cw < sw && sw < lw);
    assert!(ch < sh && sh < lh);
    assert!(nlw < sw && nlh == sh);

    let base_tb = TaskbarDisplayConfig::default();
    let compact_tb = TaskbarDisplayConfig {
        density: WidgetDensity::Compact,
        ..base_tb
    };
    let comfy_tb = TaskbarDisplayConfig {
        density: WidgetDensity::Comfortable,
        ..base_tb
    };
    let no_labels_tb = TaskbarDisplayConfig {
        show_labels: false,
        ..base_tb
    };
    let (tcw, tch) = taskbar_dimensions(&compact_tb, true, true);
    let (tsw, tsh) = taskbar_dimensions(&base_tb, true, true);
    let (tlw, tlh) = taskbar_dimensions(&comfy_tb, true, true);
    let (tnlw, tnlh) = taskbar_dimensions(&no_labels_tb, true, true);
    assert!(tcw < tsw && tsw < tlw);
    assert!(tch < tsh && tsh < tlh);
    assert!(tnlw < tsw && tnlh == tsh);

    let custom_order = WidgetMetricOrder::normalize(&[
        WidgetMetric::Network,
        WidgetMetric::Gpu,
        WidgetMetric::Cpu,
    ]);
    let (segs, n) = taskbar_compact_segments_ordered(
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_GPU),
        custom_order,
        true,
        true,
    );
    assert_eq!(n, 3);
    assert_eq!(segs[0], Some(TaskbarSegmentKind::Net));
    assert_eq!(segs[1], Some(TaskbarSegmentKind::Gpu));
    assert_eq!(segs[2], Some(TaskbarSegmentKind::Cpu));

    let (cols, cn) = taskbar_columns_ordered(
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_GPU),
        custom_order,
        true,
        true,
    );
    assert_eq!(cn, 2);
    assert_eq!(cols[0], Some(TaskbarColumn::Net));
    assert_eq!(
        cols[1],
        Some(TaskbarColumn::Pair(METRIC_GPU, Some(METRIC_CPU)))
    );

    // Network between two scalars produces 3 ordered columns (F5).
    let mid_net_order = WidgetMetricOrder::normalize(&[
        WidgetMetric::Cpu,
        WidgetMetric::Network,
        WidgetMetric::Memory,
    ]);
    let (mid_cols, mid_n) = taskbar_columns_ordered(
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_MEM),
        mid_net_order,
        true,
        true,
    );
    assert_eq!(mid_n, 3);
    assert_eq!(mid_cols[0], Some(TaskbarColumn::Pair(METRIC_CPU, None)));
    assert_eq!(mid_cols[1], Some(TaskbarColumn::Net));
    assert_eq!(mid_cols[2], Some(TaskbarColumn::Pair(METRIC_MEM, None)));

    // Card footer text stays strictly inside card height across all densities (F6).
    for density in [
        WidgetDensity::Compact,
        WidgetDensity::Standard,
        WidgetDensity::Comfortable,
    ] {
        let cspec = card_layout_spec(density);
        assert!(
            cspec.foot_text_y + cspec.foot_text_h <= cspec.h - 4.0,
            "Card footer overflow for {density:?}: {} > {}",
            cspec.foot_text_y + cspec.foot_text_h,
            cspec.h - 4.0
        );
    }

    // Vertical taskbar scales width and height with WidgetDensity (F9).
    let v_compact = TaskbarDisplayConfig {
        vertical: true,
        density: WidgetDensity::Compact,
        ..base_tb
    };
    let v_std = TaskbarDisplayConfig {
        vertical: true,
        density: WidgetDensity::Standard,
        ..base_tb
    };
    let v_comfy = TaskbarDisplayConfig {
        vertical: true,
        density: WidgetDensity::Comfortable,
        ..base_tb
    };
    let (vcw, vch) = taskbar_dimensions(&v_compact, true, true);
    let (vsw, vsh) = taskbar_dimensions(&v_std, true, true);
    let (vlw, vlh) = taskbar_dimensions(&v_comfy, true, true);
    assert!(vcw < vsw && vsw < vlw);
    assert!(vch < vsh && vsh < vlh);
}

#[test]
fn net_pair_order_respects_upload_and_download_top() {
    let rx = Some(1_887_436); // 1.8M
    let tx = Some(241_664); // 236K
    assert_eq!(
        net_pair_order(NetSpeedOrder::UploadTop, rx, tx),
        (("↑", tx), ("↓", rx))
    );
    assert_eq!(
        net_pair_order(NetSpeedOrder::DownloadTop, rx, tx),
        (("↓", rx), ("↑", tx))
    );
    assert_eq!(
        net_pair_order(NetSpeedOrder::UploadTop, None, Some(0)),
        (("↑", Some(0)), ("↓", None))
    );
    assert_eq!(
        net_pair_order(NetSpeedOrder::DownloadTop, None, Some(0)),
        (("↓", None), ("↑", Some(0)))
    );
}

#[test]
fn net_speed_order_changes_rendered_output_across_all_pill_and_taskbar_modes()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };

    // SAFETY: COM STA initialization is safe and idempotent on the test thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // SAFETY: Creating the standard Windows WIC factory after COM init.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let render_pixels = |w: f32,
                         h: f32,
                         draw_fn: &dyn Fn(&Painter, Rect, &mut String)|
     -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let px_w = w.ceil().max(1.0) as u32;
        let px_h = h.ceil().max(1.0) as u32;
        let mut painter = Painter::new(96, 100)?;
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
        // SAFETY: WIC factory and D2D factory are valid for the lifetime of this call.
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
        let bg = D2D1_COLOR_F {
            r: 0.10,
            g: 0.11,
            b: 0.12,
            a: 1.0,
        };
        painter.begin_offscreen(rt, px_w, px_h, bg)?;
        let mut buf = String::with_capacity(64);
        draw_fn(&painter, Rect::new(0.0, 0.0, w, h), &mut buf);
        painter.end_offscreen()?;

        let stride = px_w * 4;
        let mut pixels = vec![0u8; (stride * px_h) as usize];
        // SAFETY: Buffer size matches stride * px_h for the 32bpp PBGRA WIC bitmap.
        unsafe { bmp.CopyPixels(std::ptr::null(), stride, &mut pixels)? };
        Ok(pixels)
    };

    let theme = Theme::dark();
    let metrics = PillMetrics {
        cpu_pct: Some(34.0),
        mem_pct: 61.0,
        mem_used_bytes: 9_800_000_000,
        rx_bps: Some(1_887_436), // 1.8M
        tx_bps: Some(241_664),   // 236K
        gpu_pct: Some(22.0),
        npu_pct: None,
        disk_pct: Some(14.0),
        temp_celsius: Some(54),
        #[cfg(feature = "plus")]
        power_watts: Some(28.0),
        #[cfg(feature = "plus")]
        fan_rpm: Some(1200),
        #[cfg(feature = "plus")]
        fan_percent: Some(42),
        cpu_spark: [20.0; 16],
    };

    for &id in crate::theme::ThemeId::ALL {
        let face = Theme::for_theme(id, ThemeMode::Dark, theme.accent_color, None);
        for style in [PillStyle::Card, PillStyle::Ring] {
            let cfg = PillDisplayConfig {
                style,
                metrics: MonitorMetrics(METRIC_NET),
                ..Default::default()
            };
            let (w, h) = pill_dimensions_for_theme(&face, &cfg, true, true);
            let pixels = |load| {
                render_pixels(w, h, &|p, r, buf| {
                    draw_floating_pill_widget(
                        p, &face, r, &cfg, metrics, load, load, buf, None, None,
                    );
                })
            };
            assert!(
                pixels(0.0)? == pixels(99.0)?,
                "{id:?}/{style:?} network-only layout drew CPU or memory"
            );
        }
        let cfg = TaskbarDisplayConfig {
            show_tray_preview: true,
            metrics: MonitorMetrics(METRIC_NET),
            ..Default::default()
        };
        let (w, h) = taskbar_dimensions_for_theme(&face, &cfg, true, true);
        let pixels = |load| {
            render_pixels(w, h, &|p, r, buf| {
                draw_taskbar_capsule_widget(
                    p,
                    &face,
                    r,
                    &cfg,
                    PillMetrics {
                        cpu_pct: Some(load),
                        ..metrics
                    },
                    load,
                    61.0,
                    buf,
                    false,
                );
            })
        };
        assert!(
            pixels(0.0)? != pixels(100.0)?,
            "{id:?} tray preview must respond to new samples"
        );
    }

    for style in [
        PillStyle::Compact,
        PillStyle::Card,
        PillStyle::Micro,
        PillStyle::Ring,
    ] {
        let up_cfg = PillDisplayConfig {
            style,
            metrics: MonitorMetrics(velt_core::FLOATING_SUPPORTED_METRICS),
            net_speed_order: NetSpeedOrder::UploadTop,
            ..PillDisplayConfig::default()
        };
        let down_cfg = PillDisplayConfig {
            net_speed_order: NetSpeedOrder::DownloadTop,
            ..up_cfg
        };
        let (w, h) = pill_dimensions(&up_cfg, true, true);
        let up_px = render_pixels(w, h, &|p, r, buf| {
            draw_floating_pill_widget(p, &theme, r, &up_cfg, metrics, 34.0, 61.0, buf, None, None);
        })?;
        let down_px = render_pixels(w, h, &|p, r, buf| {
            draw_floating_pill_widget(
                p, &theme, r, &down_cfg, metrics, 34.0, 61.0, buf, None, None,
            );
        })?;
        assert_ne!(
            up_px, down_px,
            "Floating Pill style {style:?} must render differently for UploadTop vs DownloadTop"
        );
    }

    for (layout_mode, vertical) in [
        (TaskbarLayoutMode::CompactSingle, false),
        (TaskbarLayoutMode::DualRow, false),
        (TaskbarLayoutMode::SplitDual, false),
        (TaskbarLayoutMode::CompactSingle, true),
    ] {
        let up_cfg = TaskbarDisplayConfig {
            layout_mode,
            vertical,
            metrics: MonitorMetrics(velt_core::TASKBAR_SUPPORTED_METRICS),
            net_speed_order: NetSpeedOrder::UploadTop,
            ..TaskbarDisplayConfig::default()
        };
        let down_cfg = TaskbarDisplayConfig {
            net_speed_order: NetSpeedOrder::DownloadTop,
            ..up_cfg
        };
        let (w, h) = taskbar_dimensions(&up_cfg, true, true);
        let up_px = render_pixels(w, h, &|p, r, buf| {
            draw_taskbar_capsule_widget(p, &theme, r, &up_cfg, metrics, 34.0, 61.0, buf, false);
        })?;
        let down_px = render_pixels(w, h, &|p, r, buf| {
            draw_taskbar_capsule_widget(p, &theme, r, &down_cfg, metrics, 34.0, 61.0, buf, false);
        })?;
        assert_ne!(
            up_px, down_px,
            "Taskbar widget ({layout_mode:?}, vertical={vertical}) must render differently for UploadTop vs DownloadTop"
        );
    }

    Ok(())
}

#[test]
fn meter_fix_pill_unknown_not_zero() {
    let mut out = String::new();
    assert_eq!(fmt_pill_pct(&mut out, "C ", None, false), "C —");
    assert_eq!(fmt_pill_pct(&mut out, "", Some(0), false), "0%");
    assert_eq!(fmt_pill_pct(&mut out, "", Some(100), false), "100%");
}

#[test]
fn pill_time_constant_ema_is_frame_rate_invariant_and_clamped() {
    assert_eq!(pill_ema_alpha(0.0), 0.0);
    assert_eq!(pill_ema_alpha(-0.5), 0.0);
    assert_eq!(pill_ema_alpha(f32::NAN), 0.0);
    // At dt = tau (0.18s), alpha = 1 - e^-1 ≈ 0.6321.
    let at_tau = pill_ema_alpha(PILL_EMA_TAU_SECS);
    assert!((at_tau - (1.0 - (-1.0_f32).exp())).abs() < 1e-4);
    // Clamping dt > 1.0s yields identical alpha to dt = 1.0s.
    assert!((pill_ema_alpha(5.0) - pill_ema_alpha(1.0)).abs() < 1e-6);

    // 10 steps of 0.018s (total 0.18s) should converge identically to 1 step of 0.18s.
    let mut multi_step = 0.0_f32;
    let a_small = pill_ema_alpha(0.018);
    for _ in 0..10 {
        multi_step += (100.0 - multi_step) * a_small;
    }
    let single_step = 100.0 * pill_ema_alpha(0.18);
    assert!((multi_step - single_step).abs() < 1e-3);
}

#[test]
fn taskbar_font_scale_grows_dimensions_across_layouts_and_caps_height() {
    for mode in [
        TaskbarLayoutMode::CompactSingle,
        TaskbarLayoutMode::DualRow,
        TaskbarLayoutMode::SplitDual,
    ] {
        let base = TaskbarDisplayConfig {
            layout_mode: mode,
            font_scale_pct: 100,
            ..TaskbarDisplayConfig::default()
        };
        let medium = TaskbarDisplayConfig {
            font_scale_pct: 130,
            ..base
        };
        let large = TaskbarDisplayConfig {
            font_scale_pct: 150,
            ..base
        };
        let (w100, h100) = taskbar_dimensions(&base, true, true);
        let (w130, h130) = taskbar_dimensions(&medium, true, true);
        let (w150, h150) = taskbar_dimensions(&large, true, true);
        assert!(w130 > w100 && w150 > w130);
        assert!(h130 >= h100 && h150 >= h130 && h150 <= 44.0);
    }

    let v100 = taskbar_dimensions(
        &TaskbarDisplayConfig {
            vertical: true,
            font_scale_pct: 100,
            ..TaskbarDisplayConfig::default()
        },
        true,
        false,
    );
    let v150 = taskbar_dimensions(
        &TaskbarDisplayConfig {
            vertical: true,
            font_scale_pct: 150,
            ..TaskbarDisplayConfig::default()
        },
        true,
        false,
    );
    assert!(v150.0 > v100.0 && v150.1 > v100.1);
}

#[test]
fn taskbar_40dip_height_with_scaled_font_avoids_unnecessary_constrained_fallback() {
    for scale in [100u8, 130, 150] {
        for mode in [
            TaskbarLayoutMode::CompactSingle,
            TaskbarLayoutMode::DualRow,
            TaskbarLayoutMode::SplitDual,
        ] {
            let cfg = TaskbarDisplayConfig {
                layout_mode: mode,
                font_scale_pct: scale,
                show_tray_preview: true,
                ..TaskbarDisplayConfig::default()
            };
            let effective = taskbar_effective_layout_mode(&cfg, 40.0);
            if mode == TaskbarLayoutMode::DualRow && scale >= 130 {
                // 2 scaled rows exceed 40 DIP, so DualRow cleanly degrades to CompactSingle
                // while keeping normal layout and tray preview.
                assert_eq!(effective, TaskbarLayoutMode::CompactSingle);
            } else {
                assert_eq!(effective, mode);
            }
            // With sufficient width at standard 40 DIP taskbar height, must NOT drop into constrained.
            assert!(!taskbar_should_use_constrained(
                Theme::light(),
                &cfg,
                true,
                true,
                600.0,
                40.0
            ));
            // With insufficient width, MUST use constrained.
            assert!(taskbar_should_use_constrained(
                Theme::light(),
                &cfg,
                true,
                true,
                80.0,
                40.0
            ));
        }
    }
}

#[test]
fn pill_temp_formatter_shows_dash_when_missing_instead_of_fake_value() {
    let mut buf = String::new();
    assert_eq!(fmt_pill_temp(&mut buf, "", None, "°"), "—");
    assert_eq!(fmt_pill_temp(&mut buf, "· ", None, "°C"), "· —");
    assert_eq!(fmt_pill_temp(&mut buf, "", None, "°C"), "—");
    assert_eq!(fmt_pill_temp(&mut buf, "", Some(64), "°C"), "64°C");
    assert_eq!(fmt_pill_temp(&mut buf, "· ", Some(64), "°C"), "· 64°C");
}
