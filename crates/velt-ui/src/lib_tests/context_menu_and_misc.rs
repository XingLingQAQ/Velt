//! Context menu, history zoom, tray and localization tests for the Velt UI root.

use super::*;

#[test]
fn process_header_context_menu_and_col_picker_modal_emit_expected_actions()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(RenderPreference::Software);
    ui.resize(1280, 800, 96);
    let state = AppState::new();

    // SAFETY: CreateWindowExW creates a temporary hidden STATIC popup window for offscreen UI testing.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("velt_col_picker_test"),
            WS_POPUP,
            0,
            0,
            1280,
            800,
            None,
            None,
            None,
            None,
        )?
    };
    let result: Result<(), Box<dyn std::error::Error>> = {
        ui.paint(hwnd, &state);
        let hdr = ui
            .rclick_regions
            .iter()
            .find(|r| matches!(r.target, ContextTarget::ProcessHeader))
            .map(|r| r.rect)
            .expect("ProcessHeader right-click region missing");
        assert!(ui.open_context_menu_at(hdr.x + 20.0, hdr.y + hdr.h * 0.5));
        assert!(
            ui.context_menu
                .items
                .iter()
                .any(|item| item.action == UiAction::OpenColPicker)
        );
        assert!(
            ui.context_menu
                .items
                .iter()
                .any(|item| item.action == UiAction::ResetProcCols)
        );

        ui.close_context_menu();
        ui.col_picker_open = true;
        ui.proc_extra_cols = velt_core::EXTRA_COL_RUNTIME | velt_core::EXTRA_COL_POWER_USAGE;
        assert!(tabs::processes::extra_cols_total_width(ui.proc_extra_cols) > 0.0);
        ui.paint(hwnd, &state);
        assert!(ui.any_overlay_open());

        for expected in [
            UiAction::ToggleProcCol(0),
            UiAction::ToggleExtraProcCol(velt_core::EXTRA_COL_RUNTIME),
            UiAction::ToggleExtraProcCol(velt_core::EXTRA_COL_POWER_USAGE),
            UiAction::ResetProcCols,
            UiAction::CloseColPicker,
        ] {
            let r = ui
                .hit_regions
                .iter()
                .rfind(|hit| hit.action == expected)
                .map(|hit| hit.rect)
                .unwrap_or_else(|| panic!("missing hit region for {expected:?}"));
            assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), expected);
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
fn context_actions_keep_the_instance_captured_before_pid_reuse()
-> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    ui.resize(1200, 760, 96);
    ui.context_titles.push_str("app.exe");
    ui.rclick_regions.push(RClickRegion {
        rect: Rect::new(20.0, 100.0, 400.0, 32.0),
        title: 0..ui.context_titles.len(),
        target: ContextTarget::Process {
            pid: 4321,
            create_time: 100,
            has_children: true,
            is_expanded: false,
            is_suspended: false,
            has_exe: true,
            has_window: false,
            is_watched: false,
            is_explorer: false,
        },
    });
    assert!(ui.open_context_menu_at(120.0, 116.0));
    if let ContextTarget::Process { create_time, .. } = &mut ui.rclick_regions[0].target {
        *create_time = 200;
    }
    assert_eq!(ui.context_process_instance(), Some((4321, 100)));
    let actions: Vec<_> = ui
        .context_menu
        .items
        .iter()
        .chain(
            ui.context_menu
                .items
                .iter()
                .flat_map(|item| item.submenu.iter()),
        )
        .map(|item| item.action.clone())
        .collect();
    for expected in [
        UiAction::EndProcessPid(4321, 100),
        UiAction::KillProcessTreePid(4321, 100),
        UiAction::ToggleSuspendPid(4321, 100),
        UiAction::SetProcessPriorityPid(4321, 100, PriorityClass::High),
        UiAction::SetProcessIoPriorityPid(4321, 100, IoPriority::Normal),
        UiAction::SetProcessMemoryPriorityPid(4321, 100, 5),
        UiAction::SetProcessAffinityPresetPid(4321, 100, AffinityPreset::All),
        UiAction::SetEfficiencyModePid(4321, 100, true),
        UiAction::WriteMinidumpPid(4321, 100),
    ] {
        assert!(actions.contains(&expected), "{expected:?}");
    }
    Ok(())
}

#[test]
fn process_context_menu_is_compact_and_preserves_explorer_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    ui.resize(1200, 760, 96);

    let push_proc_region = |ui: &mut VeltUi, pid: u32, title: &str, is_explorer: bool| {
        ui.rclick_regions.clear();
        ui.context_titles.clear();
        ui.context_titles.push_str(title);
        ui.rclick_regions.push(RClickRegion {
            rect: Rect::new(20.0, 100.0, 400.0, 32.0),
            title: 0..ui.context_titles.len(),
            target: ContextTarget::Process {
                pid,
                create_time: 42,
                has_children: false,
                is_expanded: false,
                is_suspended: false,
                has_exe: true,
                has_window: false,
                is_watched: false,
                is_explorer,
            },
        });
    };

    push_proc_region(&mut ui, 4321, "chrome.exe · PID 4321", false);
    assert!(ui.open_context_menu_at(120.0, 116.0));
    assert!(ui.context_menu.items.len() <= 10);
    let (_, _, full_h) = ui.context_menu.compute_main_rect(1200.0, 760.0, 1.0);
    assert!(full_h < 340.0, "compact menu height was {full_h}");
    assert!(
        !ui.context_menu
            .items
            .iter()
            .any(|item| item.action == UiAction::RequestRestartExplorer)
    );

    push_proc_region(&mut ui, 5555, "explorer.exe · PID 5555", true);
    assert!(ui.open_context_menu_at(120.0, 116.0));
    assert!(
        ui.context_menu
            .items
            .iter()
            .any(|item| item.action == UiAction::RequestRestartExplorer)
    );
    Ok(())
}

#[test]
fn process_context_menu_cascading_submenus_hover_and_hit_test()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden render window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt submenu hit test"),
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
    let result: Result<(), Box<dyn std::error::Error>> = (|| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1200, 760, 96);
        let state = AppState::new();
        ui.paint(hwnd, &state);

        ui.rclick_regions.clear();
        ui.context_titles.clear();
        ui.context_titles.push_str("app.exe · PID 7777");
        ui.rclick_regions.push(RClickRegion {
            rect: Rect::new(40.0, 120.0, 400.0, 32.0),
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

        assert!(ui.open_context_menu_at(220.0, 136.0));
        ui.menu_progress = 1.0;

        for (label, expected_action) in [
            (
                "性能与调度",
                UiAction::SetProcessPriorityPid(7777, 42, PriorityClass::High),
            ),
            ("诊断与调试", UiAction::WriteMinidumpPid(7777, 42)),
            ("复制", UiAction::CopyProcessCommandLinePid(7777)),
        ] {
            let parent_idx = ui
                .context_menu
                .items
                .iter()
                .position(|item| item.label == label)
                .unwrap_or_else(|| panic!("missing submenu parent {label}"));
            let parent_r = ui
                .context_menu
                .parent_item_rect(parent_idx, ui.width, ui.height, 0.0, 1.0)
                .expect("parent rect");

            assert!(ui.update_hover(parent_r.x + 20.0, parent_r.y + parent_r.h * 0.5));
            assert_eq!(ui.context_menu.active_submenu, Some(parent_idx));

            ui.paint(hwnd, &state);
            assert!(ui.context_menu.submenu_rect.is_some());

            let sub_hit = ui
                .hit_regions
                .iter()
                .rfind(|hit| hit.action == expected_action)
                .map(|hit| hit.rect)
                .unwrap_or_else(|| panic!("missing submenu hit region for {expected_action:?}"));
            assert_eq!(
                ui.hit_test(sub_hit.x + sub_hit.w * 0.5, sub_hit.y + sub_hit.h * 0.5),
                expected_action
            );
        }

        // Hovering a non-parent item collapses the active submenu.
        let first_r = ui
            .context_menu
            .parent_item_rect(0, ui.width, ui.height, 0.0, 1.0)
            .expect("first item rect");
        assert!(ui.update_hover(first_r.x + 20.0, first_r.y + first_r.h * 0.5));
        assert_eq!(ui.context_menu.active_submenu, None);

        ui.close_context_menu();
        assert!(!ui.is_context_menu_open());
        Ok(())
    })();
    // SAFETY: all paint calls finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn submenu_hover_tolerance_tracks_both_opening_directions() {
    for direction in [-1.0_f32, 1.0] {
        let anchor = (300.0, 200.0);
        let sub = Rect::new(
            if direction > 0.0 { 420.0 } else { 0.0 },
            10.0,
            180.0,
            460.0,
        );
        let diagonal = (anchor.0 + direction * 50.0, 260.0);
        assert!(submenu_hover_corridor(anchor, anchor, diagonal, sub));
        assert!(!submenu_hover_corridor(anchor, diagonal, anchor, sub));
        assert!(!submenu_hover_corridor(
            anchor,
            anchor,
            (diagonal.0, 450.0),
            sub
        ));
    }
}

#[test]
fn history_timestamps_zoom_and_empty_ranges_share_plot_coordinates() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Performance);
    ui.active_metric = PerfMetric::History;
    let now = now_unix_secs();
    let start = now - 3600;
    ui.set_history(
        [360, 720, 3240]
            .into_iter()
            .map(|offset| HistoryPoint {
                timestamp_secs: start + offset,
                cpu_percent: 30.0,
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
    let panel = Rect::new(220.0, 44.0, 700.0, 400.0);
    ui.set_history_zoom(Some((start, now)));
    ui.draw_history_panel(panel, 246.0, 648.0, &state);
    for (actual, expected) in ui.history_x.iter().zip([0.1, 0.2, 0.9]) {
        assert!((actual - expected).abs() < 0.0001);
    }
    let x = ui.history_plot.x + ui.history_plot.w * 0.2;
    assert_eq!(ui.history_index_at(x), Some(1));
    assert!(ui.zoom_history_at(x, 1.0));
    let (left, right) = ui.history_zoom_range.unwrap();
    assert_eq!(left + (right - left) / 5, start + 720);

    ui.set_history_zoom(Some((start + 1200, start + 1500)));
    ui.hit_regions.clear();
    ui.draw_history_panel(panel, 246.0, 648.0, &state);
    assert!(ui.history_cpu.is_empty());
    assert!(ui.history_plot.w > 0.0);
    assert_eq!(ui.history_index_at(ui.history_plot.x), None);
    assert!(ui.scroll_at(ui.history_plot.x + 10.0, ui.history_plot.y + 10.0, -1.0, 0));
    let (left, right) = ui.history_zoom_range.unwrap();
    assert!(right - left > 300);
    Ok(())
}

#[test]
fn context_menu_and_submenu_flip_inside_viewport_at_bottom_right()
-> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    ui.resize(1000, 680, 96);
    ui.rclick_regions.clear();
    ui.context_titles.clear();
    ui.context_titles.push_str("edge.exe · PID 8888");
    ui.rclick_regions.push(RClickRegion {
        rect: Rect::new(800.0, 620.0, 180.0, 40.0),
        title: 0..ui.context_titles.len(),
        target: ContextTarget::Process {
            pid: 8888,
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

    assert!(ui.open_context_menu_at(960.0, 650.0));
    ui.menu_progress = 1.0;

    let (main_r, _, _) = ui.context_menu.compute_main_rect(ui.width, ui.height, 1.0);
    assert!(main_r.x >= MENU_MARGIN);
    assert!(main_r.y >= MENU_MARGIN);
    assert!(main_r.x + main_r.w <= ui.width - MENU_MARGIN + 0.5);
    assert!(main_r.y + main_r.h <= ui.height - MENU_MARGIN + 0.5);

    let perf_idx = ui
        .context_menu
        .items
        .iter()
        .position(|item| item.label == "性能与调度")
        .expect("missing 性能与调度");
    assert!(ui.open_context_submenu(perf_idx));
    let sub_r = ui.context_menu.submenu_rect.expect("submenu rect");
    assert!(
        sub_r.x + sub_r.w <= main_r.x,
        "submenu should flip to left of main menu at right edge: sub_r={sub_r:?}, main_r={main_r:?}"
    );
    assert!(sub_r.x >= MENU_MARGIN);
    assert!(sub_r.y >= MENU_MARGIN);
    assert!(sub_r.x + sub_r.w <= ui.width - MENU_MARGIN + 0.5);
    assert!(sub_r.y + sub_r.h <= ui.height - MENU_MARGIN + 0.5);
    Ok(())
}

#[test]
fn trim_for_tray_hide_releases_icon_and_history_caches() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    ui.icon_cache.insert(
        "C:\\Windows\\System32\\notepad.exe",
        Some(velt_core::IconPixels {
            width: 16,
            height: 16,
            rgba: vec![255; 16 * 16 * 4],
        }),
    );
    ui.set_history(Arc::from([HistoryPoint {
        timestamp_secs: 1_700_000_000,
        cpu_percent: 25.0,
        memory_percent: 50.0,
        disk_kbps: Some(0),
        cpu_source: Default::default(),
        net_adapter_luid: None,
        net_kbps: Some(0),
        top_processes: Default::default(),
    }]));
    ui.history_cpu.extend_from_slice(&[10.0, 20.0, 30.0]);
    ui.history_x.extend_from_slice(&[0.0, 0.5, 1.0]);
    assert!(!ui.icon_cache.is_empty());
    assert!(!ui.history_points.is_empty());

    ui.trim_for_tray_hide();
    assert!(ui.icon_cache.is_empty());
    assert!(ui.history_points.is_empty());
    assert!(ui.history_cpu.is_empty());
    assert_eq!(ui.history_cpu.capacity(), 0);
    assert!(ui.history_x.is_empty());
    assert_eq!(ui.history_x.capacity(), 0);
    assert!(ui.cached_proc_items.is_empty());
    assert_eq!(ui.cached_proc_items.capacity(), 0);
    Ok(())
}

#[test]
fn port_group_keys_and_palette_use_unicode_lowercase() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    let mut state = AppState::new();
    let empty_arc: Arc<str> = Arc::from("");
    let proc_sample = velt_core::ProcessSample {
        pid: 501,
        ppid: 4,
        name: "Éditeur.exe".to_owned(),
        group: velt_core::ProcessGroup::App,
        cpu_percent: 1.0,
        private_working_set: 1024 * 1024,
        working_set_size: 0,
        disk_bytes_per_sec: 0,
        net_bps: 0,
        threads: 1,
        handles: 16,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: 1024 * 1024,
        kernel_percent: 0.0,
        user_percent: 1.0,
        read_total_bytes: 0,
        write_total_bytes: 0,
        create_time: 100,
        exe_path: Arc::clone(&empty_arc),
        file_description: Arc::clone(&empty_arc),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::clone(&empty_arc),
        arch: "x64".to_owned(),
        integrity: String::new(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: false,
        category: velt_core::ProcessCategory::App,
        gpu_percent: 0.0,
        context_switches: 0,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::clone(&empty_arc),
        file_version: Arc::clone(&empty_arc),
        webview_host_name: Arc::clone(&empty_arc),
        webview_host_exe_path: empty_arc,
    };
    let snap = velt_core::SystemSnapshot {
        timestamp_ms: 1_000,
        summary: velt_core::SystemSummary::default(),
        processes: (0..45)
            .map(|n| velt_core::ProcessSample {
                pid: 600 + n,
                name: "other.exe".into(),
                ..proc_sample.clone()
            })
            .chain(std::iter::once(proc_sample.clone()))
            .collect(),
        ports: vec![velt_core::ListeningPort {
            protocol: velt_core::PortProtocol::Tcp,
            local_addr: "127.0.0.1".to_owned(),
            local_port: 9090,
            pid: 501,
            process_name: "Éditeur.exe".to_owned(),
            state: "LISTENING",
        }],
    };
    state.apply_snapshot(Arc::new(snap));

    ui.port_group_by_app = true;
    ui.ensure_port_display_cache(&state);
    assert_eq!(ui.port_group_keys.len(), 1);
    assert_eq!(
        ui.port_group_keys[0].as_ref(),
        velt_core::to_lowercase_unicode("Éditeur.exe").as_str()
    );

    ui.palette_input = "  éditeur  ".to_owned();
    let suggestions = ui.palette_suggestions(&state);
    assert!(
        suggestions
            .iter()
            .any(|(lbl, _, cmd)| lbl.contains("Éditeur.exe") && cmd == "pid 501"),
        "expected Unicode case-insensitive palette match, got {suggestions:?}"
    );
    Ok(())
}

#[cfg(feature = "theme-fluent")]
#[test]
fn fluent_page_switch_reports_dirty_while_transition_animates() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    ui.set_motion_enabled(true);
    ui.set_theme_id(ThemeId::Fluent);
    assert!(ui.is_fluent());
    let state = AppState::new();

    ui.set_active_tab(ActiveTab::Performance);
    let (keep, dirty) = ui.tick_animations(&state);
    assert!(
        keep,
        "Fluent page transition must keep the animation timer alive"
    );
    assert!(
        dirty,
        "Fluent page transition must request a repaint while animating"
    );

    let end = Instant::now() + std::time::Duration::from_millis(301);
    assert_eq!(ui.tick_animations_at(&state, end), (false, true));
    assert!(!ui.has_pending_animation());
    ui.set_active_tab(ActiveTab::Users);
    assert!(ui.has_pending_animation());
    ui.set_motion_enabled(false);
    assert!(!ui.has_pending_animation());
    ui.set_active_tab(ActiveTab::Startup);
    assert_eq!(ui.page_entrance(), 1.0);
    assert!(!ui.has_pending_animation());
    Ok(())
}

#[test]
fn service_start_mark_waits_for_running_and_respects_reduced_motion() -> windows_core::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use velt_core::{ServiceStartType, ServiceStatus};

    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Services);
    ui.set_motion_enabled(true);
    let t = Instant::now();
    let rows = |status| {
        vec![ServiceInfo {
            name: "sync".into(),
            display_name: "Workspace Sync Service".into(),
            description: String::new(),
            start_type: ServiceStartType::Auto,
            status,
            pid: None,
        }]
    };
    ui.set_services_at(rows(ServiceStatus::Stopped), t);
    let working = Arc::new(AtomicBool::new(true));
    ui.track_service_start(Arc::from("sync"), Arc::clone(&working));
    working.store(false, Ordering::Release);
    ui.set_services_at(rows(ServiceStatus::StartPending), t);
    assert!(ui.service_start_marks.is_empty());
    let running = t + Duration::from_secs(2);
    ui.set_services_at(rows(ServiceStatus::Running), running);
    assert_eq!(ui.service_running_mark("sync", running), 0.0);
    let half = running + Duration::from_millis(100);
    assert!((0.0..1.0).contains(&ui.service_running_mark("sync", half)));
    assert!(ui.tick_animations_at(&AppState::new(), half).1);
    ui.set_services_at(rows(ServiceStatus::Running), half);
    assert!(
        ui.service_running_mark("sync", half) > 0.0,
        "refresh must not restart the mark"
    );
    ui.set_motion_enabled(false);
    assert_eq!(ui.service_running_mark("sync", half), 1.0);
    ui.set_services_at(rows(ServiceStatus::Stopped), half);
    ui.track_service_start(Arc::from("sync"), working);
    ui.set_services_at(rows(ServiceStatus::Running), half);
    assert!(ui.service_start_marks.is_empty());
    Ok(())
}
