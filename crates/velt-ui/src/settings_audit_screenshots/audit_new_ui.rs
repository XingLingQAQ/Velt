//! Full new-UI verification audit screenshots.

use super::*;

pub(super) fn showcase_state() -> AppState {
    let mut state = build_realistic_state();
    // Seed realistic processes & listening ports so tables & Inspector drawer are visually audited with real rows
    let mb = 1024 * 1024u64;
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
        user: Arc::from("XingLing"),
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
        command_line: Arc::from(format!("\"C:\\Apps\\{name}\" --profile=default")),
        file_version: Arc::from("1.0.0"),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    };
    let base_summary = state
        .latest
        .as_ref()
        .expect("realistic state")
        .summary
        .clone();
    let snap_with_procs = Arc::new(SystemSnapshot {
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
                8124,
                "chrome.exe",
                "Google Chrome",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                1.8,
                1.2,
                620,
                120_000,
                220_000,
                24,
                true,
            ),
            make_proc(
                5312,
                "rust-analyzer.exe",
                "Rust Language Server",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                12.6,
                0.0,
                1890,
                6_200_000,
                0,
                32,
                false,
            ),
            make_proc(
                3108,
                "velt.exe",
                "Velt System Monitor",
                velt_core::ProcessCategory::App,
                velt_core::ProcessGroup::App,
                0.4,
                0.8,
                38,
                0,
                0,
                12,
                false,
            ),
            make_proc(
                2044,
                "Docker Desktop.exe",
                "Docker Desktop",
                velt_core::ProcessCategory::Background,
                velt_core::ProcessGroup::Background,
                1.1,
                0.0,
                960,
                450_000,
                64_000,
                28,
                false,
            ),
            make_proc(
                716,
                "dwm.exe",
                "Desktop Window Manager",
                velt_core::ProcessCategory::Windows,
                velt_core::ProcessGroup::Background,
                0.9,
                3.4,
                184,
                0,
                0,
                18,
                false,
            ),
        ],
        ports: vec![
            velt_core::ListeningPort {
                protocol: velt_core::PortProtocol::Tcp,
                local_addr: "127.0.0.1".into(),
                local_port: 5173,
                state: "LISTEN",
                pid: 4210,
                process_name: "Code.exe".into(),
            },
            velt_core::ListeningPort {
                protocol: velt_core::PortProtocol::Tcp,
                local_addr: "0.0.0.0".into(),
                local_port: 8080,
                state: "LISTEN",
                pid: 2044,
                process_name: "Docker Desktop.exe".into(),
            },
        ],
    });
    // Apply twice with advanced timestamp so rows settle from LifecycleState::New into normal steady state
    state.apply_snapshot(Arc::clone(&snap_with_procs));
    let mut steady_snap = (*snap_with_procs).clone();
    steady_snap.timestamp_ms += 6_000;
    state.apply_snapshot(Arc::new(steady_snap));
    state.selected_process = Some((4210, 133_800_000_000_000_000 + 4210));
    // Seed rich history waves so Horizon curves & MiniWaves look authentic
    for i in 0..60 {
        let t = i as f32 * 0.22;
        state
            .cpu_history
            .push(28.0 + (t.sin() * 14.0 + (t * 0.43).cos() * 9.0).abs());
        state.mem_history.push(56.0 + (t * 0.3).sin() * 6.0);
        state.disk_history.push(8.0 + (t * 0.9).sin().abs() * 18.0);
    }
    state
}

#[test]
#[ignore = "Manual offscreen Direct2D+WIC full new-ui verification screenshots"]
fn render_new_ui_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR")
            .unwrap_or_else(|| std::ffi::OsString::from("target/new_ui_audit")),
    );
    std::fs::create_dir_all(&out_dir)?;

    // SAFETY: Each COM initialization is paired with one drop on this test thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: The test thread has an initialized COM apartment.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

    let state = showcase_state();

    type AuditPage = (
        &'static str,
        ActiveTab,
        crate::PerfMetric,
        bool,
        bool,
        bool,
        (f32, f32),
    );
    let pages: [AuditPage; 15] = [
        (
            "07_users.png",
            ActiveTab::Users,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "08_services.png",
            ActiveTab::Services,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "09_ports.png",
            ActiveTab::Hunter,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "01_processes_hover_light.png",
            ActiveTab::Processes,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (820.0, 230.0),
        ),
        (
            "03_performance_cpu_dark.png",
            ActiveTab::Performance,
            crate::PerfMetric::Cpu,
            true,
            false,
            false,
            (760.0, 320.0),
        ),
        (
            "04_startup_light.png",
            ActiveTab::Startup,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (420.0, 290.0),
        ),
        (
            "04_startup_dark.png",
            ActiveTab::Startup,
            crate::PerfMetric::Cpu,
            true,
            false,
            false,
            (420.0, 290.0),
        ),
        (
            "05_memory_cleaner_dark.png",
            ActiveTab::MemoryCleaner,
            crate::PerfMetric::Cpu,
            true,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "06_settings_dark.png",
            ActiveTab::Settings,
            crate::PerfMetric::Cpu,
            true,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "11_processes_inspector_dark.png",
            ActiveTab::Processes,
            crate::PerfMetric::Cpu,
            true,
            true,
            false,
            (0.0, 0.0),
        ),
        (
            "01_processes_light.png",
            ActiveTab::Processes,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "03_performance_cpu_light.png",
            ActiveTab::Performance,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "05_memory_cleaner_light.png",
            ActiveTab::MemoryCleaner,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "06_settings_light.png",
            ActiveTab::Settings,
            crate::PerfMetric::Cpu,
            false,
            false,
            false,
            (0.0, 0.0),
        ),
        (
            "12_performance_grid_light.png",
            ActiveTab::Performance,
            crate::PerfMetric::Cpu,
            false,
            false,
            true,
            (0.0, 0.0),
        ),
    ];

    for (name, tab, metric, dark, open_inspector, cpu_grid, hover) in pages {
        let mut ui = VeltUi::new(96)?;
        ui.tab_fade = 1.0;
        ui.active_tab = tab;
        ui.active_metric = metric;
        ui.cpu_grid_mode = cpu_grid;
        ui.settings_category = 0;
        ui.hover_pos = hover;
        if open_inspector {
            ui.drawer_open = true;
            ui.drawer_progress = 1.0;
            ui.selected_row_index = Some(0);
            let (pid, created) = state.selected_process.unwrap();
            ui.selected_working_directory = Some((
                velt_core::ProcessKey::new(pid, created),
                velt_core::WorkingDirectory::Path(
                    r"D:\Projects\设计工具\workspace\packages\desktop\camofox-browser".into(),
                ),
            ));
        }
        ui.startups = vec![
            velt_core::StartupItem {
                id: "hkcu:Steam".into(),
                name: "Steam".into(),
                command: r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#.into(),
                source: velt_core::StartupSource::RegistryCurrentUser,
                enabled: true,
            },
            velt_core::StartupItem {
                id: "hkcu:PowerToys".into(),
                name: "Microsoft PowerToys".into(),
                command: r#""C:\Program Files\PowerToys\PowerToys.exe""#.into(),
                source: velt_core::StartupSource::RegistryCurrentUser,
                enabled: true,
            },
            velt_core::StartupItem {
                id: "hkcu:Discord".into(),
                name: "Discord".into(),
                command:
                    r#""C:\Users\lin\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#
                        .into(),
                source: velt_core::StartupSource::StartupFolder,
                enabled: true,
            },
            velt_core::StartupItem {
                id: "hkcu:Velt".into(),
                name: "Velt".into(),
                command: r"C:\Apps\velt.exe --minimized".into(),
                source: velt_core::StartupSource::RegistryCurrentUser,
                enabled: true,
            },
            velt_core::StartupItem {
                id: "hkcu:Docker".into(),
                name: "Docker Desktop".into(),
                command: r"C:\Program Files\Docker\Docker Desktop.exe".into(),
                source: velt_core::StartupSource::RegistryCurrentUser,
                enabled: false,
            },
        ];
        ui.memory_overview = crate::MemoryOverview {
            phys_total_bytes: 32u64 << 30,
            phys_used_bytes: 15u64 << 30,
            phys_avail_bytes: 17u64 << 30,
            commit_total_bytes: 19u64 << 30,
            commit_limit_bytes: 40u64 << 30,
            system_cache_bytes: 6u64 << 30,
            kernel_paged_bytes: 2u64 << 30,
            kernel_nonpaged_bytes: 1u64 << 30,
            ..Default::default()
        };
        ui.theme = if dark {
            crate::theme::Theme::dark()
        } else {
            crate::theme::Theme::light()
        };
        render_frame_to_png_sized(&wic, &mut ui, &state, 1440, 860, &out_dir.join(name))?;
        if open_inspector || (!dark && !cpu_grid && !name.contains("hover")) {
            use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};
            let lang = current_lang();
            set_current_lang(ResolvedLang::EnUs);
            ui.set_language(Language::EnUs, ResolvedLang::EnUs);
            ui.set_font_scale_pct(110);
            render_frame_to_png_sized(
                &wic,
                &mut ui,
                &state,
                720,
                480,
                &out_dir.join(format!("narrow_{name}")),
            )?;
            set_current_lang(lang);
        }
    }

    #[cfg(feature = "theme-paper")]
    {
        use crate::theme::{Theme, ThemeId, ThemeMode};
        use velt_state::SortColumn;
        let mut state = state;
        let mut snapshot = (**state.latest.as_ref().unwrap()).clone();
        snapshot.timestamp_ms += 1_000;
        snapshot.summary.process_io_source = velt_core::ProcessIoSource::ProcessTransfers;
        snapshot.summary.process_net_source = velt_core::ProcessNetSource::TcpOnly;
        snapshot.processes[0].disk_bytes_per_sec = 9_227_966;
        snapshot.processes[0].net_bps = 123_456_789;
        state.apply_snapshot(Arc::new(snapshot));
        for (sort, name, width, height) in [
            (SortColumn::Disk, "paper-io-narrow", 720, 480),
            (SortColumn::Net, "paper-net-wide", 1440, 860),
            (SortColumn::Cpu, "paper-cpu-mid", 1080, 680),
        ] {
            state.toggle_sort(sort);
            let mut ui = VeltUi::new_with_font_scale(96, 110)?;
            ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Dark, ui.accent_color, None);
            ui.set_motion_enabled(false);
            ui.byte_unit = velt_core::ByteUnit::BinaryIec;
            render_frame_to_png_sized(
                &wic,
                &mut ui,
                &state,
                width,
                height,
                &out_dir.join(format!("{name}.png")),
            )?;
            for col in [
                SortColumn::Cpu,
                SortColumn::Memory,
                SortColumn::Gpu,
                SortColumn::Disk,
                SortColumn::Net,
            ] {
                let action = crate::UiAction::SortBy(col);
                let mut hits = 0;
                for hit in ui.hit_regions.iter().filter(|h| h.action == action) {
                    let r = hit.rect;
                    assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
                    hits += 1;
                }
                assert_eq!(hits, 2, "{name}: {col:?} total and caption");
            }
        }
    }
    println!("Rendered new-ui audit screenshots to {}", out_dir.display());
    Ok(())
}

/// Capture actual Paper render frames at deterministic animation ticks. Optional
/// output uses only synthetic samples and is never written by normal tests.
#[cfg(feature = "theme-paper")]
#[test]
fn paper_header_and_page_motion() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    use std::time::{Duration, Instant};
    use velt_state::SortColumn;
    let frames = MotionFrames::new()?;
    let mut state = showcase_state();
    state.selected_process = None;
    state.sort = SortColumn::Cpu;
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Light, ui.accent_color, None);
    ui.hover_pos = (-1., -1.);
    let mut at = Instant::now() + Duration::from_secs(30);
    ui.last_tick = Some(at);
    let mut advance = |ui: &mut VeltUi, state: &AppState, count| {
        let mut dirty = false;
        for _ in 0..count {
            at += Duration::from_millis(16);
            dirty |= ui.tick_animations_at(state, at).1;
        }
        dirty
    };
    assert!(ui.motion_enabled());
    frames.frame(&mut ui, &state, 1240, 780, "01-start")?;
    advance(&mut ui, &state, 70);
    frames.frame(&mut ui, &state, 1240, 780, "02-rest")?;
    assert!(!ui.paper_mark.pending());
    let mut snap = state.latest.as_deref().unwrap().clone();
    snap.timestamp_ms += 1000;
    snap.summary.disk_total_bytes_per_sec = 250 * 1048576;
    snap.summary.disk_throughput_available = true;
    snap.summary.total_cpu_percent = 86.;
    // Force a different process to take the lead, even if the fixture's CPU and
    // memory rankings happen to agree.
    let first = ui.headline_swap.instance.unwrap();
    let next = snap
        .processes
        .iter_mut()
        .find(|p| p.pid != 0 && p.pid != first.0)
        .unwrap();
    next.private_working_set = 6 << 30;
    let target = (next.pid, next.create_time);
    state.apply_snapshot(Arc::new(snap));
    state.sort = SortColumn::Memory;
    ui.select_hero_metric(1);
    frames.frame(&mut ui, &state, 1240, 780, "03-new")?;
    assert!(ui.has_pending_animation() && ui.paper_mark.pending());
    assert_eq!(ui.headline_swap.instance, Some(target));
    assert_eq!(ui.headline_swap.progress, 0.);
    let inspect = UiAction::InspectInstance(target.0, target.1);
    let r = ui
        .hit_regions
        .iter()
        .find(|h| h.action == inspect)
        .unwrap()
        .rect;
    assert_eq!(ui.hit_test(r.x + 4., r.y + 16.), inspect);
    assert!(advance(&mut ui, &state, 4));
    frames.frame(&mut ui, &state, 1240, 780, "04-reading")?;
    assert!(ui.metric_glider_index.is_some_and(|x| x > 0. && x < 1.));
    advance(&mut ui, &state, 70);
    frames.frame(&mut ui, &state, 1240, 780, "05-reading-done")?;
    assert_eq!(ui.metric_glider_index, Some(1.));
    assert!(!ui.paper_mark.pending());
    let (pid, created) = ui.headline_swap.instance.unwrap();
    let name_hit = ui
        .hit_regions
        .iter()
        .find(|h| h.action == UiAction::InspectInstance(pid, created))
        .unwrap()
        .rect;
    assert_eq!(
        ui.hit_test(name_hit.x + 3., name_hit.y + 12.),
        UiAction::InspectInstance(pid, created)
    );
    let start = ui.nav_glider_x.unwrap();
    ui.trigger_tab_fade();
    ui.set_active_tab(ActiveTab::Services);
    frames.frame(&mut ui, &state, 1240, 780, "06-page")?;
    assert!(ui.has_pending_animation());
    assert!(advance(&mut ui, &state, 4));
    frames.frame(&mut ui, &state, 1240, 780, "07-page-mid")?;
    assert!(ui.tab_fade > 0. && ui.tab_fade < 1.);
    assert!(ui.nav_glider_x.unwrap() > start && ui.nav_glider_x.unwrap() < ui.nav_glider_target.0);
    advance(&mut ui, &state, 70);
    frames.frame(&mut ui, &state, 1240, 780, "08-page-end")?;
    assert_eq!(ui.nav_glider_x, Some(ui.nav_glider_target.0));
    assert_eq!(ui.tab_fade, 1.);
    ui.set_active_tab(ActiveTab::Settings);
    frames.frame(&mut ui, &state, 1240, 780, "09-settings")?;
    ui.set_settings_category(5);
    assert!(ui.has_pending_animation());
    advance(&mut ui, &state, 4);
    frames.frame(&mut ui, &state, 1240, 780, "10-category-mid")?;
    assert!(ui.settings_enter > 0. && ui.settings_enter < 1.);
    advance(&mut ui, &state, 70);
    frames.frame(&mut ui, &state, 1240, 780, "11-category-end")?;
    assert_eq!(ui.settings_enter, 1.);
    assert!(!ui.has_pending_animation());
    ui.set_font_scale_pct(110);
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Dark, ui.accent_color, None);
    ui.set_active_tab(ActiveTab::Processes);
    frames.frame(&mut ui, &state, 720, 480, "12-narrow")?;
    for x in [24., 61., 110.] {
        assert_eq!(ui.hit_test(x, 24.), UiAction::None);
        assert!(ui.is_drag_region(x, 24.));
    }
    assert!(ui.sidebar_nav_rects[0].1.y >= crate::HEADER_H);
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_header_brand_geometry() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    let mut ui = VeltUi::new(96)?;
    ui.hover_pos = (-1., -1.);
    ui.set_active_tab(ActiveTab::Services);
    ui.set_motion_enabled(false);
    for (w, scale, dpi, mode) in [
        (1240, 100, 96, ThemeMode::Light),
        (959, 95, 96, ThemeMode::Dark),
        (960, 100, 144, ThemeMode::Light),
        (720, 110, 120, ThemeMode::Dark),
    ] {
        ui.theme = Theme::for_theme(ThemeId::VeltPaper, mode, ui.accent_color, None);
        ui.set_font_scale_pct(scale);
        frames.frame_at_dpi(&mut ui, &state, (w, 480), dpi, &format!("brand-{w}"))?;
        let brand = ui.header_control_rects[0];
        let left = if w < 960 { 16. } else { 32. };
        assert_eq!((brand.x, brand.y, brand.h), (left, 8., 32.));
        let right = brand.x + brand.w;
        for x in [left + 2., left + 32., right - 8.] {
            assert_eq!(ui.hit_test(x, 24.), UiAction::None);
            assert!(ui.is_drag_region(x, 24.));
        }
        assert!(ui.is_drag_region(left - 2., 24.));
        assert!(ui.is_drag_region(right + 6., 24.));
        let first_tab = ui.sidebar_nav_rects[0].1;
        if first_tab.y < crate::HEADER_H {
            assert_eq!(first_tab.x, (right + 18.).round());
        }
        let mut render = |x, suffix| {
            ui.hover_pos = (x, 24.);
            frames.strip(&mut ui, &format!("brand-{w}-{suffix}"), |ui| {
                ui.draw_header(crate::Rect::new(0., 0., w as f32, 48.), &state);
            })
        };
        let idle = render(-1., "idle")?;
        let hover = render(left + 32., "hover")?;
        assert!(idle == hover, "brand acquired a button background on hover");
    }
    Ok(())
}

struct MotionFrames {
    wic: IWICImagingFactory,
    out: Option<PathBuf>,
    _com: ComGuard,
}
impl MotionFrames {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let out = std::env::var_os("VELT_PAPER_MOTION_DIR").map(PathBuf::from);
        if let Some(dir) = &out {
            std::fs::create_dir_all(dir)?;
        }
        // SAFETY: all WIC and D2D objects remain on this initialized test thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _com = ComGuard(true);
        // SAFETY: COM is initialized and the factory is dropped before the guard.
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self { wic, out, _com })
    }
    fn frame(
        &self,
        ui: &mut VeltUi,
        state: &AppState,
        w: u32,
        h: u32,
        name: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.frame_at_dpi(ui, state, (w, h), 96, name)
    }
    fn frame_at_dpi(
        &self,
        ui: &mut VeltUi,
        state: &AppState,
        size: (u32, u32),
        dpi: u32,
        name: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (w, h) = (size.0 * dpi / 96, size.1 * dpi / 96);
        let (bmp, rt) = self.surface(ui, w, h)?;
        ui.paint_offscreen_at_dpi(rt, w, h, dpi, state)?;
        if let Some(dir) = &self.out {
            save_wic_bitmap_png(&self.wic, &bmp, w, h, &dir.join(format!("{name}.png")))?;
        }
        Ok(())
    }
    fn surface(
        &self,
        ui: &VeltUi,
        w: u32,
        h: u32,
    ) -> windows_core::Result<(
        windows::Win32::Graphics::Imaging::IWICBitmap,
        windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    )> {
        let wic = &self.wic;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        };
        // SAFETY: the bitmap and its render target stay on this COM thread.
        let (bmp, rt) = unsafe {
            let bmp =
                wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let rt = ui
                .painter
                .d2d_factory()
                .CreateWicBitmapRenderTarget(&bmp, &props)?;
            (bmp, rt)
        };
        Ok((bmp, rt))
    }

    #[cfg(feature = "theme-paper")]
    fn strip(
        &self,
        ui: &mut VeltUi,
        name: &str,
        draw: impl FnOnce(&mut VeltUi),
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (w, h) = (240, 48);
        let (bmp, rt) = self.surface(ui, w, h)?;
        ui.painter.begin_offscreen(rt, w, h, ui.theme.sky_top)?;
        draw(ui);
        ui.painter.end_offscreen()?;
        if let Some(dir) = &self.out {
            save_wic_bitmap_png(&self.wic, &bmp, w, h, &dir.join(format!("{name}.png")))?;
        }
        let mut pixels = vec![0; (w * h * 4) as usize];
        // SAFETY: the 32bpp PBGRA bitmap has w*h pixels; stride is w*4 bytes.
        unsafe { bmp.CopyPixels(std::ptr::null(), w * 4, &mut pixels)? };
        Ok(pixels)
    }
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_header_mark_moves_while_the_list_is_frozen() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        Rect,
        theme::{AccentColor, Theme, ThemeId, ThemeMode},
    };
    use std::time::{Duration, Instant};
    let frames = MotionFrames::new()?;
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(
        ThemeId::VeltPaper,
        ThemeMode::Light,
        AccentColor::Cobalt,
        None,
    );
    ui.hover_pos = (-1., -1.);
    let mut state = AppState::default();
    let start = Instant::now() + Duration::from_secs(30);
    let mut previous: Vec<u8> = Vec::new();
    let mut changes = 0;
    // Repeat a CPU-bound sample for a full pass, including while frozen.
    // Count visible blue peaks, not just changing pixels in the icon.
    let mut extrema = [(usize::MAX, 0); 4];
    let mut seen = [false; 4];
    for i in 0..=225 {
        if i % 25 == 0 && i < 225 {
            let channel = ((i / 25 + 1).min(4)) % 4;
            if i == 25 {
                state.set_paused(true);
            }
            if i == 50 {
                state.set_ctrl_frozen(true);
                state.set_paused(false);
            }
            state.apply_snapshot(Arc::new(SystemSnapshot {
                timestamp_ms: 1000 + i * 40,
                summary: SystemSummary {
                    total_cpu_percent: if channel == 0 { 90. } else { 12. },
                    memory_total_bytes: 16 << 30,
                    memory_used_bytes: 10 << 30,
                    gpu_name: "GPU".into(),
                    gpu_utilization_percent: if channel == 2 { 75. } else { 8. },
                    disk_throughput_available: true,
                    disk_total_bytes_per_sec: if channel == 3 { 160 << 20 } else { 1 << 20 },
                    ..Default::default()
                },
                processes: Vec::new(),
                ports: Vec::new(),
            }));
        }
        let now = start + Duration::from_millis(i * 40);
        ui.tick_animations_at(&state, now);
        // Idle ticks clear the clock. Paint must still use this frame's synthetic time.
        ui.last_tick = Some(now);
        let pixels = frames.strip(&mut ui, &format!("mark-{i:03}"), |ui| {
            ui.draw_header(Rect::new(0., 0., 1240., 48.), &state);
        })?;
        if i >= 100 {
            for ((lo, hi), x) in extrema.iter_mut().zip([34, 39, 44, 49]) {
                let height = pixels
                    .as_chunks::<960>()
                    .0
                    .iter()
                    .filter(|row| row[x * 4 + 2] < 155)
                    .count();
                *lo = (*lo).min(height);
                *hi = (*hi).max(height);
            }
        }
        if i > 0 && i < 225 && i % 25 == 0 {
            assert!(ui.has_pending_animation());
            assert_eq!(state.latest.as_ref().unwrap().timestamp_ms, 1000);
        }
        if !previous.is_empty() {
            let mut changed = false;
            for (row, last) in pixels
                .as_chunks::<960>()
                .0
                .iter()
                .zip(previous.as_chunks::<960>().0)
            {
                assert_eq!(
                    &row[56 * 4..140 * 4],
                    &last[56 * 4..140 * 4],
                    "wordmark moved"
                );
                changed |= row[32 * 4..52 * 4] != last[32 * 4..52 * 4];
            }
            changes += usize::from(changed);
        }
        if i % 25 == 24 {
            assert!(!ui.paper_mark.pending());
            let mut heights = [0usize; 4];
            let mut blue = [0i16; 4];
            for (j, x) in [34, 39, 44, 49].into_iter().enumerate() {
                for row in pixels.as_chunks::<960>().0 {
                    let red = row[x * 4 + 2];
                    heights[j] += usize::from(red < 155);
                    blue[j] = blue[j].max(row[x * 4] as i16 - red as i16);
                }
            }
            let peak = blue
                .iter()
                .position(|&b| b > 100)
                .expect("missing blue crest");
            assert_eq!(heights[peak], *heights.iter().max().unwrap());
            if i >= 75 {
                seen[peak] = true;
            }
            assert!(changes >= 12, "only {changes} visible frames at {i}");
            changes = 0;
        }
        previous = pixels;
    }
    assert_eq!(seen, [true; 4]);
    for (lo, hi) in extrema {
        assert!(hi - lo >= 4, "imperceptible movement: {lo}..{hi} px");
    }
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_header_short_history_keeps_the_sheet_but_not_the_stroke()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        Rect,
        theme::{AccentColor, Theme, ThemeId, ThemeMode},
    };
    let frames = MotionFrames::new()?;
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(
        ThemeId::VeltPaper,
        ThemeMode::Light,
        AccentColor::Cobalt,
        None,
    );
    let missing = f32::NAN;
    for (i, values) in [
        [missing, missing, missing, missing, 0.5, 0.5],
        [0.5, 0.5, missing, 0.5, 0.5, missing],
        [missing, missing, missing, missing, missing, 0.5],
        [missing; 6],
        [0.5; 6],
    ]
    .iter()
    .enumerate()
    {
        let pixels = frames.strip(&mut ui, &format!("ridge-{i}"), |ui| {
            let t = ui.theme;
            ui.painter.draw_horizon_curve(
                0,
                i as u64,
                Rect::new(0., 0., 240., 48.),
                values,
                1.,
                t.surface,
                t.ink,
                t.ink,
            );
        })?;
        let at = |x: usize, y: usize| pixels[(240 * y + x) * 4];
        let has_stroke = |x| (21..30).any(|y| at(x, y) < 140);
        if i == 3 {
            assert_eq!(at(10, 35), at(10, 5));
        } else {
            assert!(at(10, 35) > at(10, 5));
            assert!((0..240).all(|x| at(x, 35) == at(10, 35)));
        }
        assert_eq!(has_stroke(22), matches!(i, 1 | 4));
        assert_eq!(has_stroke(88), i == 4);
        assert_eq!(has_stroke(220), matches!(i, 0 | 2 | 4));
    }
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_memory_motion_and_hit_regions() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        UiAction,
        memory_motion::Phase,
        theme::{Theme, ThemeId, ThemeMode},
    };
    use std::time::{Duration, Instant};
    use velt_core::{MemoryCleanLogEntry, MemoryCleanTargets};
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Light, ui.accent_color, None);
    ui.set_active_tab(ActiveTab::MemoryCleaner);
    ui.memory_overview = crate::MemoryOverview {
        phys_total_bytes: 16 << 30,
        phys_used_bytes: 11 << 30,
        phys_avail_bytes: 5 << 30,
        commit_total_bytes: 18 << 30,
        commit_limit_bytes: 32 << 30,
        system_cache_bytes: 2 << 30,
        kernel_paged_bytes: 200 << 20,
        kernel_nonpaged_bytes: 100 << 20,
        ..Default::default()
    };
    ui.mem_targets = MemoryCleanTargets::gentle();
    ui.hover_pos = (-1., -1.);
    let paint = |ui: &mut VeltUi, name: &str| frames.frame(ui, &state, 1240, 820, name);
    let hit = |ui: &VeltUi, action: UiAction| {
        ui.hit_regions
            .iter()
            .find(|h| h.action == action)
            .map(|h| h.rect)
    };
    paint(&mut ui, "mem-00")?;
    assert!(hit(&ui, UiAction::CleanMemoryCustom).is_some());
    let mut last_y = 0.;
    for (id, group) in [(0, 0), (1, 1), (5, 0), (2, 1), (3, 2), (4, 0)] {
        let action = UiAction::ToggleMemTarget(id);
        let r = hit(&ui, action.clone()).unwrap();
        assert!(r.y > last_y);
        last_y = r.y;
        ui.hover_pos = (r.x + 24., r.y + 20.);
        assert_eq!(ui.hit_test(ui.hover_pos.0, ui.hover_pos.1), action);
        paint(&mut ui, "mem-enter")?;
        assert!(ui.has_pending_animation());
        ui.tick_animations_at(&state, ui.frame_time() + Duration::from_millis(210));
        assert_eq!(ui.cleaning.hover[group], 1.);
        paint(&mut ui, &format!("mem-01-hover-{id}"))?;
    }
    ui.hover_pos = (-1., -1.);
    ui.mem_targets = MemoryCleanTargets::deep();
    ui.auto_clean_mem_threshold = Some(85);
    ui.auto_clean_interval_mins = Some(30);
    paint(&mut ui, "mem-02-preset")?;
    assert!(ui.segments.values().any(|s| s.pending()));
    let start = ui.frame_time().max(Instant::now());
    let at = |ms| start + Duration::from_millis(ms);
    for i in 1..=40 {
        ui.tick_animations_at(&state, at(i * 16));
        if i == 4 {
            paint(&mut ui, "mem-03-mid")?;
        }
    }
    assert!(!ui.cleaning.pending());
    assert!(!ui.segments.values().any(|s| s.pending()));
    paint(&mut ui, "mem-04-settled")?;
    for action in [
        UiAction::ApplyMemPreset(1),
        UiAction::SetAutoCleanThreshold(Some(85)),
        UiAction::SetAutoCleanInterval(Some(30)),
    ] {
        let r = hit(&ui, action.clone()).unwrap();
        assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
    }
    // Synthetic report only. Never dispatch a system cleanup from this test.
    ui.cleaning.start(at(700), ui.memory_used_cells(), true);
    ui.tick_animations_at(&state, at(750));
    paint(&mut ui, "mem-05-start")?;
    assert!(hit(&ui, UiAction::CleanMemoryCustom).is_none());
    ui.memory_overview.phys_used_bytes = 8 << 30;
    ui.memory_overview.phys_avail_bytes = 8 << 30;
    ui.mem_clean_logs.push(MemoryCleanLogEntry {
        timestamp_unix: 1_733_456_700,
        trigger: "手动",
        before_pct: 69,
        after_pct: 50,
        freed_bytes: 3 << 30,
    });
    ui.mem_session_freed_bytes = 3 << 30;
    ui.cleaning
        .finish(at(760), ui.memory_used_cells(), 3 << 30, true);
    for (ms, name) in [
        (820, "mem-06-log"),
        (1260, "mem-07-scan"),
        (1620, "mem-08-tail"),
        (2120, "mem-09-end"),
        (2390, "mem-10-done"),
    ] {
        ui.tick_animations_at(&state, at(ms));
        paint(&mut ui, name)?;
        assert!(hit(&ui, UiAction::CleanMemoryCustom).is_none());
    }
    assert_eq!(ui.cleaning.phase, Phase::Done);
    ui.tick_animations_at(&state, at(4320));
    ui.tick_animations_at(&state, at(4600));
    assert!(!ui.cleaning.pending());
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Dark, ui.accent_color, None);
    paint(&mut ui, "mem-11-dark")?;
    assert!(hit(&ui, UiAction::CleanMemoryCustom).is_some());
    ui.mem_targets = MemoryCleanTargets {
        working_sets: false,
        combine_pages: false,
        low_priority_standby: false,
        ..MemoryCleanTargets::gentle()
    };
    paint(&mut ui, "mem-12-none")?;
    assert!(hit(&ui, UiAction::CleanMemoryCustom).is_none());
    ui.tick_animations_at(&state, ui.frame_time() + Duration::from_millis(300));
    ui.set_font_scale_pct(110);
    frames.frame(&mut ui, &state, 720, 480, "mem-13-narrow")?;
    ui.list_scroll.target = 144.;
    ui.list_scroll.offset = 144.;
    frames.frame(&mut ui, &state, 720, 480, "mem-13-button")?;
    assert!(hit(&ui, UiAction::CleanMemoryCustom).is_none());
    ui.scroll_to_edge(true, 0);
    frames.frame(&mut ui, &state, 720, 480, "mem-14-scroll")?;
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_selection_tracks_active_controls_and_keeps_hits_fixed()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        HunterMode, UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    use std::time::Duration;
    use velt_state::{DrawerTab, PortProtoFilter, PortStateFilter, ViewMode};
    let frames = MotionFrames::new()?;
    let mut state = showcase_state();
    let selected = state.selected_process.take();
    state.mode = ViewMode::Normal;
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Light, ui.accent_color, None);
    let hit = |ui: &VeltUi, action: UiAction| {
        let r = ui
            .hit_regions
            .iter()
            .find(|h| h.action == action)
            .unwrap_or_else(|| panic!("missing {action:?}"))
            .rect;
        assert_eq!(ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5), action);
    };
    let moving = |ui: &VeltUi, action: UiAction| {
        let s = &ui.segments[&std::mem::discriminant(&action)];
        assert!(
            ui.has_pending_animation() && s.pending() && s.last_frame == ui.switch_anim_gen,
            "{action:?}"
        );
    };
    let advance = |ui: &mut VeltUi, state: &AppState| {
        let t = ui.frame_time();
        for i in 1..=4 {
            assert!(
                ui.tick_animations_at(state, t + Duration::from_millis(i * 16))
                    .1
            );
        }
    };
    frames.frame(&mut ui, &state, 1240, 780, "mode-before")?;
    state.mode = ViewMode::Pro;
    frames.frame(&mut ui, &state, 1240, 780, "mode-changed")?;
    moving(&ui, UiAction::SetMode(ViewMode::Pro));
    advance(&mut ui, &state);
    frames.frame(&mut ui, &state, 1240, 780, "mode-mid")?;
    for mode in [ViewMode::Normal, ViewMode::Pro] {
        hit(&ui, UiAction::SetMode(mode));
    }
    state.selected_process = selected;
    ui.drawer_progress = 1.;
    ui.drawer_open = true;
    state.drawer_tab = DrawerTab::Overview;
    frames.frame(&mut ui, &state, 1240, 780, "drawer-before")?;
    state.drawer_tab = DrawerTab::Scheduling;
    frames.frame(&mut ui, &state, 1240, 780, "drawer-changed")?;
    moving(&ui, UiAction::SetDrawerTab(DrawerTab::Scheduling));
    advance(&mut ui, &state);
    frames.frame(&mut ui, &state, 1240, 780, "drawer-mid")?;
    hit(&ui, UiAction::SetDrawerTab(DrawerTab::Scheduling));
    state.selected_process = None;
    ui.drawer_progress = 0.;
    ui.drawer_open = false;
    ui.set_active_tab(ActiveTab::Hunter);
    ui.hunter_mode = HunterMode::Port;
    ui.port_state_filter = PortStateFilter::All;
    ui.port_proto_filter = PortProtoFilter::All;
    frames.frame(&mut ui, &state, 720, 480, "ports-before")?;
    ui.port_proto_filter = PortProtoFilter::Udp;
    ui.port_state_filter = PortStateFilter::Bound;
    frames.frame(&mut ui, &state, 720, 480, "ports-changed")?;
    advance(&mut ui, &state);
    frames.frame(&mut ui, &state, 720, 480, "ports-mid")?;
    for a in [
        UiAction::SetPortProtoFilter(PortProtoFilter::Udp),
        UiAction::SetPortStateFilter(PortStateFilter::Bound),
    ] {
        moving(&ui, a.clone());
        hit(&ui, a);
    }
    ui.hunter_mode = HunterMode::File;
    frames.frame(&mut ui, &state, 720, 480, "ports-file")?;
    advance(&mut ui, &state);
    frames.frame(&mut ui, &state, 720, 480, "ports-file-mid")?;
    moving(&ui, UiAction::SetHunterMode(HunterMode::File));
    hit(&ui, UiAction::SetHunterMode(HunterMode::Port));
    ui.set_active_tab(ActiveTab::Settings);
    ui.set_settings_category(0);
    ui.set_font_scale_pct(100);
    frames.frame(&mut ui, &state, 1240, 860, "settings-before")?;
    ui.set_font_scale_pct(110);
    frames.frame(&mut ui, &state, 1240, 860, "settings-changed")?;
    advance(&mut ui, &state);
    frames.frame(&mut ui, &state, 1240, 860, "settings-mid")?;
    moving(&ui, UiAction::SetFontScalePct(110));
    hit(&ui, UiAction::SetFontScalePct(110));
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
#[ignore = "Manual localized Paper motion inspection; sets the test process language"]
fn paper_english_compact_preview() -> Result<(), Box<dyn std::error::Error>> {
    use crate::theme::{Theme, ThemeId, ThemeMode};
    use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};
    struct Restore(ResolvedLang);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _restore = Restore(current_lang());
    set_current_lang(ResolvedLang::EnUs);
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(ThemeId::VeltPaper, ThemeMode::Light, ui.accent_color, None);
    ui.set_language(Language::EnUs, ResolvedLang::EnUs);
    ui.set_font_scale_pct(110);
    ui.set_active_tab(ActiveTab::MemoryCleaner);
    ui.memory_overview = crate::MemoryOverview {
        phys_total_bytes: 32 << 30,
        phys_used_bytes: 17 << 30,
        phys_avail_bytes: 15 << 30,
        commit_total_bytes: 21 << 30,
        commit_limit_bytes: 48 << 30,
        system_cache_bytes: 1 << 30,
        kernel_paged_bytes: 200 << 20,
        ..Default::default()
    };
    ui.mem_targets = velt_core::MemoryCleanTargets::deep();
    frames.frame(&mut ui, &state, 720, 480, "en-memory")?;
    ui.list_scroll.target = 145.;
    ui.list_scroll.offset = 145.;
    frames.frame(&mut ui, &state, 720, 480, "en-memory-button")?;
    ui.list_scroll.target = 0.;
    ui.list_scroll.offset = 0.;
    frames.frame(&mut ui, &state, 1080, 800, "en-wide")?;
    ui.set_active_tab(ActiveTab::Hunter);
    ui.hunter_mode = crate::HunterMode::Port;
    frames.frame(&mut ui, &state, 720, 480, "en-ports")?;
    ui.palette_open = true;
    ui.palette_progress = 1.;
    frames.frame(&mut ui, &state, 720, 480, "en-palette")?;
    ui.palette_input = "tab".into();
    frames.frame_at_dpi(&mut ui, &state, (720, 480), 144, "en-palette-tab")?;
    Ok(())
}

#[test]
fn memory_presets_emit_the_same_commands_in_visual_order() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::{
        UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    for &id in ThemeId::ALL {
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_active_tab(ActiveTab::MemoryCleaner);
        frames.frame(&mut ui, &state, 1320, 900, &format!("presets-{}", id.id()))?;
        let mut buttons: Vec<_> = ui
            .hit_regions
            .iter()
            .filter_map(|h| match h.action {
                UiAction::ApplyMemPreset(p) => Some((h.rect, p)),
                _ => None,
            })
            .collect();
        buttons.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        assert_eq!(
            buttons.iter().map(|b| b.1).collect::<Vec<_>>(),
            [0, 1, 2],
            "{id:?}"
        );
        for (r, p) in buttons {
            assert_eq!(
                ui.hit_test(r.x + r.w * 0.5, r.y + r.h * 0.5),
                UiAction::ApplyMemPreset(p),
                "{id:?}"
            );
        }
        let target = |ui: &VeltUi, idx| {
            ui.hit_regions
                .iter()
                .find(|h| h.action == UiAction::ToggleMemTarget(idx))
                .map(|h| h.rect)
        };
        let row = target(&ui, 1).unwrap();
        ui.mem_targets = velt_core::MemoryCleanTargets::deep();
        ui.memory_overview.phys_total_bytes = 16 << 30;
        ui.memory_overview.phys_used_bytes = 11 << 30;
        ui.memory_overview.phys_avail_bytes = 5 << 30;
        ui.set_motion_enabled(false);
        frames.frame(&mut ui, &state, 1320, 900, &format!("deep-{}", id.id()))?;
        assert!(target(&ui, 1).is_none(), "{id:?}");
        assert_ne!(
            ui.hit_test(row.x + 10., row.y + 10.),
            UiAction::ToggleMemTarget(1)
        );
        assert!(target(&ui, 2).is_some());
        ui.mem_targets.standby_list = false;
        frames.frame(&mut ui, &state, 1320, 900, &format!("custom-{}", id.id()))?;
        assert!(target(&ui, 1).is_some());
    }
    Ok(())
}

#[cfg(feature = "theme-paper")]
#[test]
fn paper_startup_switches_follow_visible_items_not_old_screen_positions()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{UiAction, switch_anim_key};
    use std::time::Duration;
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    let mut ui = VeltUi::new(96)?;
    ui.set_active_tab(ActiveTab::Startup);
    let item = |id: &str, enabled| velt_core::StartupItem {
        id: id.into(),
        name: id.into(),
        command: format!("{id}.exe"),
        source: velt_core::StartupSource::RegistryCurrentUser,
        enabled,
    };
    let a = UiAction::ToggleStartup(Arc::from("Reader"));
    let b = UiAction::ToggleStartup(Arc::from("Calendar"));
    let pos = |ui: &VeltUi, action: &UiAction| ui.switch_anims[&switch_anim_key(action)].pos;
    let paint = |ui: &mut VeltUi, name: &str| frames.frame(ui, &state, 900, 580, name);
    // Keep WIC encoding time out of this synthetic animation clock.
    ui.last_tick = Some(std::time::Instant::now() + Duration::from_secs(30));
    ui.set_startups(vec![item("Reader", true), item("Calendar", false)]);
    paint(&mut ui, "startup-on")?;
    ui.set_startups(vec![item("Reader", false), item("Calendar", false)]);
    paint(&mut ui, "startup-off")?;
    assert!(ui.has_pending_animation());
    let t = ui.frame_time();
    ui.tick_animations_at(&state, t + Duration::from_millis(60));
    paint(&mut ui, "startup-mid")?;
    let mid = pos(&ui, &a);
    assert!(mid > 0. && mid < 1.);
    assert_eq!(pos(&ui, &b), 0.);
    ui.set_startups(vec![item("Calendar", false), item("Reader", true)]);
    paint(&mut ui, "startup-reverse")?;
    let hit = ui.hit_regions.iter().find(|h| h.action == a).unwrap().rect;
    assert_eq!(ui.hit_test(hit.x + 5., hit.y + 5.), a);
    assert!((pos(&ui, &a) - mid).abs() < 0.001);
    ui.tick_animations_at(&state, t + Duration::from_millis(270));
    paint(&mut ui, "startup-rest")?;
    assert_eq!(pos(&ui, &a), 1.);
    ui.set_active_tab(ActiveTab::MemoryCleaner);
    paint(&mut ui, "startup-away")?;
    ui.set_active_tab(ActiveTab::Startup);
    ui.set_startups(vec![item("Reader", false)]);
    paint(&mut ui, "startup-return")?;
    assert_eq!(
        pos(&ui, &a),
        0.,
        "Do not replay an off-screen change as if just clicked"
    );
    Ok(())
}

#[test]
fn palette_fades_as_one_surface_and_releases_actions() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(ThemeId::ALL[0], ThemeMode::Light, ui.accent_color, None);
    ui.resize(720, 480, 96);
    ui.hover_pos = (-1., -1.);
    ui.palette_input = "clean".into();
    let mut shades = Vec::new();
    let mut stale = false;
    for (index, progress) in [0., 0.2, 0.5, 0.8, 1., 0.8, 0.5, 0.2, 0.]
        .into_iter()
        .enumerate()
    {
        ui.palette_progress = progress;
        ui.palette_open = index <= 4;
        ui.hit_regions.clear();
        let (bmp, rt) = frames.surface(&ui, 720, 480)?;
        let white = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 1.,
            g: 1.,
            b: 1.,
            a: 1.,
        };
        ui.painter.begin_offscreen(rt, 720, 480, white)?;
        ui.draw_command_palette(&state);
        ui.painter.end_offscreen()?;
        if let Some(dir) = &frames.out {
            save_wic_bitmap_png(
                &frames.wic,
                &bmp,
                720,
                480,
                &dir.join(format!("fade-{index}.png")),
            )?;
        }
        let mut pixels = vec![0; 720 * 480 * 4];
        // SAFETY: WIC owns the 32bpp PBGRA source; stride and output cover the whole surface.
        unsafe { bmp.CopyPixels(std::ptr::null(), 720 * 4, &mut pixels)? };
        shades.push((pixels[0], *pixels.iter().min().unwrap()));
        if !ui.palette_open {
            stale |= ui.hit_regions.iter().any(|h| {
                matches!(
                    h.action,
                    UiAction::ExecutePaletteIdx(_)
                        | UiAction::ClearPaletteInput
                        | UiAction::ClosePalette
                )
            });
        }
    }
    assert_eq!(shades[0], (255, 255), "opening frame flashed: {shades:?}");
    assert_eq!(shades[8], (255, 255), "palette left visible text");
    for pair in shades[..=4].windows(2) {
        assert!(pair[0].0 > pair[1].0 && pair[0].1 > pair[1].1, "{shades:?}");
    }
    for i in 0..4 {
        assert_eq!(shades[i], shades[8 - i]);
    }
    assert!(!stale, "closing palette still accepts clicks");
    Ok(())
}

#[test]
fn palette_card_fits_and_keeps_its_search_field_anchored() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::{
        UiAction,
        theme::{Theme, ThemeId, ThemeMode},
    };
    let frames = MotionFrames::new()?;
    let state = showcase_state();
    for &id in ThemeId::ALL {
        let mut ui = VeltUi::new(96)?;
        ui.palette_open = true;
        ui.palette_progress = 1.;
        ui.hover_pos = (-1., -1.);
        for (w, h, mode, scale) in [
            (1240, 780, ThemeMode::Light, 100),
            (720, 480, ThemeMode::Dark, 110),
        ] {
            ui.theme = Theme::for_theme(id, mode, ui.accent_color, None);
            ui.set_font_scale_pct(scale);
            let mut anchor = None;
            for (name, query) in [
                ("open", ""),
                ("filter", "chrome"),
                ("empty", "unmatched.zzz"),
                ("argument", "kill :8080"),
            ] {
                ui.palette_input = query.to_owned();
                frames.frame(
                    &mut ui,
                    &state,
                    w,
                    h,
                    &format!("palette-{}-{w}-{name}", id.id()),
                )?;
                let card = ui
                    .hit_regions
                    .windows(2)
                    .find(|r| {
                        r[0].action == UiAction::ClosePalette && r[1].action == UiAction::None
                    })
                    .unwrap()[1]
                    .rect;
                let input = ui.text_input_layouts[crate::InputSlot::Palette.index()].hit_rect;
                assert!(ui.is_text_input_at(input.x + 24., input.y + 3.));
                assert!(!ui.is_drag_region(input.x + 24., input.y + 3.));
                assert_eq!(
                    ui.hit_test(card.x + card.w - 40., card.y + 27.),
                    UiAction::ClosePalette
                );
                assert_eq!(*anchor.get_or_insert(card.y), card.y);
                assert!(card.y >= 8. && card.y + card.h <= h as f32 - 8., "{card:?}");
                for (idx, _) in ui.palette_suggestions(&state).iter().enumerate() {
                    let action = UiAction::ExecutePaletteIdx(idx);
                    let row = ui
                        .hit_regions
                        .iter()
                        .find(|r| r.action == action)
                        .unwrap()
                        .rect;
                    assert!(row.y > card.y && row.y + row.h < card.y + card.h);
                    assert_eq!(ui.hit_test(row.x + 24., row.y + row.h / 2.), action);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn palette_motion_reverses_and_mouse_does_not_steal_keyboard_selection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::UiAction;
    use std::time::{Duration, Instant};
    let state = showcase_state();
    let frames = MotionFrames::new()?;
    let mut ui = VeltUi::new(96)?;
    ui.palette_open = true;
    assert!(ui.has_pending_animation());
    let start = Instant::now();
    for (n, open) in [true, true, false, true].into_iter().enumerate() {
        ui.palette_open = open;
        let prev = ui.palette_progress;
        let (active, dirty) =
            ui.tick_animations_at(&state, start + Duration::from_millis(n as u64 * 16));
        assert!(active && dirty);
        assert!(ui.palette_progress > 0. && ui.palette_progress < 1.);
        assert_eq!(ui.palette_progress > prev, open);
    }
    ui.palette_progress = 1.;
    frames.frame(&mut ui, &state, 720, 480, "palette-move-start")?;
    let row = ui
        .hit_regions
        .iter()
        .find(|h| h.action == UiAction::ExecutePaletteIdx(3))
        .unwrap()
        .rect;
    let (x, y) = (row.x + 20., row.y + row.h * 0.5);
    assert!(ui.update_hover(x, y));
    assert_eq!(ui.palette_selected, 3);
    frames.frame(&mut ui, &state, 720, 480, "palette-move-target")?;
    assert!(ui.palette_glider.pending() && ui.has_pending_animation());
    assert!(
        ui.tick_animations_at(&state, start + Duration::from_millis(80))
            .1
    );
    frames.frame(&mut ui, &state, 720, 480, "palette-move-mid")?;
    ui.palette_selected = 2;
    ui.update_hover(x, y);
    assert_eq!(ui.palette_selected, 2);
    ui.update_hover(x + 1., y);
    assert_eq!(ui.palette_selected, 3);
    ui.palette_open = false;
    for n in 6..30 {
        ui.tick_animations_at(&state, start + Duration::from_millis(n * 16));
        if ui.palette_progress == 0. {
            break;
        }
    }
    assert_eq!(ui.palette_progress, 0.);
    assert!(!ui.palette_glider.pending());
    Ok(())
}
