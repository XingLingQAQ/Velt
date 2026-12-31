//! Allocation assertions for settings pages and settings-driven UI.

use super::*;

#[test]
fn hotkey_recording_and_settings_frames_do_not_allocate() -> Result<(), Box<dyn std::error::Error>>
{
    with_render_window(720, 480, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(720, 480, 96);
        let state = AppState::new();
        for theme in [Theme::light(), Theme::dark()] {
            ui.theme = theme;
            for hotkey in [None, velt_core::HotkeyConfig::new(15, 0x7B)] {
                ui.memory_clean_hotkey = hotkey;
                ui.set_active_tab(ActiveTab::Settings);
                ui.set_settings_category(4);
                ui.paint(hwnd, &state);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                assert!(
                    ui.hit_regions
                        .iter()
                        .any(|r| r.action == UiAction::RecordGlobalHotkey(2))
                );
                assert!(
                    ui.hit_regions
                        .iter()
                        .any(|r| r.action == UiAction::ClearGlobalHotkey(2))
                );
                ui.begin_hotkey_recording();
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                assert!(ui.record_hotkey(0x4D, 0).is_none());
                assert!(ui.hotkey_recording && ui.hotkey_error.is_some());
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                assert!(ui.record_hotkey(0x10, 4).is_none());
                assert!(ui.hotkey_recording);
                assert_eq!(
                    ui.record_hotkey(0x4D, 3),
                    velt_core::HotkeyConfig::new(3, 0x4D)
                );
                assert!(!ui.hotkey_recording);
                assert_eq!(ui.memory_clean_hotkey, hotkey);
                ui.begin_hotkey_recording();
                assert!(ui.record_hotkey(0x1B, 0).is_none());
                assert!(!ui.hotkey_recording);
                assert_eq!(ui.memory_clean_hotkey, hotkey);
                ui.set_active_tab(ActiveTab::MemoryCleaner);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            }
        }
        Ok(())
    })
}

#[test]
fn settings_pages_reflow_and_scroll_without_allocating_or_overlapping()
-> Result<(), Box<dyn std::error::Error>> {
    for (width, height, dpi) in [(720, 480, 96), (992, 624, 144), (1240, 780, 192)] {
        let scale = dpi as f32 / 96.0;
        let (w, h) = (
            (width as f32 * scale) as i32,
            (height as f32 * scale) as i32,
        );
        with_render_window(w, h, |hwnd| {
            let mut ui = VeltUi::new_with_font_scale(dpi, 110)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize(w as u32, h as u32, dpi);
            ui.set_active_tab(ActiveTab::Settings);
            ui.floating_pill_enabled = true;
            ui.taskbar_display_enabled = true;
            ui.accent_color = AccentColor::Custom;
            ui.leak_ignored_processes = vec!["程序名称很长的示例.exe".into(), "example.exe".into()];
            ui.rules = (0..12)
                .map(|id| velt_core::WatchdogRule {
                    id,
                    process_pattern: format!("example-with-a-long-name-{id}.exe"),
                    action: velt_core::RuleAction::EcoQoS(true),
                    enabled: id % 2 == 0,
                })
                .collect();
            let state = AppState::new();
            for theme in [Theme::light(), Theme::dark()] {
                ui.theme = theme;
                for category in 0..tabs::settings::SETTINGS_CATEGORY_COUNT {
                    ui.set_settings_category(category);
                    ui.paint(hwnd, &state);
                    for fraction in [0.0, 0.5, 1.0] {
                        ui.list_scroll.offset = ui.list_scroll.max_scroll() * fraction;
                        ui.list_scroll.target = ui.list_scroll.offset;
                        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                        for (i, a) in ui.hit_regions.iter().enumerate() {
                            for b in ui.hit_regions.iter().skip(i + 1) {
                                let (a_rect, b_rect) = (a.rect, b.rect);
                                assert!(
                                    a_rect.x + a_rect.w <= b_rect.x + 0.01
                                        || b_rect.x + b_rect.w <= a_rect.x + 0.01
                                        || a_rect.y + a_rect.h <= b_rect.y + 0.01
                                        || b_rect.y + b_rect.h <= a_rect.y + 0.01,
                                    "{width}x{height}@{dpi}, page {category}: {:?} overlaps {:?}",
                                    a.action,
                                    b.action
                                );
                            }
                        }
                        let viewport = ui.list_scroll.viewport;
                        let bounds = ui.settings_row_bounds.borrow();
                        let (left, right) = if ui.uses_left_nav() {
                            (viewport.x, viewport.x + viewport.w)
                        } else {
                            // Independent expected edges at the compact, rail and capped widths.
                            let (left, right) = match width {
                                720 => (16.0, 704.0),
                                992 => (268.0, 960.0),
                                1240 => (376.0, 1144.0),
                                _ => unreachable!(),
                            };
                            for i in 0..tabs::settings::SETTINGS_CATEGORY_COUNT {
                                let action = UiAction::JumpSettingsSection(i);
                                let tab = ui
                                    .hit_regions
                                    .iter()
                                    .find(|h| h.action == action)
                                    .unwrap()
                                    .rect;
                                assert!(tab.intersect(viewport).is_none());
                                assert_eq!(
                                    ui.hit_test(tab.x + tab.w * 0.5, tab.y + tab.h * 0.5),
                                    action
                                );
                            }
                            assert!(
                                bounds.iter().any(|row| row.x == left),
                                "{width}: expected left {left}, got {bounds:?}"
                            );
                            (left, right)
                        };
                        for row in bounds.iter() {
                            assert!(
                                row.x >= left - 0.01 && row.x + row.w <= right + 0.01,
                                "{width}x{height}@{dpi}, page {category}: row {:?} outside [{left}, {right}]",
                                row
                            );
                        }
                        for hit in &ui.hit_regions {
                            if hit.rect.y >= viewport.y
                                && hit.rect.x >= viewport.x
                                && hit.rect.x < viewport.x + viewport.w
                            {
                                assert!(hit.rect.y + hit.rect.h <= viewport.y + viewport.h + 0.01);
                            }
                        }
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn settings_trailing_controls_align_in_wide_and_stacked_rows()
-> Result<(), Box<dyn std::error::Error>> {
    for width in [720, 992, 1240] {
        with_render_window(width, 2400, |hwnd| {
            let mut ui = VeltUi::new_with_font_scale(96, 110)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize(width as u32, 2400, 96);
            ui.set_active_tab(ActiveTab::Settings);
            ui.floating_pill_enabled = true;
            ui.taskbar_display_enabled = true;
            ui.accent_color = AccentColor::Custom;
            ui.rule_action_idx = 2;
            ui.leak_ignored_processes = vec!["example.exe".into()];
            ui.launch_at_startup = AutostartState::Enabled;
            ui.elevated_autostart = AutostartState::Enabled;
            ui.update_status = UpdateStatus::Available {
                latest_tag: "v0.2.6".into(),
                html_url: String::new(),
                download_url: None,
                sha256sums_url: None,
                summary: "更新说明".into(),
                asset_size_bytes: Some(5_033_164),
                published_at: Some("2026-12-12T01:40:00Z".into()),
                prerelease: Some(false),
                skipped: false,
            };
            let state = AppState::new();
            for category in 0..tabs::settings::SETTINGS_CATEGORY_COUNT {
                ui.set_settings_category(category);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                let bounds = ui.settings_row_bounds.borrow();
                let mut checked = 0;
                for hit in &ui.hit_regions {
                    if hit.rect.y < ui.list_scroll.viewport.y {
                        continue;
                    }
                    let inset = match hit.action {
                        UiAction::SetCloseBehavior(choice)
                            if choice
                                == if ui.is_fluent() {
                                    CloseBehavior::Exit
                                } else {
                                    CloseBehavior::Ask
                                } =>
                        {
                            18.5
                        }
                        UiAction::SetFontScalePct(110)
                        | UiAction::SetRowDensity(2)
                        | UiAction::SetByteUnit(ByteUnit::DecimalSi)
                        | UiAction::SetFloatingPillSurface(velt_core::PillSurface::CarbonDark)
                        | UiAction::SetFloatingPillDblClick(
                            velt_core::PillDoubleClickAction::CycleStyle,
                        )
                        | UiAction::SetTaskbarLayoutMode(velt_core::TaskbarLayoutMode::SplitDual)
                        | UiAction::SetTaskbarDisplaySide(2)
                        | UiAction::SetSampleInterval(2000)
                        | UiAction::SetCpuAlertThreshold(95)
                        | UiAction::SetMemAlertThreshold(90)
                        | UiAction::SetAutostartStrategy(2)
                        | UiAction::SetUpdateStrategy(2) => 18.5,
                        UiAction::ApplyCustomAccent
                        | UiAction::ToggleFloatingPillLocked
                        | UiAction::ToggleFloatingPillSnapEdge
                        | UiAction::TogglePillClickThrough
                        | UiAction::ToggleTaskbarDisplay
                        | UiAction::ToggleTaskbarShowTrayPreview
                        | UiAction::ToggleCpuUseUtility
                        | UiAction::ToggleLeakDetection
                        | UiAction::ToggleFloatingPillAutoHide
                        | UiAction::ToggleFullscreenThrottleSampling
                        | UiAction::ToggleFullscreenSilenceAlerts
                        | UiAction::AddRule
                        | UiAction::FocusRuleMemory
                        | UiAction::RestoreAllLeakIgnored
                        | UiAction::RestoreLeakIgnored(_)
                        | UiAction::ClearGlobalHotkey(_)
                        | UiAction::CycleDefaultTab
                        | UiAction::ToggleAlwaysOnTop
                        | UiAction::ToggleHoverPauseSort
                        | UiAction::SetIfeo(_)
                        | UiAction::RefreshIfeo
                        | UiAction::ToggleHardwareAcceleration
                        | UiAction::ImportSettingsJson
                        | UiAction::ResetSettingsDefault
                        | UiAction::CheckForUpdates => 16.0,
                        _ => continue,
                    };
                    let inset = if ui.is_fluent() { 16.0 } else { inset };
                    if ui.is_fluent() && hit.action == UiAction::ImportSettingsJson {
                        // Import is the middle of a three-button row in Fluent.
                        let adjacent = |action| {
                            ui.hit_regions
                                .iter()
                                .find(|h| h.action == action)
                                .unwrap()
                                .rect
                        };
                        let export = adjacent(UiAction::ExportSettingsJson);
                        let reset = adjacent(UiAction::ResetSettingsDefault);
                        assert_eq!((export.y, reset.y), (hit.rect.y, hit.rect.y));
                        assert_eq!(export.x + export.w + 8.0, hit.rect.x);
                        assert_eq!(hit.rect.x + hit.rect.w + 8.0, reset.x);
                        continue;
                    }
                    let row = bounds
                        .iter()
                        .filter(|row| {
                            hit.rect.y >= row.y && hit.rect.y + hit.rect.h <= row.y + row.h
                        })
                        .min_by(|a, b| a.h.total_cmp(&b.h))
                        .unwrap_or_else(|| {
                            panic!(
                                "width {width} category {category}: {:?} at {:?} outside a card",
                                hit.action, hit.rect
                            )
                        });
                    assert!(
                        (hit.rect.x + hit.rect.w - (row.x + row.w - inset)).abs() <= 1.5
                            || (hit.rect.x - (row.x + 16.0)).abs() <= 3.0,
                        "width {width}, category {category}, {:?}: rect {:?} in row {:?}",
                        hit.action,
                        hit.rect,
                        row
                    );
                    checked += 1;
                }
                assert!(
                    checked >= 2,
                    "category {category} must exercise trailing controls"
                );
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn settings_children_follow_parents_without_changing_saved_choices()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 2400, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 2400, 96);
        ui.set_active_tab(ActiveTab::Settings);
        let state = AppState::new();
        let has = |ui: &VeltUi, action: UiAction| ui.hit_regions.iter().any(|r| r.action == action);
        ui.set_settings_category(1);
        ui.floating_pill_enabled = false;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(has(&ui, UiAction::ToggleFloatingPill));
        assert!(has(&ui, UiAction::SetFloatingPillStyle(0)));
        assert!(has(&ui, UiAction::SetFloatingPillStyle(3)));
        assert!(has(
            &ui,
            UiAction::ToggleFloatingPillMetric(velt_core::METRIC_NPU)
        ));
        assert!(has(&ui, UiAction::ToggleFloatingPillLocked));
        assert!(has(&ui, UiAction::ToggleFloatingPillSnapEdge));

        ui.set_settings_category(2);
        ui.taskbar_display_enabled = false;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(has(&ui, UiAction::ToggleTaskbarDisplay));
        assert!(has(&ui, UiAction::SetTaskbarDisplaySide(1)));
        assert!(has(
            &ui,
            UiAction::ToggleTaskbarDisplayMetric(velt_core::METRIC_DISK)
        ));
        assert!(has(
            &ui,
            UiAction::SetTrayIconStyle(velt_core::TrayIconStyle::Sparkline)
        ));

        ui.set_settings_category(0);
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(!has(&ui, UiAction::FocusCustomAccentInput));
        assert!(!has(&ui, UiAction::SetAccentColor(0)));
        ui.set_focused_input(FocusedInput::CustomAccent);
        ui.set_accent_color(AccentColor::Mono);
        assert_eq!(ui.focused_input, FocusedInput::None);
        ui.set_settings_category(3);
        ui.leak_ignored_processes = vec!["example.exe".into()];
        for enabled in [true, false] {
            ui.leak_detection_enabled = enabled;
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            assert_eq!(has(&ui, UiAction::RestoreLeakIgnored(0)), enabled);
            assert_eq!(ui.leak_ignored_processes, ["example.exe"]);
        }
        ui.set_settings_category(5);
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert_eq!(
            ui.hit_regions
                .iter()
                .filter(|r| r.action == UiAction::ToggleHardwareAcceleration)
                .count(),
            1
        );
        assert!(has(&ui, UiAction::ExportSettingsJson));
        assert!(has(&ui, UiAction::ResetSettingsDefault));
        ui.set_focused_input(FocusedInput::RuleInput);
        ui.set_settings_category(usize::MAX);
        assert_eq!(ui.settings_category, 5);
        assert_eq!(ui.focused_input, FocusedInput::None);
        Ok(())
    })
}

#[test]
fn settings_rule_shortcut_and_collapsing_groups_keep_controls_in_view()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(720, 480, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(720, 480, 96);
        ui.set_active_tab(ActiveTab::Settings);
        ui.leak_ignored_processes = (0..20).map(|i| format!("ignored-{i}.exe")).collect();
        ui.reveal_process_rules();
        ui.rule_input = "example.exe".into();
        ui.set_focused_input(FocusedInput::RuleInput);
        let state = AppState::new();
        ui.paint(hwnd, &state);
        assert!(ui.list_scroll.offset > 0.0);
        assert!(
            ui.hit_regions
                .iter()
                .any(|hit| hit.action == UiAction::AddRule)
        );
        let input = ui
            .hit_regions
            .iter()
            .find(|hit| hit.action == UiAction::FocusRuleInput)
            .unwrap();
        assert_eq!(
            ui.hit_test(input.rect.x + 5.0, input.rect.y + 5.0),
            UiAction::FocusRuleInput
        );
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));

        ui.set_settings_category(1);
        ui.floating_pill_enabled = true;
        ui.paint(hwnd, &state);
        ui.scroll_to_edge(false, 0);
        ui.paint(hwnd, &state);
        ui.floating_pill_enabled = false;
        ui.paint(hwnd, &state);
        assert!(
            ui.hit_regions
                .iter()
                .any(|hit| hit.action == UiAction::ToggleFloatingPill)
        );
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        Ok(())
    })
}

#[test]
fn ui_display_defaults_match_persisted_settings() -> Result<(), Box<dyn std::error::Error>> {
    let ui = VeltUi::new(96)?;
    let defaults = velt_core::VeltSettings::default();
    assert_eq!(ui.show_col_gpu, defaults.proc_col_gpu);
    assert_eq!(ui.show_col_net, defaults.proc_col_net);
    assert_eq!(ui.tray_icon_style, defaults.tray_icon_style);
    Ok(())
}

#[test]
fn elevated_autostart_settings_have_zero_allocation_steady_frames()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Settings);
        let state = AppState::new();
        for elevated in [false, true] {
            ui.is_elevated = elevated;
            for status in [
                AutostartState::Enabled,
                AutostartState::Disabled,
                AutostartState::Unknown(
                    "读取启动项失败（0x80070005），请以管理员身份重启后重试".into(),
                ),
                AutostartState::Foreign,
                AutostartState::InvalidConfiguration,
            ] {
                ui.elevated_autostart = status.clone();
                ui.launch_at_startup = status.clone();
                ui.set_settings_category(5);
                ui.paint(hwnd, &state);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                for strategy in 0..=2u8 {
                    let region = ui
                        .hit_regions
                        .iter()
                        .find(|r| r.action == UiAction::SetAutostartStrategy(strategy))
                        .expect("autostart strategy segment");
                    let r = region.rect;
                    assert_eq!(
                        ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5),
                        UiAction::SetAutostartStrategy(strategy),
                    );
                }
            }
        }
        Ok(())
    })
}

#[test]
fn memory_cleaner_logs_and_delete_confirmations_have_zero_allocation_frames()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        let state = AppState::new();
        ui.set_active_tab(ActiveTab::MemoryCleaner);
        ui.memory_overview = MemoryOverview {
            phys_total_bytes: 16 << 30,
            phys_used_bytes: 10 << 30,
            phys_avail_bytes: 6 << 30,
            commit_total_bytes: 12 << 30,
            commit_limit_bytes: 32 << 30,
            system_cache_bytes: 3 << 30,
            kernel_paged_bytes: 200 << 20,
            kernel_nonpaged_bytes: 100 << 20,
            ..Default::default()
        };
        ui.mem_last_freed_bytes = Some(1 << 30);
        ui.mem_session_freed_bytes = 3 << 30;
        ui.mem_clean_logs = (0..8)
            .map(|i| MemoryCleanLogEntry {
                timestamp_unix: now_unix_secs() - i * 60,
                trigger: "手动",
                before_pct: 80,
                after_pct: 60,
                freed_bytes: if i % 2 == 0 { 2 << 30 } else { 0 },
            })
            .collect();
        for theme in [Theme::light(), Theme::dark()] {
            ui.theme = theme;
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            ui.scroll_to_edge(true, 0);
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        }
        ui.set_active_tab(ActiveTab::Settings);
        for target in [
            DeleteConfirmTarget::Logoff {
                session: UserSession {
                    session_id: 1000,
                    username: "示例用户".into(),
                    domain: "测试".into(),
                    session_name: "Console".into(),
                    state: velt_core::SessionState::Active,
                    logon_time: 12345,
                },
            },
            DeleteConfirmTarget::Service {
                name: "Example".into(),
            },
            DeleteConfirmTarget::Startup {
                id: "startup".into(),
                name: "示例".into(),
                is_folder: true,
            },
            DeleteConfirmTarget::Startup {
                id: "startup".into(),
                name: "示例".into(),
                is_folder: false,
            },
        ] {
            ui.delete_confirm = Some(target);
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        }
        Ok(())
    })
}

#[test]
fn heatmap_empty_cell_hover_and_anomalies_repaint_without_allocating()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::History;
        ui.history_view_mode = HistoryViewMode::Heatmap30d;
        let now = now_unix_secs();
        ui.set_history(
            (0..10)
                .map(|i| HistoryPoint {
                    timestamp_secs: now - (10 - i) * 60,
                    cpu_percent: 95.0,
                    memory_percent: 96.0,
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
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(!ui.heatmap_anomalies.is_empty());
        let empty: Vec<_> = ui
            .heatmap_data
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.sample_count == 0)
            .take(2)
            .map(|(i, _)| i)
            .collect();
        for i in empty {
            let r = ui.heatmap_cells[i];
            assert!(ui.update_hover(r.x + r.w * 0.5, r.y + r.h * 0.5));
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            assert!(!ui.update_hover(r.x + r.w * 0.5, r.y + r.h * 0.5));
        }
        assert!(ui.update_hover(-1.0, -1.0));
        ui.active_metric = PerfMetric::Memory;
        ui.memory_overview.phys_total_bytes = 16 << 30;
        ui.memory_overview.phys_used_bytes = 10 << 30;
        ui.paint(hwnd, &state);
        if ui.uses_left_nav() {
            let r = ui.perf_chart_rect;
            assert!(r.w > 0.0 && r.h > 0.0);
            ui.update_hover(r.x + 5.0, r.y + 5.0);
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            return Ok(());
        }
        let r = ui.mem_comp_rect;
        assert!(ui.update_hover(r.x + 5.0, r.y + 5.0));
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert!(ui.fmt_buf.contains("已压缩内存"));
        assert!(!ui.update_hover(r.x + 6.0, r.y + 5.0));
        assert!(ui.update_hover(-1.0, -1.0));
        Ok(())
    })
}

#[test]
fn all_port_addresses_remain_cached_beyond_64_entries() -> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = HunterMode::Port;
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: Default::default(),
            processes: vec![],
            ports: (0..90)
                .map(|i| velt_core::ListeningPort {
                    protocol: PortProtocol::Tcp,
                    local_addr: format!("10.0.0.{i}"),
                    local_port: 8000 + i,
                    pid: 2000,
                    process_name: "sample.exe".into(),
                    state: "LISTEN",
                })
                .collect(),
        }));
        ui.paint(hwnd, &state);
        for fraction in 0..=12 {
            ui.list_scroll.offset = ui.list_scroll.max_scroll() * fraction as f32 / 12.0;
            ui.list_scroll.target = ui.list_scroll.offset;
            ui.paint(hwnd, &state);
        }
        let cached = ui.port_addr_cache.len();
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        let cached = if ui.uses_left_nav() {
            ui.fluent.port_keys.iter().flatten().count()
        } else {
            cached
        };
        assert!(cached > 64);
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        Ok(())
    })
}

#[test]
fn horizontal_process_columns_translate_and_clip_headers_rows_and_dividers()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(720, 480, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(720, 480, 96);
        ui.proc_extra_cols = velt_core::EXTRA_COL_ALL_MASK;
        let mut state = AppState::new();
        state.mode = ViewMode::Pro;
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: Default::default(),
            processes: vec![watch_process()],
            ports: vec![],
        }));
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        if ui.uses_left_nav() {
            assert_eq!(ui.process_hscroll.max_scroll(), 0.0);
            for col in [
                SortColumn::Memory,
                SortColumn::Cpu,
                SortColumn::Disk,
                SortColumn::Net,
            ] {
                state.toggle_sort(col);
                assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
                let r = ui
                    .hit_regions
                    .iter()
                    .rev()
                    .find(|h| h.action == UiAction::SortBy(col))
                    .unwrap()
                    .rect;
                assert!(r.x >= 0.0 && r.x + r.w <= 720.0 && r.y >= 0.0 && r.y + r.h <= 480.0);
                assert_eq!(
                    ui.hit_test(r.x + r.w / 2.0, r.y + r.h / 2.0),
                    UiAction::SortBy(col)
                );
            }
            return Ok(());
        }
        let view = ui.process_hscroll.viewport;
        assert!(ui.process_hscroll.max_scroll() > 100.0);
        let name_x = ui
            .hit_regions
            .iter()
            .find(|r| r.action == UiAction::SortBy(SortColumn::Name))
            .map(|r| r.rect.x);
        assert!(name_x.is_some());
        assert!(ui.scroll_at(view.x + 10.0, view.y + 8.0, -100.0, 1));
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        assert_eq!(ui.process_hscroll.offset, ui.process_hscroll.max_scroll());
        assert!(
            !ui.hit_regions
                .iter()
                .any(|r| r.action == UiAction::SortBy(SortColumn::Name))
        );
        for r in &ui.rclick_regions {
            if matches!(
                r.target,
                ContextTarget::Process { .. } | ContextTarget::ProcessHeader
            ) {
                assert!(r.rect.x >= view.x && r.rect.x + r.rect.w <= view.x + view.w + 0.01);
            }
        }
        assert!(
            ui.col_dividers
                .iter()
                .filter(|d| d.table_id == 0)
                .all(|d| d.x >= view.x && d.x <= view.x + view.w)
        );
        let thumb = ui.process_hscroll.thumb;
        assert!(ui.start_scrollbar_drag(thumb.x + 1.0, thumb.y + 1.0));
        assert!(ui.update_hover(view.x + 1.0, thumb.y + 1.0));
        ui.stop_scrollbar_drag();
        assert_eq!(ui.process_hscroll.offset, 0.0);
        Ok(())
    })
}

#[test]
fn minimum_history_window_wraps_controls_and_top_five_and_clips_hits()
-> Result<(), Box<dyn std::error::Error>> {
    for dpi in [96, 144, 192] {
        let scale = dpi as f32 / 96.0;
        with_render_window((720.0 * scale) as i32, (480.0 * scale) as i32, |hwnd| {
            let mut ui = VeltUi::new(dpi)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize((720.0 * scale) as u32, (480.0 * scale) as u32, dpi);
            ui.set_active_tab(ActiveTab::Performance);
            ui.active_metric = PerfMetric::History;
            let now = now_unix_secs().saturating_sub(120);
            ui.set_history(
                vec![HistoryPoint {
                    timestamp_secs: now - 60,
                    cpu_percent: 25.0,
                    memory_percent: 40.0,
                    disk_kbps: Some(0),
                    cpu_source: Default::default(),
                    net_adapter_luid: None,
                    net_kbps: Some(0),
                    top_processes: Default::default(),
                }]
                .into(),
            );
            ui.set_history_zoom(Some((now - 600, now)));
            let state = AppState::new();
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            assert_eq!(
                ui.history_cache_key.as_ref().map(|key| key.1),
                Some(now / 60)
            );
            let viewport = ui.list_scroll.viewport;
            let controls: Vec<_> = ui
                .hit_regions
                .iter()
                .filter(|r| {
                    matches!(
                        r.action,
                        UiAction::SetHistoryMetric(_)
                            | UiAction::SetHistoryWindow7d(_)
                            | UiAction::ResetHistoryZoom
                    )
                })
                .map(|r| r.rect)
                .collect();
            assert_eq!(controls.len(), 7);
            for (i, r) in controls.iter().enumerate() {
                assert!(r.x >= viewport.x && r.x + r.w <= viewport.x + viewport.w + 0.01);
                assert!(r.y >= viewport.y && r.y + r.h <= viewport.y + viewport.h + 0.01);
                for other in &controls[i + 1..] {
                    assert!(r.intersect(*other).is_none());
                }
            }
            for r in ui.history_top_rects {
                assert!(r.x >= viewport.x && r.x + r.w <= viewport.x + viewport.w + 0.01);
            }
            assert!(ui.scroll_to_edge(true, 0));
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            for r in ui.history_top_rects {
                assert!(r.y >= viewport.y && r.y + r.h <= viewport.y + viewport.h + 0.01);
            }
            for hit in &ui.hit_regions {
                if matches!(
                    hit.action,
                    UiAction::SetHistoryMetric(_)
                        | UiAction::SetHistoryWindow7d(_)
                        | UiAction::ResetHistoryZoom
                        | UiAction::TogglePinHistoryPoint
                ) {
                    assert!(
                        hit.rect.y >= viewport.y
                            && hit.rect.y + hit.rect.h <= viewport.y + viewport.h + 0.01
                    );
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn watch_strip_scroll_exposes_every_program_at_minimum_width()
-> Result<(), Box<dyn std::error::Error>> {
    with_render_window(720, 480, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(720, 480, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::History;
        ui.history_view_mode = HistoryViewMode::ProcessWatch;
        let mut state = AppState::new();
        for i in 0..velt_state::MAX_WATCHED_PROGRAMS {
            state
                .process_watch
                .toggle_watch("", &format!("程序{i}.exe"), None, 1000)?;
        }
        ui.paint(hwnd, &state);
        let mut seen = [false; velt_state::MAX_WATCHED_PROGRAMS];
        loop {
            assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
            let view = ui.watch_hscroll.viewport;
            for hit in &ui.hit_regions {
                if let UiAction::SelectWatchProgram(i) = hit.action {
                    seen[i] = true;
                    assert!(
                        hit.rect.x >= view.x && hit.rect.x + hit.rect.w <= view.x + view.w + 0.01
                    );
                }
            }
            if !ui.scroll_at(view.x + 2.0, view.y + 2.0, -1.0, 0) {
                break;
            }
        }
        assert!(seen.into_iter().all(|v| v));
        Ok(())
    })
}

#[test]
fn network_adapter_hits_stay_within_scrolled_list() -> Result<(), Box<dyn std::error::Error>> {
    with_render_window(1240, 780, |hwnd| {
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.resize(1240, 780, 96);
        ui.set_active_tab(ActiveTab::Performance);
        ui.active_metric = PerfMetric::Network;
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            processes: vec![],
            ports: vec![],
            summary: velt_core::SystemSummary {
                net_adapters: (0..20)
                    .map(|luid| velt_core::NetworkAdapterSample {
                        luid,
                        name: format!("网卡{luid}"),
                        description: String::new(),
                        is_hardware: true,
                        is_default_egress: false,
                        rx_bytes_per_sec: 0,
                        tx_bytes_per_sec: 0,
                        link_speed_bps: 1_000_000_000,
                    })
                    .collect(),
                ..Default::default()
            },
        }));
        ui.paint(hwnd, &state);
        ui.list_scroll.offset = 15.0;
        ui.list_scroll.target = 15.0;
        assert_warmed_no_alloc(|| ui.paint(hwnd, &state));
        let view = ui.list_scroll.viewport;
        let mut count = 0;
        for hit in &ui.hit_regions {
            if let UiAction::SelectNetAdapter(Some(_)) = hit.action {
                count += 1;
                assert!(hit.rect.y >= view.y && hit.rect.y + hit.rect.h <= view.y + view.h + 0.01);
            }
        }
        assert!(count > 0);
        Ok(())
    })
}
