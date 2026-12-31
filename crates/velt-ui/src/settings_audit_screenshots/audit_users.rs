//! Fixed session/process data for offscreen user-page checks.

use super::*;
use crate::themes::{Theme, ThemeId, ThemeMode};
use crate::{UiAction, UserFlatEntry};
#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
use std::time::{Duration, Instant};
use velt_core::{
    ProcessCategory, ProcessGroup, ProcessSample, SemanticTag, SessionState, UserSession,
};

pub(super) fn fixture() -> (AppState, Vec<UserSession>) {
    let mut state = build_realistic_state();
    let mut snap = state.latest.as_deref().unwrap().clone();
    snap.timestamp_ms += 1_000;
    snap.processes = (0..20)
        .map(|i| {
            let name = match i {
                0..=3 => "chrome.exe".to_owned(),
                4 => "Code.exe".into(),
                5 => "DesktopWindowManager.exe".into(),
                6 => "explorer.exe".into(),
                7 => "PhoneExperienceHost.exe".into(),
                n => format!("WorkerService{n:02}.exe"),
            };
            let memory = (140 - i as u64 * 6) << 20;
            ProcessSample {
                pid: 6000 + i,
                ppid: 1000,
                name,
                group: ProcessGroup::App,
                cpu_percent: if i < 5 { 3.2 } else { 0.0 },
                private_working_set: memory,
                working_set_size: memory,
                disk_bytes_per_sec: if i < 5 {
                    123_500 + u64::from(i) * 10_000
                } else {
                    0
                },
                net_bps: if i < 4 { 645_000 } else { 0 },
                threads: 16,
                handles: 180,
                priority_base: 8,
                is_suspended: false,
                session_id: if i == 19 { 2 } else { 1 },
                commit_bytes: memory + (32 << 20),
                kernel_percent: 0.0,
                user_percent: 0.0,
                read_total_bytes: 0,
                write_total_bytes: 0,
                create_time: 133_800_000_000_000_000 + i64::from(i),
                exe_path: Arc::from(""),
                file_description: Arc::from(""),
                window_title: String::new(),
                subprocess_role: None,
                semantic_tag: SemanticTag::None,
                user: Arc::from("xingling"),
                arch: "x64".into(),
                integrity: "Medium".into(),
                is_efficiency_mode: false,
                is_hung: false,
                has_visible_window: i < 5,
                category: ProcessCategory::App,
                gpu_percent: if i < 4 { 1.4 } else { 0.0 },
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
        })
        .collect();
    state.apply_snapshot(Arc::new(snap));
    let sessions = vec![
        UserSession {
            session_id: 1,
            username: "xingling.workstation-administrator".into(),
            domain: "WORKSTATION".into(),
            session_name: "Console".into(),
            state: SessionState::Active,
            logon_time: 133_800_000_000_000_000,
        },
        UserSession {
            session_id: 2,
            username: "build-runner".into(),
            domain: "WORKSTATION".into(),
            session_name: "RDP-Tcp#2".into(),
            state: SessionState::Disconnected,
            logon_time: 133_800_400_000_000_000,
        },
    ];
    (state, sessions)
}

#[test]
#[ignore = "produces native memory-page review images"]
fn render_memory_gutter_audit() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use velt_core::i18n::{Language, ResolvedLang, set_current_lang};

    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/memory_gutter_audit");
    std::fs::create_dir_all(&out)?;
    // SAFETY: Both the factory and the render targets live on this COM thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state = build_realistic_state();
    for (lang, resolved, mode, w, h, scene) in [
        (
            Language::EnUs,
            ResolvedLang::EnUs,
            ThemeMode::Light,
            720,
            480,
            "compact-en110",
        ),
        (
            Language::ZhCn,
            ResolvedLang::ZhCn,
            ThemeMode::Dark,
            1440,
            860,
            "wide-zh110",
        ),
    ] {
        set_current_lang(resolved);
        for &id in ThemeId::ALL {
            let mut ui = VeltUi::new(96)?;
            ui.theme = Theme::for_theme(id, mode, ui.accent_color, None);
            ui.set_language(lang, resolved);
            ui.set_font_scale_pct(110);
            ui.set_motion_enabled(false);
            ui.set_active_tab(ActiveTab::MemoryCleaner);
            ui.memory_overview = velt_core::MemoryOverview {
                phys_total_bytes: 32 << 30,
                phys_used_bytes: 24 << 30,
                phys_avail_bytes: 8 << 30,
                kernel_paged_bytes: 1 << 30,
                kernel_nonpaged_bytes: 2 << 30,
                system_cache_bytes: 12 << 30, // Deliberately wider than available memory.
                ..Default::default()
            };
            let save = |ui: &mut VeltUi, step| {
                render_frame_to_png_sized(
                    &wic,
                    ui,
                    &state,
                    w,
                    h,
                    &out.join(format!("{}-{scene}-{step}.png", id.id())),
                )
            };
            save(&mut ui, "overview")?;
            let thumb = ui.list_scroll.thumb;
            if thumb.h == 0.0 {
                assert_eq!(ui.list_scroll.max_scroll(), 0.0);
                continue;
            }
            assert_eq!(thumb.w, 12.0);
            let x = thumb.x + 6.0;
            let y = thumb.y + thumb.h * 0.5;
            assert_eq!(ui.hit_test(x, y), UiAction::None);
            assert!(ui.update_hover(x, y));
            ui.set_motion_enabled(true);
            let now = Instant::now();
            ui.last_tick = Some(now);
            save(&mut ui, "hover-start")?;
            let leg = ui.memory_scroll_width.expect("hover animation");
            assert_eq!(leg.value(now), 3.0);
            let mid = leg.value(now + Duration::from_millis(60));
            assert!(mid > 3.0 && mid < 8.0);
            let end = now + Duration::from_millis(120);
            assert!(!leg.is_running(end));
            assert!(ui.tick_animations_at(&state, end).1, "endpoint repaint");
            ui.last_tick = Some(end);
            save(&mut ui, "hover-end")?;
            assert_eq!(ui.memory_scroll_width.unwrap().value(end), 8.0);
            assert!(ui.start_scrollbar_drag(x, y));
            assert!(ui.drag_scrollbar(h as f32 + thumb.h));
            ui.stop_scrollbar_drag();
            ui.pointer_left();
            ui.set_motion_enabled(false);
            save(&mut ui, "bottom")?;
            assert_eq!(ui.list_scroll.offset, ui.list_scroll.max_scroll());
            assert!(ui.hit_regions.iter().any(|h| {
                h.action == UiAction::SetAutoCleanInterval(Some(60))
                    && h.rect.x + h.rect.w <= thumb.x
                    && ui.hit_test(h.rect.x + h.rect.w * 0.5, h.rect.y + h.rect.h * 0.5) == h.action
            }));
        }
    }
    Ok(())
}

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
#[test]
#[ignore = "Manual offscreen Direct2D+WIC startup, file lock, service and cleanup checks"]
fn render_utility_pages_audit() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{HunterLockRow, HunterMode};
    use std::sync::atomic::{AtomicBool, Ordering};
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};
    use velt_core::{ServiceInfo, ServiceStartType, ServiceStatus, StartupItem, StartupSource};

    struct LanguageGuard(ResolvedLang);
    impl Drop for LanguageGuard {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _lang = LanguageGuard(current_lang());
    set_current_lang(ResolvedLang::EnUs);
    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/users_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: The WIC factory and render targets are used on this COM thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state = build_realistic_state();
    for &id in ThemeId::ALL {
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        if !ui.uses_left_nav() {
            continue;
        }
        ui.set_language(Language::EnUs, ResolvedLang::EnUs);
        ui.set_motion_enabled(false);
        ui.set_font_scale_pct(110);
        let save = |ui: &mut VeltUi, scene| {
            render_frame_to_png_sized(
                &wic,
                ui,
                &state,
                720,
                560,
                &out.join(format!("{}-{scene}.png", id.id())),
            )
        };
        let action_exists =
            |ui: &VeltUi, action: UiAction| ui.hit_regions.iter().any(|h| h.action == action);
        ui.set_active_tab(ActiveTab::Startup);
        save(&mut ui, "startup-empty")?;
        let startup = |i| StartupItem {
            id: format!("Startup{i}"),
            name: format!("Workspace Companion {i}"),
            command: r"C:\Apps\Companion.exe".into(),
            source: StartupSource::RegistryCurrentUser,
            enabled: i % 2 == 0,
        };
        ui.set_startups((0..2).map(startup).collect());
        save(&mut ui, "startup-two")?;
        assert!(ui.list_scroll.viewport.h <= 136.0);
        ui.set_startups((0..20).map(startup).collect());
        ui.list_scroll.offset = f32::MAX;
        save(&mut ui, "startup-scrolled")?;
        assert!(ui.list_scroll.offset > 0.0);
        assert!(
            ui.hit_regions
                .iter()
                .filter(|h| matches!(h.action, UiAction::ToggleStartup(_)))
                .all(|h| h.rect.y >= ui.list_scroll.viewport.y + 40.0)
        );

        ui.set_active_tab(ActiveTab::Services);
        let service = |name: &str, display: &str, status, start_type| ServiceInfo {
            name: name.into(),
            display_name: display.into(),
            pid: None,
            status,
            start_type,
            description: "Background application support".into(),
        };
        ui.set_services(vec![
            service(
                "sync",
                "Workspace Sync Service",
                ServiceStatus::Stopped,
                ServiceStartType::Auto,
            ),
            service(
                "manual",
                "Manual Service",
                ServiceStatus::Stopped,
                ServiceStartType::Manual,
            ),
            service(
                "active",
                "Active Service",
                ServiceStatus::Running,
                ServiceStartType::Auto,
            ),
        ]);
        let start = UiAction::StartService(Arc::from("sync"));
        save(&mut ui, "services-stopped")?;
        assert_eq!(ui.list_scroll.viewport.h, 184.0);
        let area = ui
            .hit_regions
            .iter()
            .find(|h| h.action == start)
            .expect("Start button")
            .rect;
        assert_eq!(
            ui.hit_test(area.x + area.w * 0.5, area.y + area.h * 0.5),
            start
        );
        assert!(!action_exists(
            &ui,
            UiAction::StartService(Arc::from("manual"))
        ));
        let pending = Arc::new(AtomicBool::new(true));
        ui.track_service_start(Arc::from("sync"), Arc::clone(&pending));
        ui.set_motion_enabled(true);
        let now = Instant::now();
        ui.last_tick = Some(now);
        save(&mut ui, "services-pending")?;
        assert!(ui.service_progress_visible.get());
        assert!(ui.has_pending_animation());
        assert!(
            ui.tick_animations_at(&state, now + Duration::from_millis(400))
                .1
        );
        ui.last_tick = Some(now + Duration::from_millis(400));
        save(&mut ui, "services-progress-mid")?;
        assert!(!action_exists(&ui, start.clone()));
        pending.store(false, Ordering::Release);
        save(&mut ui, "services-retry")?;
        assert!(action_exists(&ui, start));

        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = HunterMode::File;
        save(&mut ui, "hunter-empty")?;
        assert!(action_exists(&ui, UiAction::PickHunterFiles));
        assert!(action_exists(&ui, UiAction::PickHunterFolder));
        assert!(!action_exists(&ui, UiAction::RunHunterFileCheck));
        ui.hunter_file_input = r"C:\Work\Project Notes.txt".into();
        ui.hunter_query_pending = true;
        save(&mut ui, "hunter-pending")?;
        assert!(!action_exists(&ui, UiAction::RunHunterFileCheck));
        ui.hunter_query_pending = false;
        ui.hunter_queried_path = Some(ui.hunter_file_input.clone());
        ui.hunter_lockers.push(HunterLockRow {
            pid: 1200,
            create_time: 5,
            process_name: "Workspace Editor.exe".into(),
            service_name: String::new(),
            app_type: "App",
            is_suspended: false,
            exe_path: String::new(),
            matched_target: ui.hunter_file_input.clone(),
        });
        save(&mut ui, "hunter-result")?;
        assert_eq!(ui.list_scroll.viewport.h, 48.0);
        assert!(action_exists(&ui, UiAction::EndProcessPid(1200, 5)));
        ui.hunter_lockers.clear();
        ui.hunter_error =
            Some("Could not open the requested path. Check its location and try again.".into());
        save(&mut ui, "hunter-error")?;
        assert!(!action_exists(&ui, UiAction::EndProcessPid(1200, 5)));
        assert!(action_exists(&ui, UiAction::RunHunterFileCheck));

        #[cfg(feature = "plus")]
        {
            ui.set_active_tab(ActiveTab::MemoryCleaner);
            ui.memory_overview.phys_total_bytes = 32 << 30;
            ui.memory_overview.phys_used_bytes = 12 << 30;
            ui.memory_overview.phys_avail_bytes = 20 << 30;
            ui.list_scroll.offset = 460.0;
            save(&mut ui, "memory-advanced-closed")?;
            assert!(action_exists(&ui, UiAction::TogglePlusMemoryAdvanced));
            assert!(!action_exists(&ui, UiAction::PlusMemoryListCommand(4)));
            ui.plus.memory_advanced_open = true;
            ui.list_scroll.offset = 584.0;
            save(&mut ui, "memory-advanced-open")?;
            assert!(action_exists(&ui, UiAction::PlusMemoryListCommand(4)));
        }
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_settings_category(0);
        ui.apply_fluent_action(&UiAction::FluentSettingsCat(0));
        save(&mut ui, "settings-appearance")?;
        ui.settings_search = "Color mode".into();
        ui.reset_scroll();
        save(&mut ui, "settings-color-mode")?;
        for action in [
            UiAction::SetThemeDark(false),
            UiAction::SetThemeDark(true),
            UiAction::SetThemeFollowSystem,
        ] {
            let r = ui
                .hit_regions
                .iter()
                .find(|h| h.action == action)
                .expect("color-mode tile")
                .rect;
            assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
        }
    }
    Ok(())
}

#[test]
fn user_tree_discards_outgoing_rows_on_disabled_motion_and_replaced_login()
-> windows_core::Result<()> {
    use std::time::{Duration, Instant};

    let (state, mut sessions) = fixture();
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Users);
    ui.set_sessions(sessions.clone());
    ui.prepare_user_rows(&state);
    let now = Instant::now();
    for replace in [false, true] {
        ui.set_motion_enabled(true);
        let from = now + Duration::from_secs(u64::from(replace));
        assert!(ui.toggle_expand_user_session_at(1, from));
        ui.tick_animations_at(&state, from + Duration::from_millis(250));
        assert!(ui.toggle_expand_user_session_at(1, from + Duration::from_millis(300)));
        ui.prepare_user_rows(&state);
        assert!(ui.users_motion.is_active());
        assert!(ui.users_flat_rows.len() > 2);
        assert!(!ui.expanded_sessions.contains(&1));
        if replace {
            sessions[0].username = "new-login".into();
            sessions[0].logon_time += 10000000;
            ui.set_sessions(sessions.clone());
        } else {
            ui.set_motion_enabled(false);
        }
        ui.prepare_user_rows(&state);
        assert!(!ui.users_motion.is_active());
        assert_eq!(ui.users_flat_rows.len(), 2);
    }
    Ok(())
}

#[test]
#[ignore = "Offscreen Direct2D+WIC review of session and process-group disclosure frames"]
fn render_user_disclosure_frames() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/users_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: This thread owns the COM apartment and its offscreen targets.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    for &id in ThemeId::ALL {
        let (mut state, sessions) = fixture();
        // Keep both sessions visible so a screenshot can show the sibling moving.
        let mut snap = state.latest.as_deref().unwrap().clone();
        snap.timestamp_ms += 1_000;
        snap.processes
            .retain(|p| p.pid <= 6005 || p.session_id == 2);
        state.apply_snapshot(Arc::new(snap));
        let mut ui = VeltUi::new(96)?;
        ui.set_motion_enabled(false);
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_active_tab(ActiveTab::Users);
        ui.own_session_id = Some(1);
        ui.set_sessions(sessions);
        ui.set_motion_enabled(true);
        let start = Instant::now();
        let frame = |at: u64, ui: &mut VeltUi, name: &str| {
            ui.tick_animations_at(&state, start + Duration::from_millis(at));
            render_frame_to_png_sized(
                &wic,
                ui,
                &state,
                900,
                650,
                &out.join(format!("{}-tree-{name}.png", id.id())),
            )
        };
        let has_hit = |ui: &VeltUi, action| ui.hit_regions.iter().any(|hit| hit.action == action);
        let position = |ui: &VeltUi, sid| {
            ui.users_flat_rows
                .iter()
                .zip(&ui.users_row_geometry)
                .find_map(|(entry, g)| match entry {
                    UserFlatEntry::Session { idx, .. }
                        if ui.cached_users[*idx].session_id == sid =>
                    {
                        Some(g.top)
                    }
                    _ => None,
                })
                .unwrap()
        };
        frame(0, &mut ui, "collapsed")?;
        let collapsed_y = position(&ui, 2);
        assert!(ui.toggle_expand_user_session_at(1, start));
        frame(12, &mut ui, "opening")?;
        let opening_y = position(&ui, 2);
        let key = ui
            .users_flat_rows
            .iter()
            .find_map(|entry| match entry {
                UserFlatEntry::ProcessGroup { group_key, .. } => Some(group_key.clone()),
                _ => None,
            })
            .unwrap();
        let group = UiAction::ToggleExpandUserGroup(1, key.clone());
        assert!(!has_hit(&ui, group.clone()));
        frame(220, &mut ui, "open")?;
        let open_y = position(&ui, 2);
        assert!(collapsed_y < opening_y && opening_y < open_y);
        assert!(has_hit(&ui, group.clone()));

        assert!(ui.toggle_expand_user_group_at(1, key.clone(), start + Duration::from_millis(230)));
        frame(242, &mut ui, "group-opening")?;
        let group_opening_y = position(&ui, 2);
        let child = UiAction::OpenProInspectorPid(6000);
        assert!(has_hit(&ui, group.clone()));
        assert!(!has_hit(&ui, child.clone()));
        frame(450, &mut ui, "group-open")?;
        let group_open_y = position(&ui, 2);
        assert!(open_y < group_opening_y && group_opening_y < group_open_y);
        assert!(has_hit(&ui, child.clone()));

        assert!(ui.toggle_expand_user_group_at(1, key.clone(), start + Duration::from_millis(460)));
        assert!(!has_hit(&ui, child.clone()));
        frame(472, &mut ui, "group-fade")?;
        assert_eq!(position(&ui, 2), group_open_y);
        assert!(!has_hit(&ui, child.clone()));
        frame(580, &mut ui, "group-closing")?;
        let before_reverse_y = position(&ui, 2);
        assert!(open_y < before_reverse_y && before_reverse_y < group_open_y);
        assert!(has_hit(&ui, group));
        assert!(ui.toggle_expand_user_group_at(1, key, start + Duration::from_millis(580)));
        frame(580, &mut ui, "group-reversed")?;
        assert_eq!(position(&ui, 2), before_reverse_y);
        frame(800, &mut ui, "group-reopened")?;
        assert!(has_hit(&ui, child.clone()));

        assert!(ui.toggle_expand_user_session_at(1, start + Duration::from_millis(810)));
        assert!(!has_hit(&ui, child.clone()));
        frame(822, &mut ui, "session-fade")?;
        assert_eq!(position(&ui, 2), group_open_y);
        frame(940, &mut ui, "session-closing")?;
        assert!(collapsed_y < position(&ui, 2) && position(&ui, 2) < group_open_y);
        frame(1030, &mut ui, "session-closed")?;
        assert_eq!(position(&ui, 2), collapsed_y);
        assert_eq!(ui.users_flat_rows.len(), 2);
        assert!(!has_hit(&ui, child));

        if ui.uses_left_nav() {
            // The footer of an external session has destructive actions. Its
            // buttons must not accept input while it moves or fades.
            let sign_out = UiAction::RequestLogoffSession(2);
            assert!(ui.toggle_expand_user_session_at(2, start + Duration::from_millis(1040)));
            frame(1110, &mut ui, "remote-opening")?;
            assert!(!has_hit(&ui, sign_out.clone()));
            frame(1260, &mut ui, "remote-open")?;
            assert!(has_hit(&ui, sign_out.clone()));
            assert!(ui.toggle_expand_user_session_at(2, start + Duration::from_millis(1270)));
            assert!(!has_hit(&ui, sign_out.clone()));
            frame(1290, &mut ui, "remote-fade")?;
            assert!(!has_hit(&ui, sign_out));
        }
    }
    Ok(())
}

#[test]
#[ignore = "Offscreen Direct2D+WIC check of the scroll range during session collapse"]
fn render_user_disclosure_at_scroll_end() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/users_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: The COM apartment and offscreen targets belong to this thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let (state, sessions) = fixture();
    for &id in ThemeId::ALL {
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_motion_enabled(false);
        ui.set_active_tab(ActiveTab::Users);
        ui.own_session_id = Some(1);
        ui.set_sessions(sessions.clone());
        ui.toggle_expand_user_session(1);

        let frame = |ui: &mut VeltUi, name: &str| {
            render_frame_to_png_sized(
                &wic,
                ui,
                &state,
                720,
                480,
                &out.join(format!("{}-scroll-tree-{name}.png", id.id())),
            )
        };
        frame(&mut ui, "open")?;
        let old_end = ui.list_scroll.max_scroll();
        assert!(old_end > 0.0);
        ui.scroll_to_edge(true, 0);
        ui.list_scroll.offset = ui.list_scroll.target;
        assert_eq!(ui.list_scroll.offset, old_end);

        ui.set_motion_enabled(true);
        let start = Instant::now();
        assert!(ui.toggle_expand_user_session_at(1, start));
        ui.tick_animations_at(&state, start + Duration::from_millis(40));
        frame(&mut ui, "fade")?;
        assert_eq!(ui.list_scroll.offset, old_end);
        ui.tick_animations_at(&state, start + Duration::from_millis(115));
        frame(&mut ui, "closing")?;
        let new_end = ui.list_scroll.max_scroll();
        assert!(new_end > 0.0 && new_end < old_end);
        assert_eq!(ui.list_scroll.offset, new_end);
        assert_eq!(ui.list_scroll.target, new_end);

        ui.tick_animations_at(&state, start + Duration::from_millis(220));
        frame(&mut ui, "closed")?;
        assert_eq!(ui.list_scroll.max_scroll(), 0.0);
        assert_eq!(ui.list_scroll.offset, 0.0);
        assert_eq!(ui.list_scroll.target, 0.0);
        assert_eq!(ui.list_scroll.thumb.w, 0.0);
    }
    Ok(())
}

#[test]
fn user_session_refresh_does_not_undo_manual_collapse() -> windows_core::Result<()> {
    let (state, sessions) = fixture();
    let mut ui = VeltUi::new(96)?;
    ui.own_session_id = Some(1);
    ui.set_active_tab(ActiveTab::Users);
    ui.prepare_user_rows(&state);
    assert!(!ui.users_initial_expansion_done);

    ui.set_sessions(vec![sessions[0].clone()]);
    ui.prepare_user_rows(&state);
    assert_eq!(
        ui.expanded_sessions.iter().copied().collect::<Vec<_>>(),
        [1]
    );
    ui.expanded_sessions.remove(&1);
    ui.users_expanded_rev = ui.users_expanded_rev.wrapping_add(1);

    ui.set_sessions(sessions);
    ui.prepare_user_rows(&state);
    assert!(ui.expanded_sessions.is_empty());
    assert_eq!(ui.users_flat_rows.len(), 2);
    assert!(matches!(
        ui.users_flat_rows[0],
        UserFlatEntry::Session {
            expanded: false,
            ..
        }
    ));
    Ok(())
}

#[test]
fn multiple_logins_show_session_overview_on_entry() -> windows_core::Result<()> {
    let (mut state, sessions) = fixture();
    let mut ui = VeltUi::new(96)?;
    ui.own_session_id = Some(1);
    ui.set_active_tab(ActiveTab::Users);
    ui.set_sessions(sessions.clone());
    state.search_query = "#1".to_owned();
    ui.prepare_user_rows(&state);
    assert!(ui.expanded_sessions.is_empty());
    state.search_query.clear();
    ui.prepare_user_rows(&state);
    assert_eq!(ui.users_flat_rows.len(), 2);
    assert!(ui.users_flat_rows.iter().all(|row| matches!(
        row,
        UserFlatEntry::Session {
            expanded: false,
            ..
        }
    )));
    ui.expanded_sessions.insert(1);
    ui.expanded_user_groups.insert((1, Arc::from("chrome.exe")));
    ui.set_active_tab(ActiveTab::Processes);
    ui.set_active_tab(ActiveTab::Users);
    ui.set_sessions(sessions);
    ui.prepare_user_rows(&state);
    assert!(ui.expanded_sessions.is_empty() && ui.expanded_user_groups.is_empty());
    Ok(())
}

#[test]
fn user_session_rates_distinguish_pending_samples_from_measured_zero() {
    use crate::tabs::users::{UserMetric, UserMetrics, build_users_flat_rows};
    use crate::{ByteUnit, UserProcessActivity};

    let (mut state, sessions) = fixture();
    let mut snap = state.latest.as_deref().unwrap().clone();
    snap.timestamp_ms += 1_000;
    snap.processes
        .retain(|p| matches!(p.pid, 6000 | 6001 | 6019));
    for p in &mut snap.processes {
        p.cpu_percent = 0.0;
        p.disk_bytes_per_sec = 0;
        p.net_bps = 0;
        p.gpu_percent = 0.0;
    }
    snap.summary.cpu_pending = false;
    snap.summary.pid_rates_pending = snap
        .processes
        .iter()
        .filter(|p| p.pid != 6001)
        .map(velt_core::ProcessKey::from)
        .collect();
    state.apply_snapshot(Arc::new(snap));

    let rows = state.aggregate_user_sessions(&sessions);
    assert!(!rows[0].all_rates_pending);
    assert!(rows[1].all_rates_pending);
    let key: Arc<str> = Arc::from("chrome.exe");
    let entries = build_users_flat_rows(&rows, &[1, 2].into(), &[(1, key)].into(), &state);
    assert!(entries.iter().any(|row| matches!(
        row, UserFlatEntry::ProcessGroup { activity, .. } if !activity.rates_pending
    )));
    for (pid, pending) in [(6000, true), (6001, false), (6019, true)] {
        assert!(entries.iter().any(|row| matches!(
            row, UserFlatEntry::Process { pid: current, activity, .. }
                if *current == pid && activity.rates_pending == pending
        )));
    }

    let summary = &state.latest.as_deref().unwrap().summary;
    let mut buf = String::new();
    let metrics = |rates_pending| UserMetrics {
        cpu: 0.0,
        mem: 64 << 20,
        activity: UserProcessActivity {
            rates_pending,
            ..Default::default()
        },
    };
    let mut format = |metric: UserMetric, pending| {
        metric
            .format_row(
                &mut buf,
                metrics(pending),
                Some(summary),
                ByteUnit::DecimalSi,
            )
            .0
            .to_owned()
    };
    for metric in [
        UserMetric::Cpu,
        UserMetric::Disk,
        UserMetric::Net,
        UserMetric::Gpu,
    ] {
        assert_eq!(format(metric, true), "—");
        assert_ne!(format(metric, false), "—");
    }
    assert_eq!(format(UserMetric::Cpu, false), "0.0%");
    assert_ne!(format(UserMetric::Mem, true), "—");
    let mut no_gpu = summary.clone();
    no_gpu.gpu_name.clear();
    assert_eq!(
        UserMetric::Gpu
            .format_row(&mut buf, metrics(false), Some(&no_gpu), ByteUnit::DecimalSi)
            .0,
        "—"
    );
}

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
#[test]
#[ignore = "Manual offscreen Direct2D+WIC performance screenshots"]
fn render_performance_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use crate::PerfMetric;
    use velt_core::i18n::{ResolvedLang, current_lang, set_current_lang};

    struct LanguageGuard(ResolvedLang);
    impl Drop for LanguageGuard {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _lang = LanguageGuard(current_lang());
    set_current_lang(ResolvedLang::EnUs);
    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/users_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: This thread owns the COM apartment until _com is dropped.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let (state, _) = fixture();
    for &id in ThemeId::ALL.iter().filter(|&&id| id.id() != "velt-paper") {
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_font_scale_pct(110);
        ui.set_motion_enabled(false);
        ui.set_active_tab(ActiveTab::Performance);
        let save = |ui: &mut VeltUi, w, h, scene| {
            render_frame_to_png_sized(
                &wic,
                ui,
                &state,
                w,
                h,
                &out.join(format!("{}-perf-{scene}.png", id.id())),
            )
        };
        save(&mut ui, 1440, 900, "cpu-short")?;
        assert_eq!(
            ui.hit_regions
                .iter()
                .filter(|h| h.action == UiAction::SelectMetric(PerfMetric::History))
                .count(),
            1
        );
        ui.active_metric = PerfMetric::Memory;
        save(&mut ui, 1440, 900, "memory-wide")?;
        ui.active_metric = PerfMetric::Network;
        save(&mut ui, 720, 560, "network-narrow")?;
        ui.list_scroll.offset = f32::MAX;
        save(&mut ui, 720, 560, "network-scrolled")?;
        let viewport = ui.list_scroll.viewport;
        let hits: Vec<_> = ui
            .hit_regions
            .iter()
            .filter(|h| matches!(h.action, UiAction::InspectInstance(pid, created)
                if state.latest.as_ref().unwrap().processes.iter().any(|p| p.pid == pid && p.create_time == created && p.net_bps > 0)))
            .collect();
        assert_eq!(
            hits.len(),
            4,
            "{}: only four processes transferred data",
            id.id()
        );
        assert!(
            hits.iter()
                .all(|h| h.rect.y >= viewport.y && h.rect.y + h.rect.h <= viewport.y + viewport.h)
        );
        ui.active_metric = PerfMetric::History;
        ui.list_scroll.offset = 0.0;
        save(&mut ui, 720, 560, "history")?;
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| h.action == UiAction::SelectMetric(PerfMetric::Cpu))
        );
    }
    Ok(())
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC session-page screenshots"]
fn render_user_session_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

    struct LanguageGuard(ResolvedLang);
    impl Drop for LanguageGuard {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _lang = LanguageGuard(current_lang());
    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/users_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: This thread owns the COM apartment until _com is dropped.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    for &id in ThemeId::ALL {
        let (mut state, sessions) = fixture();
        set_current_lang(ResolvedLang::ZhCn);
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.active_tab = ActiveTab::Users;
        ui.own_session_id = Some(1);
        ui.set_motion_enabled(false);
        ui.set_sessions(sessions.clone());
        ui.prepare_user_rows(&state);
        ui.expanded_sessions.insert(1);
        ui.users_expanded_rev = ui.users_expanded_rev.wrapping_add(1);
        ui.prepare_user_rows(&state);
        let key = Arc::clone(
            ui.users_flat_rows
                .iter()
                .find_map(|row| match row {
                    UserFlatEntry::ProcessGroup { group_key, .. } => Some(group_key),
                    _ => None,
                })
                .expect("Chrome group"),
        );
        ui.toggle_expand_user_group(1, key);
        let save = |ui: &mut VeltUi, state: &AppState, w, h, scene| {
            render_frame_to_png_sized(
                &wic,
                ui,
                state,
                w,
                h,
                &out.join(format!("{}-{scene}.png", id.id())),
            )
        };
        save(&mut ui, &state, 1240, 780, "wide-light")?;
        let assert_neutral_search = |ui: &VeltUi| {
            if !ui.is_neutral() {
                return;
            }
            let hit = |action| {
                let mut hits = ui.hit_regions.iter().filter(|h| h.action == action);
                let rect = hits.next().expect("search control").rect;
                assert!(hits.next().is_none(), "duplicate {action:?}");
                assert_eq!(
                    ui.hit_test(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5),
                    action
                );
                rect
            };
            let command = hit(UiAction::OpenPalette);
            let filter = hit(UiAction::FocusSearch);
            assert!(command.y + command.h <= filter.y);
        };
        assert_neutral_search(&ui);

        if !ui.uses_left_nav() {
            let mut simultaneous = sessions.clone();
            simultaneous[1].state = SessionState::Active;
            ui.set_sessions(simultaneous);
            ui.expanded_sessions.clear();
            ui.users_expanded_rev += 1;
            ui.theme = Theme::for_theme(id, ThemeMode::Dark, ui.accent_color, None);
            set_current_lang(ResolvedLang::EnUs);
            ui.set_language(Language::EnUs, ResolvedLang::EnUs);
            ui.set_font_scale_pct(110);
            save(&mut ui, &state, 720, 480, "narrow-dark-en110")?;
            let menu = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::OpenUserSessionMenu)
                .expect("the other active session has management actions");
            let (x, y) = (
                menu.rect.x + menu.rect.w * 0.5,
                menu.rect.y + menu.rect.h * 0.5,
            );
            assert_eq!(ui.hit_test(x, y), UiAction::OpenUserSessionMenu);
            assert_eq!(
                ui.hit_regions
                    .iter()
                    .filter(|h| h.action == UiAction::OpenUserSessionMenu)
                    .count(),
                1
            );
            assert!(ui.open_context_menu_at(x, y));
            assert!(matches!(
                ui.context_menu.anchor,
                Some(crate::ContextAnchor::UserSession(2))
            ));
            save(&mut ui, &state, 720, 480, "narrow-session-menu")?;
            for action in [
                UiAction::DisconnectSession(2),
                UiAction::RequestLogoffSession(2),
            ] {
                let r = ui
                    .hit_regions
                    .iter()
                    .find(|h| h.action == action)
                    .expect("active session action")
                    .rect;
                assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
            }
            ui.set_sessions(sessions.clone());
            assert!(
                !ui.is_context_menu_open(),
                "status changed while menu was open"
            );
            state.search_query = "not-a-session".to_owned();
            save(&mut ui, &state, 720, 480, "no-results")?;
            assert!(ui.cached_users.is_empty());
            assert_eq!(ui.list_scroll.offset, 0.0);
        }

        if ui.uses_left_nav() {
            let child = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::OpenProInspectorPid(6000))
                .expect("expanded group child");
            assert_eq!(
                ui.hit_test(child.rect.x + 100.0, child.rect.y + child.rect.h * 0.5),
                child.action
            );
            ui.theme = Theme::for_theme(id, ThemeMode::Dark, ui.accent_color, None);
            set_current_lang(ResolvedLang::EnUs);
            ui.set_language(Language::EnUs, ResolvedLang::EnUs);
            ui.set_font_scale_pct(110);
            save(&mut ui, &state, 800, 600, "narrow-dark-en110")?;
            assert_neutral_search(&ui);
            // Locate the management trigger without expanding the remote session.
            ui.list_scroll.offset = 2_000.0;
            ui.list_scroll.target = ui.list_scroll.offset;
            save(&mut ui, &state, 720, 480, "remote-session-collapsed")?;
            let menu = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::OpenUserSessionMenu)
                .expect("collapsed remote session has a visible menu")
                .rect;
            let (x, y) = (menu.x + menu.w * 0.5, menu.y + menu.h * 0.5);
            assert_eq!(ui.hit_test(x, y), UiAction::OpenUserSessionMenu);
            assert!(ui.open_context_menu_at(x, y));
            assert!(ui.is_context_session(2));
            save(&mut ui, &state, 720, 480, "narrow-session-menu")?;
            assert!(
                ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::RequestLogoffSession(2))
            );
            assert!(
                !ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::DisconnectSession(2))
            );
            ui.close_context_menu();
            #[cfg(feature = "theme-fluent")]
            if ui.is_fluent() {
                assert_eq!(ui.fluent.nav_ind_y, Some(ui.fluent.nav_ind_target));
            }

            ui.expanded_sessions.insert(2);
            ui.users_expanded_rev = ui.users_expanded_rev.wrapping_add(1);
            ui.list_scroll.offset = 2_000.0;
            save(&mut ui, &state, 800, 600, "scrolled")?;
            let viewport = ui.list_scroll.viewport;
            assert_eq!(
                ui.hit_test(viewport.x + viewport.w * 0.5, viewport.y - 10.0),
                UiAction::None
            );
            assert!(
                ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::RequestLogoffSession(2))
            );
            assert!(
                !ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::DisconnectSession(2))
            );

            state.search_query = "not-a-session".to_owned();
            save(&mut ui, &state, 800, 600, "no-results")?;
            assert!(ui.cached_users.is_empty());
            assert_eq!(ui.list_scroll.offset, 0.0);

            state.search_query.clear();
            state.select_process(6000);
            ui.set_motion_enabled(false);
            ui.set_active_tab(ActiveTab::Processes);
            ui.show_col_disk = true;
            ui.show_col_gpu = true;
            ui.show_col_net = true;
            ui.list_scroll.offset = 44.0;
            save(&mut ui, &state, 1240, 780, "processes-wide-before-details")?;
            let original_scroll = ui.list_scroll.offset;
            let original_view_y = ui.list_scroll.viewport.y;
            let detail = ui
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::ToggleDrawer)
                .expect("Details button");
            assert_eq!(
                ui.hit_test(detail.rect.x + 10.0, detail.rect.y + 10.0),
                UiAction::ToggleDrawer
            );
            assert_eq!(ui.process_filter_counts(&state).1[0], 20);
            ui.drawer_open = true;
            let (pid, created) = state.selected_process.unwrap();
            let key = velt_core::ProcessKey::new(pid, created);
            ui.selected_working_directory = Some((
                key,
                velt_core::WorkingDirectory::Path(
                    r"D:\Projects\设计工具\workspace\packages\desktop\camofox-browser".into(),
                ),
            ));
            save(&mut ui, &state, 1240, 780, "processes-side-details")?;
            let viewport = ui.list_scroll.viewport;
            let panel = ui.drawer_panel_rect;
            assert!(panel.w > 300.0 && panel.x >= viewport.x + viewport.w);
            assert_eq!(ui.list_scroll.offset, original_scroll);
            assert_eq!(viewport.y, original_view_y);
            assert!(ui.cached_proc_items.iter().any(|i| i.has_children));
            let first_col = ui
                .hit_regions
                .iter()
                .filter(|h| {
                    matches!(h.action, UiAction::SortBy(col) if col != velt_state::SortColumn::Name)
                        && (h.rect.y + h.rect.h - viewport.y).abs() < 0.5
                })
                .map(|h| h.rect.x)
                .fold(f32::INFINITY, f32::min);
            assert!(
                first_col.is_finite() && first_col - viewport.x >= 220.0,
                "{id:?}"
            );
            assert_ne!(
                ui.hit_test(viewport.x + 4.0, viewport.y + 8.0),
                UiAction::CloseDrawer
            );

            save(&mut ui, &state, 720, 560, "processes-overlay-details")?;
            let panel = ui.drawer_panel_rect;
            assert!(
                panel.w > 280.0 && panel.x < ui.list_scroll.viewport.x + ui.list_scroll.viewport.w
            );
            assert_eq!(
                ui.hit_test(panel.x - 12.0, panel.y + 20.0),
                UiAction::CloseDrawer
            );
            save(&mut ui, &state, 720, 480, "processes-short-details")?;
            let action = UiAction::CopyWorkingDirectory(pid, created);
            let copy = ui.hit_regions.iter().find(|h| h.action == action).unwrap();
            assert_eq!(ui.hit_test(copy.rect.x + 12.0, copy.rect.y + 12.0), action);
            ui.selected_working_directory = Some((key, velt_core::WorkingDirectory::AccessDenied));
            save(&mut ui, &state, 720, 480, "processes-directory-denied")?;
            assert!(!ui.hit_regions.iter().any(|h| h.action == action));
            ui.drawer_open = false;
            save(&mut ui, &state, 720, 560, "processes-narrow")?;
            let intersects = |a: crate::painter::Rect, b: crate::painter::Rect| {
                a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
            };
            for search in ui
                .hit_regions
                .iter()
                .filter(|h| h.action == UiAction::FocusSearch)
            {
                assert!(
                    !ui.hit_regions
                        .iter()
                        .any(|h| matches!(h.action, UiAction::SetFilter(_))
                            && intersects(search.rect, h.rect))
                );
            }
        }
        ui.set_active_tab(ActiveTab::Users);
        state.search_query.clear();
        ui.set_sessions(sessions.clone());
        ui.set_language(Language::EnUs, ResolvedLang::EnUs);
        set_current_lang(ResolvedLang::EnUs);
        ui.set_font_scale_pct(110);
        ui.expanded_sessions.clear();
        ui.users_initial_expansion_done = true;
        ui.users_expanded_rev += 1;
        save(&mut ui, &state, 720, 480, "two-sessions-en110")?;
        let verify_sessions = |ui: &VeltUi| {
            for id in [1, 2] {
                let action = UiAction::ToggleExpandSession(id);
                let r = ui
                    .hit_regions
                    .iter()
                    .find(|h| h.action == action)
                    .expect("session is visible")
                    .rect;
                assert!(r.h >= 60.0, "session #{id} is clipped");
                assert_eq!(ui.hit_test(r.x + 56.0, r.y + r.h * 0.5), action);
            }
        };
        verify_sessions(&ui);
        render_frame_to_png_at_dpi(
            &wic,
            &mut ui,
            &state,
            (1080, 720),
            144,
            &out.join(format!("{}-two-sessions-en110-dpi150.png", id.id())),
        )?;
        assert_eq!((ui.width, ui.height), (720.0, 480.0));
        verify_sessions(&ui);
        for (query, scene) in [
            (r"WORKSTATION\build-runner", "filter-account-en110"),
            ("#2", "filter-session-en110"),
        ] {
            state.search_query = query.to_owned();
            save(&mut ui, &state, 720, 480, scene)?;
            assert_eq!(ui.cached_users.len(), 1, "{query}");
            assert_eq!(ui.cached_users[0].session_id, 2);
            if !ui.uses_left_nav() {
                let hit = |action| {
                    let mut hits = ui.hit_regions.iter().filter(|h| h.action == action);
                    let r = hits.next().expect("user filter control").rect;
                    assert!(hits.next().is_none(), "duplicate {action:?}");
                    assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
                    r
                };
                let command = hit(UiAction::OpenPalette);
                let filter = hit(UiAction::FocusSearch);
                let clear = hit(UiAction::ClearSearch);
                let layout = ui.text_input_layouts[crate::InputSlot::Search.index()];
                assert!(command.y + command.h <= filter.y);
                assert!(filter.x + filter.w <= clear.x);
                assert!(layout.text_w >= ui.painter.measure_text_width(query, layout.style) + 4.0);
                assert_eq!(
                    ui.text_input_overflow[crate::InputSlot::Search.index()].get(),
                    0.0
                );
                assert!(ui.start_text_input_drag(query, layout.text_x, filter.y + filter.h * 0.5));
                assert_eq!(ui.search_caret(query), 0);
                assert!(!ui.start_text_input_drag(query, clear.x + 2.0, clear.y + 2.0));
                ui.stop_text_input_drag();
                ui.set_focused_input(crate::FocusedInput::None);
            }
        }
        state.search_query.clear();
        ui.open_logoff_confirm(sessions[1].clone());
        save(&mut ui, &state, 720, 480, "sign-out-confirm-en110")?;
        let ok = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::ConfirmLogoffSession(2))
            .expect("confirmation button")
            .rect;
        assert_eq!(
            ui.hit_test(ok.x + ok.w * 0.5, ok.y + ok.h * 0.5),
            UiAction::ConfirmLogoffSession(2)
        );
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        assert_eq!(
            ui.overlay_key(27, false),
            Some(UiAction::CancelDeleteConfirm)
        );
        ui.cancel_delete_confirm();
        ui.set_session_read_failed();
        save(&mut ui, &state, 720, 480, "session-read-failed-en110")?;
    }
    println!("Rendered user audit screenshots to {}", out.display());
    Ok(())
}
