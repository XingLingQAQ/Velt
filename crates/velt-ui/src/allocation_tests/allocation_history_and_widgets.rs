//! Allocation assertions for watch/history views, pills and widget metrics.

use super::*;

#[test]
fn nonempty_watch_cache_updates_after_sample_361_and_metric_program_run_switches()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::History;
        ui.history_view_mode = HistoryViewMode::ProcessWatch;
        let mut state = AppState::new();
        let mut process = watch_process();
        let now = now_unix_secs();
        state
            .process_watch
            .toggle_watch(&process.exe_path, &process.name, Some(&process), now)?;
        for _ in 1..360 {
            state
                .process_watch
                .record_snapshot(std::slice::from_ref(&process), now);
        }
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert_eq!(ui.watch_series.len(), 360);
        assert!(ui.watch_series.iter().all(|&value| value == 25.0));
        let before = ui.watch_revision;
        assert_eq!(ui.painter.chart_revision(2), Some(before));

        process.cpu_percent = 40.0;
        state
            .process_watch
            .record_snapshot(std::slice::from_ref(&process), now);
        ui.paint(hwnd, &state);
        assert_eq!(ui.watch_series.len(), 360);
        assert_eq!(ui.watch_series.last(), Some(&40.0));
        assert!(ui.watch_revision > before);
        assert_eq!(ui.painter.chart_revision(2), Some(ui.watch_revision));
        let before = ui.watch_revision;
        ui.watch_metric = WatchMetric::Gpu;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(ui.watch_series.iter().all(|&value| value == 75.0));
        assert!(ui.watch_revision > before);
        assert_eq!(ui.painter.chart_revision(2), Some(ui.watch_revision));

        let mut other = process.clone();
        other.name = "other.exe".into();
        other.exe_path = Arc::from("C:\\Apps\\other.exe");
        other.pid += 1;
        other.gpu_percent = 12.0;
        state
            .process_watch
            .toggle_watch(&other.exe_path, &other.name, Some(&other), now)?;
        state
            .process_watch
            .record_snapshot(&[process.clone(), other.clone()], now);
        let before = ui.watch_revision;
        ui.watch_selected_prog = 1;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert_eq!(ui.watch_series, [12.0, 12.0]);
        assert!(ui.watch_revision > before);
        assert_eq!(ui.painter.chart_revision(2), Some(ui.watch_revision));

        other.create_time += 1;
        other.gpu_percent = 90.0;
        state.process_watch.record_snapshot(&[other.clone()], now);
        state.process_watch.record_snapshot(&[other], now);
        let before = ui.watch_revision;
        ui.watch_selected_run = 1;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert_eq!(ui.watch_series, [90.0, 90.0]);
        assert!(ui.watch_revision > before);
        assert_eq!(ui.painter.chart_revision(2), Some(ui.watch_revision));
        Ok(())
    })
}

#[test]
fn zoomed_and_empty_history_frames_reuse_labels_and_geometry()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::History;
        let now = now_unix_secs();
        ui.set_history(
            [600, 300, 60]
                .into_iter()
                .map(|age| HistoryPoint {
                    timestamp_secs: now - age,
                    cpu_percent: 25.0,
                    memory_percent: 40.0,
                    disk_kbps: Some(0),
                    cpu_source: Default::default(),
                    net_adapter_luid: None,
                    net_kbps: Some(0),
                    top_processes: Default::default(),
                })
                .collect::<Vec<_>>()
                .into(),
        );
        let state = AppState::new();
        for range in [(now - 900, now), (now - 3600, now - 1800)] {
            ui.set_history_zoom(Some(range));
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            assert!(ui.history_plot.w > 0.0);
        }
        assert!(ui.history_cpu.is_empty());
        Ok(())
    })
}

#[test]
fn pill_styles_and_constrained_dpi_viewports_have_zero_allocation_steady_frames()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::pill::{
        FloatingPillView, PillDisplayConfig, PillMetrics, PillStyle, TaskbarDisplayConfig,
        pill_dimensions, taskbar_dimensions,
    };
    let metrics = PillMetrics {
        cpu_pct: Some(25.0),
        mem_pct: 42.0,
        mem_used_bytes: 14_170_000_000,
        rx_bps: Some(123456),
        tx_bps: Some(9876543),
        gpu_pct: Some(70.0),
        npu_pct: Some(8.0),
        disk_pct: Some(14.0),
        temp_celsius: Some(52),
        #[cfg(feature = "plus")]
        power_watts: Some(28.0),
        #[cfg(feature = "plus")]
        fan_rpm: Some(1200),
        #[cfg(feature = "plus")]
        fan_percent: Some(42),
        cpu_spark: [25.0; 16],
    };
    for dpi in [96, 144, 192] {
        let scale = dpi as f32 / 96.0;
        for style in [
            PillStyle::Compact,
            PillStyle::Card,
            PillStyle::Micro,
            PillStyle::Ring,
        ] {
            for constrained in [false, true] {
                let mut cfg = PillDisplayConfig {
                    style,
                    metrics: velt_core::MonitorMetrics::from_bits(velt_core::METRIC_ALL_MASK),
                    ..Default::default()
                };
                let (w, h) = if constrained {
                    (48.0, 22.0)
                } else {
                    pill_dimensions(&cfg, true, true)
                };
                let width = (w * scale).round() as i32;
                let height = (h * scale).round() as i32;
                with_render_window(width, height, |hwnd| {
                    let mut view = FloatingPillView::new(dpi, Theme::light())?;
                    view.set_render_preference(RenderPreference::Software);
                    for theme in [Theme::light(), Theme::dark()] {
                        view.theme = theme;
                        for unit in [ByteUnit::Legacy, ByteUnit::BinaryIec, ByteUnit::DecimalSi] {
                            cfg.byte_unit = unit;
                            assert_warmed_no_alloc(|| view.paint(hwnd, &cfg, metrics));
                        }
                    }
                    assert!((view.width - width as f32 / scale).abs() < 0.01);
                    assert!((view.height - height as f32 / scale).abs() < 0.01);
                    Ok(())
                })?;
            }
        }
        for (layout_mode, vertical, constrained) in [
            (velt_core::TaskbarLayoutMode::CompactSingle, false, false),
            (velt_core::TaskbarLayoutMode::DualRow, false, false),
            (velt_core::TaskbarLayoutMode::SplitDual, false, false),
            (velt_core::TaskbarLayoutMode::CompactSingle, false, true),
            (velt_core::TaskbarLayoutMode::CompactSingle, true, false),
        ] {
            let mut tb_cfg = TaskbarDisplayConfig {
                metrics: velt_core::MonitorMetrics::from_bits(velt_core::METRIC_ALL_MASK),
                layout_mode,
                vertical,
                ..Default::default()
            };
            let (w, h) = if constrained {
                (64.0, 24.0)
            } else {
                taskbar_dimensions(&tb_cfg, true, true)
            };
            let width = (w * scale).round() as i32;
            let height = (h * scale).round() as i32;
            with_render_window(width, height, |hwnd| {
                let mut view = FloatingPillView::new(dpi, Theme::light())?;
                view.set_render_preference(RenderPreference::Software);
                for dark_taskbar in [false, true] {
                    tb_cfg.dark_taskbar = dark_taskbar;
                    for unit in [ByteUnit::Legacy, ByteUnit::BinaryIec, ByteUnit::DecimalSi] {
                        tb_cfg.byte_unit = unit;
                        assert_warmed_no_alloc(|| view.paint_taskbar(hwnd, &tb_cfg, metrics));
                    }
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn npu_history_navigation_and_submenu_remain_clickable_at_480_dip()
-> Result<(), Box<dyn std::error::Error>> {
    for dpi in [96, 144, 192] {
        let scale = dpi as f32 / 96.0;
        let width = (1000.0 * scale) as i32;
        let height = (480.0 * scale) as i32;
        with_render_window(width, height, |hwnd| {
            let mut ui = VeltUi::new(dpi)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize(width as u32, height as u32, dpi);
            ui.set_active_tab(ActiveTab::Performance);
            let mut state = AppState::new();
            state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
                timestamp_ms: 1000,
                summary: velt_core::SystemSummary {
                    npus: vec![velt_core::NpuAdapterSample {
                        luid: 1,
                        name: "NPU".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                processes: Vec::new(),
                ports: Vec::new(),
            }));
            ui.paint(hwnd, &state);
            // Horizontal hardware strip fits all 7 tabs (including NPU and History) without vertical scroll.
            assert_eq!(ui.perf_nav_scroll.content_h, 0.0);
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            let history = ui
                .hit_regions
                .iter()
                .find(|hit| hit.action == UiAction::SelectMetric(PerfMetric::History))
                .expect("History must be directly clickable in the horizontal hardware strip")
                .rect;
            assert!(history.h >= 32.0);
            for y in [history.y + 1.0, history.y + history.h - 1.0] {
                assert_eq!(
                    ui.hit_test(history.x + history.w * 0.5, y),
                    UiAction::SelectMetric(PerfMetric::History)
                );
            }

            for x in [120.0, 900.0] {
                ui.rclick_regions.clear();
                ui.context_titles = "sample.exe".into();
                ui.rclick_regions.push(RClickRegion {
                    rect: Rect::new(0.0, 0.0, 1000.0, 480.0),
                    title: 0..ui.context_titles.len(),
                    target: ContextTarget::Process {
                        pid: 7777,
                        create_time: 42,
                        has_children: false,
                        is_expanded: false,
                        is_suspended: false,
                        has_exe: true,
                        has_window: false,
                        is_watched: false,
                        is_explorer: false,
                    },
                });
                assert!(ui.open_context_menu_at(x, 200.0));
                ui.menu_progress = 1.0;
                let parent_idx = ui
                    .context_menu
                    .items
                    .iter()
                    .position(|item| item.label == "性能与调度")
                    .unwrap();
                assert!(ui.open_context_submenu(parent_idx));
                ui.paint(hwnd, &state);
                let sub = ui.context_menu.submenu_rect.unwrap();
                assert!(sub.y >= MENU_MARGIN && sub.y + sub.h <= 480.0 - MENU_MARGIN);
                let parent = ui
                    .context_menu
                    .parent_item_rect(parent_idx, 1000.0, 480.0, 0.0, 1.0)
                    .unwrap();
                let anchor = (parent.x + parent.w * 0.5, parent.y + parent.h * 0.5);
                ui.update_hover(anchor.0, anchor.1);
                let edge = if sub.x > anchor.0 {
                    sub.x
                } else {
                    sub.x + sub.w
                };
                ui.update_hover(
                    anchor.0 + (edge - anchor.0) * 0.6,
                    anchor.1 + (sub.y + sub.h - anchor.1) * 0.4,
                );
                assert_eq!(ui.context_menu.active_submenu, Some(parent_idx));
                let parent_scroll = ui.context_menu_scroll;
                assert!(ui.scroll_at(sub.x + sub.w * 0.5, sub.y + 20.0, -100.0, 0));
                assert_eq!(ui.context_menu_scroll, parent_scroll);
                assert!(ui.context_menu.submenu_scroll_y > 0.0);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                let last = ui
                    .hit_regions
                    .iter()
                    .find(|hit| hit.action == UiAction::AddProcessRulePid(7777))
                    .expect("last submenu item must be reachable")
                    .rect;
                assert_eq!(last.h, MENU_ITEM_H);
                assert!(last.y >= sub.y && last.y + last.h <= sub.y + sub.h);
                assert_eq!(
                    ui.hit_test(last.x + 10.0, last.y + last.h - 1.0),
                    UiAction::AddProcessRulePid(7777)
                );
                let main = ui.context_menu.compute_main_rect(1000.0, 480.0, 1.0).0;
                ui.scroll_at(main.x + 10.0, main.y + 20.0, -1.0, 0);
                assert_eq!(
                    ui.context_menu.submenu_scroll_y,
                    (ContextMenuState::compute_items_height(
                        &ui.context_menu.items[parent_idx].submenu
                    ) + MENU_PAD * 2.0
                        - sub.h)
                        .max(0.0)
                );
                ui.close_context_menu();
                assert_eq!(ui.context_menu.submenu_scroll_y, 0.0);
                assert!(ui.context_menu.submenu_anchor.is_none());
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn memory_tooltips_and_smart_transfer_totals_reuse_format_buffers()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: velt_core::SystemSummary {
                memory_total_bytes: 16 << 30,
                memory_used_bytes: 10 << 30,
                memory_compressed_bytes: Some(0),
                ..Default::default()
            },
            processes: Vec::new(),
            ports: Vec::new(),
        }));
        ui.memory_overview = MemoryOverview {
            phys_total_bytes: 16 << 30,
            phys_used_bytes: 10 << 30,
            system_cache_bytes: 3 << 30,
            compressed_bytes: Some(2 << 30),
            ..Default::default()
        };
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::Memory;
        let panel = Rect::new(20.0, 44.0, 1100.0, 680.0);
        // Warm once to locate the rendered memory composition bar.
        ui.painter.begin(hwnd, Theme::light().panel).unwrap();
        ui.hit_regions.clear();
        ui.draw_performance_tab(panel, &state);
        ui.painter.end();
        ui.hover_pos = (
            ui.mem_comp_rect.x + ui.mem_comp_rect.w * 0.25,
            ui.mem_comp_rect.y + ui.mem_comp_rect.h * 0.5,
        );
        for theme in [Theme::light(), Theme::dark()] {
            ui.theme = theme;
            assert_warmed_no_alloc(|| {
                ui.painter.begin(hwnd, theme.panel).unwrap();
                ui.hit_regions.clear();
                ui.draw_performance_tab(panel, &state);
                ui.painter.end();
            });
            assert_eq!(
                ui.mem_comp_targets[1], 0.0,
                "sampled zero must not use stale compression"
            );
        }
        let mut pending = (**state.latest.as_ref().unwrap()).clone();
        pending.summary.telemetry_pending = true;
        pending.summary.memory_compressed_bytes = Some(2 << 30);
        state.apply_snapshot(Arc::new(pending));
        assert_warmed_no_alloc(|| {
            ui.painter.begin(hwnd, ui.theme.panel).unwrap();
            ui.hit_regions.clear();
            ui.draw_performance_tab(panel, &state);
            ui.painter.end();
        });
        assert_eq!(ui.mem_comp_targets[1], 0.0);
        assert!(ui.fmt_buf.contains("已压缩内存: —"));
        ui.hover_pos = (-1.0, -1.0);
        ui.active_metric = PerfMetric::Disk;
        ui.disk_smart_view = true;
        ui.disk_smart_health = vec![
            velt_core::DiskSmartHealth {
                drive_index: 0,
                model: "Test NVMe 0".into(),
                protocol: velt_core::DiskBusProtocol::Nvme,
                status: velt_core::SmartHealthStatus::Healthy,
                status_detail: String::new(),
                remaining_life_percent: Some(99),
                temperature_celsius: Some(34),
                power_on_hours: Some(123),
                power_cycles: Some(45),
                data_read_bytes: Some(123 << 30),
                data_written_bytes: Some(45 << 30),
                media_errors: Some(0),
            },
            velt_core::DiskSmartHealth {
                drive_index: 1,
                model: "Test NVMe 1".into(),
                protocol: velt_core::DiskBusProtocol::Nvme,
                status: velt_core::SmartHealthStatus::Healthy,
                status_detail: String::new(),
                remaining_life_percent: Some(97),
                temperature_celsius: Some(38),
                power_on_hours: Some(210),
                power_cycles: Some(60),
                data_read_bytes: Some(256 << 30),
                data_written_bytes: Some(90 << 30),
                media_errors: Some(0),
            },
        ];
        for (read, written) in [
            (Some(123 << 30), Some(45 << 30)),
            (Some(123 << 30), None),
            (None, Some(45 << 30)),
        ] {
            let health = &mut ui.disk_smart_health[0];
            health.data_read_bytes = read;
            health.data_written_bytes = written;
            assert_warmed_no_alloc(|| {
                ui.painter.begin(hwnd, ui.theme.panel).unwrap();
                ui.hit_regions.clear();
                ui.draw_performance_tab(panel, &state);
                ui.painter.end();
                assert!(ui.perf_text.is_some());
                for action in [
                    UiAction::RefreshDiskSmart,
                    UiAction::SetDiskViewSmart(false),
                    UiAction::SetDiskViewSmart(true),
                ] {
                    assert!(
                        ui.hit_regions.iter().any(|r| r.action == action),
                        "SMART controls must survive every frame"
                    );
                }
            });
        }
        Ok(())
    })
}

#[test]
fn per_nic_updates_and_warmed_network_frames_do_not_allocate()
-> Result<(), Box<dyn std::error::Error>> {
    use velt_core::{NetworkAdapterSample, SystemSnapshot, SystemSummary};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden window until all paint calls finish.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt NIC allocation test"),
            WS_POPUP,
            0,
            0,
            1240,
            780,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        let sample = Arc::new(SystemSnapshot {
            timestamp_ms: 1000,
            summary: SystemSummary {
                net_adapters: (1..=3)
                    .map(|luid| NetworkAdapterSample {
                        luid,
                        name: format!("网卡 {luid}"),
                        description: "网络适配器".into(),
                        is_hardware: luid < 3,
                        is_default_egress: luid == 3,
                        rx_bytes_per_sec: luid * 65536,
                        tx_bytes_per_sec: luid * 32768,
                        link_speed_bps: 1_000_000_000,
                    })
                    .collect(),
                ..Default::default()
            },
            processes: Vec::new(),
            ports: Vec::new(),
        });
        state.apply_snapshot(sample.clone());
        let samples: Vec<_> = (2..=126)
            .map(|second| {
                let mut next = (*sample).clone();
                next.timestamp_ms = second * 1000;
                Arc::new(next)
            })
            .collect();
        COUNT.with(|count| count.set(Some(0)));
        for next in &samples {
            state.apply_snapshot(next.clone());
        }
        let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
        assert_eq!(allocations, 0, "steady per-NIC history updates");
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::Network;
        for theme in [Theme::light(), Theme::dark()] {
            ui.theme = theme;
            for selected in [None, Some(1), Some(3), Some(2), Some(1), Some(999)] {
                state.select_net_adapter(selected);
                ui.paint(hwnd, &state);
                ui.paint(hwnd, &state);
                COUNT.with(|count| count.set(Some(0)));
                for _ in 0..3 {
                    ui.paint(hwnd, &state);
                }
                let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
                assert_eq!(
                    allocations, 0,
                    "network frames after selecting {selected:?}"
                );
            }
        }
        Ok(())
    })();
    // SAFETY: rendering has finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn telemetry_units_permissions_and_disk_availability_preserve_allocation_free_frames()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.show_col_disk = true;
        ui.show_col_net = true;
        let mut state = AppState::new();
        let mut process = watch_process();
        process.disk_bytes_per_sec = 4096;
        process.net_bps = 0;
        let mut snap = velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: velt_core::SystemSummary {
                disk_total_bytes_per_sec: 4096,
                memory_used_bytes: 1_048_576,
                memory_total_bytes: 2_097_152,
                net_rx_bytes_per_sec: 4096,
                process_net_access_denied: true,
                network_status: velt_core::SampleStatus::Ready,
                ..Default::default()
            },
            processes: vec![process],
            ports: Vec::new(),
        };
        for unit in [ByteUnit::Legacy, ByteUnit::BinaryIec, ByteUnit::DecimalSi] {
            ui.byte_unit = unit;
            for available in [false, true] {
                snap.summary.disk_throughput_available = available;
                snap.summary.disk_active_available = available;
                state.apply_snapshot(Arc::new(snap.clone()));
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
                if ui.uses_left_nav() {
                    assert_eq!(
                        crate::themes::shared::pages::performance::disk_rate(&state, &snap.summary),
                        available.then_some(4096)
                    );
                    assert_eq!(ui.byte_unit, unit);
                    continue;
                }
                assert_eq!(
                    ui.kpi_text[2].1,
                    if available {
                        format_rate_unit(4096, unit)
                    } else {
                        "—".into()
                    }
                );
                assert_eq!(ui.kpi_text[0].0, "0.0%");
                assert!(ui.kpi_text[3].1.contains("管理员权限"));
                assert_eq!(ui.kpi_text[1].0, format_mem_unit(1_048_576, unit));
            }
        }
        Ok(())
    })
}

#[test]
fn disk_performance_distinguishes_unavailable_idle_and_disconnected_samples()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::Disk;
        let mut state = AppState::new();
        let mut snap = velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: velt_core::SystemSummary {
                disks: vec![velt_core::DiskSample {
                    instance: "1 D:".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            processes: Vec::new(),
            ports: Vec::new(),
        };
        for available in [false, true] {
            for rate in [0, 4096] {
                snap.summary.disk_active_available = available;
                snap.summary.disk_throughput_available = available;
                snap.summary.disk_total_bytes_per_sec = rate;
                snap.summary.disks[0].active_available = available;
                snap.summary.disks[0].throughput_available = available;
                snap.summary.disks[0].read_bytes_per_sec = rate;
                state.apply_snapshot(Arc::new(snap.clone()));
                for selected in [None, Some("1 D:".to_owned())] {
                    state.select_disk(selected);
                    assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
                    if ui.uses_left_nav() {
                        assert_eq!(
                            crate::themes::shared::pages::performance::disk_rate(
                                &state,
                                &snap.summary
                            ),
                            available.then_some(rate)
                        );
                        continue;
                    }
                    let (_, big, _, stats) = ui.perf_text.as_ref().unwrap();
                    let expected = if available {
                        format_rate_unit(rate, ui.byte_unit)
                    } else {
                        "—".into()
                    };
                    assert_eq!(big, &expected);
                    assert_eq!(stats[1].1, expected);
                    assert_eq!(stats[0].1, if available { "0.0%" } else { "—" });
                }
            }
        }
        snap.summary.disks.clear();
        snap.summary.disk_throughput_available = false;
        snap.summary.disk_active_available = false;
        state.apply_snapshot(Arc::new(snap.clone()));
        assert_eq!(state.selected_disk_instance.as_deref(), Some("1 D:"));
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        if ui.uses_left_nav() {
            assert_eq!(
                crate::themes::shared::pages::performance::disk_rate(&state, &snap.summary),
                None
            );
        }
        if !ui.uses_left_nav() {
            let (title, big, _, stats) = ui.perf_text.as_ref().unwrap();
            assert!(!title.contains("1 D:"));
            assert_eq!(big, "—");
            assert!(stats.iter().all(|(_, value)| value == "—"));
        }
        snap.timestamp_ms += 1_000;
        snap.summary.disks.push(velt_core::DiskSample {
            instance: "0 C:".to_owned(),
            ..Default::default()
        });
        state.apply_snapshot(Arc::new(snap));
        assert!(state.selected_disk_instance.is_none());
        Ok(())
    })
}

#[test]
fn small_disk_rates_keep_nonzero_values_without_allocating() {
    let mut buf = String::with_capacity(64);
    for (unit, expected) in [
        (ByteUnit::Legacy, "4 KB/s"),
        (ByteUnit::BinaryIec, "4 KiB/s"),
        (ByteUnit::DecimalSi, "4 kB/s"),
    ] {
        assert_eq!(format_rate_unit_into(&mut buf, 4096, unit), expected);
        COUNT.with(|count| count.set(Some(0)));
        for bytes in [0, 1, 512, 1023, 1024, 4096, 51_199, 1_048_576] {
            let text = format_rate_unit_into(&mut buf, bytes, unit);
            assert!(!text.is_empty());
            if bytes > 0 {
                assert!(!text.starts_with("0 "));
            }
        }
        let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
        assert_eq!(allocations, 0);
    }
}
