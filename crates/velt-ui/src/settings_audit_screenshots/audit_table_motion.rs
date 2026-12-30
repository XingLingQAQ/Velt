//! Deterministic native rendering for the process and port list transitions.

use super::*;
use crate::theme::{Theme, ThemeId, ThemeMode};
use crate::{ContextTarget, HunterMode, UiAction, VeltUi};
use std::time::{Duration, Instant};
use velt_core::i18n::{Language, ResolvedLang, set_current_lang};
use velt_core::{ListeningPort, PortProtocol, SampleStatus};
use velt_state::{SortColumn, ViewMode};

#[test]
#[ignore = "Direct2D/WIC review of the combined thread and handle column"]
fn render_process_counts_audit() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/settings_audit".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: This test creates and uses all WIC objects on this STA thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized above for the lifetime of this factory.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let (mut state, _) = super::audit_users::fixture();
    state.mode = ViewMode::Pro;
    state.selected_process = None;
    state.sort = SortColumn::Threads;
    state.sort_asc = false;
    let mut snap = state.latest.as_deref().unwrap().clone();
    snap.timestamp_ms += 3000;
    snap.processes[0].threads = 1234;
    snap.processes[0].handles = 1234567;
    snap.summary.thread_count = 6504;
    snap.summary.handle_count = 1953927;
    state.apply_snapshot(Arc::new(snap));
    for &id in ThemeId::ALL {
        for (lang, resolved, width) in [
            (Language::ZhCn, ResolvedLang::ZhCn, 1280),
            (Language::EnUs, ResolvedLang::EnUs, 960),
        ] {
            set_current_lang(resolved);
            let mut ui = VeltUi::new(96)?;
            ui.set_language(lang, resolved);
            ui.set_motion_enabled(false);
            ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
            ui.set_active_tab(ActiveTab::Processes);
            ui.apply_process_columns(&velt_core::VeltSettings {
                proc_col_threads: true,
                ..Default::default()
            });
            render_frame_to_png_sized(
                &wic,
                &mut ui,
                &state,
                width,
                780,
                &out.join(format!("{}-{width}.png", id.id())),
            )?;
            let action = UiAction::SortBy(SortColumn::Threads);
            let r = ui
                .hit_regions
                .iter()
                .find(|h| h.action == action)
                .unwrap_or_else(|| panic!("{} {width}", id.id()))
                .rect;
            assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
        }
    }
    set_current_lang(ResolvedLang::ZhCn);
    Ok(())
}

#[test]
#[ignore = "Direct2D/WIC review of process reorder and table disclosure"]
fn render_table_motion_audit() -> Result<(), Box<dyn std::error::Error>> {
    let base = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/settings_audit".into()),
    );
    let out = base.with_file_name("table_motion_audit");
    std::fs::create_dir_all(&out)?;
    // SAFETY: these WIC targets are only used on this COM thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    for &id in ThemeId::ALL {
        set_current_lang(ResolvedLang::ZhCn);
        let (mut state, _) = super::audit_users::fixture();
        state.mode = ViewMode::Pro;
        state.tree_view = true;
        state.sort = SortColumn::Pid;
        state.sort_asc = true;
        state.selected_process = None;
        let mut snap = state.latest.as_deref().unwrap().clone();
        snap.timestamp_ms += 6_000;
        snap.processes.truncate(7);
        snap.processes[1].ppid = 6000;
        snap.processes[2].ppid = 6000;
        snap.summary.port_status = SampleStatus::Ready;
        snap.ports = [
            (6000, "chrome.exe", 443),
            (6001, "chrome.exe", 9222),
            (6004, "Code.exe", 5173),
        ]
        .into_iter()
        .map(|(pid, name, local_port)| ListeningPort {
            protocol: PortProtocol::Tcp,
            local_addr: "127.0.0.1".into(),
            local_port,
            state: "LISTENING",
            pid,
            process_name: name.into(),
        })
        .collect();
        snap.processes[5].create_time = 0;
        snap.ports.push(ListeningPort {
            protocol: PortProtocol::Udp,
            local_addr: "::".into(),
            local_port: 5353,
            state: "BOUND",
            pid: 6005,
            process_name: "DesktopWindowManager.exe".into(),
        });
        // Keep the top branch simple but make scrolling exercise the real clamp.
        snap.ports.extend((0..18).map(|idx| ListeningPort {
            protocol: PortProtocol::Tcp,
            local_addr: "127.0.0.1".into(),
            local_port: 5200 + idx,
            state: "LISTENING",
            pid: 6006,
            process_name: format!("worker-{idx:02}.exe"),
        }));
        state.apply_snapshot(Arc::new(snap.clone()));
        snap.timestamp_ms += 3_000;
        state.apply_snapshot(Arc::new(snap));
        state.toggle_tree_node(6000);

        let mut ui = VeltUi::new(96)?;
        ui.set_motion_enabled(false);
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_active_tab(ActiveTab::Processes);
        ui.set_motion_enabled(true);
        ui.hover_pos = (-1.0, -1.0);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let frame = |ui: &mut VeltUi, state: &AppState, ms, name| {
            ui.tick_animations_at(state, at(ms));
            // Idle ticks may relax their clock; keep audit paints on the same timeline.
            ui.last_tick = Some(at(ms));
            render_frame_to_png_sized(
                &wic,
                ui,
                state,
                1270,
                790,
                &out.join(format!("{}-{name}.png", id.id())),
            )
        };
        let process_y = |ui: &VeltUi, pid| {
            ui.hit_regions.iter().find_map(|hit| match hit.action {
                UiAction::SelectProcess(p, _) if p == pid => Some(hit.rect.y),
                _ => None,
            })
        };
        let assert_child_context = |ui: &VeltUi, visible| {
            assert_eq!(
                ui.rclick_regions.iter().any(|region| matches!(
                    region.target,
                    ContextTarget::Process { pid: 6001, .. }
                )),
                visible,
            )
        };
        let parent = |it: &velt_state::ProcessListItem| it.row.pid == 6000;
        frame(&mut ui, &state, 0, "process-collapsed")?;
        let closed_y = process_y(&ui, 6003).unwrap();
        ui.trigger_process_disclosure_at(parent, true, at(12));
        state.toggle_tree_node(6000);
        frame(&mut ui, &state, 52, "process-opening")?;
        let middle_y = process_y(&ui, 6003).unwrap();
        assert_eq!(process_y(&ui, 6001), None);
        assert_child_context(&ui, false);
        frame(&mut ui, &state, 232, "process-open")?;
        let open_y = process_y(&ui, 6003).unwrap();
        assert!(closed_y < middle_y && middle_y < open_y, "{id:?}");
        assert!(process_y(&ui, 6001).is_some());
        assert_child_context(&ui, true);

        ui.trigger_process_disclosure_at(parent, true, at(240));
        state.toggle_tree_node(6000);
        frame(&mut ui, &state, 292, "process-fading")?;
        assert_eq!(process_y(&ui, 6003), Some(open_y));
        assert_eq!(process_y(&ui, 6001), None);
        assert_child_context(&ui, false);
        frame(&mut ui, &state, 385, "process-closing")?;
        let reverse_y = process_y(&ui, 6003).unwrap();
        assert!(closed_y < reverse_y && reverse_y < open_y);
        ui.trigger_process_disclosure_at(parent, true, at(385));
        state.toggle_tree_node(6000);
        frame(&mut ui, &state, 385, "process-reversed")?;
        assert_eq!(process_y(&ui, 6003), Some(reverse_y));
        frame(&mut ui, &state, 605, "process-reopened")?;
        assert_eq!(process_y(&ui, 6003), Some(open_y));

        state.tree_view = false;
        frame(&mut ui, &state, 640, "process-sort-before")?;
        state.toggle_sort(SortColumn::Pid);
        frame(&mut ui, &state, 650, "process-sort-start")?;
        assert!(ui.process_motion.is_reordering());
        frame(&mut ui, &state, 710, "process-sort-moving")?;
        assert!(ui.process_motion.is_reordering());
        frame(&mut ui, &state, 870, "process-sort-after")?;
        assert!(!ui.process_motion.is_reordering());

        ui.set_motion_enabled(false);
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = HunterMode::Port;
        ui.port_group_by_app = true;
        ui.set_motion_enabled(true);
        let chrome = Arc::<str>::from("chrome.exe");
        let other = UiAction::TogglePortGroup(Arc::from("code.exe"));
        // Include the unverified UDP owner in expanded rows throughout.
        ui.toggle_port_group("desktopwindowmanager.exe");
        let group_y = |ui: &VeltUi| {
            ui.hit_regions
                .iter()
                .find(|h| h.action == other)
                .map(|h| h.rect.y)
                .unwrap()
        };
        let port_regions = |ui: &VeltUi| {
            ui.rclick_regions
                .iter()
                .filter(|h| matches!(h.target, ContextTarget::HunterPort { .. }))
                .map(|h| h.rect)
                .collect::<Vec<_>>()
        };
        let can_locate = |ui: &VeltUi| {
            ui.hit_regions
                .iter()
                .any(|h| matches!(h.action, UiAction::LocatePortPid(6000, _)))
        };
        frame(&mut ui, &state, 900, "ports-closed")?;
        let port_closed_y = group_y(&ui);
        ui.toggle_port_group_at(chrome.clone(), at(912));
        frame(&mut ui, &state, 950, "ports-opening")?;
        let port_mid_y = group_y(&ui);
        assert!(!can_locate(&ui));
        assert_eq!(port_regions(&ui).len(), 1);
        frame(&mut ui, &state, 1132, "ports-open")?;
        let port_open_y = group_y(&ui);
        assert!(
            port_closed_y < port_mid_y && port_mid_y < port_open_y,
            "{id:?}"
        );
        assert!(can_locate(&ui));
        assert_eq!(port_regions(&ui).len(), 3);
        let chrome_port = state.latest.as_ref().unwrap().ports.first().unwrap();
        let created = state.latest.as_ref().unwrap().processes[0].create_time;
        assert!(ui.hit_regions.iter().any(|h| matches!(&h.action,
            UiAction::KillPortPid(key, born) if key.matches(chrome_port) && *born == created)));
        assert!(ui.rclick_regions.iter().any(|h| matches!(&h.target,
            ContextTarget::HunterPort { key, create_time: None, .. } if key.pid == 6005)));
        assert!(!ui.hit_regions.iter().any(|h| matches!(
            &h.action,
            UiAction::LocatePortPid(6005, _) | UiAction::EndProcessPid(6005, _)
        )));
        ui.list_scroll.offset = 56.0;
        ui.list_scroll.target = 56.0;
        frame(&mut ui, &state, 1140, "ports-scrolled")?;
        assert!(ui.list_scroll.offset > 0.0);
        let table_top = ui.list_scroll.viewport.y + if ui.uses_left_nav() { 40.0 } else { 0.0 };
        assert!(port_regions(&ui).iter().all(|r| r.y >= table_top));
        assert!(!port_regions(&ui).is_empty());
        ui.list_scroll.offset = 0.0;
        ui.list_scroll.target = 0.0;
        ui.toggle_port_group_at(chrome, at(1150));
        frame(&mut ui, &state, 1200, "ports-fading")?;
        assert!(!can_locate(&ui));
        assert_eq!(port_regions(&ui).len(), 1);
        frame(&mut ui, &state, 1370, "ports-closed-again")?;
        assert!(!can_locate(&ui));
        assert_eq!(group_y(&ui), port_closed_y);
        assert!(ui.port_expand_anim.is_none());

        // Exercise the actual 720px minimum, with the sidebar expanded in
        // left-navigation layouts and a larger English font.
        ui.set_motion_enabled(false);
        ui.set_sidebar_state(1);
        ui.set_language(Language::EnUs, ResolvedLang::EnUs);
        set_current_lang(ResolvedLang::EnUs);
        ui.set_font_scale_pct(110);
        ui.hunter_port_input = ":5353".into();
        ui.set_port_state_filter(velt_state::PortStateFilter::Bound);
        if ui.uses_left_nav() {
            #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
            {
                ui.apply_fluent_action(&UiAction::FluentPortsScope(1));
                ui.apply_fluent_action(&UiAction::FluentPortsProto(2));
            }
        } else {
            ui.set_port_proto_filter(velt_state::PortProtoFilter::UdpV6);
        }
        render_frame_to_png_sized(
            &wic,
            &mut ui,
            &state,
            720,
            480,
            &out.join(format!("{}-ports-compact-en110.png", id.id())),
        )?;
        let mut controls = Vec::new();
        for action in [
            UiAction::FocusHunterInput,
            UiAction::TogglePortGroupByApp,
            UiAction::ExportCsv(ActiveTab::Hunter),
            UiAction::FlushDnsCache,
            UiAction::SetPortStateFilter(velt_state::PortStateFilter::All),
            if ui.uses_left_nav() {
                UiAction::FluentPortsProto(0)
            } else {
                UiAction::SetPortProtoFilter(velt_state::PortProtoFilter::UdpV6)
            },
        ] {
            let rect = ui
                .hit_regions
                .iter()
                .find(|h| h.action == action)
                .unwrap_or_else(|| panic!("{id:?}: missing {action:?}"))
                .rect;
            assert!(rect.x >= 0.0 && rect.x + rect.w <= 720.0);
            assert_eq!(
                ui.hit_test(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5),
                action
            );
            assert!(controls.iter().all(|r| rect.intersect(*r).is_none()));
            controls.push(rect);
        }
        let expected: Vec<_> = ui
            .hunter_filtered_ports(&state)
            .into_iter()
            .map(|p| p.local_port)
            .collect();
        assert_eq!(expected, [5353]);
        let displayed: Vec<_> = ui
            .rclick_regions
            .iter()
            .filter_map(|h| match &h.target {
                ContextTarget::HunterPort { key, .. } => Some(key.local_port),
                _ => None,
            })
            .collect();
        assert_eq!(displayed, expected);
    }
    Ok(())
}
