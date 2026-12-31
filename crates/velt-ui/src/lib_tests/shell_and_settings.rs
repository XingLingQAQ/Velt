//! Shell header, settings and startup interaction tests for the Velt UI root.

use super::*;

#[test]
fn header_controls_never_overlap_across_window_sizes() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WS_POPUP,
    };
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt header overlap test"),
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
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);

        for (w, h) in [
            (480, 480),
            (600, 480),
            (720, 480),
            (800, 480),
            (826, 520),
            (872, 520),
            (960, 540),
            (1240, 780),
        ] {
            // SAFETY: hwnd is valid and owned by this test.
            unsafe {
                SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER)?;
            }
            ui.resize(w as u32, h as u32, 96);
            for tab in [
                ActiveTab::Settings,
                ActiveTab::Processes,
                ActiveTab::Performance,
                ActiveTab::Hunter,
            ] {
                ui.set_active_tab(tab);
                ui.set_focused_input(FocusedInput::Search);
                for scale in [95, 100, 110] {
                    ui.set_font_scale_pct(scale);
                    ui.paint(hwnd, &state);
                    if ui.uses_left_nav() {
                        let header = ui.header_rect;
                        let tools = ui
                            .hit_regions
                            .iter()
                            .filter(|h| {
                                h.rect.y >= header.y && h.rect.y + h.rect.h <= header.y + header.h
                            })
                            .collect::<Vec<_>>();
                        assert!(!tools.is_empty());
                        for (idx, a) in tools.iter().enumerate() {
                            for b in &tools[idx + 1..] {
                                assert!(
                                    !rects_overlap(a.rect, b.rect),
                                    "{w} {:?} overlaps {:?}",
                                    a.action,
                                    b.action
                                );
                            }
                        }
                    } else if w >= 600 {
                        assert!(
                            ui.search_text_rect.w >= 36.,
                            "hidden editor: {w} {tab:?} {scale}"
                        );
                        let pal = ui
                            .hit_regions
                            .iter()
                            .find(|h| h.action == UiAction::OpenPalette)
                            .expect("Ctrl+K palette trigger");
                        assert!(
                            pal.rect.w
                                >= ui
                                    .painter
                                    .measure_text_width("Ctrl+K", FontStyle::SmallMono)
                        );
                        assert!(ui.search_text_rect.x + ui.search_text_rect.w <= pal.rect.x);
                    }
                }
                for i in 0..ui.header_control_rects.len() {
                    for j in (i + 1)..ui.header_control_rects.len() {
                        let a = ui.header_control_rects[i];
                        let b = ui.header_control_rects[j];
                        assert!(
                            !rects_overlap(a, b),
                            "Header overlap at {w}x{h} on {tab:?}: {a:?} vs {b:?}"
                        );
                    }
                }
            }
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn settings_hit_regions_never_overlap_across_window_sizes() -> Result<(), Box<dyn std::error::Error>>
{
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WS_POPUP,
    };
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt settings overlap test"),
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
        let mut ui = VeltUi::new(96)?;
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::Settings);

        for (w, h) in [(720, 480), (826, 520), (992, 624), (1240, 780)] {
            // SAFETY: hwnd is valid and owned by this test.
            unsafe {
                SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER)?;
            }
            ui.resize(w as u32, h as u32, 96);
            ui.list_scroll.offset = 0.0;
            ui.list_scroll.target = 0.0;
            ui.paint(hwnd, &state);
            for i in 0..ui.hit_regions.len() {
                for j in (i + 1)..ui.hit_regions.len() {
                    let a = ui.hit_regions[i].rect;
                    let b = ui.hit_regions[j].rect;
                    assert!(
                        !rects_overlap(a, b),
                        "Settings HitRegion overlap at {w}x{h} (top): {:?} ({a:?}) vs {:?} ({b:?})",
                        ui.hit_regions[i].action,
                        ui.hit_regions[j].action
                    );
                }
            }
            ui.scroll_to_edge(true, 0);
            ui.paint(hwnd, &state);
            for i in 0..ui.hit_regions.len() {
                for j in (i + 1)..ui.hit_regions.len() {
                    let a = ui.hit_regions[i].rect;
                    let b = ui.hit_regions[j].rect;
                    assert!(
                        !rects_overlap(a, b),
                        "Settings HitRegion overlap at {w}x{h} (bottom): {:?} ({a:?}) vs {:?} ({b:?})",
                        ui.hit_regions[i].action,
                        ui.hit_regions[j].action
                    );
                }
            }
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn titlebar_pin_tray_trim_and_hardware_accel_toggles_work() -> Result<(), Box<dyn std::error::Error>>
{
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt pin and render toggle test"),
            WS_POPUP,
            0,
            0,
            960,
            640,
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
        ui.set_active_tab(ActiveTab::Settings);
        ui.resize(960, 1200, 96);
        ui.always_on_top = true;
        ui.paint(hwnd, &state);

        let pin = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::ToggleAlwaysOnTop)
            .map(|h| h.rect)
            .ok_or("missing titlebar pin hit region")?;
        assert_eq!(
            ui.hit_test(pin.x + pin.w * 0.5, pin.y + pin.h * 0.5),
            UiAction::ToggleAlwaysOnTop
        );

        ui.set_settings_category(5);
        ui.paint(hwnd, &state);
        assert!(
            ui.hit_regions
                .iter()
                .any(|h| h.action == UiAction::ToggleHardwareAcceleration)
        );
        assert_eq!(ui.painter.render_preference(), RenderPreference::Software);

        ui.set_render_preference(RenderPreference::Auto);
        assert_eq!(ui.painter.render_preference(), RenderPreference::Auto);

        ui.release_gpu_resources();
        assert!(ui.proc_cache_key.is_none());
        Ok(())
    })();
    // SAFETY: all paint calls finished and this test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn settings_category_pages_switch_cleanly_and_reset_scroll()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt settings category test"),
            WS_POPUP,
            0,
            0,
            960,
            560,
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
        ui.set_active_tab(ActiveTab::Settings);
        ui.resize(960, 560, 96);
        ui.paint(hwnd, &state);

        // General settings exceed the viewport at this height.
        assert!(ui.scroll(-2.0, 0));
        assert!(ui.list_scroll.target > 0.0);
        let _ = ui.tick_animations(&state);
        assert!(ui.list_scroll.offset > 0.0);

        for (idx, expected_action) in [
            (5usize, UiAction::SetAutostartStrategy(0)),
            (4, UiAction::RecordGlobalHotkey(0)),
            (3, UiAction::SetSampleInterval(1000)),
            (2, UiAction::ToggleTaskbarDisplay),
            (1, UiAction::ToggleFloatingPill),
            (0, UiAction::SetThemeDark(true)),
        ] {
            let category = if ui.is_fluent() {
                #[cfg(feature = "theme-fluent")]
                ui.apply_fluent_action(&UiAction::FluentSettingsHome);
                ui.paint(hwnd, &state);
                ui.list_scroll.offset = (idx as f32 * 82.0).min(ui.list_scroll.max_scroll());
                ui.list_scroll.target = ui.list_scroll.offset;
                ui.paint(hwnd, &state);
                UiAction::FluentSettingsCat(idx)
            } else if ui.is_neutral() {
                UiAction::NeutralSettingsCat(idx)
            } else {
                UiAction::JumpSettingsSection(idx)
            };
            let hr = ui
                .hit_regions
                .iter()
                .find(|h| h.action == category)
                .map(|h| h.rect)
                .ok_or_else(|| format!("missing settings category button {idx}"))?;
            let cx = hr.x + hr.w * 0.5;
            let cy = hr.y + hr.h * 0.5;
            assert_eq!(ui.hit_test(cx, cy), category);

            ui.set_settings_category(idx);
            assert_eq!(ui.settings_category, idx);
            assert_eq!(ui.list_scroll.offset, 0.0);
            assert_eq!(ui.list_scroll.target, 0.0);

            ui.paint(hwnd, &state);
            assert!(
                ui.hit_regions.iter().any(|h| h.action == expected_action),
                "category {idx} should render {expected_action:?}"
            );
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn startup_tab_scrolls_smoothly_when_items_exceed_viewport_without_bounce()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt startup scroll test"),
            WS_POPUP,
            0,
            0,
            960,
            560,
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
        ui.set_active_tab(ActiveTab::Startup);
        ui.resize(960, 560, 96);

        let items: Vec<StartupItem> = (0..32)
            .map(|i| StartupItem {
                id: format!("hkcu:{i}"),
                name: format!("App {i}"),
                command: format!(r#""C:\Program Files\App{i}\app.exe""#),
                source: StartupSource::RegistryCurrentUser,
                enabled: i % 2 == 0,
            })
            .collect();
        ui.set_startups(items);
        ui.paint(hwnd, &state);

        assert!(ui.list_scroll.content_h > ui.list_scroll.viewport.h);
        assert!(ui.list_scroll.thumb.h > 0.0);

        let vp = ui.list_scroll.viewport;
        let cx = vp.x + vp.w * 0.5;
        let cy = vp.y + vp.h * 0.5;
        assert!(ui.scroll_at(cx, cy, -2.0, 0));
        for _ in 0..600 {
            if !ui.tick_animations(&state).1 {
                break;
            }
        }
        let after_down = ui.list_scroll.offset;
        assert!(after_down > 0.0);

        // Repaint must not bounce scroll_offset back to 0.
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - after_down).abs() < 0.01);

        // Scroll to bottom and verify clamping at max_scroll without bounce.
        let max_scroll = (ui.list_scroll.content_h - ui.list_scroll.viewport.h).max(0.0);
        assert!(ui.scroll_at(cx, cy, -100.0, 0));
        for _ in 0..600 {
            if !ui.tick_animations(&state).1 {
                break;
            }
        }
        assert!((ui.list_scroll.offset - max_scroll).abs() < 0.01);
        ui.paint(hwnd, &state);
        assert!((ui.list_scroll.offset - max_scroll).abs() < 0.01);

        // Scroll back up to top.
        assert!(ui.scroll_at(cx, cy, 100.0, 0));
        for _ in 0..600 {
            if !ui.tick_animations(&state).1 {
                break;
            }
        }
        assert_eq!(ui.list_scroll.offset, 0.0);
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

#[test]
fn startup_tab_add_button_hit_test_and_hkcu_context_menu_delete()
-> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; the test owns this hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt startup add/delete test"),
            WS_POPUP,
            0,
            0,
            960,
            560,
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
        ui.set_active_tab(ActiveTab::Startup);
        ui.resize(960, 560, 96);
        ui.set_startups(vec![
            StartupItem {
                id: "hkcu".to_owned(),
                name: "UserApp".to_owned(),
                command: r"C:\Tools\user.exe".to_owned(),
                source: StartupSource::RegistryCurrentUser,
                enabled: true,
            },
            StartupItem {
                id: "hklm".to_owned(),
                name: "SystemApp".to_owned(),
                command: r"C:\Windows\sys.exe".to_owned(),
                source: StartupSource::RegistryLocalMachine,
                enabled: true,
            },
        ]);
        ui.paint(hwnd, &state);

        let add_rect = ui
            .hit_regions
            .iter()
            .find(|h| h.action == UiAction::AddStartupItem)
            .map(|h| h.rect)
            .ok_or("missing + 添加启动项 button hit region")?;
        assert_eq!(
            ui.hit_test(add_rect.x + add_rect.w * 0.5, add_rect.y + add_rect.h * 0.5),
            UiAction::AddStartupItem
        );

        assert_eq!(ui.rclick_regions.len(), 2);
        let r0 = ui.rclick_regions[0].rect;
        assert!(ui.open_context_menu_at(r0.x + 12.0, r0.y + 12.0));
        assert!(ui.context_menu.items.iter().any(
                |item| matches!(&item.action, UiAction::RequestDeleteStartup(id) if id.as_ref() == "hkcu")
            ));
        // Refreshing startups without the anchored id safely cancels the open context menu.
        ui.set_startups(vec![StartupItem {
            id: "hklm".to_owned(),
            name: "SystemApp".to_owned(),
            command: r"C:\Tools\sys.exe".to_owned(),
            source: StartupSource::RegistryLocalMachine,
            enabled: true,
        }]);
        assert!(!ui.is_context_menu_open());
        ui.close_context_menu();

        let r1 = ui.rclick_regions[1].rect;
        assert!(ui.open_context_menu_at(r1.x + 12.0, r1.y + 12.0));
        assert!(
            !ui.context_menu
                .items
                .iter()
                .any(|item| matches!(item.action, UiAction::DeleteStartupItem(_)))
        );
        Ok(())
    })();
    // SAFETY: all rendering has finished; this test owns hwnd.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}
