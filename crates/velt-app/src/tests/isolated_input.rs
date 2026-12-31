//! Isolated-window input, palette, clipboard and port workflow tests.

use super::*;

#[test]
fn isolated_input_type_to_locate_selects_process_by_name_prefix() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.ui.as_mut().unwrap().paint(hwnd, &app.state);
    app.on_char(hwnd, 'b');
    assert_eq!(app.state.selected_process, Some((1002, 100)));
    app.on_char(hwnd, '\u{8}');
    app.on_char(hwnd, 'a');
    assert_eq!(app.state.selected_process, Some((1001, 100)));
    // Regular search text remains empty: this is locate-only, not filtering.
    assert!(app.state.search_query.is_empty());
    Ok(())
}

#[test]
fn isolated_input_settings_permission_requires_deliberate_activation() -> windows::core::Result<()>
{
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    // Stand in for the initial tab switch so the fixture never queries
    // autostart. InputProbe stops commands before any real execution.
    let ui = app.ui.as_mut().unwrap();
    ui.set_active_tab(ActiveTab::Settings);
    ui.set_render_preference(RenderPreference::Software);
    ui.paint(hwnd, &app.state);
    let point = |ui: &VeltUi, target: UiAction| {
        (0..720)
            .step_by(3)
            .find_map(|y| {
                (0..1000).step_by(3).find_map(|x| {
                    let pos = (x as f32, y as f32);
                    (ui.hit_test(pos.0, pos.1) == target).then_some(pos)
                })
            })
            .expect("missing visible settings control")
    };
    let category = match ui.theme.id {
        #[cfg(feature = "theme-neutral")]
        velt_ui::theme::ThemeId::Neutral => UiAction::NeutralSettingsCat(5),
        #[cfg(feature = "theme-fluent")]
        velt_ui::theme::ThemeId::Fluent => UiAction::FluentSettingsCat(5),
        #[cfg(feature = "theme-paper")]
        velt_ui::theme::ThemeId::VeltPaper => UiAction::JumpSettingsSection(5),
    };
    let (x, y) = point(ui, category);
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, x, y);
    let ui = app.ui.as_mut().unwrap();
    assert_eq!(ui.settings_category, 5);
    ui.paint(hwnd, &app.state);
    let (x, y) = point(ui, UiAction::RequestElevation);
    key(&mut app, hwnd, 13, false);
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, 0.0, 0.0);
    app.on_mouse_down(hwnd, x, y);
    app.on_capture_lost(hwnd);
    app.on_mouse_up(hwnd, x, y);
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    app.on_mouse_down(hwnd, x, y);
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    app.on_mouse_up(hwnd, x, y);
    assert_eq!(app.input_probe.as_ref().unwrap().commands, ["elevate"]);
    key(&mut app, hwnd, 9, false);
    key(&mut app, hwnd, 27, false);
    key(&mut app, hwnd, 13, false);
    assert_eq!(app.input_probe.as_ref().unwrap().commands.len(), 1);
    for activate in [13, 32] {
        key(&mut app, hwnd, 9, false);
        key(&mut app, hwnd, activate, false);
        key(&mut app, hwnd, activate, false);
    }
    assert_eq!(app.input_probe.as_ref().unwrap().commands, ["elevate"; 3]);
    app.on_mouse_down(hwnd, x, y);
    app.ui.as_mut().unwrap().is_elevated = true;
    app.on_mouse_up(hwnd, x, y);
    app.execute_palette_command("elevate");
    let ui = app.ui.as_mut().unwrap();
    ui.paint(hwnd, &app.state);
    assert_ne!(ui.hit_test(x, y), UiAction::RequestElevation);
    assert_eq!(app.input_probe.as_ref().unwrap().commands.len(), 3);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn default_run_permission_input_persists_without_restarting()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.deferred_start = InitStage::Done;
    let dir = std::env::temp_dir().join(format!("velt-policy-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("settings.json");
    app.pill_shared.borrow_mut().data_dir = Some(dir.clone());
    let ui = app.ui.as_mut().unwrap();
    ui.set_render_preference(RenderPreference::Software);
    ui.set_active_tab(ActiveTab::Settings);
    ui.set_settings_category(5);
    ui.paint(hwnd, &app.state);
    let (x, y, _) = find_action(ui, 1000, 720, |a| {
        *a == UiAction::SetDefaultRunAsAdmin(true)
    })
    .unwrap();
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, 0.0, 0.0);
    assert!(!path.exists());
    app.on_mouse_down(hwnd, x, y);
    assert!(!path.exists());
    app.on_mouse_up(hwnd, x, y);
    assert!(velt_core::load_settings_from(&path).default_run_as_admin);
    assert!(!app.ui.as_ref().unwrap().is_elevated);
    let reloaded = VeltApp::new_with_environment(None, None, None, Some(&dir), false);
    assert!(reloaded.pill_shared.borrow().settings.default_run_as_admin);
    drop(reloaded);

    // Already elevated: no restart target. Tab enters the ordinary choice.
    let ui = app.ui.as_mut().unwrap();
    ui.is_elevated = true;
    ui.paint(hwnd, &app.state);
    key(&mut app, hwnd, 9, false);
    key(&mut app, hwnd, 13, false);
    assert!(!velt_core::load_settings_from(&path).default_run_as_admin);
    assert!(app.ui.as_ref().unwrap().is_elevated);
    assert!(!app.pill_shared.borrow().settings.launch_at_startup);

    // A blocked file destination mimics denied writes without altering ACLs.
    std::fs::remove_file(&path)?;
    std::fs::create_dir(&path)?;
    actions::dispatch(&mut app, hwnd, &UiAction::SetDefaultRunAsAdmin(true));
    assert!(app.ui.as_ref().unwrap().default_permission_pending);
    assert!(app.pill_shared.borrow().settings_unwritten);
    assert!(path.is_dir());
    std::fs::remove_dir(&path)?;
    app.pill_shared.borrow_mut().retry_settings();
    assert!(velt_core::load_settings_from(&path).default_run_as_admin);

    // Unreadable initial data remains protected; export is still possible.
    std::fs::write(&path, "{ broken")?;
    app.pill_shared
        .borrow_mut()
        .apply_loaded_settings(velt_core::load_settings_checked_from(&path));
    actions::dispatch(&mut app, hwnd, &UiAction::SetDefaultRunAsAdmin(true));
    assert!(app.ui.as_ref().unwrap().default_permission_pending);
    assert!(app.pill_shared.borrow().settings_warning().is_some());
    assert_eq!(std::fs::read_to_string(&path)?, "{ broken");
    assert!(!velt_core::load_settings_from(&path).default_run_as_admin);
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    std::fs::remove_file(path)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn isolated_input_exact_port_shows_candidates_or_opens_the_only_owner() -> windows::core::Result<()>
{
    let (mut app, window) = input_window()?;
    let mut snap = app.state.latest.as_ref().unwrap().as_ref().clone();
    snap.processes[0].name = "worker.exe".into();
    snap.processes[1].name = "worker.exe".into();
    snap.processes[0].private_working_set = 9999;
    snap.ports[0].local_port = 80;
    let mut another = snap.ports[1].clone();
    another.local_port = 443;
    snap.ports.push(another);
    app.state.apply_snapshot(Arc::new(snap.clone()));
    for (query, expected) in [
        (":808", None),
        (":8080", Some((1002, 100))),
        (":80", Some((1001, 100))),
    ] {
        app.state.mode = ViewMode::Normal;
        key(&mut app, window.0, b'F' as u16, true);
        app.state.search_query = query.into();
        key(&mut app, window.0, 0x0D, false);
        assert_eq!(app.state.selected_process, expected);
        assert_eq!(app.ui.as_ref().unwrap().drawer_open, expected.is_some());
    }
    snap.ports[0].local_port = 8080;
    app.state.apply_snapshot(Arc::new(snap));
    key(&mut app, window.0, b'F' as u16, true);
    app.state.search_query = ":8080".into();
    key(&mut app, window.0, 0x0D, false);
    assert_eq!(app.state.selected_process, None);
    assert!(!app.ui.as_ref().unwrap().drawer_open);
    assert_eq!(app.state.matching_process_instances().len(), 2);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_input_process_export_uses_instances_not_display_folds() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let mut snap = app.state.latest.as_ref().unwrap().as_ref().clone();
    snap.processes[1].name = snap.processes[0].name.clone();
    app.state.apply_snapshot(Arc::new(snap.clone()));
    app.state.mode = ViewMode::Normal;
    let export = |app: &mut VeltApp| {
        actions::dispatch(app, window.0, &UiAction::ExportCsv(ActiveTab::Processes));
        app.input_probe.as_mut().unwrap().csv.take().unwrap()
    };
    let grouped = export(&mut app);
    assert_eq!(grouped.lines().count(), 3);
    app.state.toggle_group_expanded("alpha.exe");
    assert_eq!(export(&mut app), grouped);
    snap.processes.clear();
    app.state.apply_snapshot(Arc::new(snap));
    assert!(!app.state.exited_rows.is_empty());
    assert_eq!(export(&mut app).lines().count(), 1);
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_input_port_csv_respects_visible_filters_and_exact_query() -> windows::core::Result<()> {
    use velt_core::{PortProtocol, SampleStatus};
    use velt_ui::theme::ThemeId;

    let (mut app, window) = input_window()?;
    let mut snap = app.state.latest.as_deref().unwrap().clone();
    snap.summary.port_status = SampleStatus::Ready;
    snap.ports = [
        (
            PortProtocol::Tcp,
            "127.0.0.1",
            8080,
            "loopback.exe",
            "LISTENING",
        ),
        (PortProtocol::Tcp, "::", 808, "wild-tcp.exe", "LISTENING"),
        (PortProtocol::Udp, "0.0.0.0", 808, "wild-udp.exe", "BOUND"),
        (
            PortProtocol::Udp,
            "192.0.2.5",
            808,
            "specific-udp.exe",
            "BOUND",
        ),
    ]
    .map(
        |(protocol, addr, local_port, name, state)| velt_core::ListeningPort {
            protocol,
            local_addr: addr.into(),
            local_port,
            pid: 1001,
            process_name: name.into(),
            state,
        },
    )
    .into();
    app.state.apply_snapshot(Arc::new(snap));
    let export = |app: &mut VeltApp| {
        actions::dispatch(app, window.0, &UiAction::ExportCsv(ActiveTab::Hunter));
        app.input_probe.as_mut().unwrap().csv.take().unwrap()
    };
    for &id in ThemeId::ALL {
        let ui = app.ui.as_mut().unwrap();
        ui.set_theme_id(id);
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_port_input = ":808".into();
        ui.set_port_proto_filter(velt_state::PortProtoFilter::Udp);
        ui.set_port_state_filter(velt_state::PortStateFilter::Bound);
        let left_nav = ui.uses_left_nav();
        if left_nav {
            actions::dispatch(&mut app, window.0, &UiAction::FluentPortsScope(1));
            actions::dispatch(&mut app, window.0, &UiAction::FluentPortsProto(2));
        }
        let csv = export(&mut app);
        assert!(csv.contains("wild-udp.exe"));
        assert_eq!(csv.contains("specific-udp.exe"), !left_nav);
        assert!(!csv.contains("loopback.exe") && !csv.contains("wild-tcp.exe"));
        assert_eq!(csv.lines().count(), if left_nav { 2 } else { 3 });
    }
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_input_exited_rows_cannot_target_reused_or_hidden_instances() -> windows::core::Result<()>
{
    use velt_core::ProcessCategory::App;
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let mut replacement = make_proc(1001, "replacement.exe", App);
    replacement.create_time = 200;
    app.state
        .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1500,
            summary: Default::default(),
            processes: vec![replacement],
            ports: Vec::new(),
        }));
    assert_eq!(app.state.exited_rows.len(), 2);
    app.ui
        .as_mut()
        .unwrap()
        .set_active_tab(ActiveTab::Processes);
    for query in ["alpha", "beta", "unrelated"] {
        app.state.search_query = query.into();
        for (mode, tree, leaks) in [
            (ViewMode::Normal, false, false),
            (ViewMode::Pro, false, false),
            (ViewMode::Pro, true, false),
            (ViewMode::Normal, false, true),
        ] {
            app.state.mode = mode;
            app.state.tree_view = tree;
            app.state.leak_filter_only = leaks;
            let rows = app.state.visible_process_items();
            let expect_exit = !tree && !leaks && query != "unrelated";
            assert_eq!(rows.len(), usize::from(expect_exit));
            assert!(
                rows.iter()
                    .all(|i| i.focus_key(mode).is_none() && i.row.name.starts_with(query))
            );
            let ui = app.ui.as_mut().unwrap();
            ui.paint(hwnd, &app.state);
            for y in 0..720 {
                assert!(!matches!(
                    ui.hit_test(300.0, y as f32),
                    UiAction::SelectProcess(..)
                ));
            }
            for vk in [0x26, 0x28] {
                key(&mut app, hwnd, vk, false);
                assert_eq!(app.state.selected_process, None);
            }
            for target in [(1001, 100), (1001, 200), (1002, 100)] {
                app.state.selected_process = Some(target);
                key(&mut app, hwnd, 0x2E, false);
                assert_eq!(app.state.selected_process, None);
                assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
            }
        }
    }
    app.state.search_query.clear();
    app.state.leak_filter_only = false;
    key(&mut app, hwnd, 0x28, false);
    assert_eq!(app.state.selected_process, Some((1001, 200)));
    Ok(())
}

#[test]
fn isolated_input_expanded_group_has_one_focus_stop_per_instance() -> windows::core::Result<()> {
    use velt_core::ProcessCategory::App;
    let (mut app, window) = input_window()?;
    app.ui
        .as_mut()
        .unwrap()
        .set_active_tab(ActiveTab::Processes);
    app.state.mode = ViewMode::Normal;
    app.state.sort = velt_state::SortColumn::Memory;
    app.state.sort_asc = false;
    app.state.toggle_group_expanded("worker.exe");
    for (first, second) in [(1001, 1002), (1002, 1001)] {
        let mut larger = make_proc(first, "worker.exe", App);
        larger.private_working_set = 4096;
        let mut smaller = make_proc(second, "worker.exe", App);
        smaller.private_working_set = 2048;
        app.state
            .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
                timestamp_ms: u64::from(first) + 1000,
                summary: Default::default(),
                processes: vec![larger, smaller, make_proc(1003, "other.exe", App)],
                ports: Vec::new(),
            }));
        let keys: Vec<_> = app
            .state
            .visible_process_items()
            .iter()
            .filter_map(|i| i.focus_key(app.state.mode))
            .collect();
        assert_eq!(keys, [(first, 100), (second, 100), (1003, 100)]);
        app.state.selected_process = None;
        app.ui.as_mut().unwrap().paint(window.0, &app.state);
        for (vk, pid) in [
            (0x28, first),
            (0x28, second),
            (0x28, 1003),
            (0x26, second),
            (0x26, first),
        ] {
            key(&mut app, window.0, vk, false);
            assert_eq!(app.state.selected_process, Some((pid, 100)));
        }
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    }
    Ok(())
}

#[test]
fn isolated_input_palette_never_runs_a_suggestion_or_picks_a_port_owner()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    key(&mut app, hwnd, b'K' as u16, true);
    for input in ["", "  ", "\u{3000}", "ki", "kill"] {
        app.ui.as_mut().unwrap().palette_input = input.into();
        key(&mut app, hwnd, 0x0D, false);
        assert!(app.ui.as_ref().unwrap().palette_open);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    }
    let ui = app.ui.as_mut().unwrap();
    ui.palette_input.clear();
    ui.paint(hwnd, &app.state);
    let y = (0..720)
        .find(|y| ui.hit_test(500.0, *y as f32) == UiAction::ExecutePaletteIdx(0))
        .expect("first suggestion must be painted and hit-testable") as f32;
    app.on_mouse_down(hwnd, 500.0, y);
    app.on_mouse_up(hwnd, 500.0, y);
    assert_eq!(app.ui.as_ref().unwrap().palette_input, "kill :");
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    key(&mut app, hwnd, 0x0D, false);
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    for ch in "8080".chars() {
        app.on_char(hwnd, ch);
    }
    key(&mut app, hwnd, 0x0D, false);
    let probe = app.input_probe.as_ref().unwrap();
    assert_eq!(probe.commands, ["kill :8080"]);
    assert_eq!(probe.tasks, 0);
    let ui = app.ui.as_ref().unwrap();
    assert_eq!(ui.active_tab, ActiveTab::Hunter);
    assert_eq!(ui.hunter_port_input, ":8080");
    assert_eq!(app.state.latest.as_ref().unwrap().ports.len(), 2);
    Ok(())
}

#[test]
fn working_directory_copy_never_substitutes_an_executable_or_a_reused_pid()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    app.input_probe.as_mut().unwrap().clipboard_writable = true;
    app.state.select_process(1001);
    let ui = app.ui.as_mut().unwrap();
    ui.set_active_tab(ActiveTab::Processes);
    ui.drawer_open = true;
    ui.selected_detail = Some(synthetic_detail(1001));
    let key = velt_core::ProcessKey::new(1001, 100);
    let path = r"D:\Projects\示例 项目\client\node-app";
    ui.selected_working_directory = Some((key, velt_core::WorkingDirectory::Path(path.into())));
    let copy = UiAction::CopyWorkingDirectory(1001, 100);
    actions::dispatch(&mut app, window.0, &copy);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some(path)
    );
    app.input_probe.as_mut().unwrap().clipboard = None;
    actions::dispatch(
        &mut app,
        window.0,
        &UiAction::CopyWorkingDirectory(1001, 99),
    );
    app.state.select_process(1002);
    actions::dispatch(&mut app, window.0, &copy);
    app.state.select_process(1001);
    app.ui.as_mut().unwrap().selected_working_directory =
        Some((key, velt_core::WorkingDirectory::AccessDenied));
    actions::dispatch(&mut app, window.0, &copy);
    assert!(app.input_probe.as_ref().unwrap().clipboard.is_none());
    Ok(())
}

#[test]
fn inspector_copies_only_the_displayed_executable_for_the_visible_instance()
-> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.input_probe.as_mut().unwrap().clipboard_writable = true;
    app.state.mode = ViewMode::Pro;
    app.state.select_process(1001);
    let ui = app.ui.as_mut().unwrap();
    ui.set_active_tab(ActiveTab::Processes);
    ui.drawer_open = true;
    let mut detail = synthetic_detail(1001);
    let path = r"C:\Program Files\Example\node.exe";
    detail.exe_path = path.into();
    detail.command_line = format!(r#""{path}" script.js --profile demo"#);
    ui.selected_detail = Some(detail);
    let action = UiAction::CopyInspectorPath(1001, 100);
    actions::dispatch(&mut app, hwnd, &action);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some(path)
    );

    app.input_probe.as_mut().unwrap().clipboard = None;
    actions::dispatch(&mut app, hwnd, &UiAction::CopyInspectorPath(1001, 99));
    assert!(app.input_probe.as_ref().unwrap().clipboard.is_none());
    app.state.select_process(1002);
    actions::dispatch(&mut app, hwnd, &action);
    assert!(app.input_probe.as_ref().unwrap().clipboard.is_none());
    app.state.select_process(1001);
    let ui = app.ui.as_mut().unwrap();
    ui.selected_detail.as_mut().unwrap().exe_path.clear();
    actions::dispatch(&mut app, hwnd, &action);
    assert!(app.input_probe.as_ref().unwrap().clipboard.is_none());
    Ok(())
}

#[test]
fn isolated_input_overlay_navigation_and_message_copy_are_scoped() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    app.ui.as_mut().unwrap().open_close_modal();
    key(&mut app, hwnd, 0x0D, false);
    assert!(!app.ui.as_ref().unwrap().close_modal_remember);
    key(&mut app, hwnd, 0x28, false);
    key(&mut app, hwnd, 0x20, false);
    assert!(app.ui.as_ref().unwrap().close_modal_remember);
    key(&mut app, hwnd, 0x1b, false);
    let msg = "测试：一段原本无法在单行内显示的操作说明。".repeat(12);
    app.ui.as_mut().unwrap().show_toast(msg.clone());
    key(&mut app, hwnd, 0x77, false);
    assert_eq!(
        app.ui.as_ref().unwrap().visible_message(),
        Some(msg.as_str())
    );
    app.ui.as_mut().unwrap().paint(hwnd, &app.state);
    key(&mut app, hwnd, 0x22, false);
    app.input_probe.as_mut().unwrap().clipboard_writable = true;
    key(&mut app, hwnd, b'C' as u16, true);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some(msg.as_str())
    );
    key(&mut app, hwnd, 0x1B, false);
    assert!(app.ui.as_ref().unwrap().visible_message().is_none());
    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
    Ok(())
}

#[test]
fn isolated_input_copies_the_active_error_details_above_onboarding() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    let ui = app.ui.as_mut().unwrap();
    ui.open_onboarding();
    ui.show_error_details("Task Manager change denied", "Registry write: Win32 5");
    ui.show_error_details("Task Manager change denied", "Helper wait: Win32 6");
    ui.paint(hwnd, &app.state);
    fn coordinates(ui: &VeltUi, action: &UiAction) -> (f32, f32) {
        for y in (8..720).step_by(8) {
            for x in (8..1000).step_by(8) {
                if ui.hit_test(x as f32, y as f32) == *action {
                    return (x as f32, y as f32);
                }
            }
        }
        panic!("Missing input target {action:?}");
    }
    let (x, y) = coordinates(ui, &UiAction::ToggleMessageDetails);
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, x, y);
    let expected = "Task Manager change denied\n\nRegistry write: Win32 5";
    let ui = app.ui.as_mut().unwrap();
    assert_eq!(ui.visible_message(), Some(expected));
    ui.paint(hwnd, &app.state);
    let (x, y) = coordinates(ui, &UiAction::CopyMessageDetails);
    app.input_probe.as_mut().unwrap().clipboard_writable = true;
    app.on_mouse_down(hwnd, x, y);
    app.on_mouse_up(hwnd, x, y);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some(expected)
    );
    app.input_probe.as_mut().unwrap().clipboard = None;
    key(&mut app, hwnd, 9, false);
    key(&mut app, hwnd, 13, false);
    assert_eq!(
        app.input_probe.as_ref().unwrap().clipboard.as_deref(),
        Some(expected)
    );
    key(&mut app, hwnd, 27, false);
    let ui = app.ui.as_mut().unwrap();
    assert!(ui.onboarding_open);
    assert!(ui.visible_message().is_none());
    ui.dismiss_error_toast();
    key(&mut app, hwnd, 0x77, false);
    assert!(
        app.ui
            .as_ref()
            .unwrap()
            .visible_message()
            .unwrap()
            .contains("Helper wait: Win32 6")
    );
    Ok(())
}

#[test]
fn palette_templates_stay_editable_and_reopening_resets_the_query() -> windows::core::Result<()> {
    let (mut app, window) = input_window()?;
    let hwnd = window.0;
    key(&mut app, hwnd, b'K' as u16, true);
    for text in [
        "lock ",
        "svc restart ",
        "svc STOP ",
        "eco ",
        "trim ",
        "kill :",
        "kill :70000",
    ] {
        app.ui.as_mut().unwrap().palette_input = text.into();
        key(&mut app, hwnd, 0x0D, false);
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.palette_open);
        assert_eq!(ui.palette_input, text);
    }
    key(&mut app, hwnd, 0x1b, false);
    assert!(!app.ui.as_ref().unwrap().palette_open);
    key(&mut app, hwnd, b'K' as u16, true);
    assert!(app.ui.as_ref().unwrap().palette_input.is_empty());
    key(&mut app, hwnd, 0x28, false);
    key(&mut app, hwnd, 0x09, false);
    assert_eq!(app.ui.as_ref().unwrap().palette_input, "lock ");
    assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
    Ok(())
}
