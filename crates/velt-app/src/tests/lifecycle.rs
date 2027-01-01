//! Window lifecycle, dock plan, watch cache, history and update tests.

use super::*;

#[test]
fn takeover_timeout_never_loads_watch_data_or_starts_workers() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("velt-takeover-{}", std::process::id()));
    let mut previous = velt_state::ProcessWatchStore::new();
    previous.toggle_watch("", "before.exe", None, 1000).unwrap();
    previous.save_to_path(&dir.join("process_watch.bin"))?;
    let mut app = VeltApp::new_with_data_dir(Some(42), None, None, Some(&dir));
    assert!(app.state.process_watch.programs.is_empty());
    assert!(!app.prepare_instance(|pid| {
        assert_eq!(pid, 42);
        previous
            .toggle_watch("", "last-save.exe", None, 1001)
            .unwrap();
        previous
            .save_to_path(&dir.join("process_watch.bin"))
            .unwrap();
        None
    }));
    assert!(app.state.process_watch.programs.is_empty());
    assert!(app.rules.is_empty());
    app.start_workers(0);
    assert!(app.watch_writer.is_none());
    assert!(app.maintenance_thread.is_none());
    drop(app);
    assert_eq!(
        velt_state::ProcessWatchStore::load_from_path(&dir.join("process_watch.bin"))
            .programs
            .len(),
        2
    );
    std::fs::remove_dir_all(dir)
}

#[test]
fn settings_load_error_blocks_overwrite_and_cached_data_dir_persists() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("velt-settings-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("settings.json");
    std::fs::write(&path, "{ corrupt")?;

    let app = VeltApp::new_with_data_dir(None, None, None, Some(&dir));
    {
        let mut st = app.pill_shared.borrow_mut();
        assert!(st.settings_load_failed);
        st.settings.accent_color = 3;
        st.save_settings();
    }
    assert_eq!(std::fs::read_to_string(&path)?, "{ corrupt");

    let updated = VeltSettings {
        theme_dark: true,
        accent_color: 6,
        custom_accent_hex: Some(0x10B981),
        ..VeltSettings::default()
    };
    velt_core::save_settings_to(&path, &updated).unwrap();
    let outcome = velt_core::load_settings_checked_from(&path);
    {
        let mut st = app.pill_shared.borrow_mut();
        st.apply_loaded_settings(outcome);
        assert!(!st.settings_load_failed);
        assert_eq!(st.settings.accent_color, 6);
        assert_eq!(st.settings.custom_accent_hex, Some(0x10B981));
        st.settings.row_density = 2;
        st.save_settings();
    }
    let reloaded = velt_core::load_settings_from(&path);
    assert_eq!(reloaded.row_density, 2);
    assert_eq!(reloaded.custom_accent_hex, Some(0x10B981));
    std::fs::remove_dir_all(dir)
}

#[test]
fn memory_overview_freezes_with_sampling_and_list_pause() -> Result<(), Box<dyn std::error::Error>>
{
    let mut ui = VeltUi::new(96)?;
    let mut state = AppState::new();
    let frozen = velt_core::MemoryOverview {
        phys_total_bytes: 123,
        ..Default::default()
    };
    ui.memory_overview = frozen;
    state.paused = true;
    refresh_memory_overview(&mut ui, &state);
    assert_eq!(ui.memory_overview, frozen);
    state.paused = false;
    state.ctrl_frozen = true;
    refresh_memory_overview(&mut ui, &state);
    assert_eq!(ui.memory_overview, frozen);
    state.ctrl_frozen = false;
    refresh_memory_overview(&mut ui, &state);
    assert!(ui.memory_overview.phys_total_bytes > 123);
    Ok(())
}

#[test]
fn isolated_input_watch_rejects_stale_clicks_and_does_not_overwrite_failed_load()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    app.input_probe = None;
    let p = std::env::temp_dir().join(format!("velt-pending-watch-{}.bin", std::process::id()));
    let original = b"VLWT";
    std::fs::write(&p, original).unwrap();
    app.state.process_watch = velt_state::ProcessWatchStore::load_from_path(&p);
    assert!(app.state.process_watch.load_issue().is_some());
    actions::dispatch(
        &mut app,
        window.0,
        &UiAction::ToggleWatchProcessPid(1001, 200),
    );
    assert!(app.state.process_watch.programs.is_empty());
    actions::dispatch(
        &mut app,
        window.0,
        &UiAction::ToggleWatchProcessPid(1001, 100),
    );
    assert!(app.state.process_watch.is_watching_instance("", 1001, 100));
    assert!(!app.state.process_watch.is_watching_instance("", 1002, 100));
    app.watch_writer = Some(velt_state::ProcessWatchWriter::new(p.clone()).unwrap());
    drop(app);
    assert_eq!(std::fs::read(&p).unwrap(), original);
    std::fs::remove_file(p).unwrap();
    Ok(())
}

#[test]
fn app_drop_flushes_watch_changes_inside_the_throttle_window() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("velt-watch-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("process_watch.bin");
    let mut app = VeltApp::new_with_environment(None, None, None, Some(&dir), false);
    app.state.process_watch = velt_state::ProcessWatchStore::new();
    app.state
        .process_watch
        .toggle_watch("", "test.exe", None, 1000)
        .unwrap();
    app.watch_writer = Some(velt_state::ProcessWatchWriter::new(path.clone())?);
    app.save_process_watch();
    assert!(!app.state.process_watch.dirty);
    app.state.process_watch.stop_watch_by_key("name:test.exe");
    assert!(
        app.last_watch_save
            .is_some_and(|t| t.elapsed().as_secs() < 30)
    );
    drop(app);
    let saved = velt_state::ProcessWatchStore::load_from_path(&path);
    assert_eq!(saved.programs.len(), 1);
    assert!(!saved.programs[0].watching);
    std::fs::remove_dir_all(dir)
}

#[test]
fn losing_focus_closes_context_menu_and_releases_ctrl_freeze()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden window through all callbacks.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt focus test"),
            WS_POPUP,
            0,
            0,
            1000,
            480,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1000, 480, 96);
        ui.set_active_tab(ActiveTab::Processes);
        ui.paint(hwnd, &app.state);
        assert!((40..460).any(|y| ui.open_context_menu_at(400.0, y as f32)));
        app.ui = Some(ui);
        app.state.set_ctrl_frozen(true);
        app.on_focus_changed(hwnd, false);
        let ui = app.ui.as_ref().unwrap();
        assert!(!ui.window_focused);
        assert!(!ui.is_context_menu_open());
        assert!(!app.state.ctrl_frozen);
        Ok(())
    })();
    // SAFETY: the app and painter have been dropped; the test still owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn history_sampling_uses_elapsed_time_not_wall_clock() {
    let start = std::time::Instant::now();
    let mut last = None;
    assert!(history_sample_due(&mut last, start));
    assert!(!history_sample_due(
        &mut last,
        start + Duration::from_secs(59)
    ));
    assert!(history_sample_due(
        &mut last,
        start + Duration::from_secs(60)
    ));
    assert!(history_sample_due(
        &mut last,
        start + Duration::from_secs(120)
    ));
}

#[test]
fn isolated_input_copy_tickets_ignore_stale_hashes_and_external_changes()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let probe = app.input_probe.as_mut().unwrap();
    probe.clipboard_sequence = 1;
    probe.clipboard_writable = true;
    let old = app.begin_copy();
    actions::dispatch(&mut app, hwnd, &UiAction::CopyProcessNamePid(1001));
    app.pending_clipboard
        .lock()
        .unwrap()
        .finish(old, "old".into());
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some("alpha.exe")
    );

    let first = app.begin_copy();
    let last = app.begin_copy();
    app.pending_clipboard
        .lock()
        .unwrap()
        .finish(last, "latest".into());
    app.pending_clipboard
        .lock()
        .unwrap()
        .finish(first, "old".into());
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some("latest")
    );
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .unwrap()
            .contains("已复制文件")
    );

    let before_external = app.begin_copy();
    let probe = app.input_probe.as_mut().unwrap();
    probe.clipboard_sequence += 1;
    probe.clipboard = Some("outside".into());
    app.pending_clipboard
        .lock()
        .unwrap()
        .finish(before_external, "late".into());
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some("outside")
    );
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .unwrap()
            .contains("未覆盖")
    );

    let denied = app.begin_copy();
    app.input_probe.as_mut().unwrap().clipboard_writable = false;
    app.pending_clipboard
        .lock()
        .unwrap()
        .finish(denied, "denied".into());
    app.on_snapshot_ready(hwnd);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some("outside")
    );
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .unwrap()
            .contains("复制失败")
    );
    assert!(!app.finish_copy(hwnd, old, "path", "success"));
    Ok(())
}

#[test]
fn isolated_input_receipts_keep_both_results_before_a_single_wakeup() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    app.input_probe = None;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_notice_task(move || {
        rx.recv().unwrap();
        (ToastTone::Error, "error:first".into())
    });
    app.run_notice_task(|| (ToastTone::Success, "ok:second".into()));
    let wait_for = |n| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.pending_toast.lock().unwrap().ready.len() != n {
            assert!(std::time::Instant::now() < limit, "completion timeout");
            std::thread::yield_now();
        }
    };
    wait_for(1);
    tx.send(()).unwrap();
    wait_for(2);
    app.on_snapshot_ready(window.0);
    let ui = app.ui.as_mut().unwrap();
    assert!(ui.has_error_toast());
    ui.toggle_message_details();
    assert!(ui.visible_message().unwrap().contains("#1 · error:first"));
    ui.overlay_key(0x27, false);
    assert!(ui.visible_message().unwrap().contains("#2 · ok:second"));
    let mut q = ActionReceipts::default();
    for _ in 0..12 {
        let id = q.start().unwrap();
        q.finish(id, (ToastTone::Error, "error".into()));
    }
    assert!(q.start().is_none());
    assert_eq!(q.ready.len(), 12);
    assert!(q.ready.pop_back().unwrap().1.contains("#12"));
    assert!(q.start().is_some());
    Ok(())
}

#[test]
fn meter_fix_history_slot_and_menu_distinguish_unknown_from_idle() {
    velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
    let mut summary = velt_core::SystemSummary {
        telemetry_pending: true,
        ..Default::default()
    };
    let now = std::time::Instant::now();
    let mut last = None;
    assert_eq!(history_cpu_due(&summary, &mut last, now), None);
    summary.telemetry_pending = false;
    summary.cpu_pending = true;
    assert_eq!(history_cpu_due(&summary, &mut last, now), None);
    assert_eq!(last, None);
    assert_eq!(cpu_label(summary.cpu_rate()), "待采样");
    summary.cpu_pending = false;
    assert_eq!(cpu_label(summary.cpu_rate()), "0%");
    assert_eq!(history_cpu_due(&summary, &mut last, now), Some(0.0));
    assert_eq!(history_cpu_due(&summary, &mut last, now), None);
}

#[test]
fn floating_pill_recovers_on_tray_changes_without_waiting_for_a_sample() -> windows::core::Result<()>
{
    let (mut app, window) = input_window()?;
    let shared = app.pill_shared.clone();
    {
        let mut st = shared.borrow_mut();
        st.main_hwnd = Some(window.0);
        st.settings.trim_on_tray_hide = false;
        st.settings.floating_pill_enabled = true;
        // The test runner's foreground application must not affect this test.
        st.settings.floating_pill_auto_hide_fullscreen = false;
    }
    let pill = app.ensure_pill_created().expect("floating window");
    // SAFETY: the test owns the pill until the cleanup below.
    let visible = || unsafe { IsWindowVisible(pill).as_bool() };
    assert!(visible());
    // Simulate a previous fullscreen hide. The main window stays hidden and
    // no collector or main-window paint runs between these notifications.
    set_pill_visible(pill, false);
    app.on_hidden_to_tray();
    assert!(visible());
    set_pill_visible(pill, false);
    app.on_shown_from_tray(window.0);
    assert!(visible());
    shared.borrow_mut().settings.floating_pill_enabled = false;
    app.on_hidden_to_tray();
    assert!(!visible());
    app.on_shown_from_tray(window.0);
    assert!(!visible());
    velt_win32::destroy_pill_window(pill);
    Ok(())
}

#[test]
fn floating_pill_refreshes_while_main_window_stays_hidden() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    {
        let mut st = app.pill_shared.borrow_mut();
        st.main_hwnd = Some(window.0);
        st.settings.floating_pill_enabled = true;
        st.settings.floating_pill_auto_hide_fullscreen = false;
    }
    let pill = app.ensure_pill_created().expect("floating window");
    // Model a pill left hidden by the previous visibility decision. Refresh
    // through the collector callback, without showing or repainting the main HWND.
    set_pill_visible(pill, false);
    app.shared.publish(velt_core::SystemSnapshot {
        timestamp_ms: 2000,
        summary: Default::default(),
        processes: Vec::new(),
        ports: Vec::new(),
    });
    app.on_snapshot_ready(window.0);
    // SAFETY: both window handles are still owned by the test.
    let visibility = unsafe {
        (
            IsWindowVisible(window.0).as_bool(),
            IsWindowVisible(pill).as_bool(),
        )
    };
    velt_win32::destroy_pill_window(pill);
    assert_eq!(visibility, (false, true));
    Ok(())
}

#[test]
fn minimized_widget_restores_the_configured_position_and_clip_in_one_pass()
-> windows::core::Result<()> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::GetWindowRgnBox;
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindow};
    let (mut app, _window) = input_window()?;
    let shared = app.pill_shared.clone();
    shared.borrow_mut().settings.floating_pill_enabled = true;
    let pill = app.ensure_pill_created().unwrap();
    let work = velt_win32::pill_work_area(pill).unwrap();
    let target = (work.left + 24, work.top + 24);
    // Simulate importing a different position during a style transition.
    set_floating_style(&shared, 1);
    assert!(shared.borrow().pill_placement.is_some());
    // SAFETY: Only the non-activating test widget is minimized.
    unsafe {
        let _ = ShowWindow(pill, SW_SHOWMINNOACTIVE);
    }
    let mut imported = shared.borrow().settings.clone();
    imported.floating_pill_pos = Some(target);
    shared.borrow_mut().replace_settings(imported);
    assert!(shared.borrow().pill_transition.is_none());
    assert!(shared.borrow().pill_placement.is_none());
    sync_floating_pill_layout(&shared);
    let actual = get_window_bounds(pill).unwrap();
    let mut clip = RECT::default();
    // SAFETY: the widget and clip are live until the end of this query.
    unsafe {
        assert_ne!(GetWindowRgnBox(pill, &mut clip).0, 0);
    }
    velt_win32::destroy_pill_window(pill);
    assert_eq!((actual.x, actual.y), target);
    assert_eq!((clip.right, clip.bottom), (actual.w, actual.h));
    Ok(())
}

#[test]
fn display_change_discards_stale_widget_anchors_and_keeps_monitor_preference()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let shared = app.pill_shared.clone();
    {
        let mut st = shared.borrow_mut();
        st.settings.floating_pill_enabled = true;
        st.settings.floating_pill_pos = Some((100, 100));
        st.settings.taskbar_display_monitor = 2;
    }
    let pill = app.ensure_pill_created().expect("floating window");
    let initial = get_window_bounds(pill).unwrap();
    shared.borrow_mut().pill_placement = Some(FloatingPlacement {
        anchor: PillAnchor::default(),
        origin: (initial.x + 50, initial.y + 50),
    });
    set_pill_visible(pill, false);
    app.on_display_changed(window.0);
    let actual = get_window_bounds(pill).unwrap();
    // SAFETY: the test still owns this live widget.
    let visible = unsafe { IsWindowVisible(pill).as_bool() };
    assert!(visible);
    assert_eq!((actual.x, actual.y), (initial.x, initial.y));
    assert!(shared.borrow().pill_placement.is_none());
    // Simulate the selected third taskbar disappearing and returning.
    for (count, expected) in [(2, 0), (3, 2)] {
        app.ui.as_mut().unwrap().taskbar_monitor_count = count;
        app.on_paint(window.0);
        assert_eq!(app.ui.as_ref().unwrap().taskbar_display_monitor, expected);
        assert_eq!(shared.borrow().settings.taskbar_display_monitor, 2);
    }
    velt_win32::destroy_pill_window(pill);
    Ok(())
}

#[test]
fn isolated_network_pill_drops_stale_values_then_accepts_real_zero() -> windows::core::Result<()> {
    use velt_core::{SampleStatus, SystemSummary};
    let (app, _window) = input_window()?;
    let mut pill = app.pill_shared.borrow_mut();
    let mut summary = SystemSummary {
        network_status: SampleStatus::Ready,
        net_rx_bytes_per_sec: 2048,
        net_tx_bytes_per_sec: 4096,
        ..Default::default()
    };
    pill.apply_network_sample(&summary);
    assert_eq!((pill.rx_bps, pill.tx_bps), (Some(2048), Some(4096)));
    summary.network_status = SampleStatus::Unavailable;
    pill.apply_network_sample(&summary);
    assert_eq!((pill.rx_bps, pill.tx_bps), (None, None));
    summary.network_status = SampleStatus::Ready;
    summary.net_rx_bytes_per_sec = 0;
    summary.net_tx_bytes_per_sec = 0;
    pill.apply_network_sample(&summary);
    assert_eq!((pill.rx_bps, pill.tx_bps), (Some(0), Some(0)));
    summary.active_net_adapter_luid = Some(7);
    pill.apply_network_sample(&summary);
    assert_eq!((pill.rx_bps, pill.tx_bps), (None, None));
    Ok(())
}

#[test]
fn isolated_window_provider_bridge_and_keyboard_owner() -> windows::core::Result<()> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.ui.as_mut().unwrap().paint(hwnd, &app.state);
    assert!(app.on_get_object(hwnd, WPARAM(0), LPARAM(0)).is_none());
    assert!(app.on_get_object(hwnd, WPARAM(0), LPARAM(-25)).is_some());
    actions::dispatch(&mut app, hwnd, &UiAction::RequestRestartExplorer);
    key(&mut app, hwnd, 13, true);
    assert!(app.ui.as_ref().unwrap().restart_explorer_modal_open);
    app.on_char(hwnd, 'x');
    assert!(app.state.search_query.is_empty());
    key(&mut app, hwnd, 27, false);
    assert!(!app.ui.as_ref().unwrap().restart_explorer_modal_open);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_window_shutdown_deadline_retains_one_writer_and_final_ack() {
    let caller = std::thread::current().id();
    let (release, gate) = mpsc::channel();
    let errors = drain_after_close(
        move || {
            assert_ne!(caller, std::thread::current().id());
            gate.recv_timeout(Duration::from_secs(3)).unwrap();
            vec!["single completion".into()]
        },
        Duration::from_millis(5),
        || {
            release.send(()).unwrap();
        },
    );
    assert_eq!(errors, ["single completion"]);
}

#[test]
fn isolated_window_binding_restores_the_actual_slot_and_initializes_once() {
    let old = velt_core::HotkeyConfig::new(3, 0x4d);
    let next = velt_core::HotkeyConfig::new(3, 0x4e);
    let mut calls = vec![];
    let (current, error) = replace_binding(
        old,
        next,
        || Ok(()),
        |key| {
            calls.push(key);
            if key == next { Err("busy") } else { Ok(()) }
        },
    );
    assert_eq!(calls, [next, old]);
    assert_eq!((current, error), (old, Some("busy")));
    assert_eq!(
        replace_binding(old, next, || Err("held"), |_| panic!()),
        (old, Some("held"))
    );
    assert_eq!(
        replace_binding(old, next, || Ok(()), |_| Err("busy")).0,
        None
    );
    assert_eq!(
        replace_binding(old, None, || Ok(()), |_| panic!()),
        (None, None)
    );
    let mut init = InitStage::Pending;
    assert!(init.post(|| false));
    assert!(init.run_once());
    assert!(!init.run_once());
    let mut init = InitStage::Pending;
    assert!(!init.post(|| true));
    assert!(!init.post(|| panic!("startup event duplicated")));
    assert!(init.run_once());
    assert!(!init.post(|| panic!("already done")));
}

#[test]
fn isolated_window_pick_waits_for_exact_instance_and_drains_orphaned_icons()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.state.selected_process = Some((1001, 100));
    app.accept_window_pick(hwnd, (1003, 100), true);
    assert_eq!(app.state.selected_process, Some((1001, 100)));
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .unwrap()
            .contains("尚未确认")
    );
    let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
    snapshot.timestamp_ms += 1000;
    snapshot
        .processes
        .push(make_proc(1003, "new.exe", velt_core::ProcessCategory::App));
    app.state.apply_snapshot(Arc::new(snapshot));
    app.retry_window_pick(hwnd);
    assert_eq!(app.state.selected_process, Some((1003, 100)));
    app.accept_window_pick(hwnd, (1001, 999), true);
    app.retry_window_pick(hwnd);
    assert_eq!(app.state.selected_process, Some((1003, 100)));
    assert!(app.pending_window_pick.is_none());
    assert!(
        !app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .unwrap()
            .contains("已锁定")
    );
    for i in 0..3 {
        let key = format!("fake-{i}.exe");
        app.icon_queued.insert(key.clone());
        app.icon_ready.lock().unwrap().push((key, None));
    }
    app.on_snapshot_ready(hwnd);
    assert!(app.icon_ready.lock().unwrap().is_empty() && app.icon_queued.is_empty());
    Ok(())
}

#[test]
fn isolated_settings_recovery_keeps_original_and_exposes_controls()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.deferred_start = InitStage::Done;
    app.ui.as_mut().unwrap().active_tab = ActiveTab::Settings;
    actions::dispatch(&mut app, hwnd, &UiAction::SetUpdateStrategy(1));
    assert_eq!(
        app.pill_shared.borrow().settings.effective_update_policy(),
        UpdatePolicy::Auto
    );
    assert!(app.pill_shared.borrow().settings_dirty);
    app.on_paint(hwnd);
    let ui = app.ui.as_ref().unwrap();
    assert!(
        ui.settings_warning
            .is_some_and(|msg| msg.contains("无数据目录"))
    );
    let (x, y, _) =
        find_action(ui, 1000, 720, |a| matches!(a, UiAction::RetrySettingsSave)).unwrap();
    assert!(find_action(ui, 1000, 720, |a| matches!(a, UiAction::ExportSettingsJson)).is_some());
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, x, y);
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .status_toast
            .as_ref()
            .is_some_and(|msg| msg.contains("请先导出"))
    );
    let dir = std::env::temp_dir().join(format!("velt-settings-synthetic-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("settings.json");
    std::fs::write(&path, "{ broken")?;
    {
        let mut st = app.pill_shared.borrow_mut();
        st.data_dir = Some(dir.clone());
        st.apply_loaded_settings(velt_core::load_settings_checked_from(&path));
        velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
        st.settings.accent_color = 3;
        st.save_settings();
        assert!(st.settings_dirty && st.settings_warning().is_some());
        assert!(st.retry_settings().contains("仍不可读"));
        assert_eq!(std::fs::read_to_string(&path)?, "{ broken");
        let fixed = VeltSettings {
            accent_color: 6,
            ..Default::default()
        };
        velt_core::save_settings_to(&path, &fixed).unwrap();
        assert!(st.retry_settings().contains("重启"));
        assert_eq!(st.settings.accent_color, 3);
        assert_eq!(velt_core::load_settings_from(&path).accent_color, 6);
    }
    drop(app);
    assert_eq!(velt_core::load_settings_from(&path).accent_color, 6);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn isolated_settings_writes_coalesce_and_stale_ack_cannot_clear_last_failure()
-> windows::core::Result<()> {
    let (app, _window) = input_window()?;
    let q = Arc::new(MaintenanceQueue::default());
    let mut st = app.pill_shared.borrow_mut();
    st.maintenance = Some(q.clone());
    st.data_dir = Some(std::env::temp_dir().join("synthetic-no-disk"));
    for n in 0..250 {
        st.settings.accent_color = (n % 6) as u8;
        st.save_settings();
    }
    st.settings.accent_color = 5;
    st.save_settings();
    q.send(Maintenance::Shutdown);
    let Maintenance::Settings(write) = q.recv() else {
        panic!("settings must drain first")
    };
    assert_eq!(write.value.accent_color, 5);
    assert_eq!(write.revision, 251);
    assert!(matches!(q.recv(), Maintenance::Shutdown));
    st.acknowledge_settings(write.revision, false);
    st.acknowledge_settings(write.revision - 1, true);
    assert!(st.settings_warning().unwrap().contains("写入失败"));
    assert!(st.settings_dirty);
    st.acknowledge_settings(write.revision, true);
    assert!(!st.settings_dirty && st.settings_warning().is_none());
    st.data_dir = None;
    Ok(())
}

#[test]
fn isolated_startup_update_clock_checks_current_policy_and_supersession()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.spawn_update_check(0, 4, UpdateCheckReason::Startup);
    assert!(!app.update_in_flight);
    app.pill_shared
        .borrow_mut()
        .settings
        .set_update_policy(UpdatePolicy::Manual);
    assert!(!app.consume_update_messages(hwnd));
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    app.pill_shared
        .borrow_mut()
        .settings
        .set_update_policy(UpdatePolicy::Auto);
    app.spawn_update_check(0, 4, UpdateCheckReason::Startup);
    app.spawn_update_check(0, 0, UpdateCheckReason::Manual);
    assert!(!app.consume_update_messages(hwnd));
    assert!(app.update_in_flight);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
    app.update_tx
        .send(UpdateWorkerMsg::Checked {
            reason: UpdateCheckReason::Manual,
            completed_at: 1234,
            result: Ok(ReleaseInfo {
                tag_name: "v2".into(),
                html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v2".into(),
                body_summary: "demo".into(),
                download_url: Some(
                    "https://github.com/XingLingQAQ/Velt/releases/download/v2/velt-v2-x64.exe"
                        .into(),
                ),
                sha256sums_url: Some(
                    "https://github.com/XingLingQAQ/Velt/releases/download/v2/SHA256SUMS.txt"
                        .into(),
                ),
                asset_size_bytes: None,
                published_at: None,
                prerelease: Some(false),
                is_newer: true,
            }),
        })
        .unwrap();
    assert!(app.consume_update_messages(hwnd));
    assert!(matches!(
        app.ui.as_ref().unwrap().update_status,
        UpdateStatus::Available {
            download_url: Some(_),
            sha256sums_url: Some(_),
            ..
        }
    ));
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
    app.update_tx
        .send(UpdateWorkerMsg::Checked {
            reason: UpdateCheckReason::Startup,
            completed_at: 2345,
            result: Ok(ReleaseInfo {
                tag_name: "v2".into(),
                html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v2".into(),
                body_summary: "demo".into(),
                download_url: Some(
                    "https://github.com/XingLingQAQ/Velt/releases/download/v2/velt-v2-x64.exe"
                        .into(),
                ),
                sha256sums_url: Some(
                    "https://github.com/XingLingQAQ/Velt/releases/download/v2/SHA256SUMS.txt"
                        .into(),
                ),
                asset_size_bytes: None,
                published_at: None,
                prerelease: Some(false),
                is_newer: true,
            }),
        })
        .unwrap();
    assert!(app.consume_update_messages(hwnd));
    // Startup check under UpdatePolicy::Auto automatically kicks off the verified download.
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 2);
    app.update_in_flight = false;
    app.ui.as_mut().unwrap().update_status = UpdateStatus::Checking;
    app.pill_shared
        .borrow_mut()
        .settings
        .set_update_policy(UpdatePolicy::Manual);
    app.update_tx
        .send(UpdateWorkerMsg::Checked {
            reason: UpdateCheckReason::Startup,
            completed_at: 5678,
            result: Err("stale".into()),
        })
        .unwrap();
    assert!(app.consume_update_messages(hwnd));
    assert_eq!(app.ui.as_ref().unwrap().last_update_check, Some(2345));
    assert_eq!(app.ui.as_ref().unwrap().update_status, UpdateStatus::Idle);
    app.update_tx
        .send(UpdateWorkerMsg::Downloaded {
            tag_name: "v2".into(),
            result: Ok(()),
        })
        .unwrap();
    assert!(app.consume_update_messages(hwnd));
    assert_eq!(
        app.ui.as_ref().unwrap().update_status,
        UpdateStatus::ReadyToRestart {
            latest_tag: "v2".into()
        }
    );
    Ok(())
}

#[test]
fn default_run_permission_only_prompts_once_after_ownership() {
    use std::cell::Cell;
    let requests = Cell::new(0);
    let start = |owns: bool, elevated: bool, admin: bool, ordinary: bool, accepted: bool| {
        let launch = LaunchArgs::default();
        with_start_guard(
            &launch,
            || Ok(owns.then_some(42)),
            |_| panic!("not a takeover"),
            |guard| {
                let sent = handoff_default_permission(
                    &launch,
                    || elevated,
                    || admin,
                    || ordinary,
                    |args| {
                        requests.set(requests.get() + 1);
                        assert_eq!(
                            args,
                            format!("--no-elevate --takeover-pid {}", std::process::id())
                        );
                        accepted
                    },
                );
                (!sent).then_some(guard)
            },
        )
    };
    assert_eq!(
        start(false, false, true, true, true),
        Err(LaunchUnavailable::AlreadyRunning)
    );
    assert_eq!(start(true, true, true, true, true), Ok(Some(42)));
    assert_eq!(start(true, false, false, true, true), Ok(Some(42)));
    assert_eq!(start(true, false, true, false, true), Ok(Some(42)));
    assert_eq!(requests.get(), 0);
    // Cancel, denial and ShellExecute failure all return false; no loop.
    assert_eq!(start(true, false, true, true, false), Ok(Some(42)));
    assert_eq!(requests.get(), 1);
    assert_eq!(start(true, false, true, true, true), Ok(None));
    assert_eq!(requests.get(), 2);
}

#[test]
fn default_run_permission_skips_special_paths_without_loading_preferences() {
    for args in [
        "--no-elevate",
        "--minimized",
        "--no-elevate --minimized",
        "--from-installer",
        "--recover-taskmgr",
        "--ifeo-taskmgr taskmgr.exe",
        "--tab 5",
        "--bounds 0,0,800,600,0",
        "--takeover-pid 42",
        "--no-elevate --takeover-pid 42",
    ] {
        let launch = parse_launch_args(args.split_ascii_whitespace().map(String::from)).unwrap();
        assert!(!handoff_default_permission(
            &launch,
            || panic!("unexpected token check"),
            || panic!("unexpected read"),
            || panic!("unexpected login query"),
            |_| panic!("unexpected request"),
        ));
    }
}

#[test]
fn isolated_startup_claim_precedes_all_persistent_actions() {
    use std::cell::Cell;
    let calls = Cell::new(0);
    for flags in [
        vec![],
        vec!["--minimized"],
        vec!["--no-elevate"],
        vec!["--ifeo-taskmgr"],
    ] {
        let launch = parse_launch_args(flags.into_iter().map(str::to_owned)).unwrap();
        let before = calls.get();
        assert_eq!(
            with_start_guard(
                &launch,
                || Ok(Some(7)),
                |_| panic!("no takeover"),
                |g| {
                    calls.set(calls.get() + 1);
                    g
                }
            ),
            Ok(7)
        );
        assert_eq!(calls.get(), before + 1);
        assert_eq!(
            with_start_guard(
                &launch,
                || Ok(None::<u8>),
                |_| panic!("no takeover"),
                |_| panic!("must not initialize")
            ),
            Err(LaunchUnavailable::AlreadyRunning)
        );
    }
    let launch = parse_launch_args(["--takeover-pid".to_owned(), "42".to_owned()]).unwrap();
    assert_eq!(
        with_start_guard(
            &launch,
            || panic!("must wait for handoff"),
            |_| None::<u8>,
            |_| panic!("must not initialize")
        ),
        Err(LaunchUnavailable::TakeoverFailed)
    );
    assert_eq!(
        with_start_guard(&launch, || panic!("must wait for handoff"), Some, |g| g),
        Ok(42)
    );
}

#[test]
fn isolated_startup_reports_failures_without_silent_recovery() {
    velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
    assert!(startup_error_message("example", false, || panic!(), || panic!()).contains("example"));
    assert!(
        startup_error_message(
            "example",
            true,
            || Ok(IfeoRemoveOutcome::Foreign),
            || panic!()
        )
        .contains("其他程序")
    );
    assert!(
        startup_error_message("example", true, || Err("sample error".into()), || panic!())
            .contains("sample error")
    );
    assert!(
        startup_error_message("example", true, || Ok(IfeoRemoveOutcome::Removed), || false)
            .contains("未能打开")
    );
    assert!(
        startup_error_message("example", true, || Ok(IfeoRemoveOutcome::Missing), || true)
            .contains("已确认")
    );
}

#[test]
fn isolated_startup_parameter_errors_and_lock_failure_never_initialize() {
    for args in [
        vec!["--tab", "9"],
        vec!["--unknown"],
        vec!["--bounds", "--minimized"],
        vec!["--tab"],
        vec!["--no-elevate", "--no-elevATE"],
        vec!["--recover-taskmgr", "--tab", "0"],
        vec!["--takeover-pid", "0"],
        vec!["--bounds", "0,0,800,600,0,1"],
    ] {
        assert!(parse_launch_args(args.into_iter().map(str::to_owned)).is_err());
    }
    let launch = parse_launch_args(
        [
            "--ifeo-taskmgr",
            "taskmgr.exe",
            "--minimized",
            "--recover-taskmgr",
        ]
        .into_iter()
        .map(str::to_owned),
    )
    .unwrap();
    assert!(launch.ifeo_taskmgr && !launch.start_minimized && !launch.recover_taskmgr);
    let result: Result<(), _> = with_start_guard(
        &launch,
        || Err::<Option<()>, _>("sample".to_owned()),
        |_| panic!(),
        |_| panic!(),
    );
    assert_eq!(result, Err(LaunchUnavailable::LockFailed("sample".into())));
    assert_eq!(parse_bounds("-100,20,1100,750,0,144").unwrap().dpi, 144);
}

#[test]
fn launch_args_parse_takeover_bounds_and_tab() {
    let parsed = parse_launch_args([
        "--takeover-pid".to_string(),
        "4242".to_string(),
        "--bounds".to_string(),
        "120,80,1280,820,0".to_string(),
        "--tab".to_string(),
        "4".to_string(),
    ])
    .unwrap();
    assert_eq!(
        parsed,
        LaunchArgs {
            recover_taskmgr: false,
            ifeo_taskmgr: false,
            set_ifeo: None,
            no_elevate: false,
            from_installer: false,
            start_minimized: false,
            takeover_pid: Some(4242),
            bounds: Some(WindowBounds {
                dpi: 0,
                x: 120,
                y: 80,
                w: 1280,
                h: 820,
                maximized: false,
            }),
            tab: Some(4),
        }
    );

    let autostart =
        parse_launch_args(["--no-elevate".to_string(), "--minimized".to_string()]).unwrap();
    assert_eq!(
        autostart,
        LaunchArgs {
            recover_taskmgr: false,
            ifeo_taskmgr: false,
            set_ifeo: None,
            no_elevate: true,
            from_installer: false,
            start_minimized: true,
            takeover_pid: None,
            bounds: None,
            tab: None,
        }
    );

    let set_ifeo_on = parse_launch_args(["--set-ifeo".to_string(), "on".to_string()]).unwrap();
    assert_eq!(set_ifeo_on.set_ifeo, Some(true));
    let set_ifeo_off = parse_launch_args(["--set-ifeo".to_string(), "OFF".to_string()]).unwrap();
    assert_eq!(set_ifeo_off.set_ifeo, Some(false));
    assert!(parse_launch_args(["--set-ifeo".to_string(), "maybe".to_string()]).is_err());
    assert!(
        parse_launch_args([
            "--set-ifeo".to_string(),
            "on".to_string(),
            "--minimized".to_string(),
        ])
        .is_err()
    );

    let ifeo = parse_launch_args([
        "--ifeo-taskmgr".to_string(),
        r"C:\Windows\system32\taskmgr.exe".to_string(),
    ])
    .unwrap();
    assert!(ifeo.ifeo_taskmgr);
    assert!(!ifeo.start_minimized);

    let max_multi_mon = parse_launch_args([
        "--bounds".to_string(),
        "-1920,0,1920,1080,1".to_string(),
        "--tab".to_string(),
        "7".to_string(),
    ])
    .unwrap();
    assert_eq!(
        max_multi_mon.bounds,
        Some(WindowBounds {
            dpi: 0,
            x: -1920,
            y: 0,
            w: 1920,
            h: 1080,
            maximized: true,
        })
    );
    assert_eq!(max_multi_mon.tab, Some(7));

    let invalid = parse_launch_args([
        "--takeover-pid".to_string(),
        "0".to_string(),
        "--bounds".to_string(),
        "10,20,0,500,2".to_string(),
        "--tab".to_string(),
        "99".to_string(),
    ]);
    assert!(invalid.is_err());

    let formatted = format_takeover_args(
        4242,
        Some(WindowBounds {
            dpi: 144,
            x: -100,
            y: 50,
            w: 1100,
            h: 700,
            maximized: true,
        }),
        5,
        false,
    );
    assert_eq!(
        formatted,
        "--takeover-pid 4242 --bounds -100,50,1100,700,1,144 --tab 5"
    );

    let formatted_minimized = format_takeover_args(4242, None, 0, true);
    assert_eq!(
        formatted_minimized,
        "--takeover-pid 4242 --tab 0 --minimized"
    );
}

#[test]
fn elevated_manual_start_takes_over_a_standard_instance() {
    let manual = LaunchArgs::default();
    assert!(should_takeover_elevated_manual_start(&manual, true, false));
    assert!(!should_takeover_elevated_manual_start(
        &manual, false, false
    ));
    assert!(!should_takeover_elevated_manual_start(&manual, true, true));

    let takeover = parse_launch_args(["--takeover-pid".to_owned(), "42".to_owned()]).unwrap();
    assert!(!should_takeover_elevated_manual_start(
        &takeover, true, false
    ));
}
