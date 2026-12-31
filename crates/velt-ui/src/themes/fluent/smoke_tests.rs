//! Smoke tests: every Fluent page and the Velt+ switch curtain must paint
//! without panicking at typical window sizes (debug + release).

use crate::themes::ThemeId;
use crate::{ActiveTab, UiAction, VeltUi};
use velt_state::AppState;

/// Vertical center of the grouped Fluent navigation rows at the 780px smoke size.
fn fluent_nav_row_y(index: usize, height: f32) -> f32 {
    if index >= 7 {
        return height - 4.0 - 18.0;
    }
    let top = 48.0 + 4.0;
    // Group 0 (Monitor): heading 24px, rows 0..=1.
    if index <= 1 {
        return top + 24.0 + index as f32 * 40.0 + 18.0;
    }
    // Group 1 (Manage): 8px group gap + 24px heading, rows 2..=6.
    let manage_top = top + 24.0 + 2.0 * 40.0 + 8.0 + 24.0;
    manage_top + (index - 2) as f32 * 40.0 + 18.0
}

#[test]
fn sidebar_state_round_trips_through_fluent_and_neutral_layout() {
    let mut ui = VeltUi::new(96).unwrap();
    ui.resize(1280, 780, 96);
    ui.set_theme_id(ThemeId::Fluent);
    ui.set_sidebar_state(2);
    assert_eq!(ui.sidebar_state(), 2);
    assert!(!ui.fluent.nav_is_wide(1280.0));
    ui.set_sidebar_state(1);
    assert_eq!(ui.sidebar_state(), 1);
    assert!(ui.fluent.nav_is_wide(1280.0));
    ui.set_sidebar_state(0);
    assert_eq!(ui.sidebar_state(), 0);
    #[cfg(feature = "theme-neutral")]
    {
        ui.set_theme_id(ThemeId::Neutral);
        ui.set_sidebar_state(2);
        assert_eq!(ui.sidebar_state(), 2);
        assert!(!ui.neutral.nav_is_wide(1280.0));
    }
}

#[test]
fn fluent_titlebar_search_is_direct_and_widget_hide_is_reachable() {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: The built-in STATIC class creates a hidden popup owned by this test thread.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltFluentSearch"),
            WS_POPUP,
            0,
            0,
            1280,
            780,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let state = AppState::new();
    let mut ui = VeltUi::new(96).unwrap();
    ui.set_render_preference(crate::painter::RenderPreference::Software);
    ui.resize(1280, 780, 96);
    ui.set_theme_id(ThemeId::Fluent);
    ui.set_active_tab(ActiveTab::Processes);
    ui.paint(hwnd, &state);

    let mut direct_search = false;
    let mut palette_in_titlebar = false;
    for x in (300..1000).step_by(4) {
        match ui.hit_test(x as f32, 24.0) {
            UiAction::FocusSearch => direct_search = true,
            UiAction::OpenPalette => palette_in_titlebar = true,
            _ => {}
        }
    }
    assert!(
        direct_search,
        "Fluent titlebar search must be a direct text field"
    );
    assert!(
        !palette_in_titlebar,
        "command palette must not open from titlebar search"
    );

    for tab in [
        ActiveTab::Performance,
        ActiveTab::MemoryCleaner,
        ActiveTab::Startup,
    ] {
        ui.set_active_tab(tab);
        ui.resize(1280, 780, 96);
        ui.paint(hwnd, &state);
        let command = ui
            .hit_regions
            .iter()
            .find(|hit| hit.action == UiAction::OpenPalette)
            .expect("non-filter page has an explicit command entry point")
            .rect;
        assert_eq!(
            ui.hit_test(command.x + command.w * 0.5, command.y + command.h * 0.5),
            UiAction::OpenPalette
        );
        assert!(
            !ui.hit_regions
                .iter()
                .any(|hit| hit.action == UiAction::FocusSearch)
        );
    }

    for tab in [ActiveTab::Processes, ActiveTab::Users, ActiveTab::Services] {
        ui.set_active_tab(tab);
        for width in [1280, 720] {
            ui.set_sidebar_state(1);
            ui.fluent.nav_init = false;
            ui.resize(width, 780, 96);
            ui.paint(hwnd, &state);
            let boxes: Vec<_> = ui
                .hit_regions
                .iter()
                .filter(|hit| hit.action == UiAction::FocusSearch)
                .collect();
            assert_eq!(boxes.len(), 1, "{tab:?}, {width}px");
            let r = boxes[0].rect;
            assert_eq!(
                ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5),
                UiAction::FocusSearch
            );
            assert_eq!(r.y < ui.header_rect.h, width > 720);
        }
    }
    ui.resize(1280, 780, 96);
    ui.set_active_tab(ActiveTab::Settings);
    ui.apply_fluent_action(&UiAction::FluentSettingsCat(1));
    ui.paint(hwnd, &state);
    let mut hide_reachable = false;
    for y in (120..260).step_by(4) {
        for x in (300..1260).step_by(8) {
            if matches!(
                ui.hit_test(x as f32, y as f32),
                UiAction::ToggleFloatingPill
            ) {
                hide_reachable = true;
                break;
            }
        }
        if hide_reachable {
            break;
        }
    }
    assert!(
        hide_reachable,
        "Fluent widget category must expose hide/show without scrolling"
    );

    // SAFETY: Painting has finished; this thread owns the temporary window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn fluent_paint_all_tabs_and_switch_curtain_do_not_panic() {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: The built-in STATIC class creates a hidden popup owned by this test thread.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltFluentSmoke"),
            WS_POPUP,
            0,
            0,
            1280,
            780,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let state = AppState::new();
    let mut ui = VeltUi::new(96).unwrap();
    ui.set_render_preference(crate::painter::RenderPreference::Software);
    ui.resize(1280, 780, 96);
    ui.set_theme_id(ThemeId::Fluent);
    assert!(ui.is_fluent());

    for tab in [
        ActiveTab::Processes,
        ActiveTab::Performance,
        ActiveTab::Startup,
        ActiveTab::Users,
        ActiveTab::Services,
        ActiveTab::Hunter,
        ActiveTab::MemoryCleaner,
        ActiveTab::Settings,
    ] {
        ui.set_active_tab(tab);
        for _ in 0..3 {
            ui.tick_animations(&state);
            ui.paint(hwnd, &state);
        }
        // The left nav must stay clickable from every page.
        let nav_tabs = [
            ActiveTab::Processes,
            ActiveTab::Performance,
            ActiveTab::Startup,
            ActiveTab::Users,
            ActiveTab::Services,
            ActiveTab::Hunter,
            ActiveTab::MemoryCleaner,
            ActiveTab::Settings,
        ];
        for (i, nt) in nav_tabs.iter().enumerate() {
            let ny = fluent_nav_row_y(i, 780.0);
            let nx = 110.0_f32;
            let hit = ui.hit_test(nx, ny);
            assert!(
                matches!(hit, UiAction::SelectTab(t) if t == *nt),
                "on {:?}: nav {:?} at ({nx},{ny}) hit {hit:?}",
                tab,
                nt
            );
        }
    }

    ui.set_active_tab(ActiveTab::Settings);
    for cat in 0..6usize {
        ui.apply_fluent_action(&UiAction::FluentSettingsCat(cat));
        ui.paint(hwnd, &state);
    }
    ui.apply_fluent_action(&UiAction::FluentSettingsHome);
    ui.paint(hwnd, &state);

    // Every left-nav item must stay clickable (no later overlay hit may cover it).
    let nav_tabs = [
        ActiveTab::Processes,
        ActiveTab::Performance,
        ActiveTab::Startup,
        ActiveTab::Users,
        ActiveTab::Services,
        ActiveTab::Hunter,
        ActiveTab::MemoryCleaner,
        ActiveTab::Settings,
    ];
    for (i, tab) in nav_tabs.iter().enumerate() {
        let x = 110.0_f32;
        let y = fluent_nav_row_y(i, 780.0);
        let hit = ui.hit_test(x, y);
        assert!(
            matches!(hit, UiAction::SelectTab(t) if t == *tab),
            "nav item {:?} at ({x},{y}) hit {hit:?}",
            tab
        );
    }

    // Every page transition must settle its 60fps animation loop so the app
    // timer can stop when the user is idle.
    for tab in [
        ActiveTab::Processes,
        ActiveTab::Performance,
        ActiveTab::Startup,
        ActiveTab::Users,
        ActiveTab::Services,
        ActiveTab::Hunter,
        ActiveTab::MemoryCleaner,
        ActiveTab::Settings,
    ] {
        ui.set_active_tab(tab);
        ui.paint(hwnd, &state);
        let mut settled = false;
        for _ in 0..400 {
            let (active, _) = ui.tick_animations(&state);
            if !active {
                settled = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        assert!(settled, "Fluent {:?} animations never settle", tab);
    }

    // Layout adaptivity: compact nav (1000px), minimal overlay nav (680px) and
    // a large window must all paint and settle without panicking or spinning.
    for (w, h) in [(1000u32, 700u32), (680, 700), (1600, 900)] {
        ui.resize(w, h, 96);
        for tab in [
            ActiveTab::Processes,
            ActiveTab::Performance,
            ActiveTab::Startup,
            ActiveTab::Users,
            ActiveTab::Services,
            ActiveTab::Hunter,
            ActiveTab::MemoryCleaner,
            ActiveTab::Settings,
        ] {
            ui.set_active_tab(tab);
            ui.paint(hwnd, &state);
            let mut settled = false;
            for _ in 0..400 {
                let (active, _) = ui.tick_animations(&state);
                if !active {
                    settled = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            assert!(settled, "Fluent {:?} at {w}x{h} never settles", tab);
        }
    }
    ui.resize(1280, 780, 96);

    // Switch curtain: Fluent -> Velt -> Fluent, crossing the settle point.
    ui.set_motion_enabled(true);
    ui.begin_theme_switch(ThemeId::VeltPaper);
    assert!(ui.theme_switch_active());
    ui.paint(hwnd, &state);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    ui.tick_animations(&state);
    assert_eq!(ui.theme_id(), ThemeId::VeltPaper);
    ui.paint(hwnd, &state);

    ui.begin_theme_switch(ThemeId::Fluent);
    ui.paint(hwnd, &state);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    ui.tick_animations(&state);
    assert_eq!(ui.theme_id(), ThemeId::Fluent);
    ui.paint(hwnd, &state);

    // SAFETY: Painting has finished; this thread owns the temporary window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[test]
fn fluent_widget_and_taskbar_content_controls_match_paper() -> Result<(), Box<dyn std::error::Error>>
{
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: The built-in STATIC class creates a hidden popup owned by this test thread.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltFluentContent"),
            WS_POPUP,
            0,
            0,
            1280,
            2200,
            None,
            None,
            None,
            None,
        )?
    };
    let state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(crate::painter::RenderPreference::Software);
    ui.resize(1280, 2200, 96);
    ui.set_theme_id(ThemeId::Fluent);
    ui.set_active_tab(ActiveTab::Settings);

    for (cat, is_taskbar, mask) in [
        (1usize, false, velt_core::FLOATING_SUPPORTED_METRICS),
        (2usize, true, velt_core::TASKBAR_SUPPORTED_METRICS),
    ] {
        ui.apply_fluent_action(&UiAction::FluentSettingsCat(cat));
        ui.paint(hwnd, &state);

        let layout = ui
            .metric_order_card
            .expect("Fluent metric order card must cache its layout");
        assert_eq!(layout.is_taskbar, is_taskbar);
        assert_eq!(layout.row_count, mask.count_ones() as usize);

        let visible: Vec<velt_core::WidgetMetric> = ui
            .widget_metric_order
            .as_slice()
            .iter()
            .copied()
            .filter(|m| (m.bit() & mask) != 0)
            .collect();
        assert_eq!(visible.len(), layout.row_count);
        for (idx, metric) in visible.iter().enumerate() {
            assert_eq!(layout.metrics[idx], *metric);
            let action = if is_taskbar {
                UiAction::ToggleTaskbarDisplayMetric(metric.bit())
            } else {
                UiAction::ToggleFloatingPillMetric(metric.bit())
            };
            assert!(
                ui.hit_regions.iter().any(|h| h.action == action),
                "Fluent category {cat} missing metric visibility toggle for {metric:?}"
            );
        }
        for order in [
            velt_core::NetSpeedOrder::UploadTop,
            velt_core::NetSpeedOrder::DownloadTop,
        ] {
            assert!(
                ui.hit_regions
                    .iter()
                    .any(|h| h.action == UiAction::SetWidgetNetSpeedOrder(order)),
                "Fluent category {cat} missing net-speed order control {order:?}"
            );
        }
        if is_taskbar {
            for style in [
                velt_core::TrayIconStyle::AppIcon,
                velt_core::TrayIconStyle::Sparkline,
                velt_core::TrayIconStyle::Bar,
                velt_core::TrayIconStyle::Number,
            ] {
                assert!(
                    ui.hit_regions
                        .iter()
                        .any(|h| h.action == UiAction::SetTrayIconStyle(style)),
                    "Fluent taskbar category missing tray icon style {style:?}"
                );
            }
        }

        let grip_x = layout.grip_end_x - 4.0;
        let row0_y = layout.card.y + layout.row_h * 0.5;
        let row2_y = layout.card.y + layout.row_h * 2.6;
        assert!(ui.start_metric_order_drag(grip_x, row0_y));
        assert!(ui.is_metric_order_drag_active());
        assert!(ui.update_metric_order_drag(row2_y));
        let action = ui.finish_metric_order_drag(row2_y);
        assert_eq!(
            action,
            UiAction::ReorderWidgetMetric {
                metric: visible[0],
                target_visible_idx: 2,
                is_taskbar,
            }
        );
    }

    // SAFETY: Painting has finished; this thread owns the temporary window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}
