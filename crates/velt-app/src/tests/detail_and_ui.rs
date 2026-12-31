//! Process detail, runtime, search/escape layers, theme and onboarding tests.

use super::*;

#[test]
fn isolated_detail_slow_handles_survive_fast_main_and_errors_clear_old_data()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.state.mode = ViewMode::Pro;
    app.state.drawer_tab = DrawerTab::ThreadsHandles;
    app.state.selected_process = Some((1001, 100));
    app.ui.as_mut().unwrap().drawer_open = true;
    let (sent, done) = mpsc::channel();
    let mut first = true;
    app.detail_worker = Some(QueryWorker::start(
        move |(pid, create_time, tab, page)| {
            let fail = std::mem::take(&mut first);
            DetailData {
                pid,
                create_time,
                tab,
                page,
                exited: false,
                issue: fail.then_some(ReadIssue::Temporary),
                detail: (!fail).then(|| synthetic_detail(pid)),
                working_directory: None,
                threads: vec![],
                modules: vec![],
                #[cfg(feature = "plus")]
                protection: None,
                #[cfg(feature = "plus")]
                privileges: vec![],
            }
        },
        move || {
            let _ = sent.send(());
        },
    )?);
    let (start, running) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (notice, arrived) = mpsc::channel();
    app.handles_worker = Some(QueryWorker::start(
        move |(pid, created, page)| {
            let _ = start.send(pid);
            let result = if gate.recv_timeout(Duration::from_secs(3)).unwrap_or(false) {
                Ok(vec![velt_core::ProcessHandleItem {
                    kind: "sample".into(),
                    target: format!("fake-{pid}"),
                    handle_value: 1,
                    object_address: 0xffff_1000,
                    object_type_index: 37,
                }])
            } else {
                Err(CoreError::AccessDenied)
            };
            (pid, created, page, result)
        },
        move || {
            let _ = notice.send(());
        },
    )?);
    let wait = Duration::from_secs(2);
    for n in 0..5 {
        app.refresh_selected_detail();
        done.recv_timeout(wait)?;
        app.on_snapshot_ready(hwnd);
        let ui = app.ui.as_ref().unwrap();
        assert_eq!(ui.selected_detail.is_some(), n > 0);
        assert_eq!(ui.detail_notice.is_some(), n == 0);
    }
    assert_eq!(running.recv_timeout(wait)?, 1001);
    release.send(true)?;
    arrived.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.ui.as_ref().unwrap().selected_handles[0].target,
        "fake-1001"
    );

    app.refresh_selected_detail();
    assert_eq!(running.recv_timeout(wait)?, 1001);
    release.send(false)?;
    arrived.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    let ui = app.ui.as_ref().unwrap();
    assert!(ui.selected_handles.is_empty() && ui.handles_notice.unwrap().contains("权限"));
    app.refresh_selected_detail();
    assert!(app.handles_in_flight.is_none());
    app.detail_request = None; // manual retry
    app.refresh_selected_detail();
    assert_eq!(running.recv_timeout(wait)?, 1001);
    app.state.selected_process = Some((1002, 100));
    app.refresh_selected_detail();
    release.send(true)?;
    assert_eq!(running.recv_timeout(wait)?, 1002);
    assert!(arrived.try_recv().is_err());
    release.send(true)?;
    arrived.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    let ui = app.ui.as_ref().unwrap();
    assert_eq!(ui.selected_handles[0].target, "fake-1002");
    assert_eq!(ui.handles_notice, None);
    Ok(())
}

#[test]
fn isolated_detail_retry_is_bounded_and_permission_errors_wait_for_manual_refresh() {
    let mut retry = ReadRetry::default();
    assert!(retry.can_start());
    for skipped in [0, 1, 3] {
        retry.observed(Some(ReadIssue::Temporary));
        for _ in 0..skipped {
            assert!(!retry.can_start());
        }
        assert!(retry.can_start());
    }
    assert!(
        retry
            .observed(Some(ReadIssue::Temporary))
            .unwrap()
            .contains("F5")
    );
    assert!(!retry.can_start());
    retry.observed(None);
    assert!(retry.can_start());
    retry.observed(Some(ReadIssue::Denied));
    assert!(!retry.can_start());
}

#[test]
fn detail_refresh_keeps_visible_data_and_does_not_queue_behind_slow_queries()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _window) = input_window()?;
    app.ui.as_mut().unwrap().drawer_open = true;
    app.state.mode = ViewMode::Pro;
    app.state.selected_process = Some((1001, 100));
    let detail = synthetic_detail(1001);
    let (started, running) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (notify, ready) = mpsc::channel();
    app.detail_worker = Some(QueryWorker::start(
        move |(pid, create_time, tab, page)| {
            let _ = started.send(());
            let _ = gate.recv();
            DetailData {
                pid,
                create_time,
                tab,
                page,
                exited: false,
                issue: None,
                detail: Some(detail.clone()),
                working_directory: None,
                threads: Vec::new(),
                modules: Vec::new(),
                #[cfg(feature = "plus")]
                protection: None,
                #[cfg(feature = "plus")]
                privileges: Vec::new(),
            }
        },
        move || {
            let _ = notify.send(());
        },
    )?);
    app.refresh_selected_detail();
    running.recv_timeout(Duration::from_secs(2))?;
    app.refresh_selected_detail();
    app.refresh_selected_detail();
    release.send(())?;
    ready.recv_timeout(Duration::from_secs(2))?;
    app.on_snapshot_ready(HWND::default());
    assert!(!app.detail_in_flight);
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|ui| ui.selected_detail.is_some())
    );
    app.refresh_selected_detail();
    running.recv_timeout(Duration::from_secs(2))?;
    assert!(app.detail_in_flight);
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|ui| !ui.detail_loading && ui.selected_detail.is_some())
    );
    release.send(())?;
    ready.recv_timeout(Duration::from_secs(2))?;
    app.on_snapshot_ready(HWND::default());
    assert!(!app.detail_in_flight);
    Ok(())
}

#[test]
fn app_drop_drains_queued_rules_and_joins_maintenance() {
    let mut app = VeltApp::new_with_environment(None, None, None, None, false);
    let tx = Arc::new(MaintenanceQueue::default());
    let rx = tx.clone();
    let (done, completed) = mpsc::channel();
    app.pill_shared.borrow_mut().maintenance = Some(tx.clone());
    app.maintenance = Some(tx.clone());
    app.maintenance_thread = Some(std::thread::spawn(Box::new(move || {
        let mut writes = 0;
        loop {
            match rx.recv() {
                Maintenance::Rules(_) => writes += 1,
                Maintenance::Shutdown => break,
                _ => {}
            }
        }
        done.send(writes).unwrap();
    }) as Box<dyn FnOnce() + Send>));
    tx.send(Maintenance::Rules(Arc::from([])));
    drop(app);
    assert_eq!(completed.try_recv().unwrap(), 1);
}

#[test]
fn collect_smart_drive_indices_queries_all_unique_disks_and_never_defaults_to_zero() {
    let mut state = AppState::new();
    assert!(collect_smart_drive_indices(&state).is_empty());

    let summary = velt_core::SystemSummary {
        disks: vec![
            velt_core::DiskSample {
                instance: "1 D:".into(),
                ..Default::default()
            },
            velt_core::DiskSample {
                instance: "0 C:".into(),
                ..Default::default()
            },
            velt_core::DiskSample {
                instance: "0 E:".into(),
                ..Default::default()
            },
            velt_core::DiskSample {
                instance: "_Total".into(),
                ..Default::default()
            },
            velt_core::DiskSample {
                instance: "99999999999999999999 X:".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    state.latest = Some(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 1,
        summary,
        processes: Vec::new(),
        ports: Vec::new(),
    }));
    assert_eq!(collect_smart_drive_indices(&state), vec![0, 1]);

    state.select_disk(Some("1 D:".into()));
    assert_eq!(collect_smart_drive_indices(&state), vec![1]);

    state.select_disk(Some("_Total".into()));
    assert!(collect_smart_drive_indices(&state).is_empty());
}

#[test]
fn missing_smart_worker_clears_loading() -> windows::core::Result<()> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    let mut ui = VeltUi::new(96)?;
    ui.disk_smart_loading = true;
    app.ui = Some(ui);
    app.request_disk_smart();
    assert!(app.ui.as_ref().is_some_and(|ui| !ui.disk_smart_loading));
    Ok(())
}

#[test]
fn missing_cached_process_path_is_resolved() {
    assert!(!resolve_process_path(std::process::id(), String::new()).is_empty());
    assert_eq!(resolve_process_path(0, "cached.exe".into()), "cached.exe");
}

#[test]
fn page_switches_return_while_enumeration_is_blocked() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let (started, running) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (notify, ready) = mpsc::channel();
    app.tab_worker = Some(QueryWorker::start(
        move |(_, page)| {
            let _ = started.send(());
            let _ = gate.recv();
            (page, Ok(TabData::Services(Vec::new())))
        },
        move || {
            let _ = notify.send(());
        },
    )?);
    app.select_tab(ActiveTab::Services);
    running.recv_timeout(Duration::from_secs(2))?;
    let start = Instant::now();
    app.select_tab(ActiveTab::Startup);
    app.select_tab(ActiveTab::Users);
    app.select_tab(ActiveTab::Services);
    let elapsed = start.elapsed();
    release.send(())?;
    running.recv_timeout(Duration::from_secs(2))?;
    release.send(())?;
    ready.recv_timeout(Duration::from_secs(2))?;
    assert!(
        elapsed < Duration::from_millis(20),
        "UI waited for enumeration: {elapsed:?}"
    );
    let current_page = app.ui.as_ref().map(|ui| ui.page_generation);
    let completed_page = app
        .tab_worker
        .as_ref()
        .and_then(QueryWorker::take)
        .map(|(page, _)| page);
    assert_eq!(completed_page, current_page);
    eprintln!("3 page switches with blocked enumeration: {elapsed:?}");
    Ok(())
}

#[test]
fn visible_user_page_refreshes_in_place_and_recovers_after_a_failed_read()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let (started, running) = mpsc::channel();
    let (result, reply) = mpsc::channel();
    let (notify, ready) = mpsc::channel();
    app.tab_worker = Some(QueryWorker::start(
        move |(tab, page)| {
            let _ = started.send(tab);
            (page, reply.recv().unwrap_or(Err(CoreError::NotFound)))
        },
        move || {
            let _ = notify.send(());
        },
    )?);
    let wait = Duration::from_secs(2);
    let session = velt_core::UserSession {
        session_id: 2,
        username: "Remote".into(),
        domain: "HOST".into(),
        session_name: "RDP-Tcp#2".into(),
        state: velt_core::SessionState::Active,
        logon_time: 100,
    };
    let hwnd = HWND::default();
    app.select_tab(ActiveTab::Users);
    assert_eq!(running.recv_timeout(wait)?, ActiveTab::Users);
    result.send(Ok(TabData::Users(vec![session.clone()])))?;
    ready.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.ui.as_ref().unwrap().sessions.as_slice(),
        std::slice::from_ref(&session)
    );
    let (page, due) = app.tab_poll_due.expect("user refresh scheduled");
    app.poll_tab_data(due - Duration::from_millis(1), true);
    app.poll_tab_data(due, false);
    assert_eq!(app.tab_poll_due, Some((page, due)));
    assert!(running.try_recv().is_err());

    app.poll_tab_data(due, true);
    assert_eq!(running.recv_timeout(wait)?, ActiveTab::Users);
    app.poll_tab_data(due + Duration::from_secs(60), true);
    assert!(app.tab_poll_due.is_none(), "wait for the outstanding read");
    result.send(Err(CoreError::AccessDenied))?;
    ready.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    assert!(app.ui.as_ref().unwrap().sessions.is_empty());
    let (_, retry) = app.tab_poll_due.expect("failed reads get a retry");

    app.poll_tab_data(retry, true);
    assert_eq!(running.recv_timeout(wait)?, ActiveTab::Users);
    let disconnected = velt_core::UserSession {
        state: velt_core::SessionState::Disconnected,
        ..session
    };
    result.send(Ok(TabData::Users(vec![disconnected.clone()])))?;
    ready.recv_timeout(wait)?;
    app.on_snapshot_ready(hwnd);
    assert_eq!(app.ui.as_ref().unwrap().sessions, [disconnected]);
    let (_, due) = app.tab_poll_due.unwrap();
    app.select_tab(ActiveTab::Processes);
    app.poll_tab_data(due, true);
    assert!(app.tab_poll_due.is_none());
    assert!(running.try_recv().is_err());
    Ok(())
}

#[test]
fn search_box_ctrl_a_select_all_delete_backspace_and_replace()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();

    // Ctrl+F focuses search box
    app.on_key_down(hwnd, b'F' as u16, true);
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::Search))
    );

    for ch in "chrome".chars() {
        app.on_char(hwnd, ch);
    }
    assert_eq!(app.state.search_query, "chrome");

    // Ctrl+A + Backspace clears all
    app.on_key_down(hwnd, b'A' as u16, true);
    assert!(app.ui.as_ref().is_some_and(|u| u.focused_selected_all()));
    app.on_char(hwnd, '\u{8}');
    assert_eq!(app.state.search_query, "");
    assert!(app.ui.as_ref().is_some_and(|u| !u.focused_selected_all()));

    // Ctrl+A + Delete clears all
    for ch in "edge".chars() {
        app.on_char(hwnd, ch);
    }
    app.on_key_down(hwnd, b'A' as u16, true);
    assert!(app.ui.as_ref().is_some_and(|u| u.focused_selected_all()));
    app.on_key_down(hwnd, 0x2E, false);
    assert_eq!(app.state.search_query, "");
    assert!(app.ui.as_ref().is_some_and(|u| !u.focused_selected_all()));

    // Ctrl+A + typing replaces all
    for ch in "firefox".chars() {
        app.on_char(hwnd, ch);
    }
    app.on_key_down(hwnd, b'A' as u16, true);
    app.on_char(hwnd, 'p');
    assert_eq!(app.state.search_query, "p");
    assert!(app.ui.as_ref().is_some_and(|u| !u.focused_selected_all()));

    // Arrow key cancels selection without deleting text
    app.on_key_down(hwnd, b'A' as u16, true);
    assert!(app.ui.as_ref().is_some_and(|u| u.focused_selected_all()));
    app.on_key_down(hwnd, 0x25, false);
    assert_eq!(app.state.search_query, "p");
    assert!(app.ui.as_ref().is_some_and(|u| !u.focused_selected_all()));
    Ok(())
}

#[test]
fn search_box_caret_navigation_partial_selection_and_mouse_hit_test()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();

    app.on_key_down(hwnd, b'F' as u16, true);
    for ch in "hello world".chars() {
        app.on_char(hwnd, ch);
    }
    assert_eq!(app.state.search_query, "hello world");
    assert_eq!(
        app.ui
            .as_ref()
            .map(|u| u.search_caret(&app.state.search_query)),
        Some(11)
    );

    // Home -> Right x2 -> insert 'X' at index 2
    app.on_key_down(hwnd, 0x24, false);
    assert_eq!(
        app.ui
            .as_ref()
            .map(|u| u.search_caret(&app.state.search_query)),
        Some(0)
    );
    app.on_key_down(hwnd, 0x27, false);
    app.on_key_down(hwnd, 0x27, false);
    app.on_char(hwnd, 'X');
    assert_eq!(app.state.search_query, "heXllo world");
    assert_eq!(
        app.ui
            .as_ref()
            .map(|u| u.search_caret(&app.state.search_query)),
        Some(3)
    );

    // Backspace removes 'X', Delete removes 'l'
    app.on_char(hwnd, '\u{8}');
    assert_eq!(app.state.search_query, "hello world");
    app.on_key_down(hwnd, 0x2E, false);
    assert_eq!(app.state.search_query, "helo world");

    // Programmatic partial selection replacement
    if let Some(ui) = &mut app.ui {
        ui.set_search_selection(&app.state.search_query, 0, 4);
        assert_eq!(
            ui.search_selection_range(app.state.search_query.len()),
            Some((0, 4))
        );
    }
    app.on_char(hwnd, 'H');
    app.on_char(hwnd, 'i');
    assert_eq!(app.state.search_query, "Hi world");
    assert_eq!(
        app.ui
            .as_ref()
            .map(|u| u.search_caret(&app.state.search_query)),
        Some(2)
    );
    Ok(())
}

#[test]
fn performance_compact_double_click_button_escape_and_navigation()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden window until the closure finishes.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt compact regression"),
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
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        let mut ui = VeltUi::new(96)?;
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.cpu_grid_mode = true;
        app.ui = Some(ui);
        app.ui.as_mut().unwrap().paint(hwnd, &app.state);
        let chart_point = |ui: &VeltUi| {
            (64..780)
                .step_by(8)
                .flat_map(|y| (0..1240).step_by(8).map(move |x| (x as f32, y as f32)))
                .find(|&(x, y)| {
                    ui.double_click_at(x, y) == Some(DoubleClickAction::TogglePerfCompact)
                })
                .expect("visible chart double-click target")
        };
        let (x, y) = chart_point(app.ui.as_ref().unwrap());
        assert_eq!(
            app.ui.as_ref().unwrap().double_click_at(x, y),
            Some(DoubleClickAction::TogglePerfCompact)
        );
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        app.on_mouse_double_click(hwnd, x, y);
        assert!(app.ui.as_ref().unwrap().perf_compact());
        app.ui.as_mut().unwrap().paint(hwnd, &app.state);
        let (x, y) = chart_point(app.ui.as_ref().unwrap());
        app.on_mouse_double_click(hwnd, x, y);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
        app.on_key_down(hwnd, 0x1B, false);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        assert!(app.ui.as_ref().unwrap().cpu_grid_mode);
        actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
        app.on_key_down(hwnd, b'F' as u16, true);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        if app.ui.as_ref().unwrap().is_neutral() {
            assert!(app.ui.as_ref().unwrap().palette_open);
            app.on_key_down(hwnd, 0x1b, false);
        } else {
            assert!(
                app.ui
                    .as_ref()
                    .unwrap()
                    .is_input_focused(FocusedInput::Search)
            );
        }
        actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
        let ui = app.ui.as_mut().unwrap();
        ui.paint(hwnd, &app.state);
        let (x, y, _) = find_action(ui, 1240, 780, |a| *a == UiAction::TogglePerfCompact)
            .expect("leave compact view");
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
        actions::dispatch(
            &mut app,
            hwnd,
            &UiAction::JumpPerfMetric(velt_ui::PerfMetric::Memory),
        );
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
        app.select_tab(ActiveTab::Processes);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        Ok(())
    })();
    // SAFETY: rendering and event dispatch have finished using the owned window.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn escape_layers_precede_the_configurable_window_close() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WM_CLOSE, WS_POPUP,
    };
    // SAFETY: STATIC is built in; only this test owns and destroys the hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            None,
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
    let pending_close = || {
        let mut msg = MSG::default();
        // SAFETY: Reads only WM_CLOSE messages for the test-owned window.
        unsafe { PeekMessageW(&mut msg, Some(hwnd), WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool() }
    };
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    for enabled in [false, true] {
        app.pill_shared.borrow_mut().settings.esc_closes_window = enabled;
        for overlay in 0..7 {
            let ui = app.ui.as_mut().unwrap();
            ui.drawer_open = true;
            app.state.search_query = "node".into();
            match overlay {
                0 => ui.run_modal_open = true,
                1 => ui.restart_explorer_modal_open = true,
                2 => ui.col_picker_open = true,
                3 => ui.open_close_modal(),
                4 => {
                    ui.palette_open = true;
                    ui.palette_input = "node".into();
                }
                5 => ui.open_delete_service_confirm("test".into()),
                _ => ui.col_menu_open = true,
            }
            app.on_key_down(hwnd, 0x1B, false);
            let ui = app.ui.as_ref().unwrap();
            assert!(!ui.any_overlay_open() && !ui.col_menu_open);
            assert!(ui.drawer_open);
            assert_eq!(app.state.search_query, "node");
            assert!(!pending_close());
        }
        let ui = app.ui.as_mut().unwrap();
        ui.set_active_tab(ActiveTab::Performance);
        ui.set_perf_compact(true);
        ui.drawer_open = true;
        app.on_key_down(hwnd, 0x1B, false);
        assert!(!app.ui.as_ref().unwrap().drawer_open);
        assert!(app.ui.as_ref().unwrap().perf_compact());
        assert_eq!(app.state.search_query, "node");
        app.on_key_down(hwnd, 0x1B, false);
        assert!(!app.ui.as_ref().unwrap().perf_compact());
        assert_eq!(app.state.search_query, "node");
        app.ui
            .as_mut()
            .unwrap()
            .set_focused_input(FocusedInput::Search);
        app.on_key_down(hwnd, 0x1B, false);
        assert!(app.state.search_query.is_empty());
        assert!(app.ui.as_ref().unwrap().any_input_focused());
        app.on_key_down(hwnd, 0x1B, false);
        assert!(!app.ui.as_ref().unwrap().any_input_focused());
        assert!(!pending_close());
        app.on_key_down(hwnd, 0x1B, false);
        assert_eq!(pending_close(), enabled);
        actions::dispatch(&mut app, hwnd, &UiAction::WinClose);
        assert!(pending_close());
    }
    app.ui.as_mut().unwrap().drawer_open = true;
    actions::dispatch(&mut app, hwnd, &UiAction::RecordMemoryHotkey);
    assert!(app.on_shortcut_key(hwnd, 0x1B, 0));
    assert!(!app.ui.as_ref().unwrap().hotkey_recording);
    assert!(app.ui.as_ref().unwrap().drawer_open);
    assert!(!pending_close());
    app.ui.as_mut().unwrap().begin_hotkey_recording();
    app.on_focus_changed(hwnd, false);
    assert!(!app.ui.as_ref().unwrap().hotkey_recording);
    app.ui.as_mut().unwrap().drawer_open = false;
    for behavior in [
        CloseBehavior::Ask,
        CloseBehavior::MinimizeToTray,
        CloseBehavior::Exit,
    ] {
        app.pill_shared.borrow_mut().settings.close_behavior = behavior;
        assert_eq!(
            app.on_close_requested(hwnd),
            behavior == CloseBehavior::Exit
        );
        assert_eq!(
            app.ui.as_ref().unwrap().close_modal_open,
            behavior == CloseBehavior::Ask
        );
        app.ui.as_mut().unwrap().dismiss_close_modal();
    }
    set_animation_timer(hwnd, false);
    set_caret_timer(hwnd, false);
    // SAFETY: Event dispatch has finished using the owned window.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    Ok(())
}

#[test]
fn ctrl_backspace_esc_and_secondary_inputs_clear_cleanly() -> Result<(), Box<dyn std::error::Error>>
{
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();

    // Ctrl+Backspace deletes by word/segment
    app.on_key_down(hwnd, b'F' as u16, true);
    for ch in "foo bar".chars() {
        app.on_char(hwnd, ch);
    }
    app.on_key_down(hwnd, 0x08, true);
    assert_eq!(app.state.search_query, "foo ");
    app.on_key_down(hwnd, 0x08, true);
    assert_eq!(app.state.search_query, "");

    // First Esc clears non-empty search while keeping focus; second Esc unfocuses
    for ch in "node".chars() {
        app.on_char(hwnd, ch);
    }
    app.on_key_down(hwnd, 0x1B, false);
    assert_eq!(app.state.search_query, "");
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::Search))
    );
    app.on_key_down(hwnd, 0x1B, false);
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|u| !u.is_input_focused(FocusedInput::Search))
    );

    // Hunter file input: Ctrl+Backspace on path + Ctrl+A + Delete
    if let Some(ui) = &mut app.ui {
        ui.set_focused_input(FocusedInput::HunterFile);
        ui.hunter_file_input = r"D:\logs\app.log".to_owned();
    }
    app.on_key_down(hwnd, 0x08, true);
    assert_eq!(
        app.ui.as_ref().map(|u| u.hunter_file_input.as_str()),
        Some(r"D:\logs\app.")
    );
    app.on_key_down(hwnd, b'A' as u16, true);
    app.on_key_down(hwnd, 0x2E, false);
    assert_eq!(
        app.ui.as_ref().map(|u| u.hunter_file_input.as_str()),
        Some("")
    );

    // Ctrl+K command palette: Ctrl+A + typing replaces all
    app.on_key_down(hwnd, b'K' as u16, true);
    assert!(app.ui.as_ref().is_some_and(|u| u.palette_open));
    for ch in "kill :8080".chars() {
        app.on_char(hwnd, ch);
    }
    app.on_key_down(hwnd, b'A' as u16, true);
    app.on_char(hwnd, 'e');
    assert_eq!(app.ui.as_ref().map(|u| u.palette_input.as_str()), Some("e"));
    Ok(())
}

#[test]
fn filter_and_search_clear_hidden_selection_and_block_delete()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use velt_core::{ProcessCategory, SystemSnapshot, SystemSummary};
    use velt_state::ProcessFilter;

    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();

    let snap = Arc::new(SystemSnapshot {
        timestamp_ms: 1,
        processes: vec![
            make_proc(1001, "alpha.exe", ProcessCategory::App),
            make_proc(1002, "svchost.exe", ProcessCategory::Windows),
        ],
        summary: SystemSummary::default(),
        ports: Vec::new(),
    });
    app.state.apply_snapshot(snap);

    // Selecting a visible process and switching filter hides it and clears selection.
    app.state.select_process(1001);
    assert!(app.is_pid_visible(1001));
    app.state.filter = ProcessFilter::System;
    app.clear_selection_if_hidden();
    assert_eq!(app.state.selected_pid(), None);

    // Searching for another process hides a stale selected_pid and Del refuses to act on it.
    app.state.filter = ProcessFilter::All;
    app.state.select_process(1001);
    app.on_key_down(hwnd, b'F' as u16, true);
    for ch in "svchost".chars() {
        app.on_char(hwnd, ch);
    }
    assert_eq!(app.state.selected_pid(), None);

    // Even if selected_pid were manually set to a hidden PID, pressing Del clears it safely.
    if let Some(ui) = &mut app.ui {
        ui.clear_text_focus();
        ui.set_active_tab(ActiveTab::Processes);
    }
    app.state.select_process(1001);
    assert!(!app.is_pid_visible(1001));
    app.on_key_down(hwnd, 0x2E, false);
    assert_eq!(app.state.selected_pid(), None);

    let old = velt_core::ProcessKey::new(1001, 100);
    let mut reused = make_proc(1001, "replacement.exe", ProcessCategory::App);
    reused.create_time += 1;
    let key = velt_core::ProcessKey::from(&reused);
    app.state.paused = true;
    app.state.apply_snapshot(Arc::new(SystemSnapshot {
        timestamp_ms: 1000,
        processes: vec![reused],
        summary: Default::default(),
        ports: Vec::new(),
    }));
    actions::dispatch(&mut app, hwnd, &UiAction::RevealAnomaly(old));
    assert_eq!(app.state.selected_pid(), None);
    assert!(app.state.paused);
    actions::dispatch(&mut app, hwnd, &UiAction::RevealAnomaly(key));
    assert_eq!(
        app.state.selected_process,
        Some((key.pid, key.create_time as i64))
    );
    assert!(!app.state.paused);
    assert_eq!(app.state.mode, ViewMode::Normal);
    assert!(
        app.ui
            .as_ref()
            .is_some_and(|ui| ui.drawer_open && ui.active_tab == ActiveTab::Processes)
    );
    assert!(app.state.visible_rows().iter().any(|r| r.pid == key.pid));
    Ok(())
}

#[test]
fn rule_memory_escape_keeps_search_and_save_errors_survive_other_toasts()
-> windows::core::Result<()> {
    velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    app.state.search_query = "worker".into();
    app.ui
        .as_mut()
        .unwrap()
        .set_focused_input(FocusedInput::RuleMemory);
    app.on_key_down(HWND::default(), 0x1B, false);
    assert_eq!(app.state.search_query, "worker");
    assert!(!app.ui.as_ref().unwrap().has_focused_text_input());
    app.pill_shared.borrow_mut().settings_save_failed = true;
    app.pending_toast
        .lock()
        .unwrap()
        .ready
        .push_back((ToastTone::Success, "已完成".into()));
    app.on_snapshot_ready(HWND::default());
    let ui = app.ui.as_mut().unwrap();
    assert_eq!(ui.status_toast.as_deref(), Some("已完成"));
    ui.clear_toast();
    ui.tick_animations(&app.state);
    assert!(
        ui.status_toast
            .as_deref()
            .is_some_and(|s| s.contains("设置未能保存"))
    );
    Ok(())
}

#[test]
fn memory_clean_in_flight_guard_and_queue_prevent_concurrent_overwrite() {
    let flag = Arc::new(AtomicBool::new(false));
    let guard = CleanInFlightGuard::try_acquire(&flag);
    assert!(guard.is_some());
    assert!(CleanInFlightGuard::try_acquire(&flag).is_none());
    drop(guard);
    assert!(CleanInFlightGuard::try_acquire(&flag).is_some());

    let gentle = MemoryCleanTargets::gentle();
    assert!(gentle.working_sets);
    assert!(!gentle.modified_page_list);
    assert!(!gentle.standby_list);
}

#[cfg(all(
    feature = "theme-switcher",
    feature = "theme-paper",
    feature = "theme-fluent"
))]
#[test]
fn theme_switch_action_persists_starts_curtain_and_keeps_old_skin_visible()
-> windows::core::Result<()> {
    use velt_ui::theme::ThemeId;
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();
    assert_eq!(app.ui.as_ref().unwrap().theme_id(), ThemeId::VeltPaper);
    let motion = app.ui.as_ref().unwrap().motion_enabled();

    actions::dispatch(&mut app, hwnd, &UiAction::SetThemeId(ThemeId::Fluent));
    {
        let ui = app.ui.as_ref().unwrap();
        // The outgoing skin stays visible while the curtain sweeps in.
        assert_eq!(ui.theme_switch_active(), motion);
        assert_eq!(
            ui.theme_id(),
            if motion {
                ThemeId::VeltPaper
            } else {
                ThemeId::Fluent
            }
        );
    }
    assert_eq!(app.pill_shared.borrow().settings.theme_id, "fluent");

    // Unknown/foreign theme ids silently fall back to the compiled default.
    assert_eq!(ThemeId::resolve_or_default("fluent"), ThemeId::Fluent);
    assert_eq!(
        ThemeId::resolve_or_default("not-a-theme"),
        ThemeId::VeltPaper
    );
    Ok(())
}

#[test]
fn custom_accent_persists_across_theme_toggles_and_follow_system() -> windows::core::Result<()> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();
    let hex = 0xE11D48u32;
    {
        let mut st = app.pill_shared.borrow_mut();
        st.settings.accent_color = AccentColor::Custom as u8;
        st.settings.custom_accent_hex = Some(hex);
        st.settings.theme_dark = false;
        st.settings.theme_follow_system = false;
    }
    app.sync_theme(hwnd);
    let expected_light =
        Theme::with_custom_accent(ThemeMode::Light, AccentColor::Custom, Some(hex));
    let expected_dark = Theme::with_custom_accent(ThemeMode::Dark, AccentColor::Custom, Some(hex));
    assert_eq!(
        app.ui.as_ref().unwrap().theme.accent.r,
        expected_light.accent.r
    );

    actions::dispatch(&mut app, hwnd, &UiAction::SetThemeDark(true));
    let ui = app.ui.as_ref().unwrap();
    assert_eq!(ui.theme.mode, ThemeMode::Dark);
    assert!(!ui.theme_follow_system);
    assert_eq!(ui.theme.accent.r, expected_dark.accent.r);
    assert_eq!(ui.theme.accent.g, expected_dark.accent.g);
    assert_eq!(ui.theme.accent.b, expected_dark.accent.b);

    app.execute_palette_command("theme light");
    let ui = app.ui.as_ref().unwrap();
    assert_eq!(ui.theme.mode, ThemeMode::Light);
    assert_eq!(ui.theme.accent.r, expected_light.accent.r);

    actions::dispatch(&mut app, hwnd, &UiAction::SetThemeFollowSystem);
    app.sync_theme_with_system_override(hwnd, Some(Some(true)));
    let ui = app.ui.as_ref().unwrap();
    assert!(ui.theme_follow_system);
    assert_eq!(ui.theme.mode, ThemeMode::Dark);
    assert_eq!(ui.theme.accent.r, expected_dark.accent.r);
    assert!(!app.pill_shared.borrow().settings.theme_dark);

    app.sync_theme_with_system_override(hwnd, Some(Some(false)));
    let ui = app.ui.as_ref().unwrap();
    assert!(ui.theme_follow_system);
    assert_eq!(ui.theme.mode, ThemeMode::Light);
    assert_eq!(ui.theme.accent.r, expected_light.accent.r);
    Ok(())
}

#[test]
fn history_subscription_publishes_only_when_history_view_is_visible() -> windows::core::Result<()> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    let queue = Arc::new(MaintenanceQueue::default());
    app.maintenance = Some(queue.clone());
    let hwnd = HWND::default();

    // Switching to Performance (default CPU sub-view) must not request history.
    app.select_tab(ActiveTab::Performance);
    assert!(matches!(queue.recv(), Maintenance::History(None)));

    // Switching to Performance -> History subscribes for the current page generation.
    actions::dispatch(
        &mut app,
        hwnd,
        &UiAction::SelectMetric(velt_ui::PerfMetric::History),
    );
    let page = app.ui.as_ref().unwrap().page_generation;
    assert!(matches!(queue.recv(), Maintenance::History(Some(p)) if p == page));

    // Hiding to tray unsubscribes and clears UI history points.
    app.ui
        .as_mut()
        .unwrap()
        .set_history(Arc::from([HistoryPoint {
            timestamp_secs: 1_700_000_000,
            cpu_percent: 12.0,
            memory_percent: 34.0,
            disk_kbps: Some(0),
            cpu_source: Default::default(),
            net_adapter_luid: None,
            net_kbps: Some(0),
            top_processes: Default::default(),
        }]));
    app.on_hidden_to_tray();
    assert!(matches!(queue.recv(), Maintenance::History(None)));
    assert!(app.ui.as_ref().unwrap().history_points.is_empty());

    // Restoring from tray re-subscribes because Performance -> History is still selected.
    app.on_shown_from_tray(hwnd);
    assert!(matches!(queue.recv(), Maintenance::History(Some(p)) if p == page));

    // Leaving History sub-view unsubscribes again.
    actions::dispatch(
        &mut app,
        hwnd,
        &UiAction::SelectMetric(velt_ui::PerfMetric::Cpu),
    );
    assert!(matches!(queue.recv(), Maintenance::History(None)));
    Ok(())
}

#[test]
fn update_check_records_timestamp_defers_popup_when_hidden_and_respects_skip()
-> windows::core::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "velt_update_flow_test_{}_{}",
        std::process::id(),
        now_unix_secs()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut app = VeltApp::new_with_data_dir(None, None, None, Some(&dir));
    app.ui = Some(VeltUi::new(96)?);
    let hwnd = HWND::default();

    let info = ReleaseInfo {
        tag_name: "v0.2.9".to_owned(),
        html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v0.2.9".to_owned(),
        body_summary: "优化更新中心与图标".to_owned(),
        download_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/velt-v0.2.9-x64.exe"
                .to_owned(),
        ),
        sha256sums_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/SHA256SUMS.txt"
                .to_owned(),
        ),
        asset_size_bytes: Some(5_033_164),
        published_at: Some("2026-12-12T01:40:00Z".to_owned()),
        prerelease: Some(false),
        is_newer: true,
    };
    app.update_tx
        .send(UpdateWorkerMsg::Checked {
            reason: UpdateCheckReason::Startup,
            completed_at: 1_765_504_242,
            result: Ok(info.clone()),
        })
        .unwrap();
    app.on_snapshot_ready(hwnd);

    // Timestamp persisted & synced, popup deferred because HWND is null (hidden).
    assert_eq!(
        app.ui.as_ref().unwrap().last_update_check,
        Some(1_765_504_242)
    );
    assert!(!app.ui.as_ref().unwrap().update_popup_visible);
    assert_eq!(app.pending_update_popup_tag.as_deref(), Some("v0.2.9"));
    let saved = velt_core::load_settings_from(&dir.join("settings.json"));
    assert_eq!(saved.last_update_check, Some(1_765_504_242));

    // Showing from tray pops up the pending notification.
    app.on_shown_from_tray(hwnd);
    assert!(app.ui.as_ref().unwrap().update_popup_visible);
    assert_eq!(app.pending_update_popup_tag, None);

    // Skipping version persists skipped_version and closes popup.
    actions::dispatch(&mut app, hwnd, &UiAction::SkipUpdateVersion);
    assert!(!app.ui.as_ref().unwrap().update_popup_visible);
    let saved = velt_core::load_settings_from(&dir.join("settings.json"));
    assert_eq!(saved.skipped_version.as_deref(), Some("v0.2.9"));

    // Re-checking a skipped version suppresses auto popup while keeping Available status.
    app.update_tx
        .send(UpdateWorkerMsg::Checked {
            reason: UpdateCheckReason::Startup,
            completed_at: 1_765_504_300,
            result: Ok(info),
        })
        .unwrap();
    app.on_snapshot_ready(hwnd);
    assert!(!app.ui.as_ref().unwrap().update_popup_visible);
    assert_eq!(app.pending_update_popup_tag, None);
    assert!(matches!(
        &app.ui.as_ref().unwrap().update_status,
        UpdateStatus::Available { skipped: true, .. }
    ));

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn onboarding_startup_trigger_and_completion_persistence() -> windows::core::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "velt_onboarding_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let settings_path = dir.join("settings.json");

    // 1. Fresh install (Missing settings.json) -> should open onboarding.
    let mut app = VeltApp::new_with_data_dir(None, None, None, Some(&dir));
    let missing = velt_core::load_settings_checked_from(&settings_path);
    assert!(matches!(
        missing,
        velt_core::SettingsLoadOutcome::Missing(_)
    ));
    app.pill_shared.borrow_mut().apply_loaded_settings(missing);
    assert!(app.pill_shared.borrow().should_open_onboarding());

    // 2. Legacy upgrade (existing settings.json without onboarding_completed) -> must NOT open.
    std::fs::write(&settings_path, r#"{"sample_interval_ms": 1000}"#).unwrap();
    let legacy = velt_core::load_settings_checked_from(&settings_path);
    assert!(matches!(legacy, velt_core::SettingsLoadOutcome::Loaded(_)));
    app.pill_shared.borrow_mut().apply_loaded_settings(legacy);
    assert!(!app.pill_shared.borrow().should_open_onboarding());

    // 3. Explicit onboarding_completed: false -> opens, and CompleteOnboarding / SkipOnboarding persists true.
    std::fs::write(&settings_path, r#"{"onboarding_completed": false}"#).unwrap();
    let explicit = velt_core::load_settings_checked_from(&settings_path);
    app.pill_shared.borrow_mut().apply_loaded_settings(explicit);
    assert!(app.pill_shared.borrow().should_open_onboarding());

    let mut ui = VeltUi::new(96)?;
    ui.open_onboarding();
    app.ui = Some(ui);
    let hwnd = HWND::default();

    actions::dispatch(&mut app, hwnd, &UiAction::OnboardingNextStep);
    assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 1);
    assert!(app.ui.as_ref().unwrap().onboarding_open);

    actions::dispatch(&mut app, hwnd, &UiAction::OnboardingPrevStep);
    assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 0);

    actions::dispatch(&mut app, hwnd, &UiAction::SkipOnboarding);
    assert!(!app.ui.as_ref().unwrap().onboarding_open);
    assert!(app.pill_shared.borrow().settings.onboarding_completed);
    let reloaded = velt_core::load_settings_checked_from(&settings_path);
    assert!(reloaded.into_settings().onboarding_completed);

    // 4. Re-running from Settings re-opens onboarding, and CompleteOnboarding closes cleanly.
    actions::dispatch(&mut app, hwnd, &UiAction::OpenOnboarding);
    assert!(app.ui.as_ref().unwrap().onboarding_open);
    assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 0);
    actions::dispatch(&mut app, hwnd, &UiAction::CompleteOnboarding);
    assert!(!app.ui.as_ref().unwrap().onboarding_open);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn user_filter_and_command_palette_keep_separate_inputs() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    for &theme in ThemeId::ALL {
        let ui = app.ui.as_mut().unwrap();
        ui.set_theme_id(theme);
        ui.set_active_tab(ActiveTab::Users);
        app.state.search_query.clear();

        app.on_key_down(hwnd, b'F' as u16, true);
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .is_input_focused(FocusedInput::Search)
        );
        for ch in r"WORKSTATION\build-runner".chars() {
            app.on_char(hwnd, ch);
        }
        assert_eq!(app.state.search_query, r"WORKSTATION\build-runner");

        app.on_key_down(hwnd, b'K' as u16, true);
        app.on_char(hwnd, 'p');
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.palette_open);
        assert_eq!(ui.palette_input, "p");
        assert_eq!(app.state.search_query, r"WORKSTATION\build-runner");
        app.on_key_down(hwnd, 0x1B, false);
        assert!(!app.ui.as_ref().unwrap().palette_open);
        assert_eq!(app.state.search_query, r"WORKSTATION\build-runner");
    }
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_user_filter_clear_and_command_clicks_do_not_overlap() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let ui = app.ui.as_mut().unwrap();
    ui.set_theme_id(ThemeId::VeltPaper);
    ui.set_active_tab(ActiveTab::Users);
    app.state.search_query = "#2".into();
    ui.paint(hwnd, &app.state);
    let find = |ui, target| {
        let (x, y, _) = find_action(ui, 1000, 180, |action| *action == target)
            .expect("user page control is clickable");
        (x, y)
    };
    let (command_x, command_y) = find(ui, UiAction::OpenPalette);
    let (filter_x, filter_y) = find(ui, UiAction::FocusSearch);
    let (clear_x, clear_y) = find(ui, UiAction::ClearSearch);
    assert!(command_y < filter_y);
    app.on_mouse_down(hwnd, command_x, command_y);
    app.on_mouse_up(hwnd, command_x, command_y);
    assert!(app.ui.as_ref().unwrap().palette_open);
    assert_eq!(app.state.search_query, "#2");
    app.on_key_down(hwnd, 0x1B, false);
    app.ui.as_mut().unwrap().paint(hwnd, &app.state);

    app.on_mouse_down(hwnd, filter_x, filter_y);
    app.on_mouse_up(hwnd, filter_x, filter_y);
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .is_input_focused(FocusedInput::Search)
    );
    app.on_mouse_down(hwnd, clear_x, clear_y);
    app.on_mouse_up(hwnd, clear_x, clear_y);
    assert!(app.state.search_query.is_empty());
    let ui = app.ui.as_ref().unwrap();
    assert_eq!(ui.active_tab, ActiveTab::Users);
    assert!(ui.is_input_focused(FocusedInput::Search));
    assert!(!ui.palette_open);
    Ok(())
}

#[test]
fn user_filter_enter_keeps_the_page_and_never_runs_process_or_file_search()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    for &theme in ThemeId::ALL {
        let ui = app.ui.as_mut().unwrap();
        ui.set_theme_id(theme);
        ui.set_active_tab(ActiveTab::Users);
        for query in [
            "",
            "build-runner",
            r"WORKSTATION\build-runner",
            "#2",
            ":8080",
        ] {
            app.state.search_query = query.to_owned();
            app.on_key_down(window.0, b'F' as u16, true);
            assert!(
                app.ui
                    .as_ref()
                    .unwrap()
                    .is_input_focused(FocusedInput::Search)
            );
            app.on_key_down(window.0, 0x0D, false);
            let ui = app.ui.as_ref().unwrap();
            assert_eq!(ui.active_tab, ActiveTab::Users);
            assert!(!ui.has_focused_text_input());
            assert_eq!(app.state.search_query, query);
        }
    }
    Ok(())
}

#[cfg(feature = "theme-all")]
#[test]
fn fluent_settings_floating_pill_toggle_hides_window() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.pill_shared.borrow_mut().settings.floating_pill_enabled = true;
    let ui = app.ui.as_mut().unwrap();
    ui.set_theme_id(ThemeId::Fluent);
    ui.floating_pill_enabled = true;
    ui.set_active_tab(ActiveTab::Settings);
    ui.apply_fluent_action(&UiAction::FluentSettingsCat(1));
    ui.paint(hwnd, &app.state);
    let mut action = UiAction::None;
    for step in 0..12 {
        ui.list_scroll.offset = step as f32 * 60.0;
        ui.list_scroll.target = ui.list_scroll.offset;
        ui.paint(hwnd, &app.state);
        let mut y = 60.0;
        while y < 720.0 {
            let mut x = 300.0;
            while x < 1000.0 {
                let hit = ui.hit_test(x, y);
                if matches!(hit, UiAction::ToggleFloatingPill) {
                    action = hit;
                    break;
                }
                x += 4.0;
            }
            if action != UiAction::None {
                break;
            }
            y += 4.0;
        }
        if action != UiAction::None {
            break;
        }
    }
    assert!(matches!(action, UiAction::ToggleFloatingPill));
    actions::dispatch(&mut app, hwnd, &action);
    assert!(!app.pill_shared.borrow().settings.floating_pill_enabled);
    assert!(!app.ui.as_ref().unwrap().floating_pill_enabled);

    // Re-enable with a real pill window, then verify disabling hides the HWND.
    app.pill_shared.borrow_mut().settings.floating_pill_enabled = true;
    app.ui.as_mut().unwrap().floating_pill_enabled = true;
    let ph = app.ensure_pill_created().expect("pill window");
    // SAFETY: this test owns the live widget until the final cleanup.
    let visible = || unsafe { IsWindowVisible(ph).as_bool() };
    assert!(visible());
    actions::dispatch(&mut app, hwnd, &UiAction::ToggleFloatingPill);
    assert!(!app.pill_shared.borrow().settings.floating_pill_enabled);
    assert!(!visible());
    velt_win32::destroy_pill_window(ph);
    Ok(())
}

#[test]
fn rejected_clean_does_not_leave_busy_or_hold_guard() -> windows::core::Result<()> {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    app.ui = Some(VeltUi::new(96)?);
    app.pending_toast.lock().unwrap().in_flight = 12;
    assert!(!app.run_memory_clean_targets_with_trigger(
        MemoryCleanMode::Gentle,
        MemoryCleanTargets::gentle(),
        CleanTrigger::Threshold
    ));
    assert!(CleanInFlightGuard::try_acquire(&app.clean_in_flight).is_some());
    assert!(app.last_auto_clean.is_none());
    assert!(app.pending_clean.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn automatic_cleanup_only_credits_successful_completion() {
    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    let now = std::time::Instant::now();
    app.complete_automatic_clean(CleanTrigger::Scheduled, false, now);
    assert!(app.last_interval_clean.is_none());
    assert!(app.automatic_clean_retry.is_some_and(|retry| retry > now));
    app.complete_automatic_clean(CleanTrigger::Scheduled, true, now);
    assert_eq!(app.last_interval_clean, Some(now));
    app.complete_automatic_clean(CleanTrigger::Threshold, false, now);
    assert!(app.last_auto_clean.is_none());
    app.complete_automatic_clean(CleanTrigger::Threshold, true, now);
    assert_eq!(app.last_auto_clean, Some(now));
    assert!(app.automatic_clean_retry.is_none());
}

#[test]
fn sampling_failure_retains_last_good_snapshot_until_recovery() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let last = app.state.latest.clone().unwrap();
    let revision = app.state.view_rev;
    for _ in 0..3 {
        app.shared.publish_result(Err(CoreError::AccessDenied));
        app.on_snapshot_ready(window.0);
        assert!(app.ui.as_ref().unwrap().sample_failure.is_some());
        assert_eq!(app.state.view_rev, revision);
        assert!(Arc::ptr_eq(app.state.latest.as_ref().unwrap(), &last));
    }
    let mut next = (*last).clone();
    next.timestamp_ms += 5000;
    app.shared.publish_result(Ok(next));
    app.on_snapshot_ready(window.0);
    assert!(app.ui.as_ref().unwrap().sample_failure.is_none());
    assert!(!app.ui.as_ref().unwrap().has_error_toast());
    let ui = app.ui.as_mut().unwrap();
    ui.show_error_details("Service error", "Win32 5");
    ui.report_sample_failure("interrupted".into(), "timeout");
    ui.sample_recovered();
    assert!(ui.has_error_toast());
    ui.dismiss_error_toast();
    assert!(!ui.has_error_toast());
    assert!(app.last_sample_success.is_some());
    assert_ne!(app.state.view_rev, revision);
    Ok(())
}

#[test]
fn working_directory_reaches_the_overview_from_the_real_detail_worker()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, window) = input_window()?;
    let pid = std::process::id();
    let mut snap = velt_core::SystemCollector::new_fast()?.collect_fast_initial()?;
    snap.processes.retain(|p| p.pid == pid);
    let created = snap.processes[0].create_time;
    app.state.apply_snapshot(Arc::new(snap));
    app.state.select_process_instance(pid, created);
    app.state.drawer_tab = DrawerTab::Overview;
    app.ui.as_mut().unwrap().drawer_open = true;
    let (tx, rx) = mpsc::channel();
    app.detail_worker = Some(QueryWorker::start(DetailData::query, move || {
        let _ = tx.send(());
    })?);
    app.refresh_selected_detail();
    rx.recv_timeout(Duration::from_secs(8))?;
    app.on_snapshot_ready(window.0);
    let ui = app.ui.as_ref().unwrap();
    let key = velt_core::ProcessKey::new(pid, created);
    let Some(velt_core::WorkingDirectory::Path(path)) = ui.working_directory_for(key) else {
        panic!("missing directory: {:?}", ui.selected_working_directory)
    };
    assert_eq!(
        std::fs::canonicalize(path)?,
        std::fs::canonicalize(std::env::current_dir()?)?
    );
    assert!(ui.selected_env.is_none());
    assert!(ui.selected_detail.is_some());
    app.state.drawer_tab = DrawerTab::Scheduling;
    app.refresh_selected_detail();
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .selected_working_directory
            .is_none()
    );
    rx.recv_timeout(Duration::from_secs(8))?;
    app.on_snapshot_ready(window.0);
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .selected_working_directory
            .is_none()
    );
    Ok(())
}
