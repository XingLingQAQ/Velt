//! Isolated-window permission, startup, settings and window-binding tests.

use super::*;

#[test]
fn process_counts_menu_changes_visible_column_and_export_together() -> windows::core::Result<()> {
    use velt_ui::theme::ThemeId;
    for &id in ThemeId::ALL {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        let ui = app.ui.as_mut().unwrap();
        #[cfg(feature = "theme-switcher")]
        ui.set_theme_id(id);
        ui.set_active_tab(ActiveTab::Processes);
        ui.apply_process_columns(&velt_core::VeltSettings::default());
        ui.paint(hwnd, &app.state);
        let menu = match id {
            #[cfg(feature = "theme-neutral")]
            ThemeId::Neutral => UiAction::NeutralOpenColumnsMenu,
            #[cfg(any(feature = "theme-paper", feature = "theme-fluent"))]
            _ => UiAction::ToggleColMenu,
        };
        for action in [menu, UiAction::ToggleProcCol(4)] {
            let ui = app.ui.as_mut().unwrap();
            ui.paint(hwnd, &app.state);
            let (x, y, _) = find_action(ui, 1000, 720, |a| *a == action)
                .unwrap_or_else(|| panic!("missing {action:?} in {id:?}"));
            app.on_mouse_down(hwnd, x, y);
            app.on_mouse_up(hwnd, x, y);
        }
        assert!(app.pill_shared.borrow().settings.proc_col_threads, "{id:?}");
        let ui = app.ui.as_mut().unwrap();
        assert!(ui.show_col_threads);
        ui.close_context_menu();
        ui.col_menu_open = false;
        ui.paint(hwnd, &app.state);
        let (x, y, _) = find_action(ui, 1000, 720, |a| {
            *a == UiAction::SortBy(velt_state::SortColumn::Threads)
        })
        .unwrap_or_else(|| panic!("no counts header in {id:?}"));
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        assert_eq!(
            app.state.sort,
            velt_state::SortColumn::Threads,
            "{id:?} header at {x},{y}"
        );
        for visible in [true, false] {
            if !visible {
                crate::actions::dispatch(&mut app, hwnd, &UiAction::ResetProcCols);
            }
            crate::actions::dispatch(&mut app, hwnd, &UiAction::ExportCsv(ActiveTab::Processes));
            let csv = app.input_probe.as_mut().unwrap().csv.take().unwrap();
            let header = csv.lines().next().unwrap();
            assert_eq!(header.ends_with(",线程,句柄"), visible);
            assert_eq!(app.ui.as_ref().unwrap().show_col_threads, visible);
            if !visible {
                assert_eq!(app.state.sort, velt_state::SortColumn::Memory);
                let ui = app.ui.as_mut().unwrap();
                ui.paint(hwnd, &app.state);
                assert!(
                    find_action(ui, 1000, 720, |a| *a
                        == UiAction::SortBy(velt_state::SortColumn::Threads))
                    .is_none()
                );
            }
        }
    }
    Ok(())
}

#[cfg(all(feature = "theme-neutral", feature = "theme-switcher"))]
#[test]
fn neutral_batch_selects_only_real_filtered_rows_and_requires_fresh_consent()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
    snapshot.processes[0].name = "alpha.exe".into();
    snapshot.processes[1].name = "alpha.exe".into();
    let mut unknown = make_proc(1003, "unverified.exe", velt_core::ProcessCategory::App);
    unknown.create_time = 0;
    snapshot.processes.push(unknown);
    snapshot.processes.push(make_proc(
        1004,
        "hidden.exe",
        velt_core::ProcessCategory::Background,
    ));
    app.state.mode = velt_state::ViewMode::Normal;
    app.state.apply_snapshot(Arc::new(snapshot.clone()));
    let ui = app.ui.as_mut().unwrap();
    ui.set_theme_id(velt_ui::theme::ThemeId::Neutral);
    ui.set_active_tab(ActiveTab::Processes);
    ui.paint(hwnd, &app.state);
    assert!(
        find_action(ui, 1000, 720, |a| matches!(
            a,
            UiAction::NeutralToggleChecked(1001..=1003, _)
        ))
        .is_none()
    );
    app.state.search_query = "alpha.exe".into();
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (sx, sy, _) = find_action(ui, 1000, 720, |a| {
        *a == UiAction::NeutralSetAllChecked(true)
    })
    .unwrap();
    app.on_mouse_down(hwnd, sx, sy);
    app.on_mouse_up(hwnd, sx, sy);
    assert_eq!(
        app.ui.as_ref().unwrap().neutral_checked(),
        &[(1001, 100), (1002, 100)]
    );
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (ex, ey, _) = find_action(ui, 1000, 720, |a| *a == UiAction::NeutralBatchEnd).unwrap();
    app.on_mouse_down(hwnd, ex, ey);
    assert!(!app.ui.as_ref().unwrap().any_overlay_open());
    app.on_mouse_up(hwnd, ex, ey);
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (cx, cy, confirm) = find_action(ui, 1000, 720, |a| {
        matches!(a, UiAction::ConfirmNeutralBatchEnd(_))
    })
    .unwrap();
    let UiAction::ConfirmNeutralBatchEnd(ref expected) = confirm else {
        unreachable!()
    };
    assert_eq!(
        expected
            .iter()
            .map(|p| (p.identity, p.name.as_str()))
            .collect::<Vec<_>>(),
        [((1001, 100), "alpha.exe"), ((1002, 100), "alpha.exe")]
    );

    key(&mut app, hwnd, 13, false); // Default focus is cancel; no action ran.
    app.on_mouse_down(hwnd, cx, cy);
    app.on_mouse_up(hwnd, -1.0, -1.0);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    assert!(app.ui.as_ref().unwrap().any_overlay_open());

    snapshot.processes[1].create_time = 200;
    app.state.apply_snapshot(Arc::new(snapshot));
    app.on_mouse_down(hwnd, cx, cy);
    app.on_mouse_up(hwnd, cx, cy);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    assert!(!app.ui.as_ref().unwrap().any_overlay_open());
    actions::dispatch(&mut app, hwnd, &UiAction::NeutralSetAllChecked(true));
    actions::dispatch(&mut app, hwnd, &UiAction::NeutralBatchEnd);
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (cx, cy, _) = find_action(ui, 1000, 720, |a| {
        matches!(a, UiAction::ConfirmNeutralBatchEnd(_))
    })
    .unwrap();
    actions::dispatch(&mut app, hwnd, &confirm); // A superseded confirmation cannot authorize this request.
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    app.on_mouse_down(hwnd, cx, cy);
    app.on_mouse_up(hwnd, cx, cy);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
    assert!(app.ui.as_ref().unwrap().neutral_checked().is_empty());
    Ok(())
}
#[test]
fn isolated_input_port_scope_requires_verified_release_and_fresh_confirmation()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
    let mut extra = snapshot.ports[0].clone();
    extra.local_port = 443;
    snapshot.ports.push(extra);
    app.state.apply_snapshot(Arc::new(snapshot.clone()));
    let ui = app.ui.as_mut().unwrap();
    ui.set_active_tab(ActiveTab::Hunter);
    ui.hunter_mode = velt_ui::HunterMode::Port;
    ui.hunter_port_input = ":8080".into();
    ui.paint(hwnd, &app.state);
    let (x, y, _) = find_action(
        ui,
        1000,
        720,
        |a| matches!(a,UiAction::KillPortPid(k,100) if k.pid==1001),
    )
    .expect("visible verified port owner");
    for cancel in 0..3 {
        app.on_mouse_down(hwnd, x, y);
        assert!(!app.ui.as_ref().unwrap().any_overlay_open());
        match cancel {
            0 => app.on_mouse_up(hwnd, -1.0, -1.0),
            1 => {
                app.on_capture_lost(hwnd);
                app.on_mouse_up(hwnd, x, y);
            }
            _ => {
                app.on_focus_changed(hwnd, false);
                app.on_mouse_up(hwnd, x, y);
            }
        }
        assert!(!app.ui.as_ref().unwrap().any_overlay_open());
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    }
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, x, y);
    let ui = app.ui.as_mut().unwrap();
    assert!(ui.any_overlay_open());
    ui.paint(hwnd, &app.state);
    let (cx, cy, confirm) = find_action(ui, 1000, 720, |a| {
        matches!(a, UiAction::ConfirmEndProcess(_))
    })
    .unwrap();
    let UiAction::ConfirmEndProcess(ref scope) = confirm else {
        unreachable!()
    };
    assert_eq!(scope.root, (1001, 100));
    assert_eq!(scope.name, "alpha.exe");
    assert_eq!(scope.ports.len(), 2);
    assert_eq!(scope.members, [(1001, 100)]);
    key(&mut app, hwnd, 13, false);
    assert!(app.ui.as_ref().unwrap().any_overlay_open());
    app.on_mouse_down(hwnd, cx, cy);
    app.on_mouse_up(hwnd, 0., 0.);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    // A refreshed endpoint set invalidates even an otherwise exact click.
    snapshot.ports.pop();
    app.state.apply_snapshot(Arc::new(snapshot.clone()));
    app.on_mouse_down(hwnd, cx, cy);
    app.on_mouse_up(hwnd, cx, cy);
    assert!(!app.ui.as_ref().unwrap().any_overlay_open());
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    snapshot.processes[0].create_time = 0;
    app.state.apply_snapshot(Arc::new(snapshot));
    let ui = app.ui.as_mut().unwrap();
    ui.resize(720, 480, 96);
    ui.paint(hwnd, &app.state);
    assert!(
        find_action(
            ui,
            720,
            480,
            |a| matches!(a,UiAction::KillPortPid(k,_) if k.pid==1001)
        )
        .is_none()
    );
    assert!(
        find_action(
            ui,
            720,
            480,
            |a| matches!(a,UiAction::KillPortPid(k,_) if k.pid==1002)
        )
        .is_some()
    );
    Ok(())
}

#[test]
fn isolated_input_port_owner_below_first_screen_is_revealed() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
    snapshot.processes = (1001..1100)
        .map(|pid| make_proc(pid, "row.exe", velt_core::ProcessCategory::App))
        .collect();
    snapshot.ports[0].pid = 1099;
    app.state.apply_snapshot(Arc::new(snapshot));
    app.state.sort = velt_state::SortColumn::Pid;
    app.state.sort_asc = true;
    app.state.tree_view = false;
    let ui = app.ui.as_mut().unwrap();
    ui.set_active_tab(ActiveTab::Hunter);
    ui.hunter_mode = HunterMode::Port;
    ui.paint(window.0, &app.state);
    actions::dispatch(&mut app, window.0, &UiAction::LocatePortPid(1099, 100));
    let ui = app.ui.as_mut().unwrap();
    ui.paint(window.0, &app.state);
    assert!(ui.list_scroll.offset > 0.0);
    assert!(
        find_action(ui, 1000, 720, |a| matches!(
            a,
            UiAction::SelectProcess(1099, 100)
        ))
        .is_some()
    );
    Ok(())
}

#[test]
fn isolated_input_tree_delete_and_port_location_revalidate_exact_instances()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
    snapshot.processes[1].ppid = 1001;
    app.state.apply_snapshot(Arc::new(snapshot.clone()));
    app.state.leak_filter_only = true;
    app.state.search_query = "unrelated".into();
    app.state.tree_view = true;
    app.state.toggle_tree_node(1001);
    app.ui.as_mut().unwrap().set_active_tab(ActiveTab::Hunter);
    actions::dispatch(&mut app, hwnd, &UiAction::LocatePortPid(1002, 101));
    assert_eq!(app.ui.as_ref().unwrap().active_tab, ActiveTab::Hunter);
    actions::dispatch(&mut app, hwnd, &UiAction::LocatePortPid(1002, 100));
    assert_eq!(app.ui.as_ref().unwrap().active_tab, ActiveTab::Processes);
    assert_eq!(app.state.selected_process, Some((1002, 100)));
    assert!(app.is_pid_visible(1002));
    key(&mut app, hwnd, 0x2E, false);
    assert!(app.ui.as_ref().unwrap().any_overlay_open());
    key(&mut app, hwnd, 13, false);
    key(&mut app, hwnd, 27, false);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    actions::dispatch(&mut app, hwnd, &UiAction::KillProcessTreePid(1001, 100));
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (_, _, confirm) = find_action(ui, 1000, 720, |a| {
        matches!(a, UiAction::ConfirmEndProcess(_))
    })
    .unwrap();
    let UiAction::ConfirmEndProcess(ref scope) = confirm else {
        unreachable!()
    };
    assert_eq!(scope.members, [(1001, 100), (1002, 100)]);
    assert!(scope.tree);
    snapshot.processes[1].create_time = 200;
    app.state.apply_snapshot(Arc::new(snapshot));
    actions::dispatch(&mut app, hwnd, &confirm);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    app.state.select_process_instance(1002, 200);
    key(&mut app, hwnd, 0x2E, false);
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    let (_, _, confirm) = find_action(ui, 1000, 720, |a| {
        matches!(a, UiAction::ConfirmEndProcess(_))
    })
    .unwrap();
    actions::dispatch(&mut app, hwnd, &confirm);
    actions::dispatch(&mut app, hwnd, &confirm);
    // Probe counts the request and discards the closure, never runs it.
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
    Ok(())
}

#[test]
fn isolated_input_listener_rows_never_request_a_bulk_disconnect() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let key = velt_ui::PortKey {
        protocol: velt_core::PortProtocol::Tcp,
        local_addr: Arc::from("127.0.0.1"),
        local_port: 8080,
        pid: 1001,
    };
    actions::dispatch(
        &mut app,
        window.0,
        &UiAction::DisconnectHunterTcp(Arc::new(key)),
    );
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_input_exit_layer_owns_all_keys_before_lower_dialogs() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    for layer in 0..3 {
        let ui = app.ui.as_mut().unwrap();
        ui.run_modal_open = layer == 0;
        ui.restart_explorer_modal_open = layer == 1;
        ui.palette_open = layer == 2;
        ui.run_input = "sample-only".into();
        ui.palette_input = "theme light".into();
        ui.open_close_modal();
        ui.paint(hwnd, &app.state);
        for (vk, ctrl) in [
            (0x0D, false),
            (0x2e, false),
            (0x08, true),
            (b'K' as u16, true),
            (b'V' as u16, true),
        ] {
            key(&mut app, hwnd, vk, ctrl);
        }
        app.on_key_down(hwnd, 0x0D, false);
        app.on_char(hwnd, 'x');
        app.on_mouse_wheel(hwnd, 500.0, 300.0, -120.0);
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.close_modal_open);
        assert_eq!(ui.run_modal_open, layer == 0);
        assert_eq!(ui.restart_explorer_modal_open, layer == 1);
        assert_eq!(ui.palette_open, layer == 2);
        assert_eq!(ui.run_input, "sample-only");
        assert_eq!(ui.palette_input, "theme light");
        assert_eq!(ui.palette_selected, 0);
        key(&mut app, hwnd, 0x1B, false);
        let ui = app.ui.as_ref().unwrap();
        assert!(!ui.close_modal_open);
        assert_eq!(ui.run_modal_open, layer == 0);
        assert_eq!(ui.restart_explorer_modal_open, layer == 1);
        assert_eq!(ui.palette_open, layer == 2);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    }
    Ok(())
}

#[test]
fn isolated_input_paste_and_cut_preserve_selection_on_clipboard_failure()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.state.select_process(1001);
    key(&mut app, hwnd, b'F' as u16, true);
    app.input_probe.as_mut().unwrap().clipboard = Some("beta".into());
    key(&mut app, hwnd, b'V' as u16, true);
    assert_eq!(app.state.search_query, "beta");
    assert_eq!(app.state.selected_pid(), None);
    key(&mut app, hwnd, b'A' as u16, true);
    key(&mut app, hwnd, b'X' as u16, true);
    assert_eq!(app.state.search_query, "beta");
    assert_eq!(
        app.ui.as_ref().unwrap().search_selection_range(4),
        Some((0, 4))
    );
    app.input_probe.as_mut().unwrap().clipboard_writable = true;
    key(&mut app, hwnd, b'X' as u16, true);
    assert!(app.state.search_query.is_empty());
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some("beta")
    );
    Ok(())
}

#[test]
fn taskbar_visibility_follows_the_new_dock_without_hiding_the_floating_pill()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

    let mut app = VeltApp::new_with_data_dir(None, None, None, None);
    let shared = app.pill_shared.clone();
    let create = |role| {
        create_pill_window(
            160,
            38,
            Some((100, 100)),
            100,
            AppPillHandler {
                shared: shared.clone(),
                view: None,

                role,
            },
        )
    };
    let ph = create(PillRole::Floating)?;
    let sh = create(PillRole::Taskbar)?;
    let rect = |hwnd| -> windows::core::Result<windows::Win32::Foundation::RECT> {
        let mut rect = windows::Win32::Foundation::RECT::default();
        // SAFETY: both test-owned pill windows remain live until the final cleanup.
        unsafe {
            GetWindowRect(hwnd, &mut rect)?;
        }
        Ok(rect)
    };
    // SAFETY: visibility is queried only for the test's live windows.
    let visible = |hwnd| unsafe { IsWindowVisible(hwnd).as_bool() };
    {
        let mut st = shared.borrow_mut();
        st.pill_hwnd = Some(ph);
        st.taskbar_hwnd = Some(sh);
        st.settings.floating_pill_enabled = true;
        st.settings.taskbar_display_enabled = true;
        st.settings.floating_pill_pos = Some((100, 100));
    }
    sync_floating_pill_layout(&shared);
    assert!(visible(ph));
    for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
        shared.borrow_mut().settings.taskbar_display_side = side;
        let single = Some(TaskbarDockLayout::Single {
            rect: (200, 100, 180, 36),
        });
        assert!(sync_taskbar_rect(&shared, single, 1.0, |widget| {
            assert_eq!(widget, sh);
            assert_eq!(rect(widget).unwrap().left, 200);
            false
        }));
        assert!(visible(ph) && visible(sh));
        assert_eq!(rect(sh)?.left, 200);
        let before_tb = rect(sh)?;

        assert!(!sync_taskbar_rect(&shared, None, 1.0, |_| panic!(
            "no dock to check"
        )));
        assert!(visible(ph) && !visible(sh));
        assert_eq!(rect(sh)?, before_tb);
        assert_eq!(app.ensure_pill_created(), Some(ph));
        assert_eq!(app.ensure_taskbar_created(), Some(sh));

        assert!(!sync_taskbar_rect(&shared, single, 1.0, |_| true));
        assert!(visible(ph) && !visible(sh));
        let st = shared.borrow();
        assert_eq!(st.settings.taskbar_display_side, side);
        assert_eq!(st.settings.floating_pill_pos, Some((100, 100)));
        assert!(st.settings.floating_pill_enabled && st.settings.taskbar_display_enabled);
    }
    shared.borrow_mut().settings.floating_pill_enabled = false;
    sync_floating_pill_layout(&shared);
    // Moving a minimized taskbar widget must not restore its old dock rectangle.
    // SAFETY: sh is owned by this test and never activated.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindow};
        let _ = ShowWindow(sh, SW_SHOWMINNOACTIVE);
    }
    sync_taskbar_rect(
        &shared,
        Some(TaskbarDockLayout::Single {
            rect: (240, 100, 180, 36),
        }),
        1.0,
        |widget| {
            assert_eq!(rect(widget).unwrap().left, 240);
            false
        },
    );
    assert!(!visible(ph) && visible(sh));
    velt_win32::destroy_pill_window(ph);
    velt_win32::destroy_pill_window(sh);
    Ok(())
}
