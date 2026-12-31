//! Allocation assertions for warmed process, onboarding, WebView2 and metric-order frames.

use super::*;

#[test]
fn warmed_frames_do_not_allocate_rust_heap_storage() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden render window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt allocation test"),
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
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        let mut state = AppState::new();
        let mut collector = velt_core::SystemCollector::new()?;
        state.apply_snapshot(Arc::new(collector.collect()?));
        state.search_query = "a".into();
        for tab in [
            ActiveTab::Processes,
            ActiveTab::Services,
            ActiveTab::Startup,
            ActiveTab::Users,
            ActiveTab::Performance,
            ActiveTab::Hunter,
            ActiveTab::Settings,
        ] {
            ui.set_active_tab(tab);
            if tab == ActiveTab::Services {
                ui.set_services(velt_core::list_services()?);
            }
            if tab == ActiveTab::Startup {
                ui.set_startups(velt_core::list_startup_items()?);
            }
            if tab == ActiveTab::Users {
                ui.set_sessions(velt_core::list_user_sessions()?);
            }
            ui.hunter_mode = HunterMode::Port;
            ui.paint(hwnd, &state);
            ui.paint(hwnd, &state);
            COUNT.with(|count| count.set(Some(0)));
            ui.paint(hwnd, &state);
            let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
            assert_eq!(allocations, 0, "{tab:?} steady frame");
        }
        ui.set_active_tab(ActiveTab::Performance);
        ui.set_history(
            (0..120)
                .map(|i| HistoryPoint {
                    timestamp_secs: now_unix_secs().saturating_sub(120 - i),
                    cpu_percent: i as f32 / 2.0,
                    memory_percent: 42.0,
                    disk_kbps: Some(2048),
                    cpu_source: Default::default(),
                    net_adapter_luid: None,
                    net_kbps: Some(1024),
                    top_processes: Default::default(),
                })
                .collect::<Vec<_>>()
                .into(),
        );
        // The minute boundary invalidates history aggregates. Keep the sampled window
        // fixed while measuring renders of an unchanged frame.
        let end = ui.history_points.last().unwrap().timestamp_secs;
        ui.history_zoom_range = Some((end.saturating_sub(3600), end));
        for metric in [
            PerfMetric::Cpu,
            PerfMetric::Memory,
            PerfMetric::Network,
            PerfMetric::Disk,
            PerfMetric::Gpu,
            PerfMetric::History,
        ] {
            ui.active_metric = metric;
            ui.cpu_grid_mode = true;
            ui.paint(hwnd, &state);
            ui.paint(hwnd, &state);
            COUNT.with(|count| count.set(Some(0)));
            ui.paint(hwnd, &state);
            let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
            assert_eq!(allocations, 0, "{metric:?} steady frame");
        }
        ui.set_active_tab(ActiveTab::Processes);
        state.mode = ViewMode::Pro;
        state.search_query.clear();
        let pid = std::process::id();
        state.select_process(pid);
        ui.selected_detail = Some(velt_core::inspect_process(pid)?);
        let (pid, created) = state.selected_process.unwrap();
        ui.selected_working_directory = Some((
            velt_core::ProcessKey::new(pid, created),
            velt_core::WorkingDirectory::Path(
                r"D:\Workspaces\客户 项目\development\web\packages\dashboard\frontend".into(),
            ),
        ));
        ui.drawer_open = true;
        ui.selected_threads = velt_core::inspect_process_threads(pid)?;
        ui.selected_modules = velt_core::inspect_process_modules(pid)?;
        ui.selected_handles = velt_core::inspect_process_handles(pid, &[])?;
        ui.drawer_progress = 1.0;
        for tab in [
            DrawerTab::Overview,
            DrawerTab::Modules,
            DrawerTab::ThreadsHandles,
        ] {
            state.drawer_tab = tab;
            ui.paint(hwnd, &state);
            ui.paint(hwnd, &state);
            if tab == DrawerTab::Overview {
                std::thread::sleep(std::time::Duration::from_millis(1100));
            }
            COUNT.with(|count| count.set(Some(0)));
            ui.paint(hwnd, &state);
            let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
            assert_eq!(allocations, 0, "{tab:?} steady drawer frame");
        }
        ui.palette_open = true;
        ui.palette_progress = 1.;
        ui.palette_input = "velt".into();
        ui.paint(hwnd, &state);
        ui.paint(hwnd, &state);
        COUNT.with(|count| count.set(Some(0)));
        ui.paint(hwnd, &state);
        let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
        assert_eq!(allocations, 0, "command palette steady frame");
        Ok(())
    })();
    // SAFETY: all paint calls finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn scrolled_grouped_process_list_frames_do_not_allocate() -> Result<(), Box<dyn std::error::Error>>
{
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden render window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt scroll allocation test"),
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
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Processes);

        let mut processes = Vec::with_capacity(260);
        let sample_icon = velt_core::IconPixels {
            width: 16,
            height: 16,
            rgba: vec![200; 16 * 16 * 4],
        };
        for i in 0..260u32 {
            let category = match i % 3 {
                0 => velt_core::ProcessCategory::App,
                1 => velt_core::ProcessCategory::Background,
                _ => velt_core::ProcessCategory::Windows,
            };
            let group = match category {
                velt_core::ProcessCategory::App => velt_core::ProcessGroup::App,
                velt_core::ProcessCategory::Background => velt_core::ProcessGroup::Background,
                velt_core::ProcessCategory::Windows => velt_core::ProcessGroup::System,
            };
            let exe = format!("C:\\Apps\\proc_{i:03}.exe");
            ui.accept_icon(&exe, Some(sample_icon.clone()));
            processes.push(velt_core::ProcessSample {
                pid: 2000 + i,
                ppid: 4,
                name: format!("proc_{i:03}.exe"),
                group,
                cpu_percent: (i % 15) as f32 * 0.5,
                private_working_set: (300 - i) as u64 * 1024 * 1024,
                working_set_size: 0,
                disk_bytes_per_sec: (i as u64) * 1024,
                net_bps: 0,
                threads: 4,
                handles: 48,
                priority_base: 8,
                is_suspended: false,
                session_id: 1,
                commit_bytes: (300 - i) as u64 * 1024 * 1024,
                kernel_percent: 0.2,
                user_percent: 0.3,
                read_total_bytes: 0,
                write_total_bytes: 0,
                create_time: 100,
                exe_path: Arc::from(exe.as_str()),
                file_description: Arc::from(""),
                window_title: String::new(),
                subprocess_role: None,
                semantic_tag: if i % 4 == 0 {
                    velt_core::SemanticTag::Builtin(velt_core::SemanticTagKind::Renderer)
                } else {
                    velt_core::SemanticTag::None
                },
                user: Arc::from("User"),
                arch: "x64".to_owned(),
                integrity: "中".to_owned(),
                is_efficiency_mode: i % 5 == 0,
                is_hung: false,
                has_visible_window: category == velt_core::ProcessCategory::App,
                category,
                gpu_percent: 0.0,
                context_switches: 0,
                hard_faults: 0,
                paged_pool_bytes: 0,
                non_paged_pool_bytes: 0,
                gpu_dedicated_bytes: 0,
                gpu_shared_bytes: 0,
                command_line: Arc::from(""),
                file_version: Arc::from(""),
                webview_host_name: Arc::from(""),
                webview_host_exe_path: Arc::from(""),
            });
        }

        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: velt_core::SystemSummary::default(),
            processes,
            ports: Vec::new(),
        }));

        // Warm caches across the full scroll range.
        ui.paint(hwnd, &state);
        while ui.scroll(-1.0, 0) {
            ui.list_scroll.offset = ui.list_scroll.target;
            ui.paint(hwnd, &state);
        }
        assert!(ui.scroll_to_edge(false, 0));
        ui.paint(hwnd, &state);

        // Steady-state scroll sweep must incur zero Rust heap allocations per frame.
        let mut frames = 0usize;
        while ui.scroll(-1.0, 0) {
            COUNT.with(|count| count.set(Some(0)));
            let _ = ui.tick_animations(&state);
            ui.paint(hwnd, &state);
            let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
            assert_eq!(allocations, 0, "scroll frame {frames}");
            frames += 1;
        }
        assert!(frames >= 10);
        Ok(())
    })();
    // SAFETY: all paint calls finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn extra_process_columns_warmed_frames_do_not_allocate() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(RenderPreference::Software);
    ui.resize(1600, 900, 96);
    ui.proc_extra_cols = velt_core::EXTRA_COL_ALL_MASK;

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("velt_extra_cols_alloc_test"),
            WS_POPUP,
            0,
            0,
            1600,
            900,
            None,
            None,
            None,
            None,
        )?
    };
    let result: Result<(), Box<dyn std::error::Error>> = {
        let mut processes = Vec::new();
        for i in 0..24u32 {
            processes.push(velt_core::ProcessSample {
                pid: 2000 + i,
                ppid: 4,
                name: format!("extra_{i}.exe"),
                group: velt_core::ProcessGroup::App,
                cpu_percent: 2.5,
                private_working_set: 64 * 1024 * 1024,
                working_set_size: 0,
                disk_bytes_per_sec: 1024 * 1024,
                net_bps: 4096,
                threads: 4,
                handles: 80,
                priority_base: 8,
                is_suspended: false,
                session_id: 1,
                commit_bytes: 96 * 1024 * 1024,
                kernel_percent: 0.5,
                user_percent: 2.0,
                read_total_bytes: 0,
                write_total_bytes: 0,
                create_time: 133_000_000_000_000_000,
                exe_path: Arc::from("C:\\App\\extra.exe"),
                file_description: Arc::from("Extra App"),
                window_title: String::new(),
                subprocess_role: None,
                semantic_tag: velt_core::SemanticTag::None,
                user: Arc::from("User"),
                arch: "x64".to_owned(),
                integrity: "高".to_owned(),
                is_efficiency_mode: false,
                is_hung: false,
                has_visible_window: true,
                category: velt_core::ProcessCategory::App,
                gpu_percent: 1.5,
                context_switches: 12_345,
                hard_faults: 3,
                paged_pool_bytes: 256 * 1024,
                non_paged_pool_bytes: 64 * 1024,
                gpu_dedicated_bytes: 128 * 1024 * 1024,
                gpu_shared_bytes: 32 * 1024 * 1024,
                command_line: Arc::from("\"C:\\App\\extra.exe\" --flag"),
                file_version: Arc::from("1.2.3.4"),
                webview_host_name: Arc::from(""),
                webview_host_exe_path: Arc::from(""),
            });
        }
        let mut state = AppState::new();
        state.mode = velt_state::ViewMode::Pro;
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: velt_core::SystemSummary::default(),
            processes,
            ports: Vec::new(),
        }));
        for _ in 0..4 {
            let _ = ui.tick_animations(&state);
            ui.paint(hwnd, &state);
        }
        for frame in 0..8 {
            COUNT.with(|count| count.set(Some(0)));
            let _ = ui.tick_animations(&state);
            ui.paint(hwnd, &state);
            let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
            assert_eq!(allocations, 0, "extra cols frame {frame}");
        }
        Ok(())
    };
    // SAFETY: all paint calls finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn onboarding_wizard_steps_have_zero_allocation_steady_frames()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1280, 800, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1280, 800, 96);
        let state = AppState::default();

        for dark in [false, true] {
            ui.theme = if dark {
                theme::Theme::dark()
            } else {
                theme::Theme::light()
            };
            ui.open_onboarding();
            for step in 0..onboarding::ONBOARDING_STEP_COUNT {
                ui.onboarding_step = step;
                assert_warmed_no_alloc(|| {
                    let _ = ui.tick_animations(&state);
                    ui.paint(hwnd, &state);
                });
            }
        }
        ui.close_onboarding();
        Ok(())
    })
}

#[test]
fn webview2_host_groups_and_overview_drawer_have_zero_allocation_steady_frames()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1280, 800, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1280, 800, 96);

        let sample_icon = velt_core::IconPixels {
            width: 16,
            height: 16,
            rgba: vec![0xD0; 16 * 16 * 4],
        };
        let host_a_exe = r"C:\Apps\Notion\Notion.exe";
        let host_b_exe = r"C:\Apps\Teams\ms-teams.exe";
        let wv_exe = r"C:\EdgeWebView\msedgewebview2.exe";
        ui.accept_icon(host_a_exe, Some(sample_icon.clone()));
        ui.accept_icon(host_b_exe, Some(sample_icon.clone()));
        ui.accept_icon(wv_exe, Some(sample_icon));

        let make_wv = |pid: u32, host: &str, host_exe: &str, mem_mb: u64| {
            let mut p = watch_process();
            p.pid = pid;
            p.name = "msedgewebview2.exe".to_owned();
            p.exe_path = Arc::from(wv_exe);
            p.file_description = Arc::from("Microsoft Edge WebView2");
            p.private_working_set = mem_mb * 1024 * 1024;
            p.working_set_size = mem_mb * 1024 * 1024;
            p.webview_host_name = Arc::from(host);
            p.webview_host_exe_path = Arc::from(host_exe);
            p
        };

        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: velt_core::SystemSummary::default(),
            processes: vec![
                make_wv(201, "Notion", host_a_exe, 240),
                make_wv(202, "Notion", host_a_exe, 180),
                make_wv(301, "Microsoft Teams", host_b_exe, 320),
                make_wv(302, "Microsoft Teams", host_b_exe, 210),
                make_wv(401, "", "", 90),
            ],
            ports: Vec::new(),
        }));
        state.select_process(301);
        ui.drawer_open = true;
        ui.drawer_progress = 1.0;

        assert_warmed_no_alloc(|| {
            let _ = ui.tick_animations(&state);
            ui.paint(hwnd, &state);
        });
        Ok(())
    })
}

#[test]
fn widget_metric_order_card_rows_and_controls_align_within_card_bounds()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        let state = AppState::new();

        for (category, is_taskbar, supported_mask) in [
            (1usize, false, velt_core::FLOATING_SUPPORTED_METRICS),
            (2usize, true, velt_core::TASKBAR_SUPPORTED_METRICS),
        ] {
            let expected_rows = supported_mask.count_ones() as usize;
            ui.set_settings_category(category);
            ui.paint(hwnd, &state);

            let order = ui.widget_metric_order;
            let visible_metrics: Vec<velt_core::WidgetMetric> = order
                .as_slice()
                .iter()
                .copied()
                .filter(|m| (m.bit() & supported_mask) != 0)
                .collect();
            assert_eq!(visible_metrics.len(), expected_rows);

            let row_h = if ui.is_fluent() { 48.0 } else { 42.0 };
            let expected_card_h = expected_rows as f32 * row_h;
            let bounds = ui.settings_row_bounds.borrow();
            let card_idx = bounds
                .iter()
                .position(|r| (r.h - expected_card_h).abs() < 0.01)
                .expect("metric order card shell should be recorded in settings_row_bounds");
            let card = bounds[card_idx];
            let rows = &bounds[card_idx + 1..card_idx + 1 + expected_rows];

            let layout = ui
                .metric_order_card
                .expect("metric_order_card layout should be cached after paint");
            assert_eq!(layout.is_taskbar, is_taskbar);
            assert_eq!(layout.row_count, expected_rows);
            assert!((layout.card.x - card.x).abs() < 0.01);
            assert!((layout.card.y - card.y).abs() < 0.01);
            assert!((layout.card.w - card.w).abs() < 0.01);
            assert!((layout.card.h - card.h).abs() < 0.01);
            assert!(layout.grip_end_x < layout.checkbox_x);

            let find_hit = |action: UiAction| -> Option<Rect> {
                ui.hit_regions
                    .iter()
                    .find(|h| h.action == action)
                    .map(|h| h.rect)
            };

            // No up/down reorder buttons remain; drag-to-reorder handles ordering.
            assert!(
                !ui.hit_regions
                    .iter()
                    .any(|h| matches!(h.action, UiAction::ReorderWidgetMetric { .. }))
            );

            for (idx, (&metric, &row)) in visible_metrics.iter().zip(rows.iter()).enumerate() {
                assert_eq!(layout.metrics[idx], metric);
                assert!(
                    (row.y - (card.y + idx as f32 * row_h)).abs() < 0.01,
                    "row {idx} y mismatch: row={row:?} card={card:?}"
                );
                assert!((row.h - row_h).abs() < 0.01);
                let row_cy = row.y + row.h * 0.5;

                let toggle_action = if is_taskbar {
                    UiAction::ToggleTaskbarDisplayMetric(metric.bit())
                } else {
                    UiAction::ToggleFloatingPillMetric(metric.bit())
                };
                let cb_r = find_hit(toggle_action).expect(
                    "checkbox toggle hit region should exist when multiple metrics are enabled",
                );
                assert!(
                    cb_r.y >= row.y + 4.5 && cb_r.y + cb_r.h <= row.y + row.h - 4.5,
                    "checkbox hit must sit cleanly inside row: cb={cb_r:?} row={row:?}"
                );
                assert!(cb_r.y >= card.y && cb_r.y + cb_r.h <= card.y + card.h);
                assert!(((cb_r.y + cb_r.h * 0.5) - row_cy).abs() < 0.01);
                assert!(
                    cb_r.x >= layout.grip_end_x,
                    "checkbox hit must sit to the right of the grip handle"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn widget_metric_order_drag_threshold_insert_math_drop_and_cancel()
-> Result<(), Box<dyn std::error::Error>> {
    // Insertion index math across a 5-row card starting at y = 100, row_h = 42.
    assert_eq!(VeltUi::metric_order_insert_idx(50.0, 100.0, 42.0, 5), 0);
    assert_eq!(VeltUi::metric_order_insert_idx(120.0, 100.0, 42.0, 5), 0);
    assert_eq!(VeltUi::metric_order_insert_idx(122.0, 100.0, 42.0, 5), 1);
    assert_eq!(VeltUi::metric_order_insert_idx(162.0, 100.0, 42.0, 5), 1);
    assert_eq!(VeltUi::metric_order_insert_idx(164.0, 100.0, 42.0, 5), 2);
    assert_eq!(VeltUi::metric_order_insert_idx(290.0, 100.0, 42.0, 5), 5);
    assert_eq!(VeltUi::metric_order_insert_idx(400.0, 100.0, 42.0, 5), 5);

    // Drop target mapping (self-slot no-ops return None).
    assert_eq!(VeltUi::metric_order_drop_target(1, 0, 5), Some(0));
    assert_eq!(VeltUi::metric_order_drop_target(1, 1, 5), None);
    assert_eq!(VeltUi::metric_order_drop_target(1, 2, 5), None);
    assert_eq!(VeltUi::metric_order_drop_target(1, 3, 5), Some(2));
    assert_eq!(VeltUi::metric_order_drop_target(1, 5, 5), Some(4));
    assert_eq!(VeltUi::metric_order_drop_target(4, 0, 5), Some(0));
    assert_eq!(VeltUi::metric_order_drop_target(4, 4, 5), None);
    assert_eq!(VeltUi::metric_order_drop_target(4, 5, 5), None);

    with_render_window(1240, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_settings_category(2); // Taskbar & Tray (5 rows)
        let state = AppState::new();
        ui.paint(hwnd, &state);

        let layout = ui.metric_order_card.expect("taskbar metric card layout");
        let row0_y = layout.card.y + layout.row_h * 0.5;
        let row3_below_mid_y = layout.card.y + layout.row_h * 3.75;

        // 1. Pressing on checkbox must NOT start drag.
        assert!(!ui.start_metric_order_drag(layout.checkbox_x + 4.0, row0_y));
        assert!(ui.metric_order_drag_state().is_none());

        // 2. Pressing on row body arms drag with active=false; < 4px stays inactive; >= 4px activates.
        let body_x = layout.checkbox_x + layout.checkbox_w + 40.0;
        assert!(ui.start_metric_order_drag(body_x, row0_y));
        assert!(!ui.is_metric_order_drag_active());
        assert!(ui.update_metric_order_drag(row0_y + 3.0));
        assert!(!ui.is_metric_order_drag_active());
        assert!(ui.update_metric_order_drag(row0_y + 5.0));
        assert!(ui.is_metric_order_drag_active());

        // Drag row 0 (Cpu) below row 3 midpoint -> insert gap 4 -> final visible index 3.
        assert!(ui.update_metric_order_drag(row3_below_mid_y));
        let drag = ui.metric_order_drag_state().expect("drag state");
        assert_eq!(drag.metric, velt_core::WidgetMetric::Cpu);
        assert_eq!(drag.target_insert_idx, 4);

        let action = ui.finish_metric_order_drag(row3_below_mid_y);
        assert_eq!(
            action,
            UiAction::ReorderWidgetMetric {
                metric: velt_core::WidgetMetric::Cpu,
                target_visible_idx: 3,
                is_taskbar: true,
            }
        );
        assert!(ui.metric_order_drag_state().is_none());

        // 3. Pressing on grip handle activates immediately; cancel clears cleanly.
        let grip_x = layout.grip_end_x - 6.0;
        assert!(ui.start_metric_order_drag(grip_x, row0_y));
        assert!(ui.is_metric_order_drag_active());
        assert!(ui.cancel_metric_order_drag());
        assert!(ui.metric_order_drag_state().is_none());
        assert!(!ui.cancel_metric_order_drag());

        // 4. Switching settings category or tab cancels active drag cleanly.
        assert!(ui.start_metric_order_drag(grip_x, row0_y));
        assert!(ui.is_metric_order_drag_active());
        ui.set_settings_category(1);
        assert!(ui.metric_order_drag_state().is_none());

        ui.set_settings_category(2);
        ui.paint(hwnd, &state);
        assert!(ui.start_metric_order_drag(grip_x, row0_y));
        ui.set_active_tab(ActiveTab::Processes);
        assert!(ui.metric_order_drag_state().is_none());

        Ok(())
    })
}

#[test]
fn widget_metric_order_drag_steady_frame_zero_allocations() -> Result<(), Box<dyn std::error::Error>>
{
    with_render_window(1240, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_settings_category(2);
        let state = AppState::new();
        ui.paint(hwnd, &state);

        let layout = ui.metric_order_card.expect("taskbar metric card layout");
        let grip_x = layout.grip_end_x - 6.0;
        let row1_y = layout.card.y + layout.row_h * 1.5;
        assert!(ui.start_metric_order_drag(grip_x, row1_y));

        let mut step = 0usize;
        assert_warmed_no_alloc(|| {
            let y = layout.card.y + layout.row_h * (0.3 + (step % 4) as f32 * 1.1);
            step += 1;
            ui.update_metric_order_drag(y);
            ui.paint(hwnd, &state);
        });
        assert!(ui.cancel_metric_order_drag());
        Ok(())
    })
}

#[cfg(feature = "theme-switcher")]
#[test]
fn fluent_and_neutral_metric_order_cards_drag_without_allocating()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::themes::ThemeId;

    let themes: &[ThemeId] = &[
        #[cfg(feature = "theme-fluent")]
        ThemeId::Fluent,
        #[cfg(feature = "theme-neutral")]
        ThemeId::Neutral,
    ];
    if themes.is_empty() {
        return Ok(());
    }
    with_render_window(1240, 2400, |hwnd| {
        let state = AppState::new();
        for &theme in themes {
            let mut ui = VeltUi::new(96)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize(1240, 2400, 96);
            ui.set_theme_id(theme);
            ui.set_active_tab(ActiveTab::Settings);
            if theme == ThemeId::Fluent {
                ui.apply_fluent_action(&UiAction::FluentSettingsCat(2));
            } else {
                ui.set_settings_category(2);
            }
            ui.paint(hwnd, &state);
            let layout = ui
                .metric_order_card
                .expect("metric order card layout must be cached for all themes");
            let grip_x = layout.grip_end_x - 4.0;
            let row1_y = layout.card.y + layout.row_h * 1.5;
            assert!(ui.start_metric_order_drag(grip_x, row1_y));

            let mut step = 0usize;
            assert_warmed_no_alloc(|| {
                let y = layout.card.y + layout.row_h * (0.4 + (step % 4) as f32 * 1.05);
                step += 1;
                ui.update_metric_order_drag(y);
                ui.paint(hwnd, &state);
            });
            assert!(ui.cancel_metric_order_drag());
        }
        Ok(())
    })
}

#[test]
fn settings_net_speed_order_controls_exist_in_floating_and_taskbar_tabs()
-> Result<(), Box<dyn std::error::Error>> {
    use velt_core::NetSpeedOrder;

    assert_eq!(
        crate::tabs::settings::net_speed_order_badge(NetSpeedOrder::UploadTop),
        "↑ / ↓"
    );
    assert_eq!(
        crate::tabs::settings::net_speed_order_badge(NetSpeedOrder::DownloadTop),
        "↓ / ↑"
    );

    with_render_window(1240, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        let state = AppState::new();

        for category in [1usize, 2usize] {
            ui.set_settings_category(category);
            ui.paint(hwnd, &state);

            let up_hit = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::UploadTop))
                .map(|h| h.rect)
                .unwrap_or_else(|| {
                    panic!("category {category} must expose UploadTop segmented control")
                });
            let down_hit = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::DownloadTop))
                .map(|h| h.rect)
                .unwrap_or_else(|| {
                    panic!("category {category} must expose DownloadTop segmented control")
                });

            assert!(up_hit.w > 40.0 && down_hit.w > 40.0);
            assert!(up_hit.x < down_hit.x);
            assert!((up_hit.y - down_hit.y).abs() < 0.01);
        }

        Ok(())
    })
}

#[cfg(feature = "plus")]
#[test]
fn plus_away_section_exposes_all_post_actions_and_32_rules_without_allocating()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1000, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1000, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_settings_category(3);
        ui.rules.clear();
        ui.plus.alert_rules = (1..=32)
            .map(|id| velt_core::plus::AlertRule {
                id,
                name: format!("Rule #{id}"),
                enabled: true,
                kind: velt_core::plus::AlertRuleKind::HighMemorySustained {
                    min_memory_percent: 85,
                    sustained_secs: 15,
                },
                severity: velt_core::plus::AlertSeverity::Warning,
                only_when_away: true,
                away_threshold_secs: 300,
                cooldown_secs: 300,
                one_shot: false,
                post_action: velt_core::plus::PostAlertAction::Sleep,
            })
            .collect();
        let state = AppState::new();
        let mut seen_actions = [false; 5];
        let mut seen_remove = std::collections::HashSet::new();
        let mut collect = |ui: &VeltUi| {
            for hit in &ui.hit_regions {
                match hit.action {
                    UiAction::PlusRemoveAlertRule(id) => {
                        seen_remove.insert(id);
                    }
                    UiAction::PlusSelectPostAction(act) => match act {
                        velt_core::plus::PostAlertAction::None => seen_actions[0] = true,
                        velt_core::plus::PostAlertAction::LockWorkstation => seen_actions[1] = true,
                        velt_core::plus::PostAlertAction::Sleep => seen_actions[2] = true,
                        velt_core::plus::PostAlertAction::Hibernate => seen_actions[3] = true,
                        velt_core::plus::PostAlertAction::Shutdown => seen_actions[4] = true,
                    },
                    _ => {}
                }
            }
        };
        ui.paint(hwnd, &state);
        collect(&ui);
        ui.list_scroll.offset = ui.list_scroll.max_scroll();
        ui.list_scroll.target = ui.list_scroll.offset;
        ui.paint(hwnd, &state);
        collect(&ui);
        assert!(
            seen_actions.iter().all(|&seen| seen),
            "away rule builder must expose all five post-alert actions: {seen_actions:?}"
        );
        assert_eq!(
            seen_remove.len(),
            32,
            "all 32 alert rules must remain manageable across scrolling"
        );
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        Ok(())
    })
}
