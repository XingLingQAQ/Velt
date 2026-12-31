//! Accessibility tree and focus unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
use windows_core::{BSTR, Interface};

struct TestWindow(HWND);
impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: hidden, test-owned HWND created on this same thread.
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
fn layout() -> Layout {
    Layout {
        origin: POINT { x: 8, y: 12 },
        w: 1280.,
        h: 800.,
        sx: 1.5,
        sy: 1.5,
    }
}
fn head(feed: &Arc<Feed>) -> IRawElementProviderFragmentRoot {
    Root(Link {
        feed: Arc::downgrade(feed),
        id: "window".into(),
    })
    .into()
}
fn read_string(p: &IRawElementProviderSimple, id: UIA_PROPERTY_ID) -> Result<String> {
    // SAFETY: p is a live in-process COM provider created by this test.
    let s = unsafe { p.GetPropertyValue(id)? };
    Ok(BSTR::try_from(&s)?.to_string())
}

#[test]
fn memory_controls_report_preset_targets_and_independent_schedules() -> Result<()> {
    let state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.resize(1280, 800, 96);
    ui.set_active_tab(ActiveTab::MemoryCleaner);
    ui.mem_targets = velt_core::MemoryCleanTargets::deep();
    ui.auto_clean_mem_threshold = Some(85);
    for (i, action) in [
        A::ApplyMemPreset(0),
        A::ApplyMemPreset(1),
        A::ApplyMemPreset(2),
        A::ToggleMemTarget(2),
        A::ToggleMemTarget(5),
        A::CleanMemoryCustom,
        A::SetAutoCleanThreshold(None),
        A::SetAutoCleanThreshold(Some(85)),
        A::SetAutoCleanInterval(None),
        A::SetAutoCleanInterval(Some(30)),
    ]
    .into_iter()
    .enumerate()
    {
        ui.push_hit(Rect::new(96., 80. + i as f32 * 32., 200., 28.), action);
    }
    let tree = ui.accessible_tree(&state, layout(), true);
    for id in [
        "memory.preset.1",
        "memory.threshold.85",
        "memory.interval.0",
    ] {
        assert_eq!(tree.node(id).unwrap().selected, Some(true));
    }
    for id in [
        "memory.preset.0",
        "memory.preset.2",
        "memory.threshold.0",
        "memory.interval.30",
    ] {
        assert_eq!(tree.node(id).unwrap().selected, Some(false));
    }
    assert_eq!(tree.node("memory.target.2").unwrap().checked, Some(true));
    assert_eq!(tree.node("memory.target.5").unwrap().checked, Some(true));
    assert!(tree.node("memory.target.1").is_none());
    assert!(!tree.node("memory.clean").unwrap().keyboard_stop);
    ui.mem_targets = velt_core::MemoryCleanTargets::PRESETS[2];
    let next = ui.accessible_tree(&state, layout(), true);
    assert_eq!(next.node("memory.target.2").unwrap().checked, Some(false));
    assert_eq!(next.node("memory.target.5").unwrap().checked, Some(false));
    assert_eq!(next.new_selection(&tree).unwrap().id, "memory.preset.2");
    Ok(())
}

#[test]
fn isolated_accessibility_tabs_announce_changes_not_frame_refreshes() -> Result<()> {
    let mut state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.resize(1280, 800, 96);
    ui.set_active_tab(ActiveTab::Processes);
    let r = |i: usize| Rect::new(96., 80. + i as f32 * 32., 200., 28.);
    for (i, a) in [
        A::SetFilter(super::super::ProcessFilter::All),
        A::SetFilter(super::super::ProcessFilter::Background),
        A::ToggleCategory(velt_core::ProcessCategory::Background),
        A::TogglePause,
        A::EndSelected,
    ]
    .into_iter()
    .enumerate()
    {
        ui.push_hit(r(i), a);
    }
    let first = ui.accessible_tree(&state, layout(), true);
    assert!(!first.node("process.end").unwrap().enabled);
    assert_eq!(first.node("sampling.pause").unwrap().checked, Some(false));
    assert!(first.new_selection(&first).is_none());
    state.filter = super::super::ProcessFilter::Background;
    state.paused = true;
    state.collapsed_categories[1] = true;
    let next = ui.accessible_tree(&state, layout(), true);
    assert_eq!(next.new_selection(&first).unwrap().id, "filter.Background");
    assert!(
        ui.accessible_tree(&state, layout(), true)
            .new_selection(&next)
            .is_none()
    );
    assert_eq!(next.node("sampling.pause").unwrap().checked, Some(true));
    assert_eq!(next.node("category.1").unwrap().expanded, Some(false));
    let feed = Arc::new(Feed {
        hwnd: 0,
        data: RwLock::new(Arc::new(next)),
    });
    let root = head(&feed);
    let pos = layout().rect(r(1));
    // SAFETY: root is a live in-process COM provider backed by feed.
    let item: IRawElementProviderSimple =
        unsafe { root.ElementProviderFromPoint(pos.left + 1., pos.top + 1.)? }.cast()?;
    assert_eq!(read_string(&item, UIA_NamePropertyId)?, "后台");
    // SAFETY: item is a live in-process COM provider queried from root.
    let is_selected = unsafe { item.GetPropertyValue(UIA_SelectionItemIsSelectedPropertyId)? };
    assert!(bool::try_from(&is_selected)?);
    // SAFETY: item is a live in-process COM provider queried from root.
    let is_focusable = unsafe { item.GetPropertyValue(UIA_IsKeyboardFocusablePropertyId)? };
    assert!(!bool::try_from(&is_focusable)?);
    Ok(())
}

#[test]
fn isolated_accessibility_painted_settings_and_hunter_are_modal_scoped() -> Result<()> {
    // SAFETY: Creates a hidden popup STATIC window owned by TestWindow on this thread.
    let win = TestWindow(unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt isolated panels"),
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
    });
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(super::super::RenderPreference::Software);
    ui.resize(1280, 800, 96);
    let state = AppState::new();
    ui.set_active_tab(ActiveTab::Settings);
    ui.paint(win.0, &state);
    let settings = ui.accessible_tree(&state, layout(), true);
    assert_eq!(
        settings.node("settings.section.0").unwrap().selected,
        Some(true)
    );
    assert_eq!(
        settings.node("settings.section.5").unwrap().name,
        "系统与配置"
    );
    assert!(settings.node("settings.permission.status").is_none());
    ui.set_settings_category(5);
    ui.paint(win.0, &state);
    assert_eq!(ui.permission_key(13), None);
    assert_eq!(ui.permission_key(9), Some(A::None));
    let normal = ui.accessible_tree(&state, layout(), true);
    let status = normal.node("settings.permission.status").unwrap();
    assert_eq!(status.name, "运行权限：普通用户");
    assert!(!status.focusable());
    let restart = normal.node("settings.permission.restart").unwrap();
    assert_eq!(restart.name, "以管理员身份重启 Velt");
    assert_eq!(restart.kind, UIA_ButtonControlTypeId);
    assert!(restart.focusable());
    assert_eq!(normal.focus().unwrap().id, restart.id);

    ui.palette_open = true;
    ui.palette_input = "elevate".into();
    ui.paint(win.0, &state);
    let modal = ui.accessible_tree(&state, layout(), true);
    assert!(modal.node("settings.permission.status").is_none());
    assert!(modal.node("settings.permission.restart").is_none());
    assert!(modal.node("settings.permission.default.admin").is_none());
    assert_eq!(ui.permission_key(13), None);
    let has_elevate = |ui: &VeltUi| {
        ui.palette_suggestions(&state)
            .iter()
            .any(|row| row.2 == "elevate")
    };
    assert!(has_elevate(&ui));
    ui.is_elevated = true;
    assert!(!has_elevate(&ui));
    ui.palette_open = false;
    ui.palette_input.clear();
    ui.paint(win.0, &state);
    let admin = ui.accessible_tree(&state, layout(), true);
    assert_eq!(
        admin.node("settings.permission.status").unwrap().name,
        "运行权限：管理员"
    );
    assert!(admin.node("settings.permission.restart").is_none());
    assert_eq!(
        admin
            .node("settings.permission.default.user")
            .unwrap()
            .selected,
        Some(true)
    );
    assert_eq!(ui.permission_key(9), Some(A::None));
    assert_eq!(ui.permission_key(39), Some(A::None));
    let focused = ui.accessible_tree(&state, layout(), true);
    assert_eq!(
        focused.focus().unwrap().id,
        "settings.permission.default.admin"
    );
    assert!(!ui.default_run_as_admin);
    assert_eq!(ui.permission_key(13), Some(A::SetDefaultRunAsAdmin(true)));
    ui.default_run_as_admin = true;
    ui.default_permission_pending = true;
    ui.paint(win.0, &state);
    let changed = ui.accessible_tree(&state, layout(), true);
    let selected = changed.node("settings.permission.default.admin").unwrap();
    assert_eq!(selected.selected, Some(true));
    assert!(selected.name.contains("未保存"));
    ui.is_elevated = false;
    ui.set_active_tab(ActiveTab::Hunter);
    ui.hunter_mode = super::super::HunterMode::Port;
    ui.hunter_port_input = "3210".into();
    ui.set_focused_input(FocusedInput::HunterPort);
    ui.paint(win.0, &state);
    let ports = ui.accessible_tree(&state, layout(), true);
    assert_eq!(ports.focus().unwrap().id, "hunter.port");
    assert_eq!(
        ports.node("hunter.port").unwrap().value.as_deref(),
        Some("3210")
    );
    assert!(ports.node("settings.section.0").is_none());
    ui.open_restart_explorer_confirm();
    ui.paint(win.0, &state);
    let modal = ui.accessible_tree(&state, layout(), true);
    assert!(modal.dialog);
    assert!(modal.node("hunter.port").is_none());
    Ok(())
}

#[test]
fn isolated_accessibility_hidden_window_routes_and_modal_focus() -> Result<()> {
    // SAFETY: no visible window, focus switch, desktop discovery or system action.
    let win = TestWindow(unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt isolated accessibility"),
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
    });
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(super::super::RenderPreference::Software);
    ui.resize(1280, 800, 96);
    let mut state = AppState::new();
    state.search_query = "演示搜索".into();
    ui.set_focused_input(FocusedInput::Search);
    ui.paint(win.0, &state);
    assert!(ui.ax_feed.is_none());
    assert!(
        ui.uia_object(win.0, WPARAM(0), LPARAM(-4), &state)
            .is_none()
    );
    assert!(
        ui.uia_object(win.0, WPARAM(0), LPARAM(UiaRootObjectId as isize), &state)
            .is_some()
    );
    let feed = ui.ax_feed.clone().unwrap();
    let root = head(&feed);
    // Hidden windows have no physical keyboard focus. Exercise the equivalent
    // foreground snapshot without moving keyboard focus on the user's PC.
    *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
    // SAFETY: root is a live in-process COM provider backed by feed.
    let focus = unsafe { root.GetFocus()? };
    let search: IRawElementProviderSimple = focus.cast()?;
    assert_eq!(read_string(&search, UIA_NamePropertyId)?, "搜索进程");
    assert_eq!(read_string(&search, UIA_ValueValuePropertyId)?, "演示搜索");
    // SAFETY: search is a live in-process COM provider cast from focus.
    let has_focus = unsafe { search.GetPropertyValue(UIA_HasKeyboardFocusPropertyId)? };
    assert!(bool::try_from(&has_focus)?);
    // SAFETY: focus is a live in-process COM provider.
    let r = unsafe { focus.BoundingRectangle()? };
    assert!(r.width > 0. && r.height > 0.);
    // SAFETY: root is a live in-process COM provider backed by feed.
    let under: IRawElementProviderSimple =
        unsafe { root.ElementProviderFromPoint(r.left + 1., r.top + 1.)? }.cast()?;
    assert_eq!(read_string(&under, UIA_AutomationIdPropertyId)?, "search");
    // SAFETY: focus is a live in-process COM provider returning a newly allocated SAFEARRAY.
    let id = unsafe { focus.GetRuntimeId()? };
    assert!(!id.is_null());
    // SAFETY: id is a non-null SAFEARRAY allocated by GetRuntimeId above.
    unsafe { SafeArrayDestroy(id)? };
    ui.open_delete_service_confirm("仅测试".into());
    ui.paint(win.0, &state);
    *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
    // SAFETY: search is a valid COM pointer whose backing node was removed from the tree.
    let stale_name = unsafe { search.GetPropertyValue(UIA_NamePropertyId) };
    assert_eq!(
        stale_name.err().unwrap().code().0 as u32,
        UIA_E_ELEMENTNOTAVAILABLE
    );
    // SAFETY: root is a live in-process COM provider backed by feed.
    let cancel = unsafe { root.GetFocus()? };
    assert_eq!(read_string(&cancel.cast()?, UIA_NamePropertyId)?, "取消");
    // SAFETY: cancel is a live in-process COM provider in the current dialog tree.
    let sibling = unsafe { cancel.Navigate(NavigateDirection_NextSibling)? };
    assert_eq!(
        read_string(&sibling.cast()?, UIA_NamePropertyId)?,
        "确认删除"
    );
    assert_eq!(feed.data.read().unwrap().nodes.len(), 2);
    // SAFETY: cancel is a live in-process COM provider; read-only SetFocus returns an error.
    let set_focus = unsafe { cancel.SetFocus() };
    assert!(set_focus.is_err());
    ui.overlay_key(9, false);
    *feed.data.write().unwrap() = Arc::new(ui.accessible_tree(&state, layout(), true));
    // SAFETY: root is a live in-process COM provider backed by feed.
    let selected = unsafe { root.GetFocus()? };
    assert_eq!(
        read_string(&selected.cast()?, UIA_NamePropertyId)?,
        "确认删除"
    );
    ui.cancel_delete_confirm();
    assert_eq!(ui.focused_input, FocusedInput::Search);
    ui.open_restart_explorer_confirm();
    ui.paint(win.0, &state);
    for _ in 0..2 {
        let tree = ui.accessible_tree(&state, layout(), true);
        assert_eq!(tree.nodes.len(), 2);
        assert_eq!(tree.nodes.iter().filter(|n| n.focused).count(), 1);
        ui.overlay_key(9, false);
    }
    ui.restart_explorer_modal_open = false;
    ui.col_picker_open = true;
    ui.paint(win.0, &state);
    for i in 0..ui.stop_count(Layer::Picker) {
        assert_eq!(ui.focused_stop(Layer::Picker), i);
        assert!(ui.focused_hit(Layer::Picker).is_some());
        let tree = ui.accessible_tree(&state, layout(), true);
        assert_eq!(tree.nodes.len(), ui.stop_count(Layer::Picker));
        assert_eq!(tree.nodes.iter().filter(|n| n.focused).count(), 1);
        ui.overlay_key(9, false);
    }
    ui.col_picker_open = false;
    ui.context_menu.open = true;
    ui.menu_progress = 1.;
    ui.context_menu.items = vec![
        super::super::ContextMenuItem::action("不可用", "", false, false, false, A::None),
        super::super::ContextMenuItem::submenu(
            "选项",
            true,
            false,
            vec![super::super::ContextMenuItem::action(
                "子项",
                "",
                true,
                false,
                false,
                A::OpenPalette,
            )],
        ),
    ];
    ui.overlay_key(0x28, false);
    ui.overlay_key(0x27, false);
    ui.paint(win.0, &state);
    let tree = ui.accessible_tree(&state, layout(), true);
    assert_eq!(tree.focus().unwrap().name, "子项");
    assert_eq!(tree.nodes[1].expanded, Some(true));
    assert!(!tree.nodes[0].enabled);
    assert!(tree.nodes.iter().all(|n| n.id.starts_with("menu.")));
    drop(feed);
    drop(ui);
    // SAFETY: root is a valid COM pointer whose weak feed has expired and returns an error.
    let expired = unsafe { root.GetFocus() };
    assert!(expired.is_err());
    Ok(())
}

#[test]
fn isolated_accessibility_virtual_rows_follow_pid_and_creation_time() -> Result<()> {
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
        exe_path: Arc::from(r"C:\Runtime\node.exe"),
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

    let mut state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Processes);
    state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 1_000,
        summary: Default::default(),
        processes: vec![make_proc(1011, 20.), make_proc(1012, 10.)],
        ports: vec![],
    }));
    state.select_process(1011);
    ui.prepare_process_items(&state);
    ui.push_hit(
        Rect::new(90., 100., 650., 34.),
        A::SelectProcess(1011, 10110),
    );
    let cwd = r"D:\Projects\示例";
    ui.selected_working_directory = Some((
        velt_core::ProcessKey::new(1011, 10110),
        velt_core::WorkingDirectory::Path(cwd.into()),
    ));
    ui.push_hit(
        Rect::new(800., 120., 24., 24.),
        A::CopyWorkingDirectory(1011, 10110),
    );
    ui.push_hit(
        Rect::new(800., 158., 24., 24.),
        A::CopyInspectorPath(1011, 10110),
    );
    let tree = ui.accessible_tree(&state, layout(), true);
    assert_eq!(
        tree.node("inspector.copy_working_directory")
            .unwrap()
            .value
            .as_deref(),
        Some(cwd)
    );
    assert_eq!(
        tree.node("inspector.copy_executable")
            .unwrap()
            .value
            .as_deref(),
        Some(r"C:\Runtime\node.exe")
    );
    let selected = tree.focus().unwrap();
    assert_eq!(selected.id, "process.1011.10110");
    assert_eq!(selected.selected, Some(true));
    assert!(selected.name.contains("proc-1011.exe"));
    let feed = Arc::new(Feed {
        hwnd: 0,
        data: RwLock::new(Arc::new(tree)),
    });
    // SAFETY: head(&feed) is a live in-process COM provider backed by feed.
    let p = unsafe { head(&feed).GetFocus()? };
    ui.hit_regions.clear();
    let mut replacement = make_proc(1011, 17.);
    replacement.create_time = 10119;
    state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
        timestamp_ms: 2_000,
        summary: Default::default(),
        processes: vec![replacement],
        ports: vec![],
    }));
    ui.prepare_process_items(&state);
    ui.push_hit(
        Rect::new(90., 128., 650., 34.),
        A::SelectProcess(1011, 10119),
    );
    ui.push_hit(
        Rect::new(800., 120., 24., 24.),
        A::CopyWorkingDirectory(1011, 10110),
    );
    let next = ui.accessible_tree(&state, layout(), true);
    assert!(next.node("inspector.copy_working_directory").is_none());
    *feed.data.write().unwrap() = Arc::new(next);
    // SAFETY: p is a valid COM pointer whose old process creation_time is no longer present.
    let stale_rect = unsafe { p.BoundingRectangle() };
    assert!(stale_rect.is_err());
    assert!(
        feed.data
            .read()
            .unwrap()
            .node("process.1011.10119")
            .is_some()
    );
    Ok(())
}
