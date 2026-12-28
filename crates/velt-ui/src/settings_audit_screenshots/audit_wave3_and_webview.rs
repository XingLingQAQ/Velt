//! Wave 3 onboarding and WebView2 host audit screenshots.

use super::*;

#[test]
#[ignore = "Manual offscreen Direct2D+WIC Wave 3 English & Onboarding visual audit"]
fn render_wave3_onboarding_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

    let prev_lang = current_lang();
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());
    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out_dir = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir)
        .join("target")
        .join("wave3_audit");
    std::fs::create_dir_all(&out_dir)?;

    let mb: u64 = 1024 * 1024;
    let make_proc = |pid: u32,
                     name: &str,
                     desc: &str,
                     cat: velt_core::ProcessCategory,
                     grp: velt_core::ProcessGroup,
                     cpu: f32,
                     gpu: f32,
                     mem_mb: u64,
                     disk: u64,
                     net: u64,
                     threads: u32,
                     eco: bool| velt_core::ProcessSample {
        pid,
        ppid: 1000,
        name: name.into(),
        group: grp,
        cpu_percent: cpu,
        private_working_set: mem_mb * mb,
        working_set_size: mem_mb * mb,
        disk_bytes_per_sec: disk,
        net_bps: net,
        threads,
        handles: threads * 18,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: (mem_mb + 120) * mb,
        kernel_percent: cpu * 0.25,
        user_percent: cpu * 0.75,
        read_total_bytes: 200 * mb,
        write_total_bytes: 60 * mb,
        create_time: 133_800_000_000_000_000 + i64::from(pid),
        exe_path: Arc::from(format!("C:\\Apps\\{name}")),
        file_description: Arc::from(desc),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".into(),
        integrity: "Medium".into(),
        is_efficiency_mode: eco,
        is_hung: false,
        has_visible_window: cat == velt_core::ProcessCategory::App,
        category: cat,
        gpu_percent: gpu,
        context_switches: 900,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from("1.0.0"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };

    let mut state = build_realistic_state();
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state")
        .summary
        .clone();
    state.apply_snapshot(Arc::new(SystemSnapshot {
        timestamp_ms: 1_765_000_030_000,
        summary: base_summary,
        processes: vec![
            make_proc(
                4210,
                "Code.exe",
                "Visual Studio Code",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                8.4,
                2.1,
                1480,
                2_400_000,
                128_000,
                42,
                false,
            ),
            make_proc(
                8120,
                "chrome.exe",
                "Google Chrome",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                5.2,
                4.5,
                2140,
                940_000,
                1_420_000,
                56,
                false,
            ),
            make_proc(
                10412,
                "rust-analyzer.exe",
                "Rust Language Server",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                12.6,
                0.0,
                1920,
                4_100_000,
                0,
                24,
                false,
            ),
            make_proc(
                2884,
                "explorer.exe",
                "Windows Explorer",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::System,
                1.1,
                0.8,
                196,
                120_000,
                0,
                74,
                false,
            ),
            make_proc(
                6320,
                "Spotify.exe",
                "Spotify",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.9,
                0.3,
                312,
                0,
                48_000,
                18,
                true,
            ),
        ],
        ports: Vec::new(),
    }));

    const W: u32 = 1280;
    const H: u32 = 800;

    // 1. English main UI - Processes (Light)
    set_current_lang(ResolvedLang::EnUs);
    let mut ui = VeltUi::new(96)?;
    ui.tab_fade = 1.0;
    ui.theme = crate::theme::Theme::light();
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    ui.active_tab = ActiveTab::Processes;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("01_en_processes_light.png"),
    )?;

    // 2a. English main UI - Settings Appearance (Language picker, Light)
    ui.active_tab = ActiveTab::Settings;
    ui.set_settings_category(0);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("02a_en_settings_appearance_light.png"),
    )?;

    // 2b. English main UI - Settings System & Config (Re-run Setup Guide, Light)
    ui.set_settings_category(5);
    ui.list_scroll.offset = 240.0;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("02b_en_settings_system_light.png"),
    )?;
    ui.list_scroll.offset = 0.0;

    // 3. Onboarding Step 1 (Simplified Chinese, Light)
    set_current_lang(ResolvedLang::ZhCn);
    ui.active_tab = ActiveTab::Processes;
    ui.theme = crate::theme::Theme::light();
    ui.theme_follow_system = true;
    ui.set_language(Language::Auto, ResolvedLang::ZhCn);
    ui.open_onboarding();
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("03_onboarding_step1_zh_light.png"),
    )?;

    // 4. Onboarding Step 1 (English, Light)
    set_current_lang(ResolvedLang::EnUs);
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    ui.theme_follow_system = false;
    ui.theme = crate::theme::Theme::light();
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("04_onboarding_step1_en_light.png"),
    )?;

    // 5. Onboarding Step 2 (English, Light)
    ui.onboarding_next_step();
    ui.is_elevated = false;
    ui.default_run_as_admin = false;
    ui.ifeo_enabled = false;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("05_onboarding_step2_en_light.png"),
    )?;

    // 6. Onboarding Step 3 (English, Dark)
    ui.onboarding_next_step();
    ui.theme = crate::theme::Theme::dark();
    ui.floating_pill_enabled = true;
    ui.taskbar_display_enabled = false;
    ui.sample_interval_ms = 1000;
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("06_onboarding_step3_en_dark.png"),
    )?;

    set_current_lang(prev_lang);
    println!("Rendered Wave 3 audit screenshots to {}", out_dir.display());
    Ok(())
}

#[test]
#[ignore]
fn render_webview2_host_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

    let prev_lang = current_lang();
    // SAFETY: STA COM initialization paired with ComGuard drop on this test thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr.is_ok());
    // SAFETY: COM is initialized on this thread; CLSID_WICImagingFactory is a standard system class.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("target")
        .join("webview2_audit");
    std::fs::create_dir_all(&out_dir)?;

    let mb: u64 = 1024 * 1024;
    let make_proc = |pid: u32,
                     ppid: u32,
                     name: &str,
                     desc: &str,
                     exe: &str,
                     cat: velt_core::ProcessCategory,
                     grp: velt_core::ProcessGroup,
                     cpu: f32,
                     mem_mb: u64,
                     role: &str| velt_core::ProcessSample {
        pid,
        ppid,
        name: name.into(),
        group: grp,
        cpu_percent: cpu,
        private_working_set: mem_mb * mb,
        working_set_size: mem_mb * mb,
        disk_bytes_per_sec: 120 * 1024,
        net_bps: 0,
        threads: 18,
        handles: 420,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: (mem_mb + 64) * mb,
        kernel_percent: cpu * 0.25,
        user_percent: cpu * 0.75,
        read_total_bytes: 90 * mb,
        write_total_bytes: 25 * mb,
        create_time: 133_800_000_000_000_000 + i64::from(pid),
        exe_path: Arc::from(exe),
        file_description: Arc::from(desc),
        window_title: String::new(),
        subprocess_role: if role.eq_ignore_ascii_case("Renderer") {
            Some(velt_core::SubprocessRole::Renderer)
        } else {
            None
        },
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".into(),
        integrity: "Medium".into(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: cat == velt_core::ProcessCategory::App,
        category: cat,
        gpu_percent: 0.4,
        context_switches: 400,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from("132.0.2957.115"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };

    let mut procs = vec![
        make_proc(
            1000,
            500,
            "ms-teams.exe",
            "Microsoft Teams",
            r"C:\Program Files\Teams\ms-teams.exe",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            3.2,
            420,
            "",
        ),
        make_proc(
            1001,
            1000,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            2.8,
            310,
            "",
        ),
        make_proc(
            1002,
            1001,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            1.6,
            245,
            "Renderer",
        ),
        make_proc(
            2000,
            500,
            "Notion.exe",
            "Notion",
            r"C:\Apps\Notion\Notion.exe",
            velt_core::ProcessCategory::App,
            velt_core::ProcessGroup::App,
            1.8,
            380,
            "",
        ),
        make_proc(
            2001,
            2000,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            1.4,
            195,
            "",
        ),
        make_proc(
            2002,
            2001,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            0.9,
            140,
            "GPU Process",
        ),
        make_proc(
            3001,
            9999,
            "msedgewebview2.exe",
            "Microsoft Edge WebView2",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            velt_core::ProcessCategory::Background,
            velt_core::ProcessGroup::Background,
            0.3,
            85,
            "",
        ),
    ];
    velt_core::resolve_webview_hosts(&mut procs);

    let mut state = build_realistic_state();
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state")
        .summary
        .clone();
    state.apply_snapshot(Arc::new(SystemSnapshot {
        timestamp_ms: 1_765_000_030_000,
        summary: base_summary,
        processes: procs,
        ports: Vec::new(),
    }));
    state.select_process(1001);

    let mut ui = VeltUi::new(96)?;
    ui.set_render_preference(crate::RenderPreference::Software);
    ui.active_tab = ActiveTab::Processes;
    ui.drawer_open = true;
    ui.drawer_progress = 1.0;

    // Distinct solid-color 16x16 host icons so icon reuse is visually obvious in PNGs.
    let make_icon = |r: u8, g: u8, b: u8| {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for _ in 0..(16 * 16) {
            rgba.extend_from_slice(&[r, g, b, 0xFF]);
        }
        velt_core::IconPixels {
            width: 16,
            height: 16,
            rgba,
        }
    };
    ui.accept_icon(
        r"C:\Program Files\Teams\ms-teams.exe",
        Some(make_icon(91, 95, 199)),
    );
    ui.accept_icon(r"C:\Apps\Notion\Notion.exe", Some(make_icon(32, 32, 32)));
    ui.accept_icon(
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
        Some(make_icon(0, 140, 215)),
    );

    const W: u32 = 1360;
    const H: u32 = 820;

    set_current_lang(ResolvedLang::ZhCn);
    ui.set_language(Language::ZhCn, ResolvedLang::ZhCn);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("webview2_processes_zh.png"),
    )?;

    set_current_lang(ResolvedLang::EnUs);
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    render_frame_to_png_sized(
        &wic,
        &mut ui,
        &state,
        W,
        H,
        &out_dir.join("webview2_processes_en.png"),
    )?;

    set_current_lang(prev_lang);
    println!("Rendered WebView2 screenshots to {}", out_dir.display());
    Ok(())
}
