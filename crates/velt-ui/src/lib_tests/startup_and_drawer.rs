//! Startup, inspector drawer and column divider tests for the Velt UI root.

use super::*;

#[test]
fn drawer_close_button_and_tree_expand_work_while_inspector_open()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use velt_core::{ProcessGroup, ProcessSample, SystemSnapshot, SystemSummary};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    fn make_proc(pid: u32, ppid: u32, mem_mb: u64) -> ProcessSample {
        let empty_arc: Arc<str> = Arc::from("");
        ProcessSample {
            pid,
            ppid,
            name: "worker.exe".to_owned(),
            group: ProcessGroup::App,
            cpu_percent: 1.0,
            private_working_set: mem_mb * 1024 * 1024,
            working_set_size: 0,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 4,
            handles: 32,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: mem_mb * 1024 * 1024,
            kernel_percent: 0.2,
            user_percent: 0.8,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time: 100,
            exe_path: Arc::clone(&empty_arc),
            file_description: Arc::clone(&empty_arc),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            user: empty_arc,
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
        }
    }

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiDrawerTreeTest"),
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
        state.mode = ViewMode::Pro;
        state.apply_snapshot(Arc::new(SystemSnapshot {
            timestamp_ms: 1_000,
            summary: SystemSummary::default(),
            processes: vec![
                make_proc(100, 4, 200),
                make_proc(101, 100, 50),
                make_proc(102, 100, 40),
            ],
            ports: Vec::new(),
        }));
        state.select_process(100);

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        ui.drawer_open = true;
        ui.drawer_progress = 1.0;

        ui.paint(hwnd, &state);
        let close_region = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::CloseDrawer)
            .map(|r| r.rect)
            .expect("CloseDrawer hit region missing");
        assert!(close_region.x >= ui.drawer_panel_rect.x + ui.drawer_panel_rect.w - 48.0);
        assert_eq!(
            ui.hit_test(
                close_region.x + close_region.w * 0.5,
                close_region.y + close_region.h * 0.5
            ),
            UiAction::CloseDrawer
        );

        assert!(
            !ui.hit_regions
                .iter()
                .any(|r| matches!(r.action, UiAction::CopyInspectorPath(..)))
        );
        let mut with_path = state.latest.as_deref().unwrap().clone();
        with_path.timestamp_ms += 1000;
        with_path.processes[0].exe_path = Arc::from(r"C:\Apps\worker.exe");
        state.apply_snapshot(Arc::new(with_path));
        ui.resize(1200, 1280, 96);
        ui.paint(hwnd, &state);
        let copy = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::CopyInspectorPath(100, 100))
            .expect("copy the visible executable, not its command line")
            .rect;
        assert_eq!(
            ui.hit_test(copy.x + copy.w / 2.0, copy.y + copy.h / 2.0),
            UiAction::CopyInspectorPath(100, 100)
        );
        let key = velt_core::ProcessKey::new(100, 100);
        let path = r"D:\Workspace\项目\very-long-directory-name\packages\web\app";
        let original_h = ui.drawer_scroll.content_h;
        ui.selected_working_directory = Some((key, velt_core::WorkingDirectory::Path(path.into())));
        ui.paint(hwnd, &state);
        assert!(ui.drawer_scroll.content_h > original_h);
        let cwd = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::CopyWorkingDirectory(100, 100))
            .expect("working directory copy button")
            .rect;
        assert_eq!(
            ui.hit_test(cwd.x + cwd.w / 2.0, cwd.y + cwd.h / 2.0),
            UiAction::CopyWorkingDirectory(100, 100)
        );
        for (width, height) in [(720, 480), (1200, 480)] {
            ui.resize(width, height, 96);
            ui.paint(hwnd, &state);
            assert!(
                ui.drawer_scroll.viewport.h >= 80.0,
                "{width}x{height}: {:?}",
                ui.drawer_scroll.viewport
            );
            let cwd = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::CopyWorkingDirectory(100, 100))
                .expect("directory must be visible even on short screens")
                .rect;
            assert_eq!(
                ui.hit_test(cwd.x + 12.0, cwd.y + 12.0),
                UiAction::CopyWorkingDirectory(100, 100)
            );
            assert!(ui.scroll_at(cwd.x + 12.0, cwd.y + 12.0, -1.0, 3));
            ui.drawer_scroll.offset = ui.drawer_scroll.target;
            ui.paint(hwnd, &state);
            assert!(
                !ui.hit_regions
                    .iter()
                    .any(|r| matches!(r.action, UiAction::CopyWorkingDirectory(..)))
            );
            ui.reset_drawer_scroll();
        }
        ui.resize(1200, 1280, 96);
        ui.selected_working_directory = Some((
            velt_core::ProcessKey::new(100, 99),
            velt_core::WorkingDirectory::Path(path.into()),
        ));
        ui.paint(hwnd, &state);
        assert!(
            !ui.hit_regions
                .iter()
                .any(|r| matches!(r.action, UiAction::CopyWorkingDirectory(..)))
        );
        ui.selected_working_directory = Some((key, velt_core::WorkingDirectory::AccessDenied));
        ui.paint(hwnd, &state);
        assert!(
            !ui.hit_regions
                .iter()
                .any(|r| matches!(r.action, UiAction::CopyWorkingDirectory(..)))
        );
        assert!(
            ui.hit_regions
                .iter()
                .any(|r| matches!(r.action, UiAction::CopyInspectorPath(..)))
        );
        ui.resize(1200, 760, 96);

        // Neutral exposes its own View menu, the other shells use the column popover.
        #[cfg(feature = "theme-neutral")]
        if ui.is_neutral() {
            ui.open_neutral_columns_menu(state.mode);
            ui.menu_progress = 1.0;
        }
        ui.col_menu_open = !ui.is_neutral();
        ui.paint(hwnd, &state);
        if ui.is_neutral() {
            assert!(
                ui.context_menu
                    .items
                    .iter()
                    .any(|item| item.action == UiAction::ToggleTreeView)
            );
        } else {
            let tree_btn = ui
                .hit_regions
                .iter()
                .find(|r| r.action == UiAction::ToggleTreeView)
                .map(|r| r.rect)
                .expect("ToggleTreeView hit region missing");
            assert_eq!(
                ui.hit_test(tree_btn.x + tree_btn.w * 0.5, tree_btn.y + tree_btn.h * 0.5),
                UiAction::ToggleTreeView
            );
        }
        ui.col_menu_open = false;
        ui.close_context_menu();
        state.tree_view = true;
        ui.paint(hwnd, &state);
        assert_eq!(state.visible_process_items().len(), 3);

        // Click chevron and double-click parent row while inspector drawer is open.
        let chev = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::ToggleExpandPid(100))
            .map(|r| r.rect)
            .expect("ToggleExpandPid(100) chevron missing in tree view");
        assert_eq!(
            ui.hit_test(chev.x + chev.w * 0.5, chev.y + chev.h * 0.5),
            UiAction::ToggleExpandPid(100)
        );
        assert!(
            ui.dbl_regions
                .iter()
                .any(|r| r.action == DoubleClickAction::ToggleTreeNode(100))
        );
        state.toggle_tree_node(100);
        assert_eq!(state.visible_process_items().len(), 1);
        state.toggle_tree_node(100);
        assert_eq!(state.visible_process_items().len(), 3);

        // Normal-mode group expansion also works while inspector drawer is open.
        state.mode = ViewMode::Normal;
        state.tree_view = false;
        ui.paint(hwnd, &state);
        assert_eq!(state.visible_process_items().len(), 2);
        let group_chev = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::ToggleExpandPid(100))
            .map(|r| r.rect)
            .expect("ToggleExpandPid(100) chevron missing in group view");
        assert_eq!(
            ui.hit_test(
                group_chev.x + group_chev.w * 0.5,
                group_chev.y + group_chev.h * 0.5
            ),
            UiAction::ToggleExpandPid(100)
        );
        assert!(
            ui.dbl_regions
                .iter()
                .any(|r| r.action == DoubleClickAction::ToggleExpandGroup(100))
        );
        state.toggle_group_expanded("worker.exe");
        assert_eq!(state.visible_process_items().len(), 5);

        // Closing the drawer drives drawer_progress toward 0.
        ui.drawer_open = false;
        let (active, _) = ui.tick_animations(&state);
        assert!(active);
        assert!(ui.drawer_progress < 1.0);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn column_divider_drag_moves_with_mouse_and_complements_neighbors()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiColDividerTest"),
            WS_POPUP,
            0,
            0,
            1280,
            760,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        state.mode = ViewMode::Pro;

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1280, 760, 96);
        ui.paint(hwnd, &state);

        if ui.uses_left_nav() {
            assert!(ui.col_dividers.is_empty());
            let cpu = ui
                .hit_regions
                .iter()
                .rev()
                .find(|r| r.action == UiAction::SortBy(SortColumn::Cpu))
                .unwrap()
                .rect;
            assert!(!ui.start_resize_drag(cpu.x, cpu.y + cpu.h / 2.0));
            assert_eq!(
                ui.hit_test(cpu.x + 2.0, cpu.y + cpu.h / 2.0),
                UiAction::SortBy(SortColumn::Cpu)
            );
            return Ok(());
        }
        // Divider 0: Name (flex) | PID (col 0, default 60, min 56)
        let d0 = ui.col_dividers[0];
        let d1 = ui.col_dividers[1];
        let orig_d0_x = d0.x;
        let orig_d1_x = d1.x;
        let div_y = (d0.y0 + d0.y1) * 0.5;

        // Drag Name | PID left by -30px -> divider moves left -30px, PID widens +30px (60 -> 90).
        assert!(ui.start_resize_drag(orig_d0_x, div_y));
        assert!(ui.update_resize_drag(orig_d0_x - 30.0));
        ui.stop_resize_drag();
        ui.paint(hwnd, &state);
        assert!((ui.col_dividers[0].x - (orig_d0_x - 30.0)).abs() < 0.5);
        assert_eq!(ui.col_w(0, 0, 60.0), 90.0);
        // Right neighbor divider (PID | Status) stays put!
        assert!((ui.col_dividers[1].x - orig_d1_x).abs() < 0.5);

        // Drag Name | PID right by +30px from new position -> divider moves right +30px back to orig_d0_x.
        let cur_d0_x = ui.col_dividers[0].x;
        assert!(ui.start_resize_drag(cur_d0_x, div_y));
        assert!(ui.update_resize_drag(cur_d0_x + 30.0));
        ui.stop_resize_drag();
        ui.paint(hwnd, &state);
        assert!((ui.col_dividers[0].x - orig_d0_x).abs() < 0.5);
        assert_eq!(ui.col_w(0, 0, 60.0), 60.0);

        // Now widen PID via Name | PID (-30 -> PID=90), then drag PID | Status right (+20) and left (-15).
        assert!(ui.start_resize_drag(orig_d0_x, div_y));
        assert!(ui.update_resize_drag(orig_d0_x - 30.0));
        ui.stop_resize_drag();
        ui.paint(hwnd, &state);
        let d0_before = ui.col_dividers[0].x;
        let d1_before = ui.col_dividers[1].x;
        let d2_before = ui.col_dividers[2].x;
        let sum_before = ui.col_w(0, 0, 60.0) + ui.col_w(0, 1, 78.0);

        assert!(ui.start_resize_drag(d1_before, div_y));
        assert!(ui.update_resize_drag(d1_before + 20.0));
        ui.stop_resize_drag();
        ui.paint(hwnd, &state);
        assert!((ui.col_dividers[1].x - (d1_before + 20.0)).abs() < 0.5);
        assert!((ui.col_dividers[0].x - d0_before).abs() < 0.5);
        assert!((ui.col_dividers[2].x - d2_before).abs() < 0.5);
        assert_eq!(ui.col_w(0, 0, 60.0), 110.0);
        assert_eq!(ui.col_w(0, 1, 78.0), 58.0);
        assert_eq!(ui.col_w(0, 0, 60.0) + ui.col_w(0, 1, 78.0), sum_before);

        let d1_mid = ui.col_dividers[1].x;
        assert!(ui.start_resize_drag(d1_mid, div_y));
        assert!(ui.update_resize_drag(d1_mid - 15.0));
        ui.stop_resize_drag();
        ui.paint(hwnd, &state);
        assert!((ui.col_dividers[1].x - (d1_mid - 15.0)).abs() < 0.5);
        assert_eq!(ui.col_w(0, 0, 60.0), 95.0);
        assert_eq!(ui.col_w(0, 1, 78.0), 73.0);
        assert_eq!(ui.col_w(0, 0, 60.0) + ui.col_w(0, 1, 78.0), sum_before);

        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn search_and_palette_clear_buttons_hit_test_and_selection_render()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiSearchClearTest"),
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
        state.search_query = "chrome.exe".to_owned();

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_focused_input(FocusedInput::Search);
        ui.select_all_focused_text(&state.search_query);
        ui.paint(hwnd, &state);

        let clear_region = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::ClearSearch)
            .map(|r| r.rect)
            .expect("ClearSearch hit region missing when search_query is non-empty");
        if !ui.uses_left_nav() {
            let palette = ui
                .hit_regions
                .iter()
                .find(|r| r.action == UiAction::OpenPalette)
                .unwrap()
                .rect;
            assert!(clear_region.x + clear_region.w <= palette.x);
        }
        assert!(clear_region.x >= ui.search_text_rect.x + ui.search_text_rect.w);
        assert_eq!(
            ui.hit_test(
                clear_region.x + clear_region.w * 0.5,
                clear_region.y + clear_region.h * 0.5,
            ),
            UiAction::ClearSearch
        );
        assert_eq!(
            ui.hit_test(ui.search_rect.x + 16.0, ui.search_rect.y + 14.0),
            UiAction::FocusSearch
        );

        ui.palette_open = true;
        ui.palette_input = "kill :8080".to_owned();
        ui.paint(hwnd, &state);
        let palette_clear = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::ClearPaletteInput)
            .map(|r| r.rect)
            .expect("ClearPaletteInput hit region missing when palette_input is non-empty");
        assert_eq!(
            ui.hit_test(
                palette_clear.x + palette_clear.w * 0.5,
                palette_clear.y + palette_clear.h * 0.5,
            ),
            UiAction::ClearPaletteInput
        );
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn network_adapter_panel_emits_all_and_single_adapter_hit_regions()
-> Result<(), Box<dyn std::error::Error>> {
    use velt_core::{NetworkAdapterSample, SystemSnapshot, SystemSummary};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiNetAdapterTest"),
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
        state.apply_snapshot(Arc::new(SystemSnapshot {
            timestamp_ms: 1_000,
            summary: SystemSummary {
                network_status: velt_core::SampleStatus::Ready,
                net_adapter_name: "全部网卡 (2)".to_owned(),
                net_rx_bytes_per_sec: 1_500_000,
                net_tx_bytes_per_sec: 300_000,
                net_adapters: vec![
                    NetworkAdapterSample {
                        luid: 101,
                        name: "Ethernet".to_owned(),
                        description: "Intel I225-V".to_owned(),
                        is_hardware: true,
                        is_default_egress: false,
                        rx_bytes_per_sec: 1_000_000,
                        tx_bytes_per_sec: 200_000,
                        link_speed_bps: 2_500_000_000,
                    },
                    NetworkAdapterSample {
                        luid: 202,
                        name: "VPN".to_owned(),
                        description: "WireGuard Tunnel".to_owned(),
                        is_hardware: false,
                        is_default_egress: false,
                        rx_bytes_per_sec: 500_000,
                        tx_bytes_per_sec: 100_000,
                        link_speed_bps: 1_000_000_000,
                    },
                ],
                ..SystemSummary::default()
            },
            processes: Vec::new(),
            ports: Vec::new(),
        }));

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::Network;
        ui.paint(hwnd, &state);

        for expected in [
            UiAction::SelectNetAdapter(Some(101)),
            UiAction::SelectNetAdapter(Some(202)),
            UiAction::SelectNetAdapter(None),
        ] {
            let rect = ui
                .hit_regions
                .iter()
                .find(|r| r.action == expected)
                .map(|r| r.rect)
                .expect("network adapter hit region missing");
            assert_eq!(
                ui.hit_test(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5),
                expected
            );
            if ui.uses_left_nav()
                && let UiAction::SelectNetAdapter(luid) = expected
            {
                state.selected_net_adapter = luid;
                ui.paint(hwnd, &state);
            }
        }

        let dns_rect = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::FlushDnsCache)
            .map(|r| r.rect)
            .expect("FlushDnsCache hit region missing");
        assert_eq!(
            ui.hit_test(dns_rect.x + dns_rect.w * 0.5, dns_rect.y + dns_rect.h * 0.5),
            UiAction::FlushDnsCache
        );
        if !ui.uses_left_nav() {
            assert!(
                ui.net_adapter_panel_y >= ui.net_stats_bottom_y + 12.0,
                "adapter panel top ({}) must be >= 12px below stat cards bottom ({})",
                ui.net_adapter_panel_y,
                ui.net_stats_bottom_y
            );

            state.select_net_adapter(Some(101));
            ui.paint(hwnd, &state);
            let (title, value, scale, stats) = ui.perf_text.as_ref().unwrap();
            assert_eq!(title, "网络 · Ethernet");
            assert_eq!(value, "1.1 MB/s");
            assert!(
                (*scale - network_chart_max((1_000_000.0 + 200_000.0) / (1024.0 * 1024.0))).abs()
                    < 0.001
            );
            assert_eq!(stats[0].1, "0.95 MB/s");
            assert_eq!(stats[1].1, "0.19 MB/s");
            state.paused = true;
            state.select_net_adapter(Some(202));
            ui.paint(hwnd, &state);
            let (title, value, _, stats) = ui.perf_text.as_ref().unwrap();
            assert_eq!(title, "网络 · VPN");
            assert_eq!(value, "0.6 MB/s");
            assert_eq!(stats[0].1, "0.48 MB/s");
            assert_eq!(stats[1].1, "0.10 MB/s");
            state.select_net_adapter(Some(999));
            ui.paint(hwnd, &state);
            let (title, value, scale, _) = ui.perf_text.as_ref().unwrap();
            assert_eq!(title, "网络 · 所选网卡已断开");
            assert_eq!(value, "已断开");
            assert_eq!(*scale, 0.5);
        }
        #[cfg(any(feature = "theme-neutral", feature = "theme-fluent"))]
        if ui.uses_left_nav() {
            for (luid, expected) in [
                (101, Some((1_000_000, 200_000))),
                (202, Some((500_000, 100_000))),
                (999, None),
            ] {
                state.select_net_adapter(Some(luid));
                ui.paint(hwnd, &state);
                assert_eq!(
                    themes::shared::pages::performance::network_rates(
                        &state,
                        &state.latest.as_ref().unwrap().summary
                    )
                    .map(|(rx, tx, _)| (rx, tx)),
                    expected
                );
            }
        }
        // The selected NIC disappears, returns without a baseline, then
        // records a genuine idle interval. The other NIC remains live.
        state.paused = false;
        state.select_net_adapter(Some(202));
        let baseline = state.latest.as_ref().unwrap().as_ref().clone();
        for (i, status) in ["已断开", "待采样", "实时"].into_iter().enumerate() {
            let mut snap = baseline.clone();
            snap.timestamp_ms = (i as u64 + 2) * 1000;
            let s = &mut snap.summary;
            s.cpu_pending = i != 2;
            s.active_net_adapter_luid = Some(202);
            s.net_rx_bytes_per_sec = 0;
            s.net_tx_bytes_per_sec = 0;
            if i == 0 {
                s.net_adapters.pop();
            } else {
                s.net_adapters[1].rx_bytes_per_sec = 0;
                s.net_adapters[1].tx_bytes_per_sec = 0;
                if i == 1 {
                    s.net_pending_luids = vec![202];
                }
            }
            assert_eq!(s.history_network_kbps(), (i == 2).then_some(0));
            state.apply_snapshot(Arc::new(snap));
            #[cfg(any(feature = "theme-neutral", feature = "theme-fluent"))]
            if ui.uses_left_nav() {
                ui.paint(hwnd, &state);
                assert_eq!(
                    themes::shared::pages::performance::network_rates(
                        &state,
                        &state.latest.as_ref().unwrap().summary
                    )
                    .map(|(rx, tx, _)| (rx, tx)),
                    (i == 2).then_some((0, 0))
                );
                continue;
            }
            let cpu = if i == 2 { "0.0%" } else { "待采样" };
            ui.set_active_tab(ActiveTab::Processes);
            ui.paint(hwnd, &state);
            assert_eq!(ui.kpi_text[0].0, cpu);
            assert_eq!(ui.kpi_text[3].1, status);
            assert_eq!(ui.kpi_text[3].0 == "—", i != 2);
            ui.set_active_tab(ActiveTab::Performance);
            ui.active_metric = PerfMetric::Cpu;
            ui.paint(hwnd, &state);
            assert_eq!(ui.perf_text.as_ref().unwrap().1, cpu);
            ui.active_metric = PerfMetric::Network;
            ui.paint(hwnd, &state);
            assert_eq!(
                ui.perf_text.as_ref().unwrap().1,
                if i == 2 { "0.0 MB/s" } else { status }
            );
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn process_and_detail_column_headers_hit_test_and_toggle_sort_without_divider_conflict()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiColumnSortTest"),
            WS_POPUP,
            0,
            0,
            1720,
            760,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut state = AppState::new();
        state.mode = ViewMode::Pro;

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.show_col_status = true;
        ui.show_col_gpu = true;
        ui.show_col_disk = true;
        ui.show_col_net = true;
        ui.show_col_threads = true;
        ui.resize(1720, 760, 96);
        ui.paint(hwnd, &state);

        let mut expected = vec![
            SortColumn::Cpu,
            SortColumn::Gpu,
            SortColumn::Memory,
            SortColumn::Disk,
            SortColumn::Net,
            SortColumn::Threads,
        ];
        if !ui.is_neutral() {
            expected.extend([SortColumn::Name, SortColumn::Pid, SortColumn::Status]);
            expected.push(if ui.is_fluent() {
                SortColumn::User
            } else {
                SortColumn::Port
            });
        }
        for expected_col in expected {
            let rect = ui
                .hit_regions
                .iter()
                .find(|r| r.action == UiAction::SortBy(expected_col))
                .map(|r| r.rect)
                .unwrap_or_else(|| {
                    panic!("missing process header hit region for {expected_col:?}")
                });
            let action = ui.hit_test(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
            assert_eq!(action, UiAction::SortBy(expected_col));
        }

        // Clicking Disk header sorts desc on first click, asc on second click.
        let disk_rect = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::SortBy(SortColumn::Disk))
            .map(|r| r.rect)
            .unwrap();
        if let UiAction::SortBy(col) = ui.hit_test(
            disk_rect.x + disk_rect.w * 0.5,
            disk_rect.y + disk_rect.h * 0.5,
        ) {
            state.toggle_sort(col);
        }
        assert_eq!(state.sort, SortColumn::Disk);
        assert!(!state.sort_asc);

        ui.paint(hwnd, &state);
        if let UiAction::SortBy(col) = ui.hit_test(
            disk_rect.x + disk_rect.w * 0.5,
            disk_rect.y + disk_rect.h * 0.5,
        ) {
            state.toggle_sort(col);
        }
        assert_eq!(state.sort, SortColumn::Disk);
        assert!(state.sort_asc);

        if ui.uses_left_nav() {
            assert!(ui.col_dividers.is_empty());
            return Ok(());
        }
        // Divider drag zone must not trigger header sort.
        let d0 = ui.col_dividers[0];
        let div_y = (d0.y0 + d0.y1) * 0.5;
        assert!(ui.is_resize_hover(d0.x, div_y));
        assert_eq!(ui.hit_test(d0.x, div_y), UiAction::None);

        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn sidebar_icons_have_consistent_centered_non_overlapping_layout()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltUiSidebarIconTest"),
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
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        let state = AppState::new();
        ui.paint(hwnd, &state);

        let expected_tabs = [
            ActiveTab::Processes,
            ActiveTab::Performance,
            ActiveTab::Startup,
            ActiveTab::Users,
            ActiveTab::Services,
            ActiveTab::Hunter,
            ActiveTab::MemoryCleaner,
            #[cfg(feature = "plus")]
            ActiveTab::Kernel,
            ActiveTab::Settings,
        ];
        if ui.uses_left_nav() {
            let mut prev_bottom = 0.0;
            for tab in expected_tabs {
                let r = ui
                    .hit_regions
                    .iter()
                    .rev()
                    .find(|h| h.action == UiAction::SelectTab(tab))
                    .unwrap()
                    .rect;
                assert!(r.y >= prev_bottom && r.y + r.h <= 760.0, "{tab:?}: {r:?}");
                assert_eq!(
                    ui.hit_test(r.x + r.w / 2.0, r.y + r.h / 2.0),
                    UiAction::SelectTab(tab)
                );
                prev_bottom = r.y + r.h;
            }
            return Ok(());
        }
        assert_eq!(ui.sidebar_nav_rects.len(), expected_tabs.len());
        let mut prev_right = 0.0_f32;
        for (idx, &tab) in expected_tabs.iter().enumerate() {
            let (recorded_tab, btn, _) = ui.sidebar_nav_rects[idx];
            assert_eq!(recorded_tab, tab);
            assert!(btn.x >= prev_right - 0.5);
            assert!(btn.y >= 0.0 && btn.y + btn.h <= HEADER_H);
            let btn_cy = btn.y + btn.h * 0.5;
            assert!((btn_cy - HEADER_H * 0.5).abs() <= 1.0);
            prev_right = btn.x + btn.w;
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn sidebar_icon_rect_scales_harmoniously_with_font_scale() {
    let btn = Rect::new(10.0, 68.0, 176.0, 33.0);
    let r95 = sidebar_icon_rect(btn, 0.95);
    let r100 = sidebar_icon_rect(btn, 1.0);
    let r110 = sidebar_icon_rect(btn, 1.1);
    assert_eq!(r95.w, 15.0);
    assert_eq!(r95.h, 15.0);
    assert_eq!(r100.w, 16.0);
    assert_eq!(r100.h, 16.0);
    assert_eq!(r110.w, 18.0);
    assert_eq!(r110.h, 18.0);
    for r in [r95, r100, r110] {
        assert!(r.y >= btn.y);
        assert!(r.y + r.h <= btn.y + btn.h);
        assert!((btn.y + btn.h * 0.5 - (r.y + r.h * 0.5)).abs() <= 0.5);
    }
}

#[test]
fn name_cell_layout_stays_single_line_and_never_overflows() {
    let wide = layout_name_cell_segments(50.0, 260.0, 90.0, Some(64.0), Some(56.0));
    assert_eq!(wide.primary_rect_w, 92.0);
    let (px, pw) = wide.tag_rect.expect("tag pill should fit");
    assert!(px >= 50.0 + 92.0);
    assert!(px + pw <= 310.0);
    let (sx, sw) = wide.secondary_rect.expect("secondary exe should fit");
    assert!(sx >= px + pw);
    assert!(sx + sw <= 310.0);

    // Short fractional name gets ceil + 2px headroom so DirectWrite never clips to "V...".
    let short_name = layout_name_cell_segments(50.0, 240.0, 24.3, None, Some(48.0));
    assert_eq!(short_name.primary_rect_w, 27.0);
    assert!(short_name.secondary_rect.is_some());

    // Long window title reserves space for the secondary .exe label when label_w >= 160.
    let long_title = layout_name_cell_segments(50.0, 220.0, 320.0, None, Some(64.0));
    let (lsx, lsw) = long_title
        .secondary_rect
        .expect("secondary exe must stay visible for long titles");
    assert!(lsw >= 64.0);
    assert!(lsx + lsw <= 270.0);

    let tight = layout_name_cell_segments(50.0, 120.0, 95.0, Some(80.0), Some(60.0));
    assert_eq!(tight.primary_rect_w, 97.0);
    if let Some((tpx, tpw)) = tight.tag_rect {
        assert!(tpx + tpw <= 170.0);
    }
    assert!(tight.secondary_rect.is_none());

    let ultra_narrow = layout_name_cell_segments(50.0, 40.0, 140.0, Some(60.0), Some(50.0));
    assert_eq!(ultra_narrow.primary_rect_w, 40.0);
    assert!(ultra_narrow.tag_rect.is_none());
    assert!(ultra_narrow.secondary_rect.is_none());
}

#[test]
fn users_tab_expanded_session_lists_all_processes_beyond_six_and_overlay_blocks_hover()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt users expand test"),
            WS_POPUP,
            0,
            0,
            960,
            640,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut collector = velt_core::SystemCollector::new()?;
        let mut snap = collector.collect()?;
        let base = snap.processes[0].clone();
        snap.processes.clear();
        for i in 0..10u32 {
            let mut p = base.clone();
            p.pid = 100 + i;
            p.session_id = 1;
            p.name = format!("proc{i}.exe");
            p.private_working_set = (10 - i) as u64 * 1024 * 1024;
            snap.processes.push(p);
        }
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(snap));

        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::Users);
        ui.set_sessions(vec![UserSession {
            session_id: 1,
            username: "Alice".to_owned(),
            domain: String::new(),
            session_name: "Console".to_owned(),
            state: SessionState::Active,
            logon_time: 100,
        }]);
        ui.expanded_sessions.insert(1);
        ui.hover_pos = (260.0, 120.0);
        ui.palette_open = true;
        assert!(ui.any_overlay_open());
        ui.paint(hwnd, &state);
        let proc_rows = ui
            .users_flat_rows
            .iter()
            .filter(|e| matches!(e, UserFlatEntry::Process { .. }))
            .count();
        assert_eq!(proc_rows, 10);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}
