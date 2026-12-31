//! Offscreen Kernel page with reproducible telemetry and interaction targets.

use super::*;
use crate::{PlusKernelTab, Rect, Theme, ThemeId, ThemeMode, UiAction};
use std::time::{Duration, Instant};
use velt_core::SignatureStatus;
use velt_core::i18n::{Language, ResolvedLang, current_lang, set_current_lang};
use velt_core::plus::{
    DriverLatencyEntry, EtwDiagSnapshot, KernelDriverInfo, PoolTagInfo, ProcessEtwActivity,
    ProcessLifecycleEvent, etw_diag_flags,
};

fn snapshot(i: u64) -> EtwDiagSnapshot {
    let peak = 20 + (i * 59) % 660 + if i.is_multiple_of(11) { 740 } else { 0 };
    EtwDiagSnapshot {
        active: true,
        active_flags: etw_diag_flags::DPC
            | etw_diag_flags::INTERRUPT
            | etw_diag_flags::PROCESS
            | etw_diag_flags::CSWITCH
            | etw_diag_flags::HARD_FAULTS,
        window_ms: 930,
        total_events: 45_000 + i,
        events_lost: 0,
        dpc_isr_top: [
            ("ndis.sys", peak),
            ("dxgkrnl.sys", peak / 2),
            ("Wdf01000.sys", 36),
        ]
        .into_iter()
        .enumerate()
        .map(|(j, (name, us))| DriverLatencyEntry {
            driver_name: name.into(),
            routine_address: 0x1000 + j as u64,
            dpc_count: 72,
            dpc_total_us: us + 950,
            dpc_max_us: us,
            isr_count: 20,
            isr_total_us: 340,
            isr_max_us: 40,
        })
        .collect(),
        process_activity_top: vec![ProcessEtwActivity {
            pid: 6240,
            context_switches: 23_000 + i,
            hard_faults: 61,
            ..ProcessEtwActivity::default()
        }],
        recent_process_events: vec![ProcessLifecycleEvent {
            timestamp_100ns: i as i64 * 10_000_000,
            pid: 6260 + i as u32,
            parent_pid: 1,
            is_start: i.is_multiple_of(2),
            image_name: "WorkspaceAgent.exe".into(),
        }],
    }
}

fn drivers() -> Vec<KernelDriverInfo> {
    (0..145).map(|i| {
        let name = if i == 0 { "WorkspaceEndpointProtectionMonitor.sys".into() }
            else { format!("workspace_driver_{i:03}.sys") };
        let path = if i == 0 {
            format!(r"C:\Windows\System32\DriverStore\FileRepository\workspaceendpointprotectionmonitor.inf_amd64_23bab456fe9bd082\subdirectory\kernel\{name}")
        } else { format!(r"C:\Windows\System32\drivers\{name}") };
        KernelDriverInfo {
            name, path, image_base: 0xFFFF_F803_AFF0_0000 + i * 0x30000,
            image_size: 128 * 1024, load_order_index: i as u16,
            signature_status: Some(if i == 0 { SignatureStatus::Invalid("The catalog reports that the file does not match its signed contents. The driver package should be checked before trusting this module.".into()) }
                else { SignatureStatus::Verified }),
            signer: if i == 0 { None } else if i < 21 { Some("Workstation Devices Ltd.".into()) }
                else { Some("Microsoft Windows".into()) },
        }
    }).collect()
}

fn pools(step: u64) -> Vec<PoolTagInfo> {
    ["MmSt", "Ntff", "File", "CM25", "Cont", "HalD", "NtFs"]
        .into_iter()
        .map(str::to_owned)
        .chain((0..45).map(|i| format!("X{i:03}")))
        .enumerate()
        .map(|(i, tag)| PoolTagInfo {
            tag,
            paged_used_bytes: (400 - i as u64 * 5) * 85_000
                + if i == 1 { step * 360_000 } else { 0 },
            paged_allocs: 549_770,
            paged_frees: 480_100,
            non_paged_used_bytes: (72 - i as u64) * 105_000,
            non_paged_allocs: 125_000,
            non_paged_frees: 119_880,
        })
        .collect()
}

fn action_at(ui: &VeltUi, action: UiAction) -> Rect {
    let hit = ui
        .hit_regions
        .iter()
        .find(|h| h.action == action)
        .unwrap_or_else(|| panic!("missing {action:?}"));
    assert_eq!(
        ui.hit_test(hit.rect.x + hit.rect.w * 0.5, hit.rect.y + hit.rect.h * 0.5),
        action
    );
    hit.rect
}

/// Render a single localized Velt+ Kernel latency screenshot for README showcase use.
pub(super) fn render_kernel_showcase(
    wic: &IWICImagingFactory,
    out: &Path,
    id: ThemeId,
    lang: ResolvedLang,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_realistic_state();
    let mut ui = VeltUi::new(96)?;
    ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
    let language = if lang == ResolvedLang::EnUs {
        Language::EnUs
    } else {
        Language::ZhCn
    };
    ui.set_language(language, lang);
    set_current_lang(lang);
    ui.set_active_tab(ActiveTab::Kernel);
    ui.set_motion_enabled(false);
    ui.plus.etw_running = true;
    let start = Instant::now();
    for i in (0..38).filter(|i| !(16..=21).contains(i)) {
        ui.plus.push_etw_snapshot_at(
            snapshot(i),
            start + Duration::from_millis(i * 1450),
            1_781_413_978 + i,
        );
    }
    render_frame_to_png_sized(wic, &mut ui, &state, 1440, 860, out)
}

#[test]
#[ignore = "Manual Direct2D and WIC screenshots with deterministic Kernel interaction checks"]
fn render_kernel_audit_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    struct LanguageGuard(ResolvedLang);
    impl Drop for LanguageGuard {
        fn drop(&mut self) {
            set_current_lang(self.0);
        }
    }
    let _language = LanguageGuard(current_lang());
    let out = PathBuf::from(
        std::env::var_os("VELT_AUDIT_OUT_DIR").unwrap_or_else(|| "target/kernel_ui_review".into()),
    );
    std::fs::create_dir_all(&out)?;
    // SAFETY: WIC objects and D2D render targets live on this COM thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _com = ComGuard(true);
    // SAFETY: COM is initialized on this thread and the WIC factory is a valid out-param target.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let state = build_realistic_state();
    for &id in ThemeId::ALL {
        let mut ui = VeltUi::new(96)?;
        ui.theme = Theme::for_theme(id, ThemeMode::Light, ui.accent_color, None);
        ui.set_language(Language::ZhCn, ResolvedLang::ZhCn);
        set_current_lang(ResolvedLang::ZhCn);
        ui.set_active_tab(ActiveTab::Kernel);
        ui.set_motion_enabled(false);
        let save = |ui: &mut VeltUi, w, h, scene| {
            render_frame_to_png_sized(
                &wic,
                ui,
                &state,
                w,
                h,
                &out.join(format!("{}-{scene}.png", id.id())),
            )
        };
        save(&mut ui, 1240, 780, "idle")?;
        action_at(&ui, UiAction::PlusToggleEtw);
        ui.plus.etw_running = true;
        let start = Instant::now();
        for i in (0..38).filter(|i| !(16..=21).contains(i)) {
            ui.plus.push_etw_snapshot_at(
                snapshot(i),
                start + Duration::from_millis(i * 1450),
                1_781_413_978 + i,
            );
        }
        save(&mut ui, 1240, 780, "latency")?;
        let event = ui.plus.kernel_events_rect.expect("events area");
        assert!(ui.update_hover(event.x + 18.0, event.y + 9.0));
        let held = ui.plus.kernel_events().0[0].subject.clone();
        ui.plus.push_etw_snapshot_at(
            snapshot(38),
            start + Duration::from_millis(38 * 1450),
            1_781_414_016,
        );
        assert!(ui.plus.kernel_events().1.is_some_and(|n| n > 0));
        assert_eq!(ui.plus.kernel_events().0[0].subject, held);
        let some_id = *ui
            .hit_regions
            .iter()
            .filter_map(|h| match &h.action {
                UiAction::PlusPinKernelSample(Some(id)) => Some(id),
                _ => None,
            })
            .nth(12)
            .expect("timeline bar");
        ui.plus.pin_kernel_sample(Some(some_id));
        save(&mut ui, 1240, 780, "latency-held")?;
        action_at(&ui, UiAction::PlusPinKernelSample(None));
        assert!(ui.update_hover(0.0, 0.0));
        assert!(ui.plus.kernel_events().1.is_none());

        ui.plus.kernel_tab = PlusKernelTab::Drivers;
        ui.plus.drivers = drivers();
        let first = ui.plus.drivers[0].name.clone();
        ui.plus.kernel_selected_driver = Some(first.clone());
        ui.reset_scroll();
        save(&mut ui, 1240, 780, "drivers")?;
        let driver_path = ui
            .plus
            .visible_driver_file()
            .expect("visible driver path")
            .to_owned();
        assert_eq!(driver_path, ui.plus.drivers[0].path);
        let digest = "c1".repeat(32);
        ui.plus
            .driver_file_digests
            .insert(driver_path.clone(), Ok(digest.clone()));
        save(&mut ui, 1240, 780, "driver-digest")?;
        action_at(&ui, UiAction::PlusCopyKernelText(driver_path));
        action_at(&ui, UiAction::PlusCopyKernelText(digest.clone()));
        action_at(&ui, UiAction::PlusSelectKernelDriver(first.clone()));
        ui.list_scroll.offset = 20_000.0;
        ui.list_scroll.target = 20_000.0;
        save(&mut ui, 1240, 780, "drivers-bottom")?;
        let last = "workspace_driver_144.sys".to_owned();
        action_at(&ui, UiAction::PlusSelectKernelDriver(last.clone()));
        ui.plus.driver_search = "driver_144".into();
        ui.reset_scroll();
        save(&mut ui, 1240, 780, "drivers-search")?;
        action_at(&ui, UiAction::PlusSelectKernelDriver(last.clone()));
        action_at(&ui, UiAction::PlusClearDriverSearch);
        assert_eq!(
            ui.plus.kernel_selected_driver.as_deref(),
            Some(last.as_str())
        );
        ui.plus.driver_search = "no-such-driver".into();
        save(&mut ui, 1240, 780, "drivers-no-results")?;
        assert!(ui.plus.kernel_selected_driver.is_none());
        assert!(ui.plus.visible_driver_file().is_none());
        ui.plus.driver_search.clear();
        ui.plus.kernel_selected_driver = Some(first);
        ui.plus.kernel_driver_detail_open = true;
        ui.plus.kernel_driver_reveal_selection = true;
        ui.set_font_scale_pct(110);
        ui.theme = Theme::for_theme(id, ThemeMode::Dark, ui.accent_color, None);
        ui.set_language(Language::EnUs, ResolvedLang::EnUs);
        set_current_lang(ResolvedLang::EnUs);
        save(&mut ui, 800, 600, "driver-detail-narrow")?;
        action_at(&ui, UiAction::PlusCloseKernelDriver);
        let max = (ui.list_scroll.content_h - ui.list_scroll.viewport.h).max(0.0);
        ui.list_scroll.offset = max;
        ui.list_scroll.target = max;
        save(&mut ui, 800, 600, "driver-detail-narrow-scrolled")?;
        action_at(&ui, UiAction::PlusCopyKernelText(digest));
        assert!(ui.close_kernel_driver_detail());
        save(&mut ui, 800, 600, "driver-list-narrow")?;
        assert!(ui.plus.visible_driver_file().is_none());

        ui.plus.kernel_tab = PlusKernelTab::Pools;
        for i in 0..14 {
            ui.plus.record_pool_tags(pools(i));
        }
        ui.reset_scroll();
        save(&mut ui, 800, 600, "pools-narrow")?;
        action_at(&ui, UiAction::PlusTogglePoolTag("Ntff".into()));
        ui.plus.kernel_open_pool = Some("Ntff".into());
        ui.plus.pool_growing_only = true;
        save(&mut ui, 800, 600, "pool-expanded-narrow")?;
        action_at(&ui, UiAction::PlusTogglePoolGrowingOnly);
        action_at(&ui, UiAction::PlusTogglePoolTag("Ntff".into()));
        assert!(
            !ui.hit_regions
                .iter()
                .any(|h| h.action == UiAction::PlusTogglePoolTag("MmSt".into()))
        );
        save(&mut ui, 1240, 780, "pool-expanded-wide")?;
    }
    Ok(())
}
