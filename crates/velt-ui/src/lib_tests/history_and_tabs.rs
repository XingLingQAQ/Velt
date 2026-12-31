//! History, tabs, ports and notification tests for the Velt UI root.

use super::*;

#[test]
fn history_hover_and_toast_hold_only_repaint_changed_pixels() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let state = AppState::new();
    ui.set_active_tab(ActiveTab::Performance);
    ui.active_metric = PerfMetric::History;
    ui.history_plot = Rect::new(400.0, 100.0, 600.0, 200.0);
    ui.list_scroll.viewport = ui.history_plot;
    ui.history_points = (0..10)
        .map(|i| HistoryPoint {
            timestamp_secs: i,
            cpu_percent: 0.0,
            memory_percent: 0.0,
            disk_kbps: Some(0),
            cpu_source: Default::default(),
            net_adapter_luid: None,
            net_kbps: Some(0),
            top_processes: Default::default(),
        })
        .collect::<Vec<_>>()
        .into();
    ui.history_start = 0;
    ui.history_end = 10;
    ui.history_display_range = Some((0, 9));
    assert!(ui.update_hover(410.0, 110.0));
    assert!(!ui.update_hover(411.0, 111.0));
    assert!(ui.update_hover(480.0, 111.0));
    assert!(ui.update_hover(100.0, 111.0));
    assert!(!ui.update_hover(101.0, 111.0));
    ui.nav_indicator_y = Some(ui.target_nav_indicator_y());
    ui.set_motion_enabled(true);
    // Do not count an in-progress sidebar entrance as a repaint caused by the toast.
    let start = Instant::now();
    for i in 1..=30 {
        ui.tick_animations_at(&state, start + std::time::Duration::from_millis(i * 40));
    }
    ui.show_toast("保持显示");
    let deadline = ui.toast_clock.deadline.unwrap();
    assert_eq!(
        ui.tick_animations_at(&state, deadline - std::time::Duration::from_secs(1)),
        (true, false)
    );
    assert_eq!(
        ui.tick_animations_at(&state, deadline + motion::TOAST_FADE / 2),
        (true, true)
    );
    Ok(())
}

#[test]
fn history_series_are_reused_and_replaced_when_same_length_data_changes() -> windows_core::Result<()>
{
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Performance);
    ui.active_metric = PerfMetric::History;
    let point = |cpu| HistoryPoint {
        timestamp_secs: now_unix_secs(),
        cpu_percent: cpu,
        memory_percent: 42.0,
        disk_kbps: Some(2048),
        cpu_source: Default::default(),
        net_adapter_luid: None,
        net_kbps: Some(1024),
        top_processes: Default::default(),
    };
    ui.set_history(vec![point(10.0), point(20.0)].into());
    let rect = Rect::new(400.0, 44.0, 800.0, 700.0);
    let state = AppState::new();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    let revision = ui.history_revision;
    let storage = ui.history_cpu.as_ptr();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_eq!(ui.history_revision, revision);
    assert_eq!(ui.history_cpu.as_ptr(), storage);
    ui.set_history(vec![point(30.0), point(40.0)].into());
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_ne!(ui.history_revision, revision);
    assert_eq!(ui.history_cpu, [30.0, 40.0]);
    ui.history_metric = HistoryMetric::Disk;
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_eq!(ui.history_cpu, [2.0, 2.0]);
    ui.history_metric = HistoryMetric::Network;
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_eq!(ui.history_cpu, [1.0, 1.0]);
    let mut absent = point(21.0);
    absent.net_kbps = None;
    let mut idle = point(20.0);
    idle.net_kbps = Some(0);
    ui.set_history(vec![idle, absent, point(22.0)].into());
    ui.history_pinned_idx = Some(1);
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_eq!(ui.history_cpu[0], 0.0);
    assert!(ui.history_cpu[1].is_nan());
    assert_eq!(ui.history_cpu[2], 1.0);
    assert!(ui.history_max.is_finite());

    for metric in [
        HistoryMetric::Cpu,
        HistoryMetric::Memory,
        HistoryMetric::Disk,
        HistoryMetric::Network,
    ] {
        let r = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::SetHistoryMetric(metric))
            .map(|h| h.rect)
            .expect("history metric segment hit region missing");
        assert_eq!(
            ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5),
            UiAction::SetHistoryMetric(metric)
        );
    }
    assert!(
        ui.history_stats_top_y >= ui.history_chart_bottom_y + 12.0,
        "history stats top ({}) must be >= 12px below chart bottom ({})",
        ui.history_stats_top_y,
        ui.history_chart_bottom_y
    );
    assert!(
        ui.history_top_row_y >= ui.history_stats_bottom_y + 12.0,
        "history top processes row ({}) must be >= 12px below stats bottom ({})",
        ui.history_top_row_y,
        ui.history_stats_bottom_y
    );
    Ok(())
}

#[test]
fn ordinary_toasts_do_not_discard_the_first_queued_alert() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let state = AppState::new();
    ui.queue_alert("First".into());
    ui.queue_alert("Second".into());
    ui.show_toast("Saved");
    ui.show_toast("Refreshed");
    ui.queue_alert("Third".into());
    for expected in ["First", "Second", "Third"] {
        let end = ui.toast_clock.deadline.unwrap() + motion::TOAST_FADE;
        ui.tick_animations_at(&state, end);
        assert_eq!(ui.status_toast.as_deref(), Some(expected));
    }
    assert!(ui.pending_alerts.is_empty());
    Ok(())
}

#[test]
fn logoff_confirmation_expires_when_the_login_changes() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let original = UserSession {
        session_id: 7,
        username: "Example".into(),
        domain: "HOST".into(),
        session_name: "Console".into(),
        state: velt_core::SessionState::Active,
        logon_time: 100,
    };
    ui.set_sessions(vec![original.clone()]);
    ui.open_logoff_confirm(original.clone());
    ui.set_sessions(vec![original.clone()]);
    assert!(ui.take_logoff_confirmation(8).is_none());
    assert!(ui.take_logoff_confirmation(7).is_some());
    assert!(ui.take_logoff_confirmation(7).is_none());
    for changed in [
        UserSession {
            username: "Other".into(),
            ..original.clone()
        },
        UserSession {
            logon_time: 200,
            ..original.clone()
        },
        UserSession {
            domain: "Other".into(),
            ..original.clone()
        },
    ] {
        ui.set_sessions(vec![original.clone()]);
        ui.open_logoff_confirm(original.clone());
        ui.set_sessions(vec![changed]);
        assert!(ui.delete_confirm.is_none());
        assert!(ui.take_logoff_confirmation(7).is_none());
    }
    ui.open_logoff_confirm(original);
    ui.set_sessions(Vec::new());
    assert!(ui.delete_confirm.is_none());
    Ok(())
}

#[test]
fn user_session_reads_distinguish_failure_and_do_not_rebuild_an_unchanged_list()
-> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Users);
    assert!(ui.session_read_state == SessionReadState::Loading);
    assert!(ui.set_sessions(Vec::new()));
    assert!(ui.session_read_state == SessionReadState::Ready);
    assert!(!ui.set_sessions(Vec::new()));

    let session = UserSession {
        session_id: 7,
        username: "Alex".into(),
        domain: "HOST".into(),
        session_name: "Console".into(),
        state: SessionState::Active,
        logon_time: 100,
    };
    assert!(ui.set_sessions(vec![session.clone()]));
    ui.expanded_sessions.insert(7);
    ui.expanded_user_groups.insert((7, Arc::from("Example")));
    ui.open_logoff_confirm(session.clone());
    assert!(!ui.set_sessions(vec![session.clone()]));
    let disconnected = UserSession {
        state: SessionState::Disconnected,
        ..session.clone()
    };
    assert!(ui.set_sessions(vec![disconnected]));
    assert!(ui.expanded_sessions.contains(&7));
    assert!(ui.delete_confirm.is_some());

    let replacement = UserSession {
        logon_time: 200,
        ..session
    };
    assert!(ui.set_sessions(vec![replacement.clone()]));
    assert!(ui.expanded_sessions.is_empty() && ui.expanded_user_groups.is_empty());
    assert!(ui.delete_confirm.is_none());

    ui.open_logoff_confirm(replacement.clone());
    assert!(ui.set_session_read_failed());
    assert!(ui.session_read_state == SessionReadState::Failed);
    assert!(ui.sessions.is_empty() && ui.delete_confirm.is_none());
    assert!(!ui.set_session_read_failed());
    assert!(ui.set_sessions(vec![replacement]));
    assert!(ui.session_read_state == SessionReadState::Ready);
    ui.set_active_tab(ActiveTab::Processes);
    assert!(ui.session_read_state == SessionReadState::Loading);
    Ok(())
}

#[test]
fn simultaneous_rule_alerts_are_displayed_in_order() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let state = AppState::new();
    ui.queue_alert("First".into());
    ui.queue_alert("Second".into());
    ui.queue_alert("Third".into());
    assert_eq!(ui.status_toast.as_deref(), Some("First"));
    for expected in ["Second", "Third"] {
        let end = ui.toast_clock.deadline.unwrap() + motion::TOAST_FADE;
        ui.tick_animations_at(&state, end);
        assert_eq!(ui.status_toast.as_deref(), Some(expected));
    }
    assert!(ui.pending_alerts.is_empty());
    Ok(())
}

#[test]
fn port_list_count_and_export_share_all_filters() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let ports = vec![
        ListeningPort {
            protocol: PortProtocol::Tcp,
            local_addr: "::".into(),
            local_port: 80,
            pid: 10,
            process_name: "Server.exe".into(),
            state: "LISTENING",
        },
        ListeningPort {
            protocol: PortProtocol::Tcp,
            local_addr: "127.0.0.1".into(),
            local_port: 80,
            pid: 11,
            process_name: "Other.exe".into(),
            state: "LISTENING",
        },
        ListeningPort {
            protocol: PortProtocol::Udp,
            local_addr: "::".into(),
            local_port: 80,
            pid: 12,
            process_name: "Bound.exe".into(),
            state: "BOUND",
        },
    ];
    let mut state = AppState::new();
    state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 1000,
        summary: Default::default(),
        processes: Vec::new(),
        ports,
    }));
    ui.port_proto_filter = PortProtoFilter::TcpV6;
    ui.port_state_filter = PortStateFilter::Listening;
    ui.hunter_port_input = "tcpv6".into();
    ui.ensure_port_display_cache(&state);
    assert_eq!(ui.cached_port_matched_count, 1);
    let filtered = ui.hunter_filtered_ports(&state);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].pid, 10);
    let csv = velt_state::export_ports_csv(&filtered);
    assert!(csv.contains("Server.exe"));
    assert!(!csv.contains("Other.exe"));
    ui.set_port_state_filter(PortStateFilter::Bound);
    ui.ensure_port_display_cache(&state);
    assert_eq!(ui.cached_port_matched_count, 0);
    assert!(ui.hunter_filtered_ports(&state).is_empty());
    Ok(())
}

#[test]
fn history_zoom_heatmap_and_process_watch_modes_render_cleanly() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Performance);
    ui.active_metric = PerfMetric::History;
    let now = now_unix_secs();
    let pt = |dt: u64, cpu: f32, mem: f32| HistoryPoint {
        timestamp_secs: now.saturating_sub(dt),
        cpu_percent: cpu,
        memory_percent: mem,
        disk_kbps: Some(1024),
        cpu_source: Default::default(),
        net_adapter_luid: None,
        net_kbps: Some(512),
        top_processes: Default::default(),
    };
    ui.set_history(
        vec![
            pt(300, 90.0, 50.0),
            pt(240, 92.0, 52.0),
            pt(180, 20.0, 90.0),
            pt(120, 25.0, 91.0),
        ]
        .into(),
    );
    let rect = Rect::new(400.0, 44.0, 800.0, 700.0);
    let mut state = AppState::new();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert!(ui.history_plot.w > 0.0);
    assert!(ui.scroll_at(
        ui.history_plot.x + ui.history_plot.w * 0.5,
        ui.history_plot.y + ui.history_plot.h * 0.5,
        1.0,
        0,
    ));
    assert!(ui.history_zoom_range.is_some());
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert!(
        ui.hit_regions
            .iter()
            .any(|h| h.action == UiAction::ResetHistoryZoom)
    );

    ui.history_view_mode = HistoryViewMode::Heatmap30d;
    ui.hit_regions.clear();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert_eq!(ui.heatmap_anomalies.len(), 2);
    assert!(
        ui.hit_regions
            .iter()
            .any(|h| matches!(h.action, UiAction::JumpToHistoryRange(_, _)))
    );

    state
        .process_watch
        .toggle_watch(r"C:\Apps\demo.exe", "demo.exe", None, now)
        .unwrap();
    ui.history_view_mode = HistoryViewMode::ProcessWatch;
    ui.hit_regions.clear();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert!(
        ui.hit_regions
            .iter()
            .any(|h| matches!(h.action, UiAction::SelectWatchProgram(0)))
    );
    assert!(
        !ui.hit_regions
            .iter()
            .any(|h| matches!(h.action, UiAction::RemoveWatchProgram(_)))
    );
    state.process_watch.stop_watch_by_key(r"c:\apps\demo.exe");
    ui.hit_regions.clear();
    ui.draw_history_panel(rect, 426.0, 748.0, &state);
    assert!(ui.hit_regions.iter().any(|h| matches!(&h.action, UiAction::RemoveWatchProgram(key) if key.as_ref() == r"c:\apps\demo.exe")));
    Ok(())
}

#[test]
fn stopped_watch_programs_are_reachable_in_all_32_slots() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let mut state = AppState::new();
    for i in 0..velt_state::MAX_WATCHED_PROGRAMS {
        let name = format!("p{i}.exe");
        state
            .process_watch
            .toggle_watch("", &name, None, 1000)
            .unwrap();
    }
    for i in 0..velt_state::MAX_WATCHED_PROGRAMS {
        state
            .process_watch
            .stop_watch_by_key(&format!("name:p{i}.exe"));
    }
    ui.history_view_mode = HistoryViewMode::ProcessWatch;
    let rect = Rect::new(400.0, 44.0, 800.0, 700.0);
    for i in 0..velt_state::MAX_WATCHED_PROGRAMS {
        ui.watch_selected_prog = i;
        ui.hit_regions.clear();
        ui.draw_history_panel(rect, 426.0, 748.0, &state);
        assert!(ui.hit_regions.iter().any(|h| matches!(&h.action,
                UiAction::RemoveWatchProgram(key) if key.as_ref() == format!("name:p{i}.exe"))));
        if i + 1 < velt_state::MAX_WATCHED_PROGRAMS {
            assert!(
                ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::SelectWatchProgram(i + 1))
            );
        }
    }
    Ok(())
}

#[test]
fn switching_tabs_releases_inactive_lists_and_cache_keys() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    for tab in [
        ActiveTab::Processes,
        ActiveTab::Services,
        ActiveTab::Users,
        ActiveTab::Startup,
        ActiveTab::Hunter,
        ActiveTab::Performance,
    ] {
        ui.set_active_tab(tab);
        ui.cached_proc_items = Vec::with_capacity(256);
        ui.proc_cache_key = Some((
            1,
            ViewMode::Normal,
            ProcessFilter::All,
            SortColumn::Memory,
            false,
            false,
            String::new(),
        ));
        ui.services = Vec::with_capacity(256);
        ui.cached_svc_indices = vec![0; 256];
        ui.svc_cache_key = Some((256, 0, String::new()));
        ui.sessions = Vec::with_capacity(256);
        ui.cached_users = Vec::with_capacity(256);
        ui.user_cache_key = Some((1, 256, String::new()));
        ui.startups = Vec::with_capacity(256);
        ui.cached_ports = vec![0; 256];
        ui.port_cache_key = Some((1, String::new(), PortProtoFilter::All, PortStateFilter::All));
        ui.hunter_lockers = Vec::with_capacity(256);
        ui.history_points = Arc::from([]);
        ui.selected_threads = Vec::with_capacity(256);
        ui.selected_handles = Vec::with_capacity(256);
        ui.selected_modules = Vec::with_capacity(256);
        ui.set_active_tab(ActiveTab::Settings);
        assert_eq!(ui.cached_proc_items.capacity(), 0);
        assert_eq!(ui.services.capacity(), 0);
        assert_eq!(ui.cached_svc_indices.capacity(), 0);
        assert_eq!(ui.sessions.capacity(), 0);
        assert_eq!(ui.cached_users.capacity(), 0);
        assert_eq!(ui.startups.capacity(), 0);
        assert_eq!(ui.cached_ports.capacity(), 0);
        assert_eq!(ui.hunter_lockers.capacity(), 0);
        assert!(ui.history_points.is_empty());
        assert_eq!(ui.selected_threads.capacity(), 0);
        assert_eq!(ui.selected_handles.capacity(), 0);
        assert_eq!(ui.selected_modules.capacity(), 0);
        assert!(
            ui.proc_cache_key.is_none()
                && ui.svc_cache_key.is_none()
                && ui.user_cache_key.is_none()
                && ui.port_cache_key.is_none()
        );
    }
    ui.set_active_tab(ActiveTab::Services);
    ui.services.reserve(32);
    let capacity = ui.services.capacity();
    ui.set_active_tab(ActiveTab::Services);
    assert_eq!(ui.services.capacity(), capacity);
    Ok(())
}

#[test]
fn port_demand_tracks_visible_consumers() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    let mut state = AppState::new();
    assert!(!ui.needs_ports(&state));
    state.mode = ViewMode::Pro;
    assert!(ui.needs_ports(&state));
    state.mode = ViewMode::Normal;
    state.search_query = ":8080".to_owned();
    assert!(ui.needs_ports(&state));
    ui.set_active_tab(ActiveTab::Performance);
    assert!(ui.needs_ports(&state));
    ui.set_active_tab(ActiveTab::Services);
    assert!(!ui.needs_ports(&state));
    ui.set_active_tab(ActiveTab::Hunter);
    assert!(!ui.needs_ports(&state));
    ui.hunter_mode = HunterMode::Port;
    assert!(ui.needs_ports(&state));
    ui.cached_ports = vec![0; 256];
    ui.port_cache_key = Some((1, String::new(), PortProtoFilter::All, PortStateFilter::All));
    ui.hunter_mode = HunterMode::File;
    ui.release_inactive_tab_data();
    assert_eq!(ui.cached_ports.capacity(), 0);
    assert!(ui.port_cache_key.is_none());
    Ok(())
}

#[test]
fn tab_rendering_rebuilds_only_active_data_after_switches_and_refreshes()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt tab cache test"),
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
        let mut collector = velt_core::SystemCollector::new()?;
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(collector.collect()?));
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        for _ in 0..2 {
            for tab in [
                ActiveTab::Processes,
                ActiveTab::Services,
                ActiveTab::Users,
                ActiveTab::Hunter,
                ActiveTab::Performance,
                ActiveTab::Startup,
                ActiveTab::Settings,
            ] {
                ui.set_active_tab(tab);
                if tab == ActiveTab::Services {
                    ui.set_services(velt_core::list_services()?);
                }
                if tab == ActiveTab::Users {
                    ui.set_sessions(velt_core::list_user_sessions()?);
                }
                ui.hunter_mode = HunterMode::Port;
                ui.paint(hwnd, &state);
                assert!(!ui.hit_regions.is_empty());
                assert_eq!(ui.proc_cache_key.is_some(), tab == ActiveTab::Processes);
                assert_eq!(
                    ui.port_cache_key.is_some(),
                    tab == ActiveTab::Hunter && !ui.uses_left_nav()
                );
                #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
                if ui.uses_left_nav() {
                    assert_eq!(ui.fluent.port_rev.is_some(), tab == ActiveTab::Hunter);
                }
                if tab != ActiveTab::Processes {
                    assert_eq!(ui.cached_proc_items.capacity(), 0);
                }
                if tab == ActiveTab::Hunter {
                    let ports = &ui.cached_ports;
                    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
                    let ports = if ui.uses_left_nav() {
                        &ui.fluent.port_indices
                    } else {
                        ports
                    };
                    assert_eq!(*ports, ui.hunter_filtered_port_indices(&state));
                }
            }
        }
        ui.set_active_tab(ActiveTab::Users);
        let session = |username: &str| UserSession {
            session_id: 1,
            username: username.to_owned(),
            domain: String::new(),
            session_name: "Console".to_owned(),
            state: SessionState::Active,
            logon_time: 100,
        };
        ui.set_sessions(vec![session("Alice")]);
        ui.paint(hwnd, &state);
        assert_eq!(ui.cached_users[0].username, "Alice");
        ui.set_sessions(vec![session("Bob")]);
        ui.paint(hwnd, &state);
        assert_eq!(ui.cached_users[0].username, "Bob");
        state.search_query = "Alice".to_owned();
        ui.paint(hwnd, &state);
        assert!(ui.cached_users.is_empty());
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn row_formatting_reuses_storage_and_preserves_units() {
    let mut buf = String::with_capacity(256);
    let ptr = buf.as_ptr();
    for (bytes, expected) in [
        (0, "0.0 MB"),
        (1_572_864, "1.5 MB"),
        (50 * 1024 * 1024, "50 MB"),
        (1024 * 1024 * 1024, "1.00 GB"),
        (u64::MAX, "17179869184.00 GB"),
    ] {
        assert_eq!(format_mem_into(&mut buf, bytes), expected);
        assert_eq!(buf.as_ptr(), ptr);
    }
    assert_eq!(
        format_text(&mut buf, format_args!("{:.1}%", Fixed::new(12.25))),
        "12.2%"
    );
    assert_eq!(format_text(&mut buf, format_args!(":{}", 65535)), ":65535");
    assert_eq!(
        format_text(&mut buf, format_args!("{}  ({})", "浏览器 😀", 12)),
        "浏览器 😀  (12)"
    );
    assert_eq!(buf.as_ptr(), ptr);
}

#[test]
fn byte_unit_formatting_supports_legacy_iec_and_si() {
    let mut buf = String::with_capacity(128);
    let ptr = buf.as_ptr();
    let gib = 1024_u64 * 1024 * 1024;
    assert_eq!(
        format_mem_unit_into(&mut buf, gib, ByteUnit::Legacy),
        "1.00 GB"
    );
    assert_eq!(
        format_mem_unit_into(&mut buf, gib, ByteUnit::BinaryIec),
        "1.00 GiB"
    );
    assert_eq!(
        format_mem_unit_into(&mut buf, gib, ByteUnit::DecimalSi),
        "1.07 GB"
    );

    let ten_mib = 10_u64 * 1024 * 1024;
    assert_eq!(
        format_mem_unit_into(&mut buf, ten_mib, ByteUnit::Legacy),
        "10.0 MB"
    );
    assert_eq!(
        format_mem_unit_into(&mut buf, ten_mib, ByteUnit::BinaryIec),
        "10.0 MiB"
    );
    assert_eq!(
        format_mem_unit_into(&mut buf, ten_mib, ByteUnit::DecimalSi),
        "10.5 MB"
    );

    let one_mib_s = 1024_u64 * 1024;
    assert_eq!(
        format_rate_unit_into(&mut buf, one_mib_s, ByteUnit::Legacy),
        "1.00 MB/s"
    );
    assert_eq!(
        format_rate_unit_into(&mut buf, one_mib_s, ByteUnit::BinaryIec),
        "1.00 MiB/s"
    );
    assert_eq!(
        format_rate_unit_into(&mut buf, one_mib_s, ByteUnit::DecimalSi),
        "1.05 MB/s"
    );

    assert_eq!(
        format_rate_mbs_into(&mut buf, 1.0, ByteUnit::Legacy, 2),
        "1.00 MB/s"
    );
    assert_eq!(
        format_rate_mbs_into(&mut buf, 1.0, ByteUnit::BinaryIec, 2),
        "1.00 MiB/s"
    );
    assert_eq!(
        format_rate_mbs_into(&mut buf, 1.0, ByteUnit::DecimalSi, 2),
        "1.05 MB/s"
    );
    assert_eq!(buf.as_ptr(), ptr);
}

#[test]
fn context_titles_survive_repaint_and_release() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    for _ in 0..2 {
        ui.rclick_regions.clear();
        ui.context_titles.clear();
        ui.context_titles.push_str("前一行");
        let start = ui.context_titles.len();
        ui.context_titles.push_str("浏览器 😀 · PID 123");
        ui.rclick_regions.push(RClickRegion {
            rect: Rect::new(0.0, 0.0, 100.0, 30.0),
            title: start..ui.context_titles.len(),
            target: ContextTarget::Process {
                pid: 123,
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
        assert!(ui.open_context_menu_at(10.0, 10.0));
        assert_eq!(ui.context_menu.title, "浏览器 😀 · PID 123");
    }
    ui.discard_resources();
    assert!(!ui.open_context_menu_at(10.0, 10.0));
    assert!(ui.proc_cache_key.is_none());
    Ok(())
}

#[test]
fn narrow_and_zero_window_sizes_never_panic() -> windows_core::Result<()> {
    assert_eq!(safe_clamp(50.0, 100.0, 80.0), 100.0);
    let mut ui = VeltUi::new(96)?;
    let state = AppState::new();
    for (w, h) in [(0u32, 0u32), (200, 120), (720, 480)] {
        ui.resize(w, h, 96);
        let _ = ui.compute_shell_layout();
        let _ = ui.update_hover(10.0, 10.0);
        let _ = ui.scroll_by_page(1.0, 10);
        let _ = ui.scroll_to_edge(true, 10);
        let _ = ui.palette_suggestions(&state);
    }
    Ok(())
}

#[test]
fn wheel_and_drawer_scroll_interpolate_smoothly_and_snap_within_half_px() -> windows_core::Result<()>
{
    let mut ui = VeltUi::new(192)?;
    let state = AppState::new();
    ui.list_scroll.viewport = Rect::new(200.0, 100.0, 600.0, 400.0);
    ui.list_scroll.content_h = 2000.0;
    assert!(ui.scroll_at(300.0, 200.0, -0.25, 0));
    assert!((ui.list_scroll.target - 21.0).abs() < 0.01);
    assert!(
        ui.list_scroll.offset > 0.0 && ui.list_scroll.offset < ui.list_scroll.target,
        "mouse wheel must advance scroll_offset on the first frame to avoid a zero-motion paint"
    );
    for _ in 0..600 {
        if !ui.tick_animations(&state).1 {
            break;
        }
    }
    assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);

    ui.drawer_panel_rect = Rect::new(840.0, 50.0, 360.0, 600.0);
    ui.drawer_scroll.viewport = Rect::new(850.0, 120.0, 340.0, 400.0);
    ui.drawer_scroll.content_h = 1200.0;
    assert!(ui.scroll_at(900.0, 200.0, -0.5, 0));
    assert!((ui.drawer_scroll.target - 36.0).abs() < 0.01);
    assert!(
        ui.drawer_scroll.offset > 0.0 && ui.drawer_scroll.offset < ui.drawer_scroll.target,
        "drawer wheel must advance drawer_scroll_offset on the first frame"
    );
    for _ in 0..600 {
        if !ui.tick_animations(&state).1 {
            break;
        }
    }
    assert_eq!(ui.drawer_scroll.offset, ui.drawer_scroll.target);
    Ok(())
}

#[test]
fn overlay_isolation_and_scroll_clamping_work() -> windows_core::Result<()> {
    let mut ui = VeltUi::new(96)?;
    ui.list_scroll.viewport = Rect::new(200.0, 100.0, 600.0, 400.0);
    ui.list_scroll.content_h = 1200.0;
    ui.list_scroll.offset = 500.0;
    ui.list_scroll.target = 500.0;
    ui.clamp_list_scroll(400.0, 200.0);
    assert_eq!(ui.list_scroll.offset, 0.0);
    assert_eq!(ui.list_scroll.target, 0.0);

    ui.list_scroll.content_h = 1200.0;
    ui.palette_open = true;
    assert!(!ui.scroll_at(300.0, 200.0, -1.0, 50));
    assert!(ui.double_click_at(300.0, 200.0).is_none());
    assert!(!ui.open_context_menu_at(300.0, 200.0));
    assert!(!ui.start_scrollbar_drag(300.0, 200.0));
    ui.palette_open = false;

    ui.set_focused_input(FocusedInput::Search);
    ui.set_active_tab(ActiveTab::Settings);
    assert_eq!(ui.focused_input, FocusedInput::None);

    // Switch animation states are keyed by stable action ID, never positional cursor.
    let r = Rect::new(0.0, 0.0, 32.0, 18.0);
    let id_a: Arc<str> = Arc::from("startup-a");
    let id_b: Arc<str> = Arc::from("startup-b");
    ui.draw_pill_switch(r, true, UiAction::ToggleStartup(Arc::clone(&id_a)));
    ui.draw_pill_switch(r, false, UiAction::ToggleStartup(Arc::clone(&id_b)));
    let key_a = switch_anim_key(&UiAction::ToggleStartup(Arc::clone(&id_a)));
    let key_b = switch_anim_key(&UiAction::ToggleStartup(Arc::clone(&id_b)));
    assert_ne!(key_a, key_b);
    assert_eq!(ui.switch_anims.get(&key_a).map(|e| e.pos), Some(1.0));
    assert_eq!(ui.switch_anims.get(&key_b).map(|e| e.pos), Some(0.0));
    // Drawing B first (simulating virtualized scroll) never leaks A's animation state.
    ui.draw_pill_switch(r, false, UiAction::ToggleStartup(Arc::clone(&id_b)));
    assert_eq!(ui.switch_anims.get(&key_b).map(|e| e.pos), Some(0.0));
    Ok(())
}

#[test]
fn nav_indicator_snaps_to_initial_tab_and_header_omits_ctrl_k_button()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt nav indicator test"),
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
        let state = AppState::new();

        // 1. Default startup on Processes tab
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        assert!(ui.nav_glider_x.is_none());
        assert_eq!(ui.tick_animations(&state), (false, false));
        assert!(ui.nav_glider_x.is_none());

        ui.paint(hwnd, &state);
        if ui.uses_left_nav() {
            assert!(ui.nav_glider_x.is_none());
            let service = ui
                .hit_regions
                .iter()
                .find(|r| r.action == UiAction::SelectTab(ActiveTab::Services))
                .unwrap()
                .rect;
            assert_eq!(
                ui.hit_test(service.x + service.w / 2.0, service.y + service.h / 2.0),
                UiAction::SelectTab(ActiveTab::Services)
            );
            ui.set_active_tab(ActiveTab::Services);
            ui.paint(hwnd, &state);
            assert!(ui.tick_animations(&state).0);
            assert!(ui.nav_glider_x.is_none());
            return Ok(());
        }
        let proc_btn = ui
            .hit_regions
            .iter()
            .filter(|r| r.action == UiAction::SelectTab(ActiveTab::Processes))
            .nth(1)
            .expect("Processes topbar tab");
        assert_eq!(ui.nav_glider_x, Some(proc_btn.rect.x));
        assert_eq!(ui.nav_glider_w, Some(proc_btn.rect.w));

        // Header embeds the Ctrl+K palette trigger inside the search bar.
        assert!(
            ui.hit_regions
                .iter()
                .any(|r| r.action == UiAction::OpenPalette)
        );
        let spy_count = ui
            .hit_regions
            .iter()
            .filter(|r| r.action == UiAction::StartWindowSpy)
            .count();
        assert_eq!(
            spy_count, 1,
            "Processes frame must render exactly one window spy button"
        );
        let spy_btn = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::StartWindowSpy)
            .expect("Window spy button");
        assert!(ui.search_rect.x + ui.search_rect.w <= spy_btn.rect.x - 6.0 + 0.01);

        // Subsequent tab switch animates horizontally from the snapped glider position
        ui.set_active_tab(ActiveTab::Services);
        ui.paint(hwnd, &state);
        let before_x = ui.nav_glider_x.expect("initialized glider");
        assert!(ui.tick_animations(&state).0);
        let after_x = ui.nav_glider_x.expect("animating glider");
        assert!(after_x > before_x);

        // 2. Custom default_tab startup (e.g. Performance, Hunter, Settings)
        for tab in [
            ActiveTab::Performance,
            ActiveTab::Startup,
            ActiveTab::Hunter,
            ActiveTab::MemoryCleaner,
            ActiveTab::Settings,
        ] {
            let mut custom_ui = VeltUi::new(96)?;
            custom_ui.set_render_preference(RenderPreference::Software);
            custom_ui.active_tab = tab;
            assert!(custom_ui.nav_glider_x.is_none());
            custom_ui.paint(hwnd, &state);
            let btn = custom_ui
                .hit_regions
                .iter()
                .find(|r| r.action == UiAction::SelectTab(tab))
                .expect("target topbar button");
            if tab == ActiveTab::Settings {
                assert!(custom_ui.nav_glider_x.is_none());
            } else {
                assert_eq!(custom_ui.nav_glider_x, Some(btn.rect.x));
            }
        }
        Ok(())
    })();
    // SAFETY: hwnd was created above and is destroyed once at test end.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn row_density_and_nav_index_round_trip() {
    let mut ui = VeltUi::new(96).expect("VeltUi init");
    ui.row_density = 0;
    assert_eq!(ui.row_height(), 28.0);
    ui.row_density = 1;
    assert_eq!(ui.row_height(), 34.0);
    ui.row_density = 2;
    assert_eq!(ui.row_height(), 40.0);

    let max_idx = if cfg!(feature = "plus") { 8 } else { 7 };
    for idx in 0..=max_idx {
        let tab = ActiveTab::from_nav_index(idx);
        assert_eq!(tab.nav_index(), idx as usize);
    }
    #[cfg(feature = "plus")]
    assert_eq!(ActiveTab::from_nav_index(8), ActiveTab::Kernel);
    assert_eq!(ActiveTab::from_nav_index(max_idx + 1), ActiveTab::Processes);
    assert_eq!(ActiveTab::from_nav_index(99), ActiveTab::Processes);
}

#[test]
fn close_modal_state_and_hit_blocking() {
    let mut ui = VeltUi::new(96).expect("VeltUi init");
    assert!(!ui.close_modal_open);
    assert!(!ui.close_modal_remember);
    assert!(!ui.any_overlay_open());

    ui.open_close_modal();
    assert!(ui.close_modal_open);
    assert!(!ui.close_modal_remember);
    assert!(ui.any_overlay_open());

    ui.toggle_close_modal_remember();
    assert!(ui.close_modal_remember);
    ui.toggle_close_modal_remember();
    assert!(!ui.close_modal_remember);

    ui.toggle_close_modal_remember();
    assert!(ui.close_modal_remember);
    ui.dismiss_close_modal();
    assert!(!ui.close_modal_open);
    assert!(!ui.close_modal_remember);
    assert!(!ui.any_overlay_open());
}

#[test]
fn memory_cleaner_scroll_matches_rendered_bounds_without_bounce()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt memory cleaner scroll test"),
            WS_POPUP,
            0,
            0,
            1100,
            620,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let state = AppState::new();
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::MemoryCleaner);
        ui.resize(1100, 620, 96);

        // 1. Initial render with 0 logs: content exceeds 620px window body, scroll starts at 0.
        ui.paint(hwnd, &state);
        let body = ui.list_scroll.viewport;
        assert!(body.h > 0.0);
        let max_scroll_0 = (ui.list_scroll.content_h - body.h).max(0.0);
        assert!(max_scroll_0 > 0.0);
        assert_eq!(ui.list_scroll.offset, 0.0);
        assert_eq!(ui.list_scroll.target, 0.0);

        // 2. Scroll to bottom via wheel (total_rows = 0) and verify zero bounce across re-renders.
        let cx = body.x + body.w * 0.5;
        let cy = body.y + body.h * 0.5;
        for _ in 0..20 {
            ui.scroll_at(cx, cy, -1.0, 0);
        }
        for _ in 0..600 {
            if !ui.tick_animations(&state).1 {
                break;
            }
        }
        assert!((ui.list_scroll.offset - max_scroll_0).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);
        assert!(!ui.scroll_at(cx, cy, -1.0, 0));
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - max_scroll_0).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);
        let _ = ui.tick_animations(&state);
        assert!((ui.list_scroll.offset - max_scroll_0).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);

        // 3. Scroll back to top and verify zero bounce.
        for _ in 0..20 {
            ui.scroll_at(cx, cy, 1.0, 0);
        }
        for _ in 0..600 {
            if !ui.tick_animations(&state).1 {
                break;
            }
        }
        assert_eq!(ui.list_scroll.offset, 0.0);
        assert_eq!(ui.list_scroll.target, 0.0);
        assert!(!ui.scroll_at(cx, cy, 1.0, 0));
        ui.paint(hwnd, &state);
        assert_eq!(ui.list_scroll.offset, 0.0);
        assert_eq!(ui.list_scroll.target, 0.0);

        // 4. Add log entries -> scroll to new bottom -> reduce logs -> verify clean clamp & zero bounce.
        ui.mem_clean_logs = (0..8)
            .map(|i| MemoryCleanLogEntry {
                timestamp_unix: 1_700_000_000 + i * 60,
                trigger: "手动",
                before_pct: 70,
                after_pct: 52,
                freed_bytes: 512 * 1024 * 1024,
            })
            .collect();
        ui.paint(hwnd, &state);
        let max_scroll_8 = (ui.list_scroll.content_h - ui.list_scroll.viewport.h).max(0.0);
        assert!(max_scroll_8 > max_scroll_0);
        assert!(ui.scroll_to_edge(true, 0));
        assert!((ui.list_scroll.offset - max_scroll_8).abs() < 0.01);
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - max_scroll_8).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);

        ui.mem_clean_logs.truncate(1);
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - max_scroll_0).abs() < 0.01);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - max_scroll_0).abs() < 0.01);
        let _ = ui.tick_animations(&state);
        assert_eq!(ui.list_scroll.offset, ui.list_scroll.target);

        Ok(())
    })();
    // SAFETY: `hwnd` was created in this test and is destroyed before returning.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}
