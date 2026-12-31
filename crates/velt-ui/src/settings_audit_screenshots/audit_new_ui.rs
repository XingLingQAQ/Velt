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

    println!("Rendered new-ui audit screenshots to {}", out_dir.display());
    Ok(())
}
