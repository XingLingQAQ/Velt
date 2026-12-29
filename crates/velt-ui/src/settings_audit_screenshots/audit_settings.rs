//! Settings audit screenshot renderers (round 1 and round 3).

use super::*;

#[test]
#[ignore = "Manual offscreen Direct2D+WIC visual audit screenshot generator"]
fn render_settings_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());

    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = output_dir();
    std::fs::create_dir_all(&out_dir)?;

    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.active_tab = ActiveTab::Settings;
    ui.tab_fade = 1.0;
    ui.floating_pill_enabled = true;
    ui.rules = build_sample_rules();

    // 01: Appearance and typography
    ui.settings_category = 0;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("01_appearance.png"))?;

    // 02-05: Floating pill (4 styles at top)
    ui.settings_category = 1;
    for (style, filename) in [
        (PillStyle::Compact, "02_float_capsule.png"),
        (PillStyle::Card, "03_float_panel.png"),
        (PillStyle::Micro, "04_float_bar.png"),
        (PillStyle::Ring, "05_float_ring.png"),
    ] {
        ui.floating_pill_style = style as u8;
        ui.list_scroll.reset();
        render_frame_to_png(&wic, &mut ui, &state, &out_dir.join(filename))?;
    }

    // 06: Floating pill (bottom: 4 cards + surface + metrics + interactions)
    ui.floating_pill_style = PillStyle::Ring as u8;
    let max_scroll = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = max_scroll;
    ui.list_scroll.target = max_scroll;
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("06_float_bottom.png"))?;

    // 07: Taskbar and tray
    ui.settings_category = 2;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("07_taskbar_tray.png"))?;

    // 08: Monitoring and automation (top)
    ui.settings_category = 3;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("08_monitor_top.png"))?;

    // 09: Monitoring and automation (bottom with Watchdog rules)
    let monitor_max = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = monitor_max;
    ui.list_scroll.target = monitor_max;
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("09_monitor_bottom.png"),
    )?;

    // 10: Hotkeys and interaction
    ui.settings_category = 4;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("10_hotkeys.png"))?;

    // 11: System and configuration
    ui.settings_category = 5;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("11_system.png"))?;

    println!("Rendered 11 screenshots to {}", out_dir.display());
    Ok(())
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC round3 audit screenshot generator"]
fn render_round3_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());

    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let out_dir = output_dir().with_file_name("audit_round3");
    std::fs::create_dir_all(&out_dir)?;

    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.floating_pill_enabled = true;
    ui.rules = build_sample_rules();

    // Compute a Unix timestamp whose local HH:MM:SS is exactly 01:50:42
    let target_hms: i64 = 3600 + 50 * 60 + 42;
    let base_day: i64 = 1_765_497_600; // 2026-12-12 00:00:00 UTC
    let offset = velt_core::local_utc_offset_secs(base_day as u64);
    let last_check_ts = (base_day + target_hms - offset) as u64;

    ui.last_update_check = Some(last_check_ts);
    ui.update_status = crate::UpdateStatus::Available {
        latest_tag: "v0.2.9".to_owned(),
        html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v0.2.9".to_owned(),
        download_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/velt-v0.2.9-x64.exe"
                .to_owned(),
        ),
        sha256sums_url: Some(
            "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/SHA256SUMS.txt"
                .to_owned(),
        ),
        summary: "优化版本与更新中心及启动自动检测 · 还原轻盈空心侧边栏图标与任务栏胶囊样式"
            .to_owned(),
        asset_size_bytes: Some(5_033_164), // 4.8 MB
        published_at: Some("2026-12-12T01:40:00Z".to_owned()),
        prerelease: Some(false),
        skipped: false,
    };

    // 01: Settings - System and configuration (bottom, version/update card fully visible)
    ui.active_tab = ActiveTab::Settings;
    ui.settings_category = 5;
    ui.update_popup_visible = false;
    ui.list_scroll.reset();
    // First frame computes scroll bounds, then scroll to bottom
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("01_update_center_available.png"),
    )?;
    let max_scroll = ui.list_scroll.max_scroll();
    ui.list_scroll.offset = max_scroll;
    ui.list_scroll.target = max_scroll;
    render_frame_to_png(
        &wic,
        &mut ui,
        &state,
        &out_dir.join("01_update_center_available.png"),
    )?;

    // 02: Main window bottom-right "Velt update available" popup
    ui.active_tab = ActiveTab::Performance;
    ui.update_popup_visible = true;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("02_update_popup.png"))?;

    // 03: Full left sidebar (verify Services and outline icons for Ports, Memory, Settings)
    ui.active_tab = ActiveTab::Performance;
    ui.update_popup_visible = false;
    ui.list_scroll.reset();
    render_frame_to_png(&wic, &mut ui, &state, &out_dir.join("03_sidebar_icons.png"))?;

    println!(
        "Rendered 3 round3 audit screenshots to {}",
        out_dir.display()
    );
    Ok(())
}
