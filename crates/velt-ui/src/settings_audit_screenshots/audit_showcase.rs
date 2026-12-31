//! README showcase screenshots rendered offscreen for every theme and locale.
//!
//! Run manually with:
//! `cargo test -p velt-ui --lib --features theme-all,plus render_readme_showcase -- --ignored --nocapture`

use super::*;
use crate::pill::{
    PillDisplayConfig, PillMetrics, PillStyle, draw_floating_pill_widget, pill_dimensions_for_theme,
};
use crate::themes::{Theme, ThemeId, ThemeMode};
use velt_core::VeltSettings;
use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};

fn accent_color() -> crate::theme::AccentColor {
    crate::theme::AccentColor::from_u8(VeltSettings::default().accent_color)
}

fn theme_key(id: ThemeId) -> &'static str {
    match id {
        ThemeId::VeltPaper => "paper",
        ThemeId::Fluent => "fluent",
        ThemeId::Neutral => "neutral",
    }
}

fn showcase_state(lang: ResolvedLang) -> AppState {
    use std::sync::Arc;
    use velt_core::{ListeningPort, PortProtocol};

    let mut state = super::audit_new_ui::showcase_state();
    if let Some(latest) = state.latest.as_ref() {
        let mut snap = (**latest).clone();
        snap.timestamp_ms += 1_000;
        snap.ports = vec![
            ListeningPort {
                protocol: PortProtocol::Tcp,
                local_addr: "127.0.0.1".into(),
                local_port: 5173,
                state: "LISTEN",
                pid: 4210,
                process_name: "Code.exe".into(),
            },
            ListeningPort {
                protocol: PortProtocol::Tcp,
                local_addr: "0.0.0.0".into(),
                local_port: 8080,
                state: "LISTEN",
                pid: 2044,
                process_name: "Docker Desktop.exe".into(),
            },
            ListeningPort {
                protocol: PortProtocol::Tcp,
                local_addr: "0.0.0.0".into(),
                local_port: 5432,
                state: "LISTEN",
                pid: 9384,
                process_name: "postgres.exe".into(),
            },
            ListeningPort {
                protocol: PortProtocol::Tcp,
                local_addr: "127.0.0.1".into(),
                local_port: 6379,
                state: "LISTEN",
                pid: 6680,
                process_name: "redis-server.exe".into(),
            },
            ListeningPort {
                protocol: PortProtocol::Tcp,
                local_addr: "0.0.0.0".into(),
                local_port: 3000,
                state: "LISTEN",
                pid: 8120,
                process_name: "node.exe".into(),
            },
            ListeningPort {
                protocol: PortProtocol::Udp,
                local_addr: "0.0.0.0".into(),
                local_port: 5353,
                state: "LISTEN",
                pid: 1704,
                process_name: "svchost.exe".into(),
            },
        ];
        state.apply_snapshot(Arc::new(snap));
    }
    if lang == ResolvedLang::EnUs
        && let Some(latest) = state.latest.as_ref()
    {
        let mut snap = (**latest).clone();
        snap.timestamp_ms += 1_000;
        snap.summary.cpu_name = "Sample CPU · 16 cores".into();
        snap.summary.net_adapter_name = "Sample Ethernet adapter".into();
        snap.summary.gpu_name = "Sample GPU · 16 GB".into();
        if let Some(gpu) = snap.summary.gpus.first_mut() {
            gpu.name = "Sample GPU · 16 GB".into();
        }
        state.apply_snapshot(Arc::new(snap));
    }
    state
}

fn apply_common_ui(ui: &mut VeltUi) {
    ui.tab_fade = 1.0;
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
}

#[allow(clippy::too_many_arguments)]
fn render_page(
    wic: &IWICImagingFactory,
    state: &AppState,
    path: &Path,
    id: ThemeId,
    mode: ThemeMode,
    lang: ResolvedLang,
    tab: ActiveTab,
    settings_category: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = VeltUi::new(96)?;
    ui.set_language(
        if lang == ResolvedLang::EnUs {
            Language::EnUs
        } else {
            Language::ZhCn
        },
        lang,
    );
    ui.theme = Theme::for_theme(id, mode, accent_color(), None);
    ui.active_tab = tab;
    ui.active_metric = crate::PerfMetric::Cpu;
    ui.settings_category = settings_category;
    apply_common_ui(&mut ui);
    render_frame_to_png_sized(wic, &mut ui, state, 1440, 860, path)
}

fn render_pill_sheet(
    wic: &IWICImagingFactory,
    path: &Path,
    id: ThemeId,
    lang: ResolvedLang,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::painter::{Painter, Rect};
    use crate::themes::rgb;

    set_current_lang(lang);
    let mut painter = Painter::new(144, 100)?;
    painter.set_language(lang);
    let metrics = PillMetrics {
        cpu_pct: Some(23.0),
        mem_pct: 61.0,
        mem_used_bytes: 19_500_000_000,
        rx_bps: Some(1_278_274_300),
        tx_bps: Some(241_664),
        gpu_pct: Some(94.0),
        npu_pct: Some(0.0),
        disk_pct: Some(5.0),
        temp_celsius: Some(82),
        #[cfg(feature = "plus")]
        power_watts: Some(128.0),
        #[cfg(feature = "plus")]
        fan_rpm: Some(3200),
        #[cfg(feature = "plus")]
        fan_percent: Some(82),
        cpu_spark: [
            9.0, 13.0, 22.0, 18.0, 29.0, 30.0, 16.0, 20.0, 25.0, 37.0, 27.0, 23.0, 11.0, 9.0, 12.0,
            23.0,
        ],
    };
    let styles = [
        PillStyle::Compact,
        PillStyle::Card,
        PillStyle::Micro,
        PillStyle::Ring,
    ];
    let modes = [ThemeMode::Light, ThemeMode::Dark];
    let themes = modes.map(|mode| Theme::for_theme(id, mode, accent_color(), None));
    let mut sizes = [[(0.0_f32, 0.0_f32); 4]; 2];
    let mut cols = [(0.0_f32, 0.0_f32); 2];
    for (mi, theme) in themes.iter().enumerate() {
        for (si, style) in styles.iter().enumerate() {
            let cfg = PillDisplayConfig {
                style: *style,
                ..Default::default()
            };
            let size = pill_dimensions_for_theme(theme, &cfg, true, true);
            sizes[mi][si] = size;
            cols[mi].0 = cols[mi].0.max(size.0);
            cols[mi].1 += size.1 + 14.0;
        }
    }
    let pad = 24.0_f32;
    let gap = 36.0_f32;
    let dip_w = pad * 2.0 + cols[0].0 + gap + cols[1].0;
    let dip_h = pad * 2.0 + cols[0].1.max(cols[1].1);
    let px_w = (dip_w * 1.5).ceil() as u32;
    let px_h = (dip_h * 1.5).ceil() as u32;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 144.0,
        dpiY: 144.0,
        ..Default::default()
    };
    // SAFETY: WIC and Direct2D resources belong to this thread and remain alive during rendering.
    let (bmp, rt) = unsafe {
        let bmp = wic.CreateBitmap(
            px_w,
            px_h,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let rt = painter
            .d2d_factory()
            .CreateWicBitmapRenderTarget(&bmp, &props)?;
        (bmp, rt)
    };
    let desktop = rgb(0xe6ebf1);
    painter.begin_offscreen(rt, px_w, px_h, desktop)?;
    let mut buf = String::with_capacity(96);
    for (mi, theme) in themes.iter().enumerate() {
        let x = pad + if mi == 0 { 0.0 } else { cols[0].0 + gap };
        let mut y = pad;
        for (si, style) in styles.iter().enumerate() {
            let (w, h) = sizes[mi][si];
            let cfg = PillDisplayConfig {
                style: *style,
                ..Default::default()
            };
            let rect = Rect::new(x, y, w, h);
            let mut clean = None;
            draw_floating_pill_widget(
                &painter,
                theme,
                rect,
                &cfg,
                metrics,
                23.0,
                61.0,
                &mut buf,
                None,
                Some(&mut clean),
            );
            y += h + 14.0;
        }
    }
    painter.end_offscreen()?;
    save_wic_bitmap_png(wic, &bmp, px_w, px_h, path)
}

#[test]
#[ignore = "Manual Direct2D+WIC README showcase screenshots across all themes and locales"]
fn render_readme_showcase() -> Result<(), Box<dyn std::error::Error>> {
    struct LanguageGuard(ResolvedLang);
    impl Drop for LanguageGuard {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _language = LanguageGuard(current_lang());
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf();
    let out_root = std::env::var_os("VELT_SHOWCASE_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root.join("docs").join("showcase"));
    std::fs::create_dir_all(&out_root)?;

    // SAFETY: WIC objects and Direct2D render targets live on this COM thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state_zh = showcase_state(ResolvedLang::ZhCn);
    let state_en = showcase_state(ResolvedLang::EnUs);

    for (lang, folder) in [(ResolvedLang::ZhCn, "zh-CN"), (ResolvedLang::EnUs, "en")] {
        set_current_lang(lang);
        let state = if lang == ResolvedLang::EnUs {
            &state_en
        } else {
            &state_zh
        };
        let dir = out_root.join(folder);
        let themes_dir = dir.join("themes");
        std::fs::create_dir_all(&themes_dir)?;

        for &id in ThemeId::ALL {
            let key = theme_key(id);
            render_page(
                &wic,
                state,
                &themes_dir.join(format!("{key}-processes-light.png")),
                id,
                ThemeMode::Light,
                lang,
                ActiveTab::Processes,
                0,
            )?;
            #[cfg(feature = "plus")]
            super::audit_kernel::render_kernel_showcase(
                &wic,
                &themes_dir.join(format!("{key}-kernel-plus-light.png")),
                id,
                lang,
            )?;
        }

        let paper = ThemeId::VeltPaper;
        render_page(
            &wic,
            state,
            &dir.join("01-processes-light.png"),
            paper,
            ThemeMode::Light,
            lang,
            ActiveTab::Processes,
            0,
        )?;
        render_page(
            &wic,
            state,
            &dir.join("02-performance-light.png"),
            paper,
            ThemeMode::Light,
            lang,
            ActiveTab::Performance,
            0,
        )?;
        render_page(
            &wic,
            state,
            &dir.join("03-memory-cleaner-light.png"),
            paper,
            ThemeMode::Light,
            lang,
            ActiveTab::MemoryCleaner,
            0,
        )?;
        render_page(
            &wic,
            state,
            &dir.join("04-hunter-ports-light.png"),
            paper,
            ThemeMode::Light,
            lang,
            ActiveTab::Hunter,
            0,
        )?;
        render_page(
            &wic,
            state,
            &dir.join("05-settings-widgets-light.png"),
            paper,
            ThemeMode::Light,
            lang,
            ActiveTab::Settings,
            1,
        )?;
        render_page(
            &wic,
            state,
            &dir.join("06-settings-system-dark.png"),
            paper,
            ThemeMode::Dark,
            lang,
            ActiveTab::Settings,
            5,
        )?;
        render_pill_sheet(&wic, &dir.join("07-floating-pill.png"), paper, lang)?;
        #[cfg(feature = "plus")]
        super::audit_kernel::render_kernel_showcase(
            &wic,
            &dir.join("08-kernel-plus-light.png"),
            paper,
            lang,
        )?;
    }
    println!(
        "Rendered README showcase screenshots to {}",
        out_root.display()
    );
    Ok(())
}
