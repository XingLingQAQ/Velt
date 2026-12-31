//! Sidebar, header, process list culling and viewport tests for the Velt UI root.

use super::*;

#[test]
fn inspector_icon_buttons_affinity_and_sidebar_icons_render_without_overlap()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt inspector polish test"),
            WS_POPUP,
            0,
            0,
            1280,
            820,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut collector = velt_core::SystemCollector::new()?;
        let snap = collector.collect()?;
        let target_pid = snap.processes[0].pid;
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(snap));
        state.select_process(target_pid);

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1280, 820, 96);
        ui.drawer_open = true;
        ui.drawer_progress = 1.0;
        ui.selected_detail = Some(velt_core::ProcessDetail {
            pid: target_pid,
            exe_path: r"C:\test.exe".to_owned(),
            command_line: String::new(),
            affinity_mask: 0x00FF,
            system_affinity_mask: 0xFFFF,
            priority_class: velt_core::PriorityClass::Normal,
            io_priority: Some(velt_core::IoPriority::Normal),
            memory_priority: Some(5),
        });
        ui.paint(hwnd, &state);

        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::ToggleSuspendSelected))
        );
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::ToggleWatchProcessPid(..)))
        );
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::EndTreeSelected))
        );
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::SetEfficiencyModePid(_, _, _)))
        );
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::EmptyWorkingSetPid(_, _)))
        );
        state.drawer_tab = DrawerTab::Scheduling;
        ui.paint(hwnd, &state);
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::AnalyzeWaitChain(_)))
        );
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn gpu_perf_layout_enforces_spacing_and_zero_overlap() {
    for (w, h) in [(900.0, 540.0), (1200.0, 760.0), (1440.0, 900.0)] {
        let right_r = Rect::new(220.0, 44.0, w - 220.0, h - 44.0);
        let px = right_r.x + 26.0;
        let pw = right_r.w - 52.0;
        let gl = layout_gpu_perf_regions(right_r, px, pw);
        assert!(gl.engines_r.y >= gl.chart_r.y + gl.chart_r.h + 12.0);
        assert!(gl.stats_y >= gl.engines_r.y + gl.engines_r.h + 12.0);
        assert!(gl.stats_y + 58.0 <= right_r.y + right_r.h);
    }
}

#[test]
fn drawer_tabs_hit_test_and_reset_scroll_on_switch() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::{SystemSnapshot, SystemSummary};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiDrawerTabsTest"),
            WS_POPUP,
            0,
            0,
            1200,
            760,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        let pid = std::process::id();
        let mut snap = SystemSnapshot {
            timestamp_ms: 1_000,
            summary: SystemSummary::default(),
            processes: vec![],
            ports: Vec::new(),
        };
        snap.processes.push(velt_core::ProcessSample {
            pid,
            ppid: 4,
            name: "velt.exe".to_owned(),
            group: velt_core::ProcessGroup::App,
            cpu_percent: 1.0,
            private_working_set: 10 * 1024 * 1024,
            working_set_size: 0,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 4,
            handles: 32,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: 10 * 1024 * 1024,
            kernel_percent: 0.2,
            user_percent: 0.8,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time: 100,
            exe_path: Arc::from(""),
            file_description: Arc::from(""),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            user: Arc::from(""),
            arch: "x64".to_owned(),
            integrity: "中".to_owned(),
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: false,
            category: velt_core::ProcessCategory::Background,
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
        state.apply_snapshot(Arc::new(snap));
        state.select_process(pid);

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        ui.drawer_open = true;
        ui.drawer_progress = 1.0;
        ui.drawer_scroll.offset = 120.0;
        ui.drawer_scroll.target = 120.0;
        ui.paint(hwnd, &state);

        let tab_regions: Vec<_> = ui
            .hit_regions
            .iter()
            .filter_map(|r| match r.action {
                UiAction::SetDrawerTab(dt) => Some((dt, r.rect)),
                _ => None,
            })
            .collect();
        #[cfg(feature = "plus")]
        {
            assert_eq!(tab_regions.len(), 5);
            assert_eq!(tab_regions[4].0, DrawerTab::Privileges);
        }
        #[cfg(not(feature = "plus"))]
        assert_eq!(tab_regions.len(), 4);
        assert_eq!(tab_regions[0].0, DrawerTab::Overview);
        assert_eq!(tab_regions[1].0, DrawerTab::Scheduling);
        assert_eq!(tab_regions[2].0, DrawerTab::Modules);
        assert_eq!(tab_regions[3].0, DrawerTab::ThreadsHandles);

        for (dt, rect) in &tab_regions {
            let hit = ui.hit_test(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
            assert_eq!(hit, UiAction::SetDrawerTab(*dt));
        }

        ui.reset_drawer_scroll();
        assert_eq!(ui.drawer_scroll.offset, 0.0);
        assert_eq!(ui.drawer_scroll.target, 0.0);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn category_header_hit_regions_and_group_toggle_work() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiCategoryHitTest"),
            WS_POPUP,
            0,
            0,
            1200,
            760,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        let mut snap = velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: velt_core::SystemSummary::default(),
            processes: Vec::new(),
            ports: Vec::new(),
        };
        let mut app_proc = velt_core::ProcessSample {
            pid: 1001,
            ppid: 4,
            name: "Code.exe".to_owned(),
            group: velt_core::ProcessGroup::App,
            cpu_percent: 2.0,
            private_working_set: 200 * 1024 * 1024,
            working_set_size: 0,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 4,
            handles: 32,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: 200 * 1024 * 1024,
            kernel_percent: 0.2,
            user_percent: 1.8,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time: 100,
            exe_path: Arc::from(r"C:\Program Files\Code.exe"),
            file_description: Arc::from("Visual Studio Code"),
            window_title: "Code".to_owned(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            user: Arc::from("User"),
            arch: "x64".to_owned(),
            integrity: "中".to_owned(),
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: true,
            category: velt_core::ProcessCategory::App,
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
        };
        let bg_proc = velt_core::ProcessSample {
            pid: 1002,
            name: "node.exe".to_owned(),
            group: velt_core::ProcessGroup::Background,
            window_title: String::new(),
            has_visible_window: false,
            category: velt_core::ProcessCategory::Background,
            ..app_proc.clone()
        };
        let sys_proc = velt_core::ProcessSample {
            pid: 1003,
            name: "svchost.exe".to_owned(),
            group: velt_core::ProcessGroup::System,
            window_title: String::new(),
            has_visible_window: false,
            category: velt_core::ProcessCategory::Windows,
            ..app_proc.clone()
        };
        app_proc.private_working_set = 300 * 1024 * 1024;
        snap.processes.push(app_proc);
        snap.processes.push(bg_proc);
        snap.processes.push(sys_proc);
        state.apply_snapshot(Arc::new(snap));

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        ui.set_active_tab(ActiveTab::Processes);
        ui.paint(hwnd, &state);

        let sys_filter_btn = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::SetFilter(ProcessFilter::System))
            .map(|h| h.rect)
            .ok_or("missing SetFilter(System) hit region")?;
        assert_eq!(
            ui.hit_test(
                sys_filter_btn.x + sys_filter_btn.w * 0.5,
                sys_filter_btn.y + sys_filter_btn.h * 0.5
            ),
            UiAction::SetFilter(ProcessFilter::System)
        );

        let app_hdr = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::ToggleCategory(velt_core::ProcessCategory::App))
            .map(|h| h.rect)
            .ok_or("missing App category header hit region")?;
        assert_eq!(
            ui.hit_test(app_hdr.x + 20.0, app_hdr.y + app_hdr.h * 0.5),
            UiAction::ToggleCategory(velt_core::ProcessCategory::App)
        );
        state.toggle_category_collapsed(velt_core::ProcessCategory::App);
        ui.paint(hwnd, &state);
        assert!(ui.cached_proc_items.iter().all(|i| i.row.pid != 1001));

        state.filter = ProcessFilter::System;
        ui.paint(hwnd, &state);
        assert_eq!(ui.cached_proc_items.len(), 2);
        assert_eq!(ui.cached_proc_items[1].row.pid, 1003);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn grouped_process_list_scroll_bounds_culling_and_height_consistency()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: STATIC is built in; this test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiGroupedScrollTest"),
            WS_POPUP,
            0,
            0,
            1200,
            760,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        let mut processes = Vec::new();
        for i in 0..80u32 {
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
            processes.push(velt_core::ProcessSample {
                pid: 1000 + i,
                ppid: 4,
                name: format!("proc_{i:02}.exe"),
                group,
                cpu_percent: 1.0,
                private_working_set: (100 - i) as u64 * 1024 * 1024,
                working_set_size: 0,
                disk_bytes_per_sec: 0,
                net_bps: 0,
                threads: 2,
                handles: 10,
                priority_base: 8,
                is_suspended: false,
                session_id: 1,
                commit_bytes: (100 - i) as u64 * 1024 * 1024,
                kernel_percent: 0.2,
                user_percent: 0.8,
                read_total_bytes: 0,
                write_total_bytes: 0,
                create_time: 100,
                exe_path: Arc::from(""),
                file_description: Arc::from(""),
                window_title: String::new(),
                subprocess_role: None,
                semantic_tag: velt_core::SemanticTag::None,
                user: Arc::from("User"),
                arch: "x64".to_owned(),
                integrity: "中".to_owned(),
                is_efficiency_mode: false,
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
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1_000,
            summary: velt_core::SystemSummary::default(),
            processes,
            ports: Vec::new(),
        }));

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        ui.set_active_tab(ActiveTab::Processes);
        ui.paint(hwnd, &state);

        let total_items = ui.cached_proc_items.len();
        assert_eq!(total_items, 83);
        let stride = if ui.uses_left_nav() {
            36.0
        } else {
            ui.row_height() + 1.0
        };
        let side = ui.uses_left_nav();
        let neutral = ui.is_neutral();
        let height = |n: usize| {
            if side {
                (n - 3) as f32 * stride + if neutral { 3.0 * 34.0 } else { 3.0 * 40.0 }
            } else {
                n as f32 * stride + 8.0
            }
        };
        assert!((ui.list_scroll.content_h - height(total_items)).abs() < 0.01);

        // Culling: only visible rows in the viewport emit rclick_regions, not all 80 processes.
        let visible_max = ((ui.list_scroll.viewport.h / stride).ceil() as usize) + 2;
        assert!(ui.rclick_regions.len() <= visible_max);
        assert!(ui.rclick_regions.len() < 30);

        // Scroll to the bottom and verify clamping and last row visibility.
        let max_scroll = (ui.list_scroll.content_h - ui.list_scroll.viewport.h).max(0.0);
        assert!(max_scroll > 0.0);
        assert!(ui.scroll_to_edge(true, 0));
        assert!((ui.list_scroll.offset - max_scroll).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);
        ui.paint(hwnd, &state);
        assert!(ui.rclick_regions.len() <= visible_max);
        assert!(
            ui.rclick_regions
                .iter()
                .all(|reg| reg.rect.y + reg.rect.h >= ui.list_scroll.viewport.y
                    && reg.rect.y <= ui.list_scroll.viewport.y + ui.list_scroll.viewport.h)
        );

        // Collapsing a category shrinks list_content_h and clamps scroll_offset cleanly.
        state.toggle_category_collapsed(velt_core::ProcessCategory::Background);
        ui.paint(hwnd, &state);
        let collapsed_items = ui.cached_proc_items.len();
        assert!(collapsed_items < total_items);
        assert!((ui.list_scroll.content_h - height(collapsed_items)).abs() < 0.01);
        let new_max = (ui.list_scroll.content_h - ui.list_scroll.viewport.h).max(0.0);
        assert!(ui.list_scroll.offset <= new_max + 0.01);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn refresh_anchors_scroll_to_top_visible_row() -> windows_core::Result<()> {
    let mut state = AppState::new();
    state.mode = velt_state::ViewMode::Pro;
    state.sort = velt_state::SortColumn::Cpu;
    state.sort_asc = false;
    let make_proc = |pid: u32, cpu: f32| velt_core::ProcessSample {
        pid,
        ppid: 4,
        name: format!("proc-{pid}.exe"),
        group: velt_core::ProcessGroup::Background,
        cpu_percent: cpu,
        private_working_set: 1024,
        working_set_size: 0,
        disk_bytes_per_sec: 0,
        net_bps: 0,
        threads: 2,
        handles: 10,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: 1024,
        kernel_percent: 0.0,
        user_percent: cpu,
        read_total_bytes: 0,
        write_total_bytes: 0,
        create_time: pid as i64 * 10,
        exe_path: Arc::from(""),
        file_description: Arc::from(""),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".to_owned(),
        integrity: "中".to_owned(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: false,
        category: velt_core::ProcessCategory::Background,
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
    };
    let processes: Vec<_> = (1..=40).map(|i| make_proc(i, (41 - i) as f32)).collect();
    state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 1_000,
        summary: velt_core::SystemSummary::default(),
        processes,
        ports: Vec::new(),
    }));

    let mut ui = VeltUi::new(96)?;
    ui.list_scroll.viewport = Rect::new(200.0, 100.0, 600.0, 300.0);
    ui.set_active_tab(ActiveTab::Processes);
    ui.prepare_process_items(&state);
    let stride = ui.row_height() + 1.0;
    ui.list_scroll.offset = 10.0 * stride;
    ui.list_scroll.target = 10.0 * stride;
    let anchored_pid = ui.cached_proc_items[10].row.pid;

    // Reorder snapshot so anchored_pid moves down by 3 rows.
    let mut processes2: Vec<_> = (1..=40)
        .map(|i| {
            let cpu = if i == anchored_pid - 1 || i == anchored_pid - 2 || i == anchored_pid - 3 {
                1.0
            } else {
                (41 - i) as f32
            };
            make_proc(i, cpu)
        })
        .collect();
    processes2.push(make_proc(100, 99.0));
    processes2.push(make_proc(101, 98.0));
    processes2.push(make_proc(102, 97.0));
    processes2.push(make_proc(103, 96.0));
    processes2.push(make_proc(104, 95.0));
    state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 2_000,
        summary: velt_core::SystemSummary::default(),
        processes: processes2,
        ports: Vec::new(),
    }));

    ui.prepare_process_items(&state);
    let new_top_idx = (ui.list_scroll.offset / stride).floor() as usize;
    assert_eq!(ui.cached_proc_items[new_top_idx].row.pid, anchored_pid);
    Ok(())
}

#[test]
fn large_and_maximized_viewports_fill_shell_and_process_table_without_right_gap()
-> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    for (phys_w, phys_h, dpi) in [
        (1240u32, 780u32, 96u32),
        (1920, 1080, 96),
        (1240, 780, 96),
        (2560, 1440, 144),
        (1860, 1170, 144),
        (1240, 780, 96),
    ] {
        ui.resize(phys_w, phys_h, dpi);
        let scale = dpi as f32 / 96.0;
        let expected_w = phys_w as f32 / scale;
        let expected_h = phys_h as f32 / scale;
        let (sidebar_r, header_r, body_r) = ui.compute_shell_layout();

        assert!((sidebar_r.w - SIDEBAR_W).abs() < 0.5);
        assert!((header_r.x - SIDEBAR_W).abs() < 0.5);
        assert!((header_r.w - (expected_w - SIDEBAR_W)).abs() < 0.5);
        assert!((body_r.x - SIDEBAR_W).abs() < 0.5);
        assert!((body_r.w - (expected_w - SIDEBAR_W)).abs() < 0.5);
        assert!((body_r.h - (expected_h - HEADER_H)).abs() < 0.5);

        let hdr_w = body_r.w - 40.0;
        for is_pro in [false, true] {
            let cols = ui.compute_process_column_widths(hdr_w, is_pro);
            assert!(
                (cols.total() - hdr_w).abs() < 0.5,
                "table width {} should match hdr_w {} (is_pro={is_pro})",
                cols.total(),
                hdr_w
            );
            assert!(cols.name > 400.0);
        }

        // Even after user resizes numeric columns, the flexible Name column absorbs remaining width.
        ui.col_widths[0][2] = Some(120.0);
        ui.col_widths[0][4] = Some(140.0);
        let cols_after = ui.compute_process_column_widths(hdr_w, true);
        assert!((cols_after.total() - hdr_w).abs() < 0.5);
        ui.col_widths[0] = [None; 8];
    }
    Ok(())
}
