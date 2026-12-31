//! Neutral theme smoke checks (compiled with the Velt+ switcher).

#[test]
fn neutral_theme_metadata() {
    use crate::themes::{ThemeId, ThemeStyle};
    assert_eq!(ThemeId::Neutral.id(), "neutral");
    assert_eq!(ThemeId::resolve_or_default("neutral"), ThemeId::Neutral);
    let t = crate::themes::Theme::for_theme(
        ThemeId::Neutral,
        crate::themes::ThemeMode::Light,
        crate::themes::AccentColor::Cobalt,
        None,
    );
    assert_eq!(t.style(), ThemeStyle::Neutral);
    assert!(ThemeStyle::Neutral.ignores_accent());
    assert!(ThemeStyle::Neutral.uses_left_nav());
}

#[test]
fn neutral_pages_render_offscreen() -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };

    let out = std::env::temp_dir().join("velt-neutral-smoke");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;

    // SAFETY: The guard balances a successful apartment initialization on this thread.
    let _com = crate::settings_audit_screenshots::ComGuard(
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok(),
    );
    let wic: IWICImagingFactory =
        // SAFETY: The WIC factory is used and dropped within this apartment.
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let state = velt_state::AppState::new();
    let mut ui = crate::VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    let tabs = [
        crate::ActiveTab::Processes,
        crate::ActiveTab::Performance,
        crate::ActiveTab::Startup,
        crate::ActiveTab::Users,
        crate::ActiveTab::Services,
        crate::ActiveTab::Hunter,
        crate::ActiveTab::MemoryCleaner,
        crate::ActiveTab::Settings,
    ];
    for (mi, mode) in [
        crate::themes::ThemeMode::Light,
        crate::themes::ThemeMode::Dark,
    ]
    .into_iter()
    .enumerate()
    {
        ui.theme = crate::themes::Theme::for_theme(
            crate::themes::ThemeId::Neutral,
            mode,
            crate::themes::AccentColor::Cobalt,
            None,
        );
        ui.reset_theme_layout();
        for (ti, tab) in tabs.iter().enumerate() {
            ui.set_active_tab(*tab);
            if *tab == crate::ActiveTab::Settings {
                ui.settings_category = 0;
            }
            let path = out.join(format!("{mi}_{ti}.png"));
            crate::settings_audit_screenshots::render_frame_to_png_sized(
                &wic, &mut ui, &state, 1280, 800, &path,
            )?;
            assert!(path.exists(), "missing {}", path.display());
        }
    }
    // Narrow-window minimal layout (no sidebar, full-bleed sheet).
    ui.theme = crate::themes::Theme::for_theme(
        crate::themes::ThemeId::Neutral,
        crate::themes::ThemeMode::Light,
        crate::themes::AccentColor::Cobalt,
        None,
    );
    ui.reset_theme_layout();
    for (ti, tab) in [crate::ActiveTab::Processes, crate::ActiveTab::Settings]
        .into_iter()
        .enumerate()
    {
        ui.set_active_tab(tab);
        if tab == crate::ActiveTab::Settings {
            ui.settings_category = 0;
        }
        let path = out.join(format!("minimal_{ti}.png"));
        crate::settings_audit_screenshots::render_frame_to_png_sized(
            &wic, &mut ui, &state, 700, 640, &path,
        )?;
        assert!(path.exists(), "missing {}", path.display());
    }
    Ok(())
}

#[test]
fn neutral_widget_and_taskbar_content_controls_work() -> Result<(), Box<dyn std::error::Error>> {
    use crate::themes::{AccentColor, Theme, ThemeId, ThemeMode};
    use crate::{ActiveTab, UiAction, VeltUi};
    use velt_state::AppState;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // SAFETY: The built-in STATIC class creates a hidden popup owned by this test thread.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("VeltNeutralContent"),
            WS_POPUP,
            0,
            0,
            1280,
            2400,
            None,
            None,
            None,
            None,
        )?
    };
    let state = AppState::new();
    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(crate::painter::RenderPreference::Software);
    ui.resize(1280, 2400, 96);
    ui.theme = Theme::for_theme(
        ThemeId::Neutral,
        ThemeMode::Light,
        AccentColor::Cobalt,
        None,
    );
    ui.reset_theme_layout();
    ui.set_active_tab(ActiveTab::Settings);

    for (cat, is_taskbar, mask) in [
        (1usize, false, velt_core::FLOATING_SUPPORTED_METRICS),
        (2usize, true, velt_core::TASKBAR_SUPPORTED_METRICS),
    ] {
        ui.set_settings_category(cat);
        ui.paint(hwnd, &state);

        let layout = ui
            .metric_order_card
            .expect("Neutral metric order card must cache its layout");
        assert_eq!(layout.is_taskbar, is_taskbar);
        assert_eq!(layout.row_count, mask.count_ones() as usize);

        let visible: Vec<velt_core::WidgetMetric> = ui
            .widget_metric_order
            .as_slice()
            .iter()
            .copied()
            .filter(|m| (m.bit() & mask) != 0)
            .collect();
        for metric in &visible {
            let action = if is_taskbar {
                UiAction::ToggleTaskbarDisplayMetric(metric.bit())
            } else {
                UiAction::ToggleFloatingPillMetric(metric.bit())
            };
            assert!(
                ui.hit_regions.iter().any(|h| h.action == action),
                "Neutral category {cat} missing metric visibility toggle for {metric:?}"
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
                "Neutral category {cat} missing net-speed order control {order:?}"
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
                    "Neutral taskbar category missing tray icon style {style:?}"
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
