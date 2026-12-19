//! Velt Task Manager desktop binary wiring `velt-core`, `velt-state`, `velt-win32`, and `velt-ui`.

#![windows_subsystem = "windows"]

mod actions;
mod maintenance;
mod worker;

use maintenance::{MaintenanceQueue, acknowledge_rules, flush_rules};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use velt_core::Fixed;
use worker::QueryWorker;

use velt_core::{
    CloseBehavior, CoreError, DiskSmartHealth, HistoryPoint, HistoryStore,
    IFEO_VERIFY_FAILED_WIN32, IconPixels, IfeoRemoveOutcome, MAX_CLEAN_LOG_ENTRIES,
    MemoryCleanLogEntry, MemoryCleanMode, MemoryCleanReport, MemoryCleanTargets, PaletteCommand,
    ReleaseInfo, RuleEvaluator, ServiceInfo, ServiceOp, TaskbarDockSide, TrustReport, UpdatePolicy,
    VeltSettings, WaitChainReport, WatchdogRule, analyze_process_wait_chain, check_latest_release,
    clean_system_memory, clean_system_memory_with_targets, download_and_apply_update,
    extract_exe_icon, find_lockers_for_paths, flush_dns_cache, inspect_process,
    inspect_process_for_instance, inspect_process_handles_for_instance,
    inspect_process_modules_for_instance, inspect_process_threads_for_instance, is_elevated,
    is_taskmgr_replaced, list_listening_ports, list_services, list_startup_items,
    list_user_sessions, load_clean_history, load_rules, normalize_lock_path, now_unix_secs,
    parse_lock_paths, parse_palette_command, parse_physical_drive_index, query_disk_smart_health,
    query_memory_overview, query_system_dark_mode, query_system_taskbar_dark_mode,
    remove_taskmgr_replacement, restart_service, resume_process_for_instance, save_clean_history,
    save_rules, set_taskmgr_replacement, start_service, stop_service, suspend_process_for_instance,
    sync_run_at_startup_if_needed, sync_taskmgr_replacement_if_needed,
    terminate_process_for_instance, top5_from_processes, trim_current_working_set,
    verify_process_trust,
};
use velt_state::{AppState, CollectorLoop, DrawerTab, SharedSnapshot, ViewMode};
use velt_ui::menu::{POPUP_MENU_WIDTH, PopupMenuEntry, PopupMenuView};
use velt_ui::painter::RenderPreference;
use velt_ui::pill::{
    FloatingPillView, PillDisplayConfig, PillStyle, TaskbarDisplayConfig, pill_dimensions,
    taskbar_dimensions,
};
use velt_ui::theme::{AccentColor, Theme, ThemeMode};
use velt_ui::{
    ActiveTab, DoubleClickAction, FocusedInput, HunterLockRow, HunterMode, UiAction, UpdateStatus,
    VeltUi,
};
use velt_win32::{
    CursorKind, PillHandler, PopupMenuHandler, SingleInstanceGuard, TaskbarDockLayout,
    TaskbarDockSide as Win32DockSide, TrayIconStyle, TrayMenuCmd, TrayMenuState, WindowBounds,
    WindowConfig, WindowHandler, acquire_single_instance_checked, activate_existing_instance,
    apply_pill_region, begin_window_spy, close_and_wait_takeover, close_window,
    compute_taskbar_dock_plan, copy_to_clipboard_if_current, create_pill_window,
    end_window_spy_instance_at_cursor, force_close_window, get_window_bounds, hide_to_tray,
    init_dpi_awareness, invalidate, is_foreground_fullscreen, is_shift_down, is_window_maximized,
    launch_native_taskmgr, open_file_location, pick_files_dialog, pick_folder_dialog,
    pick_open_json_dialog, pick_save_csv_dialog, pick_save_json_dialog, pick_startup_file_dialog,
    post_deferred_init, post_icon_ready, post_snapshot_ready, query_taskbar_edge,
    read_from_clipboard_checked, relaunch_elevated_with_args, release_capture, resize_pill_window,
    restore_and_focus_window, run_elevated_helper_and_wait, run_window, set_animation_timer,
    set_capture, set_caret_timer, set_pill_click_through, set_pill_opacity, set_pill_visible,
    set_window_dark_mode, set_window_topmost, show_message_box, show_popup_menu,
    sync_floating_pill_position, sync_pill_exact_rect, toggle_main_window_visibility,
    toggle_maximize_window, update_tray_icon_metrics,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

fn window_dpi(hwnd: HWND) -> u32 {
    // SAFETY: hwnd is a valid window handle on the UI thread; GetDpiForWindow returns 0 on invalid handles.
    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96)
}

fn window_scale(hwnd: HWND) -> f32 {
    window_dpi(hwnd) as f32 / 96.0
}

struct AppPopupMenuHandler {
    view: PopupMenuView,
}

impl PopupMenuHandler for AppPopupMenuHandler {
    fn on_menu_paint(&mut self, hwnd: HWND, hover: Option<(f32, f32)>, pressed: bool) {
        self.view.paint(hwnd, hover, pressed);
    }

    fn on_menu_size(&mut self, _hwnd: HWND, width: u32, height: u32) {
        self.view.resize(width, height);
    }

    fn on_menu_dpi_changed(&mut self, _hwnd: HWND, dpi: u32) {
        self.view.set_dpi(dpi);
    }

    fn hit_test_command(&self, lx: f32, ly: f32) -> Option<usize> {
        self.view.hit_test_command(lx, ly)
    }
}

pub(crate) fn to_win32_tray_style(style: velt_core::TrayIconStyle) -> TrayIconStyle {
    TrayIconStyle::from_u8(style.as_u8())
}

fn pill_cfg_from_settings(s: &VeltSettings) -> PillDisplayConfig {
    PillDisplayConfig {
        style: PillStyle::from_u8(s.floating_pill_style),
        surface: s.floating_pill_surface,
        byte_unit: s.byte_unit,
        metrics: s.floating_pill_metrics,
        show_bars: s.floating_pill_show_bars,
        net_speed_order: s.widget_net_speed_order,
        metric_order: s.widget_metric_order,
        density: s.widget_density,
        opacity_pct: s.floating_pill_opacity,
        show_labels: s.widget_show_labels,
    }
}

fn taskbar_cfg_from_settings(
    s: &VeltSettings,
    vertical: bool,
    dark_taskbar: bool,
) -> TaskbarDisplayConfig {
    TaskbarDisplayConfig {
        byte_unit: s.byte_unit,
        metrics: s.taskbar_display_metrics,
        layout_mode: s.taskbar_layout_mode,
        show_tray_preview: s.taskbar_show_tray_preview,
        vertical,
        dark_taskbar,
        net_speed_order: s.widget_net_speed_order,
        metric_order: s.widget_metric_order,
        density: s.widget_density,
        opacity_pct: s.floating_pill_opacity,
        show_labels: s.widget_show_labels,
        font_scale_pct: s.taskbar_font_scale_pct,
    }
}

fn refresh_memory_overview(ui: &mut VeltUi, state: &AppState) {
    if !state.paused && !state.ctrl_frozen {
        ui.memory_overview = query_memory_overview();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CleanTrigger {
    Manual,
    Tray,
    Threshold,
    Scheduled,
    Hotkey,
    Pill,
    Taskbar,
}

impl CleanTrigger {
    fn label(self) -> &'static str {
        let s = velt_core::i18n::strings();
        match self {
            Self::Manual => s.core.trigger_manual,
            Self::Tray => s.core.trigger_tray,
            Self::Threshold => s.core.trigger_threshold,
            Self::Scheduled => s.core.trigger_scheduled,
            Self::Hotkey => s.core.trigger_hotkey,
            Self::Pill => s.core.trigger_pill,
            Self::Taskbar => s.core.trigger_taskbar,
        }
    }
}

type PendingCleanQueue = Arc<Mutex<Vec<(CleanTrigger, MemoryCleanReport)>>>;

struct CleanInFlightGuard(Arc<AtomicBool>);

impl CleanInFlightGuard {
    fn try_acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(Arc::clone(flag)))
    }
}

impl Drop for CleanInFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct PillShared {
    maintenance: Option<Arc<MaintenanceQueue>>,
    data_dir: Option<std::path::PathBuf>,
    settings: VeltSettings,
    settings_load_failed: bool,
    settings_dirty: bool,
    settings_save_failed: bool,
    settings_unwritten: bool,
    settings_revision: u64,
    theme: Theme,
    cpu_pct: Option<f32>,
    mem_pct: f32,
    mem_used_bytes: u64,
    rx_bps: Option<u64>,
    tx_bps: Option<u64>,
    gpu_pct: Option<f32>,
    npu_pct: Option<f32>,
    disk_pct: Option<f32>,
    temp_celsius: Option<u32>,
    cpu_spark: [f32; 16],
    pill_hwnd: Option<HWND>,
    taskbar_hwnd: Option<HWND>,
    taskbar_vertical: bool,
    taskbar_dark: bool,
    main_hwnd: Option<HWND>,
    pending_clean: PendingCleanQueue,
    clean_in_flight: Arc<AtomicBool>,
}

fn cpu_label(cpu: Option<f32>) -> String {
    cpu.map_or_else(
        || velt_core::i18n::strings().app.pending_sample.to_owned(),
        |value| format!("{:.0}%", Fixed::new(value)),
    )
}

impl PillShared {
    fn apply_network_sample(&mut self, summary: &velt_core::SystemSummary) {
        let network = summary.network_rates();
        self.rx_bps = network.map(|(rx, _)| rx);
        self.tx_bps = network.map(|(_, tx)| tx);
    }

    fn apply_loaded_settings(&mut self, outcome: velt_core::SettingsLoadOutcome) {
        self.settings_load_failed = outcome.is_error();
        self.settings = outcome.into_settings();
        velt_core::i18n::apply_language_setting(self.settings.language);
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.settings_dirty = false;
        self.settings_unwritten = false;
        self.settings_save_failed = false;
    }

    fn should_open_onboarding(&self) -> bool {
        !self.settings_load_failed && !self.settings.onboarding_completed
    }

    fn settings_warning(&self) -> Option<&'static str> {
        let s = velt_core::i18n::strings();
        if self.settings_load_failed {
            Some(s.app.settings_warn_load_failed)
        } else if self.data_dir.is_none() {
            Some(s.app.settings_warn_no_data_dir)
        } else if self.settings_unwritten {
            Some(s.app.settings_warn_save_failed)
        } else {
            None
        }
    }

    fn acknowledge_settings(&mut self, revision: u64, ok: bool) {
        if self.settings_revision == revision {
            self.settings_dirty = !ok;
            self.settings_unwritten = !ok;
            self.settings_save_failed = !ok;
        }
    }

    fn save_settings(&mut self) {
        self.settings_dirty = true;
        self.settings_revision = self.settings_revision.wrapping_add(1);
        let revision = self.settings_revision;
        if self.settings_load_failed || self.data_dir.is_none() {
            self.acknowledge_settings(revision, false);
        } else if let Some(dir) = &self.data_dir {
            let path = dir.join("settings.json");
            if let Some(queue) = &self.maintenance {
                queue.send(Maintenance::Settings(SettingsWrite {
                    path,
                    revision,
                    value: Box::new(self.settings.clone()),
                }));
                return;
            }
            // Never block a live window when the background worker could not start.
            let ok = self.main_hwnd.is_none()
                && velt_core::save_settings_to(&path, &self.settings).is_ok();
            self.acknowledge_settings(revision, ok);
        }
        if self.settings_save_failed
            && let Some(hwnd) = self.main_hwnd
        {
            post_snapshot_ready(hwnd.0 as isize);
        }
    }

    fn retry_settings(&mut self) -> &'static str {
        let s = velt_core::i18n::strings();
        let Some(dir) = &self.data_dir else {
            return s.app.settings_retry_no_data_dir;
        };
        if self.settings_load_failed {
            // Never replace a repaired file with the in-memory defaults. Back up the
            // session separately, then let the next startup reapply all OS preferences.
            return match velt_core::load_settings_checked_from(&dir.join("settings.json")) {
                velt_core::SettingsLoadOutcome::Loaded(_) => s.app.settings_retry_original_readable,
                velt_core::SettingsLoadOutcome::LoadError(_) => {
                    s.app.settings_retry_original_unreadable
                }
                velt_core::SettingsLoadOutcome::Missing(_) => s.app.settings_retry_original_missing,
            };
        }
        self.save_settings();
        if self.settings_save_failed {
            s.app.settings_retry_save_failed
        } else if self.settings_dirty {
            s.app.settings_retry_submitted
        } else {
            s.app.settings_saved
        }
    }

    fn pending_settings(&mut self) -> Option<SettingsWrite> {
        self.maintenance = None;
        self.main_hwnd = None;
        if !self.settings_dirty || self.settings_load_failed {
            return None;
        }
        Some(SettingsWrite {
            path: self.data_dir.as_ref()?.join("settings.json"),
            revision: self.settings_revision,
            value: Box::new(self.settings.clone()),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillRole {
    Floating,
    Taskbar,
}

fn spawn_pill_clean(shared: &Rc<RefCell<PillShared>>, source: CleanTrigger) {
    let (pending_clean, clean_in_flight, raw_main) = {
        let st = shared.borrow();
        (
            st.pending_clean.clone(),
            st.clean_in_flight.clone(),
            st.main_hwnd.map_or(0, |h| h.0 as isize),
        )
    };
    if let Some(guard) = CleanInFlightGuard::try_acquire(&clean_in_flight) {
        std::thread::spawn(Box::new(move || {
            let _guard = guard;
            let report = clean_system_memory(MemoryCleanMode::Gentle);
            if let Ok(mut queue) = pending_clean.lock() {
                queue.push((source, report));
            }
            if raw_main != 0 {
                post_snapshot_ready(raw_main);
            }
        }) as Box<dyn FnOnce() + Send>);
    }
}

fn sync_pills_layout(shared: &Rc<RefCell<PillShared>>) {
    sync_floating_pill_layout(shared);
    sync_taskbar_display_layout(shared);
}

fn sync_floating_pill_layout(shared: &Rc<RefCell<PillShared>>) {
    let (enabled, auto_hide, click_through, saved_pos, cfg, has_gpu, has_disk, main_hwnd, ph) = {
        let st = shared.borrow();
        (
            st.settings.floating_pill_enabled,
            st.settings.floating_pill_auto_hide_fullscreen,
            st.settings.pill_click_through,
            st.settings.floating_pill_pos,
            pill_cfg_from_settings(&st.settings),
            st.gpu_pct.is_some(),
            st.disk_pct.is_some(),
            st.main_hwnd,
            st.pill_hwnd,
        )
    };
    let Some(ph) = ph else {
        return;
    };
    if !enabled {
        set_pill_visible(ph, false);
        return;
    }
    set_pill_click_through(ph, click_through);
    let hide_fs = auto_hide && main_hwnd.is_some_and(|mh| is_foreground_fullscreen(mh, ph));
    let scale = window_scale(ph);
    let (fw_f, fh_f) = pill_dimensions(&cfg, has_gpu, has_disk);
    let fw = (fw_f * scale).round() as i32;
    let fh = (fh_f * scale).round() as i32;
    sync_floating_pill_position(ph, fw, fh, saved_pos);
    apply_pill_region(ph, fw, fh, pill_radius_px(&cfg, fh, scale));
    set_pill_visible(ph, !hide_fs);
    if !hide_fs {
        invalidate(ph);
    }
}

fn sync_taskbar_display_layout(shared: &Rc<RefCell<PillShared>>) {
    let (enabled, auto_hide, dock_side, has_gpu, has_disk, main_hwnd, th) = {
        let st = shared.borrow();
        (
            st.settings.taskbar_display_enabled,
            st.settings.taskbar_display_auto_hide_fullscreen,
            st.settings.taskbar_display_side,
            st.gpu_pct.is_some(),
            st.disk_pct.is_some(),
            st.main_hwnd,
            st.taskbar_hwnd,
        )
    };
    let Some(th) = th else {
        return;
    };
    if !enabled {
        shared.borrow_mut().taskbar_vertical = false;
        set_pill_visible(th, false);
        return;
    }
    let is_vertical = query_taskbar_edge().is_vertical();
    let tb_cfg = {
        let mut st = shared.borrow_mut();
        st.taskbar_vertical = is_vertical;
        taskbar_cfg_from_settings(&st.settings, is_vertical, st.taskbar_dark)
    };
    set_pill_click_through(th, false);
    let hide_fs = auto_hide && main_hwnd.is_some_and(|mh| is_foreground_fullscreen(mh, th));
    let scale = velt_win32::query_taskbar_dpi() as f32 / 96.0;
    let (tw_f, th_f) = taskbar_dimensions(&tb_cfg, has_gpu, has_disk);
    let tw = (tw_f * scale).round() as i32;
    let th_px = (th_f * scale).round() as i32;
    let win32_side = match dock_side {
        TaskbarDockSide::Left => Win32DockSide::Left,
        TaskbarDockSide::Center => Win32DockSide::Center,
        TaskbarDockSide::Right => Win32DockSide::Right,
    };
    let plan = compute_taskbar_dock_plan(tw, th_px, None, win32_side);
    sync_taskbar_rect(shared, plan, hide_fs);
}

fn sync_taskbar_rect(
    shared: &Rc<RefCell<PillShared>>,
    plan: Option<TaskbarDockLayout>,
    hide_fs: bool,
) {
    let (th, vertical) = {
        let st = shared.borrow();
        (st.taskbar_hwnd, st.taskbar_vertical)
    };
    let Some(th) = th else {
        return;
    };
    match plan {
        Some(TaskbarDockLayout::Single { rect: (x, y, w, h) })
        | Some(TaskbarDockLayout::Split {
            left: (x, y, w, h), ..
        }) => {
            let dpi = velt_win32::query_taskbar_dpi().max(96);
            let scale = dpi as f32 / 96.0;
            let radius = if vertical {
                (10.0 * scale).round() as i32
            } else {
                h / 2
            };
            sync_pill_exact_rect(th, x, y, w, h, true);
            apply_pill_region(th, w, h, radius);
            set_pill_visible(th, !hide_fs);
            if !hide_fs {
                invalidate(th);
            }
        }
        None => {
            set_pill_visible(th, false);
        }
    }
}

fn pill_radius_px(cfg: &PillDisplayConfig, ph: i32, scale: f32) -> i32 {
    match cfg.style {
        PillStyle::Compact => ph / 2,
        PillStyle::Card | PillStyle::Ring => (14.0 * scale).round() as i32,
        PillStyle::Micro => (8.0 * scale).round() as i32,
    }
}

struct AppPillHandler {
    shared: Rc<RefCell<PillShared>>,
    view: Option<FloatingPillView>,
    last_dims: (i32, i32, i32),
    role: PillRole,
}

impl PillHandler for AppPillHandler {
    fn on_pill_paint(&mut self, hwnd: HWND) {
        let (cfg, tb_cfg, theme, hw_accel, metrics) = {
            let st = self.shared.borrow();
            (
                pill_cfg_from_settings(&st.settings),
                taskbar_cfg_from_settings(&st.settings, st.taskbar_vertical, st.taskbar_dark),
                st.theme,
                st.settings.hardware_acceleration,
                velt_ui::pill::PillMetrics {
                    cpu_pct: st.cpu_pct,
                    mem_pct: st.mem_pct,
                    mem_used_bytes: st.mem_used_bytes,
                    rx_bps: st.rx_bps,
                    tx_bps: st.tx_bps,
                    gpu_pct: st.gpu_pct,
                    npu_pct: st.npu_pct,
                    disk_pct: st.disk_pct,
                    temp_celsius: st.temp_celsius,
                    cpu_spark: st.cpu_spark,
                },
            )
        };
        let scale = window_scale(hwnd);
        if self.role == PillRole::Floating {
            let (lw, lh) =
                pill_dimensions(&cfg, metrics.gpu_pct.is_some(), metrics.disk_pct.is_some());
            let pw = (lw * scale).round() as i32;
            let ph = (lh * scale).round() as i32;
            let radius_px = pill_radius_px(&cfg, ph, scale);
            if (pw, ph, radius_px) != self.last_dims {
                self.last_dims = (pw, ph, radius_px);
                resize_pill_window(hwnd, pw, ph);
                apply_pill_region(hwnd, pw, ph, radius_px);
            }
        }
        if let Some(view) = &mut self.view {
            view.set_dpi((scale * 96.0).round() as u32);
            view.set_render_preference(if hw_accel {
                RenderPreference::Auto
            } else {
                RenderPreference::Software
            });
            view.theme = theme;
            match self.role {
                PillRole::Floating => view.paint(hwnd, &cfg, metrics),
                PillRole::Taskbar => view.paint_taskbar(hwnd, &tb_cfg, metrics),
            }
        }
    }

    fn on_pill_dpi_changed(&mut self, _hwnd: HWND, dpi: u32) {
        if let Some(view) = &mut self.view {
            view.set_dpi(dpi);
        }
    }

    fn on_pill_size(&mut self, _hwnd: HWND, width: u32, height: u32) {
        if let Some(view) = &mut self.view {
            view.resize(width, height);
        }
    }

    fn on_pill_double_click(&mut self) {
        if self.role != PillRole::Floating {
            return;
        }
        let (action, main_hwnd) = {
            let st = self.shared.borrow();
            (st.settings.floating_pill_dblclick, st.main_hwnd)
        };
        match action {
            velt_core::PillDoubleClickAction::OpenMain => {
                if let Some(main_hwnd) = main_hwnd {
                    toggle_main_window_visibility(main_hwnd);
                }
            }
            velt_core::PillDoubleClickAction::CleanMemory => {
                spawn_pill_clean(&self.shared, CleanTrigger::Pill);
            }
            velt_core::PillDoubleClickAction::CycleStyle => {
                {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_style = (st.settings.floating_pill_style + 1) % 4;
                    st.save_settings();
                }
                sync_floating_pill_layout(&self.shared);
            }
        }
    }

    fn on_pill_moved(&mut self, x: i32, y: i32) {
        if self.role != PillRole::Floating {
            return;
        }
        let mut st = self.shared.borrow_mut();
        st.settings.floating_pill_pos = Some((x, y));
        st.save_settings();
    }

    fn on_pill_workarea_changed(&mut self, _hwnd: HWND) {
        if self.role == PillRole::Taskbar && self.shared.borrow().settings.taskbar_display_enabled {
            let dark = query_system_taskbar_dark_mode();
            if let Some(d) = dark {
                self.shared.borrow_mut().taskbar_dark = d;
            }
            sync_taskbar_display_layout(&self.shared);
        }
    }

    fn on_pill_hover(&mut self, hwnd: HWND, lx: f32, ly: f32) {
        let should_repaint = self.role == PillRole::Taskbar
            || self.shared.borrow().settings.floating_pill_style == 1;
        if let Some(view) = &mut self.view {
            view.hover = Some((lx, ly));
        }
        if should_repaint {
            invalidate(hwnd);
        }
    }

    fn on_pill_mouse_leave(&mut self, hwnd: HWND) {
        let should_repaint = self.role == PillRole::Taskbar
            || self.shared.borrow().settings.floating_pill_style == 1;
        if let Some(view) = &mut self.view {
            view.hover = None;
        }
        if should_repaint {
            invalidate(hwnd);
        }
    }

    fn on_pill_quick_action(&mut self, lx: f32, ly: f32) -> bool {
        if self.role == PillRole::Taskbar {
            if let Some(main_hwnd) = self.shared.borrow().main_hwnd {
                toggle_main_window_visibility(main_hwnd);
            }
            return true;
        }
        let has_clean_btn = matches!(self.shared.borrow().settings.floating_pill_style, 0 | 1 | 3);
        if has_clean_btn
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.hit_test_clean_btn(lx, ly))
        {
            spawn_pill_clean(&self.shared, CleanTrigger::Pill);
            return true;
        }
        false
    }

    fn on_pill_right_click(&mut self, hwnd: HWND) {
        let (theme, cpu, mem, style, opacity, locked, dock_side) = {
            let st = self.shared.borrow();
            (
                st.theme,
                st.cpu_pct,
                st.mem_pct,
                st.settings.floating_pill_style,
                st.settings.floating_pill_opacity,
                st.settings.floating_pill_locked,
                st.settings.taskbar_display_side,
            )
        };
        let t = &velt_core::i18n::strings().tray;
        let entries = match self.role {
            PillRole::Taskbar => vec![
                PopupMenuEntry::Header(format!(
                    "{} · CPU {cpu} · MEM {mem:.0}%",
                    t.taskbar_header_prefix,
                    cpu = cpu_label(cpu),
                    mem = Fixed::new(mem)
                )),
                PopupMenuEntry::Action {
                    id: 20,
                    label: t.open_hide_velt.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 1,
                    label: t.clean_memory_quick.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 21,
                    label: t.taskbar_pos_left.to_owned(),
                    checked: dock_side == TaskbarDockSide::Left,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 22,
                    label: t.taskbar_pos_right.to_owned(),
                    checked: dock_side == TaskbarDockSide::Right,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 23,
                    label: t.close_taskbar_display.to_owned(),
                    checked: false,
                    danger: false,
                },
            ],
            PillRole::Floating => vec![
                PopupMenuEntry::Header(format!(
                    "{} · CPU {cpu} · MEM {mem:.0}%",
                    t.pill_header_prefix,
                    cpu = cpu_label(cpu),
                    mem = Fixed::new(mem)
                )),
                PopupMenuEntry::Action {
                    id: 1,
                    label: t.clean_memory_quick.to_owned(),
                    checked: false,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 2,
                    label: t.pill_style_compact.to_owned(),
                    checked: style == 0,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 3,
                    label: t.pill_style_two_line.to_owned(),
                    checked: style == 1,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 4,
                    label: t.pill_style_bar.to_owned(),
                    checked: style == 2,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 5,
                    label: t.pill_opacity_100.to_owned(),
                    checked: opacity == 100,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 6,
                    label: t.pill_opacity_92.to_owned(),
                    checked: opacity == 92,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 7,
                    label: t.pill_opacity_82.to_owned(),
                    checked: opacity == 82,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 8,
                    label: t.pill_opacity_72.to_owned(),
                    checked: opacity == 72,
                    danger: false,
                },
                PopupMenuEntry::Separator,
                PopupMenuEntry::Action {
                    id: 9,
                    label: t.pill_lock_position.to_owned(),
                    checked: locked,
                    danger: false,
                },
                PopupMenuEntry::Action {
                    id: 10,
                    label: t.close_desktop_pill.to_owned(),
                    checked: false,
                    danger: false,
                },
            ],
        };
        let dpi = window_dpi(hwnd);
        let Ok(view) = PopupMenuView::new(dpi, theme, entries, RenderPreference::Auto) else {
            return;
        };
        let lh = view.layout.height;
        let handler = AppPopupMenuHandler { view };
        let Some(cmd) = show_popup_menu(
            hwnd,
            POPUP_MENU_WIDTH,
            lh,
            self.role == PillRole::Taskbar,
            handler,
        ) else {
            return;
        };
        match cmd {
            1 => spawn_pill_clean(
                &self.shared,
                if self.role == PillRole::Taskbar {
                    CleanTrigger::Taskbar
                } else {
                    CleanTrigger::Pill
                },
            ),
            2..=4 => {
                let next_style = (cmd - 2) as u8;
                let (main_hwnd, ph) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_style = next_style;
                    st.save_settings();
                    (st.main_hwnd, st.pill_hwnd)
                };
                if let Some(p) = ph {
                    invalidate(p);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            5..=8 => {
                let next_op = match cmd {
                    5 => 100,
                    6 => 92,
                    7 => 82,
                    _ => 72,
                };
                let (main_hwnd, ph) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_opacity = next_op;
                    st.save_settings();
                    (st.main_hwnd, st.pill_hwnd)
                };
                if let Some(p) = ph {
                    set_pill_opacity(p, next_op);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            9 => {
                let main_hwnd = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_locked = !st.settings.floating_pill_locked;
                    st.save_settings();
                    st.main_hwnd
                };
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            10 => {
                let (main_hwnd, ph) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.floating_pill_enabled = false;
                    st.save_settings();
                    (st.main_hwnd, st.pill_hwnd)
                };
                if let Some(p) = ph {
                    set_pill_visible(p, false);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            20 => {
                if let Some(mh) = self.shared.borrow().main_hwnd {
                    toggle_main_window_visibility(mh);
                }
            }
            21 | 22 => {
                let next = if cmd == 21 {
                    TaskbarDockSide::Left
                } else {
                    TaskbarDockSide::Right
                };
                let main_hwnd = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.taskbar_display_side = next;
                    st.save_settings();
                    st.main_hwnd
                };
                sync_taskbar_display_layout(&self.shared);
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            23 => {
                let (main_hwnd, th) = {
                    let mut st = self.shared.borrow_mut();
                    st.settings.taskbar_display_enabled = false;
                    st.save_settings();
                    (st.main_hwnd, st.taskbar_hwnd)
                };
                if let Some(t) = th {
                    set_pill_visible(t, false);
                }
                if let Some(mh) = main_hwnd {
                    invalidate(mh);
                }
            }
            _ => {}
        }
    }

    fn is_pill_locked(&self) -> bool {
        self.role == PillRole::Taskbar || self.shared.borrow().settings.floating_pill_locked
    }

    fn pill_snap_edge(&self) -> bool {
        self.role == PillRole::Floating && self.shared.borrow().settings.floating_pill_snap_edge
    }
}

struct PendingHunterLockers {
    page: u64,
    summary: Option<String>,
    display_input: String,
    short_label: String,
    result: Result<Vec<HunterLockRow>, String>,
}

enum TabData {
    Startup(Vec<velt_core::StartupItem>),
    Users(Vec<velt_core::UserSession>),
    Services(Vec<ServiceInfo>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadIssue {
    Denied,
    Temporary,
}
impl ReadIssue {
    fn from_error(error: &CoreError) -> Self {
        if matches!(error, CoreError::AccessDenied | CoreError::Win32(5)) {
            Self::Denied
        } else {
            Self::Temporary
        }
    }
}

#[derive(Default)]
struct ReadRetry {
    failures: u8,
    skip: u8,
    blocked: bool,
}
impl ReadRetry {
    fn can_start(&mut self) -> bool {
        if self.blocked {
            return false;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return false;
        }
        true
    }
    fn observed(&mut self, issue: Option<ReadIssue>) -> Option<&'static str> {
        let s = velt_core::i18n::strings();
        match issue {
            None => {
                *self = Self::default();
                None
            }
            Some(ReadIssue::Denied) => {
                self.blocked = true;
                Some(s.app.notice_access_denied_f5)
            }
            Some(ReadIssue::Temporary) => {
                self.failures = self.failures.saturating_add(1);
                if self.failures > 3 {
                    self.blocked = true;
                    Some(s.app.notice_read_failed_f5)
                } else {
                    self.skip = (1 << (self.failures - 1)) - 1;
                    Some(s.app.notice_read_error_auto_retry)
                }
            }
        }
    }
}

struct DetailData {
    pid: u32,
    create_time: i64,
    tab: DrawerTab,
    page: u64,
    exited: bool,
    issue: Option<ReadIssue>,
    detail: Option<velt_core::ProcessDetail>,
    env: Option<velt_core::ProcessEnvInfo>,
    threads: Vec<velt_core::ThreadInfo>,
    modules: Vec<velt_core::ModuleInfo>,
}

struct SettingsWrite {
    path: std::path::PathBuf,
    revision: u64,
    value: Box<VeltSettings>,
}

enum Maintenance {
    Settings(SettingsWrite),
    Snapshot(Arc<velt_core::SystemSnapshot>, Arc<[WatchdogRule]>),
    History(Option<u64>),
    Rules(Arc<[WatchdogRule]>),
    Shutdown,
}

enum MaintenanceResult {
    SettingsSaved(u64, bool),
    HistoryWarning(String),
    RulesSaved(Arc<[WatchdogRule]>, Result<(), CoreError>),
    History(u64, Arc<[HistoryPoint]>),
    Alert(velt_core::RuleAlert, u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateCheckReason {
    Startup,
    Manual,
}

enum UpdateWorkerMsg {
    StartupDue(u64),
    Checked {
        reason: UpdateCheckReason,
        completed_at: u64,
        result: Result<ReleaseInfo, String>,
    },
    Downloaded {
        tag_name: String,
        result: Result<(), String>,
    },
}

type TabWorker = QueryWorker<(ActiveTab, u64), (u64, Result<TabData, CoreError>)>;
type TrustWorker =
    QueryWorker<(u32, i64, u64, String, String), (u32, i64, u64, Option<TrustReport>)>;
type HandlesWorker = QueryWorker<
    (u32, i64, u64),
    (
        u32,
        i64,
        u64,
        Result<Vec<velt_core::ProcessHandleItem>, CoreError>,
    ),
>;
type LockerWorker =
    QueryWorker<(Vec<String>, Option<Arc<velt_core::SystemSnapshot>>, u64), PendingHunterLockers>;
type SmartQueryWorker = QueryWorker<(u64, Vec<u32>), (u64, Vec<DiskSmartHealth>)>;
type IconReadyQueue = Arc<Mutex<Vec<(String, Option<IconPixels>)>>>;

// Test-only boundary for exercising the window callbacks without dispatching
// external work, reading the clipboard, or opening a real application session.
#[cfg(test)]
#[derive(Default)]
struct InputProbe {
    commands: Vec<String>,
    tasks: usize,
    clipboard: Option<String>,
    clipboard_writable: bool,
    clipboard_sequence: u32,
    csv: Option<String>,
}

#[derive(Default)]
struct ActionReceipts {
    sequence: u64,
    in_flight: usize,
    ready: VecDeque<String>,
}
impl ActionReceipts {
    fn start(&mut self) -> Option<u64> {
        // Apply backpressure before starting work, never evict a pending result.
        if self.in_flight + self.ready.len() >= 12 {
            return None;
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.in_flight += 1;
        Some(self.sequence)
    }
    fn finish(&mut self, id: u64, message: String) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if !message.is_empty() {
            self.ready.push_back(format!("#{id} · {message}"));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CopyTicket {
    request: u64,
    sequence: u32,
}
#[derive(Default)]
struct PendingCopy {
    request: u64,
    ready: Option<(CopyTicket, String)>,
}
impl PendingCopy {
    fn begin(&mut self, sequence: u32) -> CopyTicket {
        self.request = self.request.wrapping_add(1);
        self.ready = None;
        CopyTicket {
            request: self.request,
            sequence,
        }
    }
    fn finish(&mut self, ticket: CopyTicket, value: String) {
        if ticket.request == self.request {
            self.ready = Some((ticket, value))
        }
    }
}

#[derive(Clone, Copy)]
struct WindowPick {
    identity: (u32, i64),
    previous: Option<(u32, i64)>,
    page: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InitStage {
    Pending,
    Posted,
    Done,
}
impl InitStage {
    fn post(&mut self, send: impl FnOnce() -> bool) -> bool {
        if *self != Self::Pending {
            return false;
        }
        if send() {
            *self = Self::Posted;
            false
        } else {
            true
        }
    }
    fn run_once(&mut self) -> bool {
        std::mem::replace(self, Self::Done) != Self::Done
    }
}

fn replace_binding(
    previous: Option<velt_core::HotkeyConfig>,
    requested: Option<velt_core::HotkeyConfig>,
    release: impl FnOnce() -> Result<(), &'static str>,
    mut set: impl FnMut(Option<velt_core::HotkeyConfig>) -> Result<(), &'static str>,
) -> (Option<velt_core::HotkeyConfig>, Option<&'static str>) {
    if previous == requested {
        return (previous, None);
    }
    if previous.is_some()
        && let Err(reason) = release()
    {
        return (previous, Some(reason));
    }
    if requested.is_none() {
        return (None, None);
    }
    match set(requested) {
        Ok(()) => (requested, None),
        Err(error) => match previous {
            Some(old) if set(Some(old)).is_ok() => (previous, Some(error)),
            Some(_) => (
                None,
                Some(
                    velt_core::i18n::strings()
                        .app
                        .hotkey_conflict_restore_failed,
                ),
            ),
            None => (None, Some(error)),
        },
    }
}

struct VeltApp {
    #[cfg(test)]
    input_probe: Option<InputProbe>,
    state: AppState,
    shared: SharedSnapshot,
    tab_worker: Option<TabWorker>,
    detail_worker: Option<QueryWorker<(u32, i64, DrawerTab, u64), DetailData>>,
    handles_worker: Option<HandlesWorker>,
    trust_worker: Option<TrustWorker>,
    copy_path_worker: Option<QueryWorker<(CopyTicket, u32), (CopyTicket, String)>>,
    detail_request: Option<(u32, i64, DrawerTab, u64)>,
    detail_in_flight: bool,
    detail_retry: ReadRetry,
    handles_in_flight: Option<(u32, i64, u64)>,
    handles_retry: ReadRetry,
    maintenance: Option<Arc<MaintenanceQueue>>,
    unsaved_rules: Option<Arc<[WatchdogRule]>>,
    maintenance_thread: Option<std::thread::JoinHandle<()>>,
    maintenance_ready: mpsc::Receiver<MaintenanceResult>,
    maintenance_output: Option<mpsc::Sender<MaintenanceResult>>,
    rules: Arc<[WatchdogRule]>,
    wait_worker: Option<QueryWorker<velt_core::ProcessKey, Result<WaitChainReport, String>>>,
    smart_worker: Option<SmartQueryWorker>,
    smart_request_seq: u64,
    smart_request_page_gen: u64,
    pending_toast: Arc<Mutex<ActionReceipts>>,
    pending_clipboard: Arc<Mutex<PendingCopy>>,
    pending_clean: PendingCleanQueue,
    clean_in_flight: Arc<AtomicBool>,
    launched_command: Arc<Mutex<Option<String>>>,
    pending_services: Arc<Mutex<Option<()>>>,
    locker_worker: Option<LockerWorker>,
    icon_tx: Option<mpsc::Sender<String>>,
    icon_ready: IconReadyQueue,
    icon_queued: HashSet<String>,
    pill_shared: Rc<RefCell<PillShared>>,
    last_auto_clean: Option<std::time::Instant>,
    last_watch_save: Option<std::time::Instant>,
    watch_writer: Option<velt_state::ProcessWatchWriter>,
    last_interval_clean: Option<std::time::Instant>,
    fullscreen_throttled: bool,
    collector: Option<CollectorLoop>,
    ui: Option<VeltUi>,
    hwnd: Option<HWND>,
    dpi: u32,
    animating: bool,
    caret_timer_on: bool,
    deferred_start: InitStage,
    start_minimized: bool,
    pressed_action: Option<(UiAction, Option<(u32, i64)>)>,
    window_spy_active: bool,
    pending_window_pick: Option<WindowPick>,
    registered_hotkeys: [Option<velt_core::HotkeyConfig>; 4],
    takeover_pid: Option<u32>,
    data_dir: Option<std::path::PathBuf>,
    initial_tab: Option<u8>,
    instance_guard: Option<SingleInstanceGuard>,
    update_tx: mpsc::Sender<UpdateWorkerMsg>,
    update_rx: mpsc::Receiver<UpdateWorkerMsg>,
    update_in_flight: bool,
    update_generation: u64,
    pending_update_popup_tag: Option<String>,
    shown_update_popup_tag: Option<String>,
}

// Existing history formats require a measured CPU value. An incomplete
// interval cannot consume the minute slot: retry at the next valid observation.
fn history_cpu_due(
    summary: &velt_core::SystemSummary,
    last: &mut Option<std::time::Instant>,
    now: std::time::Instant,
) -> Option<f32> {
    let cpu = summary.cpu_rate()?;
    history_sample_due(last, now).then_some(cpu)
}

fn history_sample_due(last: &mut Option<std::time::Instant>, now: std::time::Instant) -> bool {
    if last.is_some_and(|t| now.duration_since(t).as_secs() < velt_core::HISTORY_SAMPLE_SECS) {
        return false;
    }
    *last = Some(now);
    true
}

// Called after the native window has been destroyed. Preserve the process lock
// until the very last write completes; a timeout is not permission to race a
// second writer or leave the user with partially persisted state.
fn drain_after_close(
    job: impl FnOnce() -> Vec<String> + Send + 'static,
    deadline: std::time::Duration,
    on_slow: impl FnOnce(),
) -> Vec<String> {
    let slot = Arc::new(Mutex::new(Some(job)));
    let worker = slot.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = std::thread::Builder::new()
        .name("velt-finish".into())
        .spawn(move || {
            let job = worker
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap();
            let result = job();
            let _ = tx.send(());
            result
        });
    match handle {
        Ok(handle) => {
            if matches!(
                rx.recv_timeout(deadline),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                on_slow();
            }
            handle.join().unwrap_or_else(|_| {
                vec![
                    velt_core::i18n::strings()
                        .app
                        .shutdown_save_worker_aborted
                        .into(),
                ]
            })
        }
        Err(_) => {
            // Resource exhaustion must not drop the final settings/watch edit.
            let job = slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap();
            job()
        }
    }
}

impl Drop for VeltApp {
    fn drop(&mut self) {
        let mut collector = self.collector.take();
        if let Some(worker) = &collector {
            worker.request_stop();
        }
        if let Some(tx) = self.maintenance.take() {
            tx.send(Maintenance::Shutdown);
        }
        let mut writer = self.watch_writer.take();
        if let Some(writer) = &writer
            && (self.state.process_watch.dirty || writer.take_error().is_some())
        {
            writer.save_async(&mut self.state.process_watch);
        }
        let fallback = if self.instance_guard.is_some()
            && writer.is_none()
            && self.state.process_watch.dirty
        {
            self.data_dir.as_ref().map(|dir| {
                (
                    dir.join("process_watch.bin"),
                    std::mem::take(&mut self.state.process_watch),
                )
            })
        } else {
            None
        };
        let pending = self.pill_shared.borrow_mut().pending_settings();
        let thread = self.maintenance_thread.take();
        let mut rules = self.unsaved_rules.take();
        if collector.is_none()
            && writer.is_none()
            && fallback.is_none()
            && pending.is_none()
            && thread.is_none()
            && rules.is_none()
        {
            return;
        }
        let ready = std::mem::replace(&mut self.maintenance_ready, mpsc::channel().1);
        let errors = drain_after_close(
            move || {
                let mut errors = Vec::new();
                if let Some(writer) = writer.as_mut() {
                    let result = match writer.finish_timeout(std::time::Duration::from_millis(250))
                    {
                        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
                            eprintln!("Velt: waiting for the final watch write");
                            writer.finish()
                        }
                        other => other,
                    };
                    if let Err(error) = result {
                        errors.push(format!(
                            "{}{error}",
                            velt_core::i18n::strings().app.shutdown_watch_prefix
                        ));
                    }
                }
                if let Some((path, store)) = fallback
                    && let Err(error) = store.save_to_path(&path)
                {
                    errors.push(format!(
                        "{}{error}",
                        velt_core::i18n::strings().app.shutdown_watch_prefix
                    ));
                }
                if let Some(handle) = thread
                    && handle.join().is_err()
                {
                    errors.push(
                        velt_core::i18n::strings()
                            .app
                            .shutdown_maint_worker_aborted
                            .into(),
                    );
                }
                let mut settings = pending;
                while let Ok(result) = ready.try_recv() {
                    match result {
                        MaintenanceResult::SettingsSaved(revision, true)
                            if settings
                                .as_ref()
                                .is_some_and(|pending| revision == pending.revision) =>
                        {
                            settings = None
                        }
                        MaintenanceResult::RulesSaved(saved, result) => {
                            acknowledge_rules(&mut rules, &saved, &result)
                        }
                        _ => {}
                    }
                }
                if let Err(error) = flush_rules(&mut rules, save_rules) {
                    errors.push(format!(
                        "{}{error}",
                        velt_core::i18n::strings().app.shutdown_rules_prefix
                    ));
                }
                if let Some(write) = settings
                    && let Err(error) = velt_core::save_settings_to(&write.path, &write.value)
                {
                    errors.push(format!(
                        "{}{error}",
                        velt_core::i18n::strings().app.shutdown_settings_prefix
                    ));
                }
                if let Some(worker) = collector.as_mut()
                    && !worker.stop_with_timeout(std::time::Duration::from_millis(250))
                {
                    eprintln!("Velt: a native sampler did not stop within its shutdown budget");
                }
                errors
            },
            std::time::Duration::from_secs(2),
            || eprintln!("Velt: waiting for pending data after window close"),
        );
        if !errors.is_empty() {
            let message = errors.join("\n");
            eprintln!("Velt: {message}");
            if self.instance_guard.is_some() {
                show_message_box(
                    velt_core::i18n::strings().app.shutdown_partial_save_title,
                    &message,
                    true,
                );
            }
        }
    }
}

fn collect_smart_drive_indices(state: &AppState) -> Vec<u32> {
    let Some(snapshot) = state.latest.as_ref() else {
        return Vec::new();
    };
    if let Some(selected) = state.active_disk(&snapshot.summary) {
        return parse_physical_drive_index(&selected.instance)
            .into_iter()
            .collect();
    }
    let mut indices: Vec<u32> = snapshot
        .summary
        .disks
        .iter()
        .filter_map(|d| parse_physical_drive_index(&d.instance))
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

impl VeltApp {
    fn prepare_instance(
        &mut self,
        takeover: impl FnOnce(u32) -> Option<SingleInstanceGuard>,
    ) -> bool {
        if self.instance_guard.is_none() {
            self.instance_guard = self.takeover_pid.take().and_then(takeover);
        }
        if self.instance_guard.is_none() {
            return false;
        }
        if let Some(dir) = &self.data_dir {
            let outcome = velt_core::load_settings_checked_from(&dir.join("settings.json"));
            self.pill_shared.borrow_mut().apply_loaded_settings(outcome);
        }
        self.state.process_watch = self
            .data_dir
            .as_ref()
            .map(|dir| {
                velt_state::ProcessWatchStore::load_from_path(&dir.join("process_watch.bin"))
            })
            .unwrap_or_default();
        self.rules = load_rules().into();
        true
    }

    fn save_process_watch(&mut self) {
        if let Some(writer) = &self.watch_writer {
            writer.save_async(&mut self.state.process_watch);
            self.last_watch_save = Some(std::time::Instant::now());
        }
    }

    fn start_workers(&mut self, raw_hwnd: isize) {
        if self.instance_guard.is_none() {
            return;
        }
        if self.state.process_watch.load_issue().is_none()
            && let Some(path) = self.data_dir.as_ref().map(|d| d.join("process_watch.bin"))
        {
            self.watch_writer = velt_state::ProcessWatchWriter::new(path).ok();
        }
        self.tab_worker = QueryWorker::start(
            |(tab, page)| {
                let data = match tab {
                    ActiveTab::Startup => list_startup_items().map(TabData::Startup),
                    ActiveTab::Users => list_user_sessions().map(TabData::Users),
                    _ => list_services().map(TabData::Services),
                };
                (page, data)
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.detail_worker = QueryWorker::start(
            |(pid, create_time, tab, page)| {
                let expected_create_time = (create_time > 0).then_some(create_time);
                let detail_res = inspect_process_for_instance(pid, expected_create_time);
                let mut exited = matches!(detail_res, Err(CoreError::NotFound));
                let issue = detail_res.as_ref().err().map(ReadIssue::from_error);
                let detail = detail_res.ok();
                let mut result = DetailData {
                    pid,
                    create_time,
                    tab,
                    page,
                    exited,
                    issue,
                    detail,
                    env: None,
                    threads: Vec::new(),
                    modules: Vec::new(),
                };
                if !exited {
                    match tab {
                        DrawerTab::Overview => {}
                        DrawerTab::Modules => {
                            match inspect_process_modules_for_instance(pid, expected_create_time) {
                                Ok(modules) => result.modules = modules,
                                Err(CoreError::NotFound) => exited = true,
                                Err(error) => result.issue = Some(ReadIssue::from_error(&error)),
                            }
                        }
                        DrawerTab::ThreadsHandles => {
                            match inspect_process_threads_for_instance(pid, expected_create_time) {
                                Ok(threads) => result.threads = threads,
                                Err(CoreError::NotFound) => exited = true,
                                Err(error) => result.issue = Some(ReadIssue::from_error(&error)),
                            }
                        }
                    }
                    result.exited = exited;
                }
                result
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.handles_worker = QueryWorker::start(
            |(pid, create_time, page)| {
                let expected_create_time = (create_time > 0).then_some(create_time);
                let res = list_listening_ports(&[]).and_then(|ports| {
                    inspect_process_handles_for_instance(pid, expected_create_time, &ports)
                });
                (pid, create_time, page, res)
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.trust_worker = QueryWorker::start(
            |(pid, created, page, path, name): (u32, i64, u64, String, String)| {
                let expected_create_time = (created > 0).then_some(created);
                let trust = match inspect_process_for_instance(pid, expected_create_time) {
                    Ok(detail) => {
                        let resolved = if path.is_empty() {
                            detail.exe_path
                        } else {
                            path
                        };
                        Some(verify_process_trust(&resolved, &name))
                    }
                    Err(CoreError::NotFound) => None,
                    Err(_) => {
                        let resolved = resolve_process_path(pid, path);
                        Some(verify_process_trust(&resolved, &name))
                    }
                };
                (pid, created, page, trust)
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.wait_worker = QueryWorker::start(
            |key| analyze_process_wait_chain(key).map_err(|e| e.to_string()),
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.smart_worker = QueryWorker::start(
            |(req_id, drive_indices): (u64, Vec<u32>)| {
                let mut results = Vec::with_capacity(drive_indices.len());
                for idx in drive_indices {
                    results.push(query_disk_smart_health(idx));
                }
                (req_id, results)
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.copy_path_worker = QueryWorker::start(
            |(ticket, pid)| (ticket, resolve_process_path(pid, String::new())),
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        self.locker_worker = QueryWorker::start(
            |(paths, snapshot, page): (
                Vec<String>,
                Option<Arc<velt_core::SystemSnapshot>>,
                u64,
            )| {
                let snap_procs = snapshot
                    .as_ref()
                    .map_or(&[][..], |s| s.processes.as_slice());
                let mut dir_cnt = 0usize;
                let mut file_cnt = 0usize;
                for p in &paths {
                    if std::path::Path::new(p).is_dir() {
                        dir_cnt += 1;
                    } else {
                        file_cnt += 1;
                    }
                }
                let s = velt_core::i18n::strings();
                let summary = if paths.len() > 1 {
                    Some(format!(
                        "{}{}{}{}{}{}{}",
                        s.app.hunter_selected_prefix,
                        paths.len(),
                        s.app.hunter_selected_files_mid,
                        file_cnt,
                        s.app.hunter_selected_folders_mid,
                        dir_cnt,
                        s.app.hunter_selected_suffix
                    ))
                } else if dir_cnt == 1 {
                    Some(s.app.hunter_folder_mode_hint.to_owned())
                } else {
                    None
                };
                let display_input = paths.join("; ");
                let short_label = paths.first().map_or_else(String::new, |path| path.clone());
                let res = find_lockers_for_paths(&paths, snap_procs).map(|lockers| {
                    lockers
                        .into_iter()
                        .map(|info| {
                            let sample = snap_procs
                                .iter()
                                .find(|p| p.pid == info.pid && p.create_time == info.create_time);
                            let exe_path =
                                sample.map(|p| p.exe_path.to_string()).unwrap_or_default();
                            let is_suspended = sample.is_some_and(|p| p.is_suspended);
                            let process_name = if info.process_name.is_empty() {
                                sample
                                    .map_or_else(|| format!("PID {}", info.pid), |p| p.name.clone())
                            } else {
                                info.process_name
                            };
                            HunterLockRow {
                                pid: info.pid,
                                create_time: info.create_time,
                                process_name,
                                service_name: info.service_name,
                                app_type: info.app_type,
                                is_suspended,
                                exe_path,
                                matched_target: info.matched_target,
                            }
                        })
                        .collect()
                });
                PendingHunterLockers {
                    page,
                    summary,
                    display_input,
                    short_label,
                    result: res,
                }
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        let tx = Arc::new(MaintenanceQueue::default());
        let rx = tx.clone();
        let Some(output) = self.maintenance_output.take() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("velt-maintenance".into())
            .spawn(Box::new(move || {
                let mut history = HistoryStore::load();
                if let Some(issue) = history.load_issue() {
                    let _ = output.send(MaintenanceResult::HistoryWarning(format!(
                        "{issue}{}",
                        velt_core::i18n::strings()
                            .app
                            .history_issue_memory_only_suffix
                    )));
                    post_snapshot_ready(raw_hwnd);
                }
                let mut history_save_failed = false;
                let mut published_history: Option<Arc<[HistoryPoint]>> = None;
                let mut evaluator = RuleEvaluator::new();
                let mut rule_alerts = Vec::with_capacity(64);
                let mut last_history_sample = None;
                let mut history_page = None;
                loop {
                    match rx.recv() {
                        Maintenance::Shutdown => {
                            if history.load_issue().is_none()
                                && let Err(error) = history.save()
                            {
                                eprintln!("Could not save history: {error}");
                            }
                            break;
                        }
                        Maintenance::Settings(write) => {
                            let ok = velt_core::save_settings_to(&write.path, &write.value).is_ok();
                            let _ =
                                output.send(MaintenanceResult::SettingsSaved(write.revision, ok));
                            post_snapshot_ready(raw_hwnd);
                        }
                        Maintenance::Rules(rules) => {
                            evaluator.update_rules(&rules);
                            let result = save_rules(&rules);
                            let _ = output.send(MaintenanceResult::RulesSaved(rules, result));
                            post_snapshot_ready(raw_hwnd);
                        }
                        Maintenance::History(Some(page)) => {
                            history_page = Some(page);
                            let published = published_history.get_or_insert_with(|| {
                                history.entries().iter().cloned().collect::<Vec<_>>().into()
                            });
                            let _ = output
                                .send(MaintenanceResult::History(page, Arc::clone(published)));
                            post_snapshot_ready(raw_hwnd);
                        }
                        Maintenance::History(None) => {
                            history_page = None;
                            published_history = None;
                        }
                        Maintenance::Snapshot(snap, rules) => {
                            // A warmup frame cannot trigger alerts or spend the minute slot.
                            if snap.summary.telemetry_pending {
                                continue;
                            }
                            evaluator.evaluate_into(&rules, &snap.processes, &mut rule_alerts);
                            for alert in rule_alerts.drain(..) {
                                let _ =
                                    output.send(MaintenanceResult::Alert(alert, snap.timestamp_ms));
                                post_snapshot_ready(raw_hwnd);
                            }
                            let now = now_unix_secs();
                            let s = &snap.summary;
                            let Some(cpu_percent) = history_cpu_due(
                                s,
                                &mut last_history_sample,
                                std::time::Instant::now(),
                            ) else {
                                continue;
                            };
                            history.push(HistoryPoint {
                                timestamp_secs: now,
                                cpu_percent,
                                memory_percent: if s.memory_total_bytes == 0 {
                                    0.0
                                } else {
                                    (s.memory_used_bytes as f64 / s.memory_total_bytes as f64
                                        * 100.0) as f32
                                },
                                disk_kbps: (s.disk_total_bytes_per_sec / 1024).min(u32::MAX as u64)
                                    as u32,
                                net_kbps: s.history_network_kbps(),
                                top_processes: top5_from_processes(&snap.processes),
                            });
                            if history.load_issue().is_none() {
                                let result = history.save();
                                if !history_save_failed && let Err(err) = &result {
                                    let _ =
                                        output.send(MaintenanceResult::HistoryWarning(format!(
                                            "{}{err}",
                                            velt_core::i18n::strings()
                                                .app
                                                .history_save_failed_prefix
                                        )));
                                    post_snapshot_ready(raw_hwnd);
                                }
                                history_save_failed = result.is_err();
                            }
                            if let Some(page) = history_page {
                                let published: Arc<[HistoryPoint]> =
                                    history.entries().iter().cloned().collect::<Vec<_>>().into();
                                let _ = output
                                    .send(MaintenanceResult::History(page, Arc::clone(&published)));
                                published_history = Some(published);
                                post_snapshot_ready(raw_hwnd);
                            } else {
                                published_history = None;
                            }
                        }
                    }
                }
            }) as Box<dyn FnOnce() + Send>);
        if let Ok(handle) = spawned {
            self.maintenance = Some(tx);
            self.maintenance_thread = Some(handle);
        }
        self.pill_shared.borrow_mut().maintenance = self.maintenance.clone();
        if (self.tab_worker.is_none()
            || self.detail_worker.is_none()
            || self.trust_worker.is_none()
            || self.copy_path_worker.is_none()
            || self.maintenance.is_none())
            && let Some(ui) = &mut self.ui
        {
            ui.show_toast(velt_core::i18n::strings().app.worker_start_failed);
        }
    }

    fn new(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
    ) -> Self {
        Self::new_with_data_dir(
            takeover_pid,
            initial_tab,
            instance_guard,
            velt_core::app_data_dir().as_deref(),
        )
    }

    fn new_with_data_dir(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
        data_dir: Option<&std::path::Path>,
    ) -> Self {
        Self::new_with_environment(
            takeover_pid,
            initial_tab,
            instance_guard,
            data_dir,
            query_system_taskbar_dark_mode().unwrap_or(true),
        )
    }

    fn new_with_environment(
        takeover_pid: Option<u32>,
        initial_tab: Option<u8>,
        instance_guard: Option<SingleInstanceGuard>,
        data_dir: Option<&std::path::Path>,
        taskbar_dark: bool,
    ) -> Self {
        let (maintenance_output, maintenance_ready) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let pending_clean = Arc::new(Mutex::new(Vec::new()));
        let clean_in_flight = Arc::new(AtomicBool::new(false));
        Self {
            #[cfg(test)]
            input_probe: None,
            state: AppState::new(),
            shared: SharedSnapshot::new(),
            tab_worker: None,
            detail_worker: None,
            handles_worker: None,
            trust_worker: None,
            copy_path_worker: None,
            detail_request: None,
            detail_in_flight: false,
            detail_retry: ReadRetry::default(),
            handles_in_flight: None,
            handles_retry: ReadRetry::default(),
            maintenance: None,
            unsaved_rules: None,
            maintenance_ready,
            maintenance_thread: None,
            maintenance_output: Some(maintenance_output),
            rules: Arc::from([]),
            wait_worker: None,
            smart_worker: None,
            smart_request_seq: 0,
            smart_request_page_gen: 0,
            pending_toast: Arc::default(),
            pending_clipboard: Arc::default(),
            pending_clean: pending_clean.clone(),
            clean_in_flight: clean_in_flight.clone(),
            launched_command: Arc::new(Mutex::new(None)),
            pending_services: Arc::new(Mutex::new(None)),
            locker_worker: None,
            icon_tx: None,
            icon_ready: Arc::new(Mutex::new(Vec::new())),
            icon_queued: HashSet::new(),
            pill_shared: Rc::new(RefCell::new({
                let outcome = data_dir
                    .map(|dir| velt_core::load_settings_checked_from(&dir.join("settings.json")))
                    .unwrap_or_else(|| {
                        velt_core::SettingsLoadOutcome::Missing(VeltSettings::default())
                    });
                let settings_load_failed = outcome.is_error();
                let settings = outcome.into_settings();
                PillShared {
                    maintenance: None,
                    data_dir: data_dir.map(std::path::Path::to_owned),
                    settings_load_failed,
                    settings_dirty: false,
                    settings_save_failed: false,
                    settings_unwritten: false,
                    settings_revision: 0,
                    settings,
                    theme: Theme::light(),
                    cpu_pct: None,
                    mem_pct: 0.0,
                    mem_used_bytes: 0,
                    rx_bps: None,
                    tx_bps: None,
                    gpu_pct: None,
                    npu_pct: None,
                    disk_pct: None,
                    temp_celsius: None,
                    cpu_spark: [0.0; 16],
                    pill_hwnd: None,
                    taskbar_hwnd: None,
                    taskbar_vertical: false,
                    taskbar_dark,
                    main_hwnd: None,
                    pending_clean,
                    clean_in_flight,
                }
            })),
            last_auto_clean: None,
            last_watch_save: None,
            watch_writer: None,
            last_interval_clean: None,
            fullscreen_throttled: false,
            collector: None,
            ui: None,
            hwnd: None,
            dpi: 96,
            animating: false,
            caret_timer_on: false,
            deferred_start: InitStage::Pending,
            start_minimized: false,
            pressed_action: None,
            window_spy_active: false,
            pending_window_pick: None,
            registered_hotkeys: [None; 4],
            takeover_pid,
            data_dir: data_dir.map(std::path::Path::to_owned),
            initial_tab,
            instance_guard,
            update_tx,
            update_rx,
            update_in_flight: false,
            update_generation: 0,
            pending_update_popup_tag: None,
            shown_update_popup_tag: None,
        }
    }

    fn spawn_update_check(&mut self, raw_hwnd: isize, delay_secs: u64, reason: UpdateCheckReason) {
        if self.update_in_flight {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        if delay_secs > 0 {
            let turn = self.update_generation;
            #[cfg(test)]
            if self.input_probe.is_some() {
                let _ = self.update_tx.send(UpdateWorkerMsg::StartupDue(turn));
                return;
            }
            let tx = self.update_tx.clone();
            if let Err(err) = std::thread::Builder::new()
                .name("velt-startup-clock".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(delay_secs));
                    if tx.send(UpdateWorkerMsg::StartupDue(turn)).is_ok() {
                        post_snapshot_ready(raw_hwnd);
                    }
                })
                && let Some(ui) = &mut self.ui
            {
                ui.update_status = UpdateStatus::Error(err.to_string());
            }
            return;
        }
        self.update_in_flight = true;
        if let Some(ui) = &mut self.ui {
            ui.update_status = UpdateStatus::Checking;
        }
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return;
        }
        let tx = self.update_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("velt-update-check".to_owned())
            .spawn(move || {
                let res =
                    check_latest_release(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string());
                let completed_at = now_unix_secs();
                let _ = tx.send(UpdateWorkerMsg::Checked {
                    reason,
                    completed_at,
                    result: res,
                });
                post_snapshot_ready(raw_hwnd);
            });
        if let Err(err) = spawned {
            self.update_in_flight = false;
            if let Some(ui) = &mut self.ui {
                ui.update_status = UpdateStatus::Error(format!(
                    "{}{err}",
                    velt_core::i18n::strings()
                        .app
                        .update_thread_start_failed_prefix
                ));
            }
        }
    }

    fn spawn_update_download(
        &mut self,
        raw_hwnd: isize,
        tag_name: String,
        download_url: String,
        sha256sums_url: Option<String>,
    ) {
        if self.update_in_flight {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        self.update_in_flight = true;
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return;
        }
        if let Some(ui) = &mut self.ui {
            ui.update_status = UpdateStatus::Downloading {
                latest_tag: tag_name.clone(),
            };
        }
        let tx = self.update_tx.clone();
        std::thread::spawn(Box::new(move || {
            let res = download_and_apply_update(&download_url, sha256sums_url.as_deref())
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(UpdateWorkerMsg::Downloaded {
                tag_name,
                result: res,
            });
            post_snapshot_ready(raw_hwnd);
        }) as Box<dyn FnOnce() + Send>);
    }

    fn consume_update_messages(&mut self, hwnd: HWND) -> bool {
        let mut dirty = false;
        while let Ok(msg) = self.update_rx.try_recv() {
            if let UpdateWorkerMsg::StartupDue(turn) = &msg {
                let permitted = self.pill_shared.borrow().settings.effective_update_policy()
                    != UpdatePolicy::Manual;
                if *turn == self.update_generation && !self.update_in_flight && permitted {
                    self.spawn_update_check(hwnd.0 as isize, 0, UpdateCheckReason::Startup);
                    dirty = true;
                }
                continue;
            }
            dirty = true;
            self.update_in_flight = false;
            match msg {
                UpdateWorkerMsg::StartupDue(_) => continue,
                UpdateWorkerMsg::Checked {
                    reason,
                    completed_at,
                    result,
                } => {
                    let (update_policy, skipped_version) = {
                        let mut st = self.pill_shared.borrow_mut();
                        let policy = st.settings.effective_update_policy();
                        if reason == UpdateCheckReason::Startup && policy == UpdatePolicy::Manual {
                            if let Some(ui) = &mut self.ui
                                && ui.update_status == UpdateStatus::Checking
                            {
                                ui.update_status = UpdateStatus::Idle;
                            }
                            continue;
                        }
                        st.settings.last_update_check = Some(completed_at);
                        st.save_settings();
                        (policy, st.settings.skipped_version.clone())
                    };
                    if let Some(ui) = &mut self.ui {
                        ui.last_update_check = Some(completed_at);
                    }
                    match result {
                        Ok(info) => {
                            if info.is_newer {
                                let skipped =
                                    skipped_version.as_deref() == Some(info.tag_name.as_str());

                                let tag = info.tag_name.clone();
                                let auto_install_target = if reason == UpdateCheckReason::Startup
                                    && !skipped
                                    && update_policy == UpdatePolicy::Auto
                                    && info.prerelease != Some(true)
                                {
                                    match (info.download_url.clone(), info.sha256sums_url.clone()) {
                                        (Some(dl_url), Some(sums_url)) => Some((dl_url, sums_url)),
                                        _ => None,
                                    }
                                } else {
                                    None
                                };
                                let visible = !hwnd.0.is_null()
                                    // SAFETY: hwnd is the live main window handle.
                                    && unsafe {
                                        IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
                                    };
                                if let Some(ui) = &mut self.ui {
                                    ui.update_status = UpdateStatus::Available {
                                        latest_tag: info.tag_name,
                                        html_url: info.html_url,
                                        download_url: info.download_url,
                                        sha256sums_url: info.sha256sums_url,
                                        summary: info.body_summary,
                                        asset_size_bytes: info.asset_size_bytes,
                                        published_at: info.published_at,
                                        prerelease: info.prerelease,
                                        skipped,
                                    };
                                    if skipped || auto_install_target.is_some() {
                                        if self.pending_update_popup_tag.as_deref()
                                            == Some(tag.as_str())
                                        {
                                            self.pending_update_popup_tag = None;
                                        }
                                        ui.update_popup_visible = false;
                                    } else if reason == UpdateCheckReason::Manual
                                        || self.shown_update_popup_tag.as_deref()
                                            != Some(tag.as_str())
                                    {
                                        if visible {
                                            ui.update_popup_visible = true;
                                            self.shown_update_popup_tag = Some(tag.clone());
                                            self.pending_update_popup_tag = None;
                                        } else {
                                            self.pending_update_popup_tag = Some(tag.clone());
                                        }
                                    }
                                }
                                if let Some((dl_url, sums_url)) = auto_install_target {
                                    self.spawn_update_download(
                                        hwnd.0 as isize,
                                        tag,
                                        dl_url,
                                        Some(sums_url),
                                    );
                                }
                            } else {
                                self.pending_update_popup_tag = None;
                                if let Some(ui) = &mut self.ui {
                                    ui.update_status = UpdateStatus::UpToDate {
                                        latest_tag: info.tag_name,
                                    };
                                    ui.update_popup_visible = false;
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = &mut self.ui {
                                ui.update_status = UpdateStatus::Error(err);
                            }
                        }
                    }
                }
                UpdateWorkerMsg::Downloaded {
                    tag_name,
                    result: Ok(()),
                } => {
                    if let Some(ui) = &mut self.ui {
                        let notice = format!(
                            "{tag_name}{}",
                            velt_core::i18n::strings().app.update_manual_verify_suffix
                        );
                        ui.update_status = UpdateStatus::ReadyToRestart {
                            latest_tag: tag_name,
                        };
                        ui.show_toast(notice);
                    }
                }
                UpdateWorkerMsg::Downloaded {
                    result: Err(err), ..
                } => {
                    if let Some(ui) = &mut self.ui {
                        ui.update_status = UpdateStatus::Error(err.clone());
                        ui.show_toast(actions::concat_str(
                            velt_core::i18n::strings().app.auto_update_failed_prefix,
                            &err,
                            "",
                        ));
                    }
                }
            }
        }
        dirty
    }

    fn request_elevated_takeover(&self, hwnd: Option<HWND>) -> bool {
        let old_pid = std::process::id();
        let bounds = hwnd.and_then(get_window_bounds);
        let hidden = hwnd.is_some_and(|h| {
            // SAFETY: h is the live main window handle.
            unsafe { !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool() }
        });
        let tab = self
            .ui
            .as_ref()
            .map(|u| u.active_tab.nav_index() as u8)
            .unwrap_or(0);
        let args = format_takeover_args(old_pid, bounds, tab, hidden);
        relaunch_elevated_with_args(&args)
    }

    fn ensure_pill_created(&mut self) -> Option<HWND> {
        if let Some(ph) = self.pill_shared.borrow().pill_hwnd {
            return Some(ph);
        }
        let (pos, opacity, theme, hw_accel, cfg, has_gpu, has_disk) = {
            let st = self.pill_shared.borrow();
            (
                st.settings.floating_pill_pos,
                st.settings.floating_pill_opacity,
                st.theme,
                st.settings.hardware_acceleration,
                pill_cfg_from_settings(&st.settings),
                st.gpu_pct.is_some(),
                st.disk_pct.is_some(),
            )
        };
        let scale = (self.dpi.max(96) as f32) / 96.0;
        let (lw, lh) = pill_dimensions(&cfg, has_gpu, has_disk);
        let w = (lw * scale).round() as i32;
        let h = (lh * scale).round() as i32;
        let radius_px = pill_radius_px(&cfg, h, scale);
        let mut view = FloatingPillView::new(self.dpi, theme).ok()?;
        view.set_render_preference(if hw_accel {
            RenderPreference::Auto
        } else {
            RenderPreference::Software
        });
        let handler = AppPillHandler {
            shared: self.pill_shared.clone(),
            view: Some(view),
            last_dims: (w, h, radius_px),
            role: PillRole::Floating,
        };
        let ph = create_pill_window(w, h, pos, opacity, handler).ok()?;
        self.pill_shared.borrow_mut().pill_hwnd = Some(ph);
        sync_floating_pill_layout(&self.pill_shared);
        Some(ph)
    }

    fn ensure_taskbar_created(&mut self) -> Option<HWND> {
        if let Some(th) = self.pill_shared.borrow().taskbar_hwnd {
            return Some(th);
        }
        let (theme, hw_accel, tb_cfg, has_gpu, has_disk) = {
            let st = self.pill_shared.borrow();
            (
                st.theme,
                st.settings.hardware_acceleration,
                taskbar_cfg_from_settings(&st.settings, st.taskbar_vertical, st.taskbar_dark),
                st.gpu_pct.is_some(),
                st.disk_pct.is_some(),
            )
        };
        let dpi = velt_win32::query_taskbar_dpi().max(96);
        let scale = dpi as f32 / 96.0;
        let (lw, lh) = taskbar_dimensions(&tb_cfg, has_gpu, has_disk);
        let w = (lw * scale).round() as i32;
        let h = (lh * scale).round() as i32;
        let mut view = FloatingPillView::new(dpi, theme).ok()?;
        view.set_render_preference(if hw_accel {
            RenderPreference::Auto
        } else {
            RenderPreference::Software
        });
        let handler = AppPillHandler {
            shared: self.pill_shared.clone(),
            view: Some(view),
            last_dims: (w, h, 0),
            role: PillRole::Taskbar,
        };
        let th = create_pill_window(w, h, None, 100, handler).ok()?;
        let radius = if tb_cfg.vertical {
            (10.0 * scale).round() as i32
        } else {
            h / 2
        };
        apply_pill_region(th, w, h, radius);
        self.pill_shared.borrow_mut().taskbar_hwnd = Some(th);
        sync_taskbar_display_layout(&self.pill_shared);
        Some(th)
    }

    fn set_floating_pill_enabled(&mut self, enabled: bool) {
        {
            let mut st = self.pill_shared.borrow_mut();
            st.settings.floating_pill_enabled = enabled;
            st.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            ui.floating_pill_enabled = enabled;
            ui.show_toast(if enabled {
                s.app.pill_enabled
            } else {
                s.app.pill_disabled
            });
        }
        if enabled {
            let _ = self.ensure_pill_created();
        }
        sync_floating_pill_layout(&self.pill_shared);
        if let Some(hwnd) = self.hwnd {
            invalidate(hwnd);
        }
    }

    fn set_taskbar_display_enabled(&mut self, enabled: bool) {
        {
            let mut st = self.pill_shared.borrow_mut();
            st.settings.taskbar_display_enabled = enabled;
            if let Some(dark) = query_system_taskbar_dark_mode() {
                st.taskbar_dark = dark;
            }
            st.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            ui.taskbar_display_enabled = enabled;
            ui.show_toast(if enabled {
                s.app.taskbar_enabled
            } else {
                s.app.taskbar_disabled
            });
        }
        if enabled {
            let _ = self.ensure_taskbar_created();
        }
        sync_taskbar_display_layout(&self.pill_shared);
        if let Some(hwnd) = self.hwnd {
            invalidate(hwnd);
        }
    }

    fn run_task(&mut self, task: impl FnOnce() -> String + Send + 'static) {
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return;
        }
        self.run_boxed_task(Box::new(task));
    }

    // Share the completion adapter instead of specializing it for every action.
    #[inline(never)]
    fn run_boxed_task(&mut self, task: Box<dyn FnOnce() -> String + Send>) {
        let id = self
            .pending_toast
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .start();
        let Some(id) = id else {
            if let Some(ui) = &mut self.ui {
                ui.show_toast(velt_core::i18n::strings().app.task_queue_full);
            }
            return;
        };
        let slot = self.pending_toast.clone();
        let hwnd = self.hwnd.map_or(0, |h| h.0 as isize);
        if let Err(err) = std::thread::Builder::new()
            .name("velt-action".into())
            .spawn(Box::new(move || {
                let msg = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                    .unwrap_or_else(|_| {
                        velt_core::i18n::strings()
                            .app
                            .bg_task_interrupted
                            .to_owned()
                    });
                slot.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish(id, msg);
                if hwnd != 0 {
                    post_snapshot_ready(hwnd);
                }
            }) as Box<dyn FnOnce() + Send>)
        {
            self.pending_toast
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish(
                    id,
                    format!(
                        "{}{err}",
                        velt_core::i18n::strings().app.task_start_failed_prefix
                    ),
                );
            if hwnd != 0 {
                post_snapshot_ready(hwnd);
            }
        }
    }

    fn run_flush_dns(&mut self) {
        self.run_task(|| {
            let s = velt_core::i18n::strings();
            match flush_dns_cache() {
                Ok(()) => s.app.dns_flushed.to_owned(),
                Err(CoreError::AccessDenied) | Err(CoreError::Win32(5)) => {
                    s.app.dns_flush_admin_required.to_owned()
                }
                Err(e) => actions::fmt_err(s.errors.flush_dns_failed, &e),
            }
        });
    }

    fn record_memory_clean(&mut self, trigger: CleanTrigger, report: &MemoryCleanReport) {
        if let Some(ui) = &mut self.ui {
            ui.last_mem_clean_summary = Some(report.message.clone());
            ui.mem_last_freed_bytes = Some(report.freed_bytes);
            ui.mem_session_freed_bytes = ui
                .mem_session_freed_bytes
                .saturating_add(report.freed_bytes);
            refresh_memory_overview(ui, &self.state);
            ui.mem_clean_logs.insert(
                0,
                MemoryCleanLogEntry {
                    timestamp_unix: now_unix_secs(),
                    trigger: trigger.label(),
                    before_pct: report.before_pct,
                    after_pct: report.after_pct,
                    freed_bytes: report.freed_bytes,
                },
            );
            if ui.mem_clean_logs.len() > MAX_CLEAN_LOG_ENTRIES {
                ui.mem_clean_logs.truncate(MAX_CLEAN_LOG_ENTRIES);
            }
            let _ = save_clean_history(&ui.mem_clean_logs);
        }
    }

    #[inline(never)]
    fn configure_global_hotkey(
        &mut self,
        hwnd: HWND,
        slot: u8,
        hotkey: Option<velt_core::HotkeyConfig>,
        save: bool,
    ) {
        let id = match slot {
            0 => velt_win32::HOTKEY_ID_TOGGLE_WINDOW,
            1 => velt_win32::HOTKEY_ID_TOGGLE_PILL,
            2 => velt_win32::HOTKEY_ID_MEMORY_CLEAN,
            3 => velt_win32::HOTKEY_ID_HUNTER,
            _ => return,
        };
        let registered = &mut self.registered_hotkeys[slot as usize];
        let (actual, error) = replace_binding(
            *registered,
            hotkey,
            || velt_win32::release_registered_hotkey(hwnd, id),
            |key| velt_win32::register_free_hotkey(hwnd, id, key),
        );
        *registered = actual;
        let mut shared = self.pill_shared.borrow_mut();
        let field = match slot {
            0 => &mut shared.settings.toggle_window_hotkey,
            1 => &mut shared.settings.toggle_pill_hotkey,
            2 => &mut shared.settings.memory_clean_hotkey,
            _ => &mut shared.settings.hunter_hotkey,
        };
        *field = actual;
        if save {
            shared.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            match slot {
                0 => ui.toggle_window_hotkey = actual,
                1 => ui.toggle_pill_hotkey = actual,
                2 => ui.memory_clean_hotkey = actual,
                _ => ui.hunter_hotkey = actual,
            }
            ui.hotkey_recording = false;
            ui.hotkey_recording_slot = None;
            ui.hotkey_error = error;
            if let Some(message) = error {
                ui.queue_alert(message.into());
            }
        }
    }

    fn configure_memory_hotkey(
        &mut self,
        hwnd: HWND,
        hotkey: Option<velt_core::HotkeyConfig>,
        save: bool,
    ) {
        self.configure_global_hotkey(hwnd, 2, hotkey, save);
    }

    fn run_memory_clean_targets_with_trigger(
        &mut self,
        mode: MemoryCleanMode,
        targets: MemoryCleanTargets,
        trigger: CleanTrigger,
    ) -> bool {
        let Some(guard) = CleanInFlightGuard::try_acquire(&self.clean_in_flight) else {
            if trigger == CleanTrigger::Manual
                && let Some(ui) = &mut self.ui
            {
                ui.show_toast(velt_core::i18n::strings().app.mem_clean_in_progress);
            }
            return false;
        };
        let queue = self.pending_clean.clone();
        self.run_task(move || {
            let _guard = guard;
            let mut report = clean_system_memory_with_targets(mode, targets);
            if trigger == CleanTrigger::Hotkey {
                let s = velt_core::i18n::strings();
                report.message.clear();
                report.message.push_str(s.app.mem_clean_hotkey_freed_prefix);
                velt_core::write_freed_bytes(&mut report.message, report.freed_bytes);
                if report.elevated_needed {
                    report
                        .message
                        .push_str(s.app.mem_clean_partial_admin_suffix);
                }
            }
            let message = report.message.clone();
            if let Ok(mut queue) = queue.lock() {
                queue.push((trigger, report));
            }
            message
        });
        true
    }

    fn run_memory_clean_with_trigger(&mut self, mode: MemoryCleanMode, trigger: CleanTrigger) {
        self.run_memory_clean_targets_with_trigger(
            mode,
            MemoryCleanTargets::from_mode(mode),
            trigger,
        );
    }

    fn run_memory_clean(&mut self, mode: MemoryCleanMode) {
        self.run_memory_clean_with_trigger(mode, CleanTrigger::Manual);
    }

    fn run_memory_clean_targets(&mut self, targets: MemoryCleanTargets) {
        self.run_memory_clean_targets_with_trigger(
            MemoryCleanMode::Gentle,
            targets,
            CleanTrigger::Manual,
        );
    }

    fn sync_caret_timer(&mut self, hwnd: HWND, reset: bool) {
        let focused = if let Some(ui) = &mut self.ui {
            if reset {
                ui.reset_caret();
            }
            ui.has_text_focus()
        } else {
            false
        };
        if focused {
            if reset || !self.caret_timer_on {
                self.caret_timer_on = true;
                set_caret_timer(hwnd, true);
            }
        } else if self.caret_timer_on {
            self.caret_timer_on = false;
            set_caret_timer(hwnd, false);
        }
    }

    fn ensure_animating(&mut self, hwnd: HWND) {
        // SAFETY: hwnd is the live main window; both calls only inspect its visibility.
        if unsafe { !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() } {
            return;
        }
        if !self.animating {
            self.animating = true;
            set_animation_timer(hwnd, true);
        }
    }

    fn restart_collector(&mut self, interval_ms: u64) {
        if let Some(collector) = &self.collector {
            collector.set_interval_ms(interval_ms);
            return;
        }
        let Some(hwnd) = self.hwnd else {
            return;
        };
        let raw_hwnd = hwnd.0 as isize;
        let shared = self.shared.clone();
        let include_ports = self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.needs_ports(&self.state));
        if let Ok(loop_handle) = CollectorLoop::start_with_ports(
            shared,
            interval_ms,
            include_ports,
            Box::new(move || post_snapshot_ready(raw_hwnd)),
        ) {
            let net_luid = self.pill_shared.borrow().settings.selected_net_adapter_luid;
            if net_luid.is_some() {
                loop_handle.set_net_adapter(net_luid);
            }
            let cpu_use_utility = self.pill_shared.borrow().settings.cpu_use_utility;
            loop_handle.set_cpu_use_utility(cpu_use_utility);
            let extra_cols_mask = self.pill_shared.borrow().settings.proc_extra_cols;
            loop_handle.set_extra_cols_mask(extra_cols_mask);
            self.collector = Some(loop_handle);
        }
    }

    fn sync_port_collection(&mut self) {
        let needed = self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.needs_ports(&self.state));
        if let Some(collector) = &mut self.collector {
            collector.set_collect_ports(needed);
        }
        if !needed
            && let Some(snapshot) = self.state.latest.as_mut().and_then(Arc::get_mut)
            && (snapshot.ports.capacity() != 0
                || snapshot.summary.port_status != velt_core::SampleStatus::NotRequested)
        {
            snapshot.ports = Vec::new();
            snapshot.summary.port_status = velt_core::SampleStatus::NotRequested;
            self.state.view_rev = self.state.view_rev.wrapping_add(1);
        }
    }

    fn select_tab(&mut self, tab: ActiveTab) {
        let entering_settings =
            tab == ActiveTab::Settings && self.ui.as_ref().is_some_and(|ui| ui.active_tab != tab);
        if let Some(ui) = &mut self.ui {
            if ui.active_tab != tab {
                ui.trigger_tab_fade();
                self.detail_request = None;
                self.detail_in_flight = false;
                if let Some(worker) = &self.detail_worker {
                    worker.cancel();
                }
                if let Some(worker) = &self.handles_worker {
                    worker.cancel();
                }
                if let Some(worker) = &self.trust_worker {
                    worker.cancel();
                }
                if let Some(worker) = &self.wait_worker {
                    worker.cancel();
                }
            }
            ui.set_active_tab(tab);
            ui.reset_scroll();
        }
        if tab != ActiveTab::Processes {
            self.state.set_ctrl_frozen(false);
        }
        if entering_settings {
            self.refresh_autostart_settings();
            if let Some(ui) = &mut self.ui {
                ui.ifeo_enabled = is_taskmgr_replaced();
                ui.is_elevated = is_elevated();
            }
        }
        self.refresh_tab_data();
        self.sync_port_collection();
        self.refresh_selected_detail();
    }

    fn sync_ctrl_freeze(&mut self, hwnd: HWND, ctrl_down: bool) {
        let should_freeze = ctrl_down
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.window_focused && ui.active_tab == ActiveTab::Processes);
        if self.state.set_ctrl_frozen(should_freeze) {
            invalidate(hwnd);
        }
    }

    pub(crate) fn sync_history_subscription(&mut self) {
        let Some(ui) = &mut self.ui else { return };
        let wants_history = ui.active_tab == ActiveTab::Performance
            && ui.active_metric == velt_ui::PerfMetric::History;
        if wants_history {
            if let Some(tx) = &self.maintenance {
                tx.send(Maintenance::History(Some(ui.page_generation)));
            }
        } else {
            ui.clear_history();
            if let Some(tx) = &self.maintenance {
                tx.send(Maintenance::History(None));
            }
        }
    }

    fn refresh_tab_data(&mut self) {
        if let Some(ui) = &mut self.ui {
            match ui.active_tab {
                ActiveTab::Startup | ActiveTab::Users | ActiveTab::Services => {
                    if let Some(worker) = &self.tab_worker {
                        worker.request((ui.active_tab, ui.page_generation));
                    }
                }
                ActiveTab::Performance => {
                    refresh_memory_overview(ui, &self.state);
                }
                ActiveTab::MemoryCleaner => {
                    refresh_memory_overview(ui, &self.state);
                }
                _ => {}
            }
        }
        self.sync_history_subscription();
    }

    pub(crate) fn invalidate_disk_smart_request(&mut self) {
        self.smart_request_seq = self.smart_request_seq.wrapping_add(1);
        if let Some(ui) = &mut self.ui {
            ui.disk_smart_loading = false;
        }
    }

    pub(crate) fn request_disk_smart(&mut self) {
        let drive_indices = collect_smart_drive_indices(&self.state);
        self.smart_request_seq = self.smart_request_seq.wrapping_add(1);
        let req_id = self.smart_request_seq;
        let page_gen = self.ui.as_ref().map_or(0, |ui| ui.page_generation);
        self.smart_request_page_gen = page_gen;

        if drive_indices.is_empty() || self.smart_worker.is_none() {
            if let Some(ui) = &mut self.ui {
                ui.disk_smart_loading = false;
                if drive_indices.is_empty() {
                    ui.disk_smart_health.clear();
                }
            }
            return;
        }
        if let Some(ui) = &mut self.ui {
            ui.disk_smart_loading = true;
        }
        if let Some(worker) = &self.smart_worker {
            worker.request((req_id, drive_indices));
        }
    }

    fn queue_initialization(&mut self, hwnd: HWND) {
        if self.instance_guard.is_some()
            && self
                .deferred_start
                .post(|| post_deferred_init(hwnd.0 as isize))
        {
            // A full message queue must not silently skip initialization.
            self.on_deferred_init(hwnd);
        }
    }

    fn accept_window_pick(&mut self, hwnd: HWND, identity: (u32, i64), retry: bool) {
        let (pid, created) = identity;
        if created > 0 && self.state.is_process_live(identity) && self.state.reveal_process(pid) {
            if let Some(ui) = &mut self.ui {
                ui.drawer_open = true;
                ui.set_active_tab(ActiveTab::Processes);
                ui.scroll_to_pid(&self.state, pid);
                let name = self
                    .state
                    .latest
                    .as_ref()
                    .and_then(|s| {
                        s.processes
                            .iter()
                            .find(|p| (p.pid, p.create_time) == identity)
                    })
                    .map_or(velt_core::i18n::strings().app.process_fallback_name, |p| {
                        p.name.as_str()
                    });
                ui.show_toast(format!(
                    "{}{name} (PID {pid})",
                    velt_core::i18n::strings().app.spy_locked_prefix
                ));
            }
            self.refresh_selected_detail();
        } else if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            if retry && created > 0 && !self.state.paused && !self.state.ctrl_frozen {
                self.pending_window_pick = Some(WindowPick {
                    identity,
                    previous: self.state.selected_process,
                    page: ui.page_generation,
                });
                ui.show_toast(s.app.spy_pending_confirm);
            } else {
                ui.show_toast(s.app.spy_exited_or_mismatch);
            }
        }
        self.ensure_animating(hwnd);
    }

    fn retry_window_pick(&mut self, hwnd: HWND) {
        if let Some(pick) = self.pending_window_pick.take()
            && self.state.selected_process == pick.previous
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.page_generation == pick.page && !ui.any_overlay_open())
        {
            self.accept_window_pick(hwnd, pick.identity, false);
        }
    }

    fn refresh_selected_detail(&mut self) {
        let Some(ui) = &mut self.ui else { return };
        let target = self
            .state
            .selected_process
            .filter(|(pid, created)| *created > 0 && self.state.is_process_live((*pid, *created)));
        let Some((pid, create_time)) =
            target.filter(|_| ui.drawer_open && ui.active_tab == ActiveTab::Processes)
        else {
            self.detail_request = None;
            self.detail_in_flight = false;
            self.handles_in_flight = None;
            ui.detail_notice = None;
            ui.handles_notice = None;
            ui.detail_loading = false;
            if let Some(worker) = &self.detail_worker {
                worker.cancel();
            }
            if let Some(worker) = &self.handles_worker {
                worker.cancel();
            }
            if let Some(worker) = &self.trust_worker {
                worker.cancel();
            }
            if ui.drawer_open && ui.active_tab == ActiveTab::Processes {
                ui.selected_detail = None;
                ui.selected_env = None;
                ui.selected_threads.clear();
                ui.selected_handles.clear();
                ui.selected_modules.clear();
                ui.selected_trust = None;
                ui.detail_notice = Some(velt_core::i18n::strings().app.detail_pending_or_exited);
            }
            return;
        };
        let key = (pid, create_time, self.state.drawer_tab, ui.page_generation);
        let same = self.detail_request == Some(key);
        let changed_process = self
            .detail_request
            .is_none_or(|old| (old.0, old.1, old.3) != (key.0, key.1, key.3));
        if !same {
            self.detail_request = Some(key);
            self.detail_in_flight = false;
            self.handles_in_flight = None;
            if let Some(worker) = &self.handles_worker {
                worker.cancel();
            }
            self.detail_retry = ReadRetry::default();
            self.handles_retry = ReadRetry::default();
            ui.detail_notice = None;
            ui.handles_notice = None;
            ui.detail_loading = self.detail_worker.is_some();
            ui.selected_detail = None;
            ui.selected_env = None;
            ui.selected_threads.clear();
            ui.selected_handles.clear();
            ui.selected_modules.clear();
        }
        if changed_process {
            ui.selected_trust = None;
            if let Some(worker) = &self.trust_worker
                && let Some(sample) = self.state.latest.as_ref().and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| (p.pid, p.create_time) == (pid, create_time))
                })
            {
                worker.request((
                    pid,
                    create_time,
                    ui.page_generation,
                    sample.exe_path.to_string(),
                    sample.name.clone(),
                ));
            }
        }
        if !self.detail_in_flight && self.detail_retry.can_start() {
            if let Some(worker) = &self.detail_worker {
                self.detail_in_flight = true;
                worker.request(key);
            } else {
                ui.detail_notice = Some(velt_core::i18n::strings().app.detail_service_unavailable);
            }
        }
        // A fast detail refresh must never supersede an unfinished handle query.
        let handles_key = (pid, create_time, ui.page_generation);
        if self.state.drawer_tab == DrawerTab::ThreadsHandles
            && self.handles_in_flight != Some(handles_key)
            && self.handles_retry.can_start()
        {
            let s = velt_core::i18n::strings();
            if let Some(worker) = &self.handles_worker {
                self.handles_in_flight = Some(handles_key);
                ui.handles_notice = Some(if ui.selected_handles.is_empty() {
                    s.app.handles_loading
                } else {
                    s.app.handles_updating
                });
                worker.request(handles_key);
            } else {
                ui.handles_notice = Some(s.app.handles_service_unavailable);
            }
        }
    }

    fn is_pid_visible(&self, pid: u32) -> bool {
        self.state.selected_process.is_some_and(|identity| {
            identity.0 == pid
                && self.state.is_process_live(identity)
                && self
                    .state
                    .visible_process_items()
                    .iter()
                    .any(|item| item.focus_key(self.state.mode) == Some(identity))
        })
    }

    fn clear_selection_if_hidden(&mut self) {
        let Some(pid) = self.state.selected_pid() else {
            return;
        };
        if !self.is_pid_visible(pid) {
            self.state.selected_process = None;
            self.detail_request = None;
            self.detail_in_flight = false;
            if let Some(ui) = &mut self.ui {
                ui.detail_loading = false;
                ui.selected_detail = None;
                ui.selected_env = None;
                ui.selected_threads.clear();
                ui.selected_handles.clear();
                ui.selected_modules.clear();
                ui.selected_trust = None;
            }
        }
    }

    fn process_exe_path(&self, pid: u32) -> String {
        if let Some(detail) = self
            .ui
            .as_ref()
            .and_then(|u| u.selected_detail.as_ref())
            .filter(|d| d.pid == pid && !d.exe_path.is_empty())
        {
            return detail.exe_path.clone();
        }
        self.state
            .latest
            .as_ref()
            .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
            .map(|p| p.exe_path.to_string())
            .filter(|p| !p.is_empty())
            .unwrap_or_default()
    }

    fn terminate_pid_with_toast(&mut self, pid: u32, created: i64) {
        self.run_task(move || {
            let s = velt_core::i18n::strings();
            match terminate_process_for_instance(pid, Some(created)) {
                Ok(()) => actions::fmt_u64(s.app.pid_terminated_prefix, pid as u64, ""),
                Err(e) => actions::fmt_err(s.errors.terminate_failed, &e),
            }
        });
    }

    fn toggle_suspend_pid(&mut self, pid: u32, created: i64) {
        let Some(suspended) = self
            .state
            .latest
            .as_ref()
            .and_then(|s| {
                s.processes
                    .iter()
                    .find(|p| p.pid == pid && p.create_time == created)
            })
            .map(|p| p.is_suspended)
        else {
            return;
        };
        self.run_task(move || {
            let res = if suspended {
                resume_process_for_instance(pid, Some(created))
            } else {
                suspend_process_for_instance(pid, Some(created))
            };
            let s = velt_core::i18n::strings();
            match res {
                Ok(()) => actions::fmt_u64(
                    if suspended {
                        s.app.pid_resumed_prefix
                    } else {
                        s.app.pid_suspended_prefix
                    },
                    pid as u64,
                    "",
                ),
                Err(e) => actions::fmt_err(s.errors.action_failed, &e),
            }
        });
    }

    fn inspect_file_locks(&mut self, path: &str) {
        let paths = parse_lock_paths(path);
        self.inspect_lock_paths(&paths);
    }

    fn inspect_lock_paths(&mut self, raw_paths: &[String]) {
        let s = velt_core::i18n::strings();
        let paths: Vec<String> = raw_paths
            .iter()
            .map(|p| normalize_lock_path(p))
            .filter(|p| !p.is_empty())
            .collect();
        if paths.is_empty() {
            if let Some(ui) = &mut self.ui {
                ui.show_toast(s.app.hunter_enter_valid_path);
            }
            return;
        }

        let display_input = paths.join("; ");
        let short_label = if paths.len() == 1 {
            std::path::Path::new(&paths[0])
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&paths[0])
                .to_owned()
        } else {
            actions::fmt_u64("", paths.len() as u64, s.app.hunter_targets_suffix)
        };

        if let Some(ui) = &mut self.ui {
            ui.set_active_tab(ActiveTab::Hunter);
            ui.hunter_mode = HunterMode::File;
            ui.hunter_file_input = display_input.clone();
            ui.hunter_selected_summary = None;
            ui.clear_text_focus();
            ui.trigger_tab_fade();
            ui.reset_scroll();
            ui.show_toast(actions::concat_str(
                s.app.hunter_scanning_prefix,
                &short_label,
                s.app.hunter_scanning_suffix,
            ));
        }
        if let (Some(worker), Some(ui)) = (&self.locker_worker, &self.ui) {
            worker.request((paths, self.state.latest.clone(), ui.page_generation));
        }
    }

    fn resolve_target_instances(&self, target: &str) -> Vec<(u32, i64)> {
        let pid = target.trim().parse::<u32>().ok();
        let q = velt_core::to_lowercase_unicode(target.trim());
        self.state
            .latest
            .as_ref()
            .map(|s| {
                s.processes
                    .iter()
                    .filter(|p| {
                        p.pid > 4
                            && pid.map_or_else(
                                || velt_core::to_lowercase_unicode(&p.name).contains(&q),
                                |pid| p.pid == pid,
                            )
                    })
                    .map(|p| (p.pid, p.create_time))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn sync_theme(&mut self, hwnd: HWND) {
        self.sync_theme_with_system_override(hwnd, None);
    }

    pub(crate) fn sync_theme_with_system_override(
        &mut self,
        hwnd: HWND,
        system_dark_override: Option<Option<bool>>,
    ) {
        let (effective_dark, follow_system, accent, custom_hex, theme, pill_hwnd, taskbar_hwnd) = {
            let mut st = self.pill_shared.borrow_mut();
            let follow_system = st.settings.theme_follow_system;
            let system_dark = if follow_system {
                system_dark_override.unwrap_or_else(query_system_dark_mode)
            } else {
                None
            };
            let effective_dark = st.settings.effective_theme_dark(system_dark);
            let accent = AccentColor::from_u8(st.settings.accent_color);
            let custom_hex = st.settings.custom_accent_hex;
            let mode = if effective_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let theme = Theme::with_custom_accent(mode, accent, custom_hex);
            st.theme = theme;
            st.taskbar_dark = query_system_taskbar_dark_mode().unwrap_or(effective_dark);
            (
                effective_dark,
                follow_system,
                accent,
                custom_hex,
                theme,
                st.pill_hwnd,
                st.taskbar_hwnd,
            )
        };
        if let Some(ph) = pill_hwnd {
            invalidate(ph);
        }
        if let Some(th) = taskbar_hwnd {
            invalidate(th);
        }
        if let Some(ui) = &mut self.ui {
            ui.apply_theme(effective_dark, follow_system, accent, custom_hex);
            debug_assert_eq!(ui.theme.accent.r, theme.accent.r);
        }
        if !hwnd.0.is_null() {
            set_window_dark_mode(hwnd, effective_dark);
            invalidate(hwnd);
        }
    }

    fn fill_palette_suggestion(&mut self, index: usize) {
        let Some(ui) = &mut self.ui else { return };
        if !ui.palette_open || ui.close_modal_open {
            return;
        }
        let suggestions = ui.palette_suggestions(&self.state);
        if let Some((_, _, text)) = suggestions.get(index) {
            ui.palette_input.clone_from(text);
            ui.text_selected_all = false;
            ui.palette_selected = 0;
            ui.reset_caret();
        }
    }

    fn execute_palette_command(&mut self, raw: &str) {
        let cmd = parse_palette_command(raw);
        if matches!(cmd, PaletteCommand::Elevate)
            && let Some(ui) = &mut self.ui
            && ui.is_elevated
        {
            ui.show_toast(velt_core::i18n::strings().app.already_elevated);
            return;
        }
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.commands.push(raw.to_owned());
            if !matches!(cmd, PaletteCommand::KillPort(_)) {
                return;
            }
        }
        match cmd {
            PaletteCommand::Empty => {}
            PaletteCommand::KillPort(port) => {
                // A port identifies neither a unique owner nor a process instance.
                // Only navigate to its results; require a separate explicit row action.
                if let Some(ui) = &mut self.ui {
                    ui.hunter_mode = HunterMode::Port;
                    ui.hunter_port_input = actions::fmt_u64(":", port as u64, "");
                    ui.clear_text_focus();
                    ui.show_toast(velt_core::i18n::strings().app.palette_select_port_first);
                }
                self.select_tab(ActiveTab::Hunter);
            }
            PaletteCommand::FindLock(path) => self.inspect_file_locks(&path),
            PaletteCommand::ServiceControl { op, name } => {
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(actions::concat_str(
                        s.app.service_running_prefix,
                        &name,
                        s.app.service_running_suffix,
                    ));
                }
                let svc_slot = self.pending_services.clone();
                self.run_task(move || {
                    let s = velt_core::i18n::strings();
                    let res = match op {
                        ServiceOp::Start => start_service(&name),
                        ServiceOp::Stop => stop_service(&name),
                        ServiceOp::Restart => restart_service(&name),
                    };
                    match res {
                        Ok(()) => {
                            if let Ok(mut g) = svc_slot.lock() {
                                *g = Some(());
                            }
                            actions::concat_str(s.app.service_executed_prefix, &name, "")
                        }
                        Err(e) => actions::fmt_err(s.errors.service_action_failed, &e),
                    }
                });
            }
            PaletteCommand::EcoMode(target) => {
                let instances = self.resolve_target_instances(&target);
                self.run_task(move || {
                    let mut ok_cnt = 0usize;
                    for (pid, created) in instances {
                        if velt_core::set_efficiency_mode_for_instance(pid, Some(created), true)
                            .is_ok()
                        {
                            ok_cnt += 1;
                        }
                    }
                    let s = velt_core::i18n::strings();
                    actions::fmt_u64(
                        s.app.eco_enabled_count_prefix,
                        ok_cnt as u64,
                        s.app.eco_enabled_count_suffix,
                    )
                });
            }
            PaletteCommand::TrimMemory(target) => {
                let instances = self.resolve_target_instances(&target);
                self.run_task(move || {
                    let mut ok_cnt = 0usize;
                    for (pid, created) in instances {
                        if velt_core::empty_working_set_for_instance(pid, Some(created)).is_ok() {
                            ok_cnt += 1;
                        }
                    }
                    let s = velt_core::i18n::strings();
                    actions::fmt_u64(
                        s.app.trimmed_ws_count_prefix,
                        ok_cnt as u64,
                        s.app.trimmed_ws_count_suffix,
                    )
                });
            }
            PaletteCommand::CleanMemory { deep } => {
                let mode = if deep {
                    MemoryCleanMode::Deep
                } else {
                    MemoryCleanMode::Gentle
                };
                self.run_memory_clean(mode);
            }
            PaletteCommand::FlushDns => {
                self.run_flush_dns();
            }
            PaletteCommand::SetThemeDark(dark) => {
                {
                    let mut st = self.pill_shared.borrow_mut();
                    st.settings.theme_follow_system = false;
                    st.settings.theme_dark = dark;
                    st.save_settings();
                }
                self.sync_theme(self.hwnd.unwrap_or_default());
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if dark {
                        s.app.theme_switched_dark
                    } else {
                        s.app.theme_switched_light
                    });
                }
            }
            PaletteCommand::Elevate => {
                let ok = self.request_elevated_takeover(self.hwnd);
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if ok {
                        s.app.uac_requesting
                    } else {
                        s.app.uac_cancelled_or_failed
                    });
                }
            }
            PaletteCommand::RunTask => {
                if let Some(ui) = &mut self.ui {
                    ui.run_modal_open = true;
                    ui.set_focused_input(FocusedInput::RunInput);
                }
            }
            PaletteCommand::RestartExplorer => {
                if let Some(ui) = &mut self.ui {
                    ui.open_restart_explorer_confirm();
                }
            }
            PaletteCommand::FuzzyJump(q) => {
                let lower = q.trim().to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("tab ") {
                    let target = match rest.trim() {
                        "processes" | "进程" => Some(ActiveTab::Processes),
                        "performance" | "perf" | "性能" => Some(ActiveTab::Performance),
                        "startup" | "启动" => Some(ActiveTab::Startup),
                        "users" | "用户" => Some(ActiveTab::Users),
                        "services" | "服务" => Some(ActiveTab::Services),
                        "network" | "网络" | "hunter" | "占用" | "端口" => {
                            Some(ActiveTab::Hunter)
                        }
                        "settings" | "设置" => Some(ActiveTab::Settings),
                        _ => None,
                    };
                    if let Some(tab) = target {
                        self.select_tab(tab);
                        return;
                    }
                }
                if let Some(pid_str) = lower.strip_prefix("pid ")
                    && let Ok(pid) = pid_str.trim().parse::<u32>()
                {
                    self.state.select_process(pid);
                    self.state.mode = ViewMode::Pro;
                    if let Some(ui) = &mut self.ui {
                        ui.drawer_open = true;
                        ui.set_active_tab(ActiveTab::Processes);
                    }
                    self.refresh_selected_detail();
                    return;
                }
                self.state.search_query = q;
                if let Some(ui) = &mut self.ui {
                    ui.set_active_tab(ActiveTab::Processes);
                    ui.reset_scroll();
                }
            }
        }
    }

    fn focused_text_is_empty(&self) -> bool {
        self.ui
            .as_ref()
            .is_none_or(|ui| ui.focused_text_is_empty(&self.state.search_query))
    }

    fn clear_focused_text(&mut self) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.clear_focused_text(&mut self.state.search_query))
    }

    fn pop_char_focused_text(&mut self) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.pop_char_focused_text(&mut self.state.search_query))
    }

    fn pop_word_focused_text(&mut self) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.pop_word_focused_text(&mut self.state.search_query))
    }

    fn read_input_clipboard(&mut self, hwnd: HWND) -> Option<String> {
        #[cfg(test)]
        if let Some(probe) = &self.input_probe {
            return probe.clipboard.clone();
        }
        match read_from_clipboard_checked(hwnd)? {
            velt_win32::ClipboardRead::Text(text) => Some(text),
            other => {
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if matches!(other, velt_win32::ClipboardRead::TooLong) {
                        s.app.clipboard_too_long
                    } else {
                        s.app.clipboard_invalid_unicode
                    });
                }
                self.ensure_animating(hwnd);
                invalidate(hwnd);
                None
            }
        }
    }

    fn copy_sequence(&self) -> u32 {
        #[cfg(test)]
        if let Some(probe) = &self.input_probe {
            return probe.clipboard_sequence;
        }
        velt_win32::clipboard_sequence()
    }

    fn begin_copy(&self) -> CopyTicket {
        if let Some(worker) = &self.copy_path_worker {
            worker.cancel();
        }
        let sequence = self.copy_sequence();
        self.pending_clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(sequence)
    }

    fn write_input_clipboard(&mut self, hwnd: HWND, text: &str) -> bool {
        self.begin_copy();
        self.commit_clipboard(hwnd, text, None)
    }

    fn commit_clipboard(&mut self, hwnd: HWND, text: &str, expected: Option<u32>) -> bool {
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            if expected.is_some_and(|seq| seq == 0 || seq != probe.clipboard_sequence) {
                return false;
            }
            if probe.clipboard_writable {
                probe.clipboard = Some(text.to_owned());
                probe.clipboard_sequence = probe.clipboard_sequence.wrapping_add(1);
            }
            return probe.clipboard_writable;
        }
        copy_to_clipboard_if_current(hwnd, text, expected)
    }

    fn finish_copy(&mut self, hwnd: HWND, ticket: CopyTicket, text: &str, success: &str) -> bool {
        if ticket.request
            != self
                .pending_clipboard
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .request
        {
            return false;
        }
        let s = velt_core::i18n::strings();
        let message = if text.is_empty() {
            s.app.clipboard_nothing_to_copy
        } else if ticket.sequence == 0 || ticket.sequence != self.copy_sequence() {
            s.app.clipboard_changed_not_overwritten
        } else if self.commit_clipboard(hwnd, text, Some(ticket.sequence)) {
            success
        } else {
            s.app.clipboard_copy_unconfirmed
        };
        if let Some(ui) = &mut self.ui {
            ui.show_toast(message);
        }
        self.ensure_animating(hwnd);
        true
    }

    fn handle_close_key(&mut self, hwnd: HWND, vk: u16) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        if !ui.close_modal_open {
            return false;
        }
        if vk == 0x1B {
            ui.dismiss_close_modal();
            self.sync_caret_timer(hwnd, true);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
        }
        true
    }

    fn insert_str_focused_text(&mut self, text: &str) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        let changed = ui.insert_str_focused_text(&mut self.state.search_query, text);
        if changed && ui.is_input_focused(FocusedInput::Search) {
            self.clear_selection_if_hidden();
        }
        changed
    }

    fn insert_char_focused_text(&mut self, ch: char) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.insert_char_focused_text(&mut self.state.search_query, ch))
    }
}

impl WindowHandler for VeltApp {
    fn on_create(&mut self, hwnd: HWND, dpi: u32) {
        self.hwnd = Some(hwnd);
        self.dpi = dpi;
        if !self.prepare_instance(close_and_wait_takeover) {
            show_message_box(
                "Velt",
                velt_core::i18n::strings()
                    .app
                    .takeover_temporarily_unavailable,
                true,
            );
            force_close_window(hwnd);
            return;
        }
        self.pill_shared.borrow_mut().main_hwnd = Some(hwnd);
        let settings_copy = {
            let mut st = self.pill_shared.borrow_mut();
            let accent = AccentColor::from_u8(st.settings.accent_color);
            let effective_dark =
                st.settings
                    .effective_theme_dark(if st.settings.theme_follow_system {
                        query_system_dark_mode()
                    } else {
                        None
                    });
            let mode = if effective_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            st.theme = Theme::with_custom_accent(mode, accent, st.settings.custom_accent_hex);
            set_window_dark_mode(hwnd, effective_dark);
            st.settings.clone()
        };
        if settings_copy.always_on_top {
            set_window_topmost(hwnd, true);
        }
        match VeltUi::new_with_font_scale(dpi, settings_copy.font_scale_pct) {
            Ok(mut ui) => {
                let accent = AccentColor::from_u8(settings_copy.accent_color);
                let initial_theme = self.pill_shared.borrow().theme;
                ui.set_custom_accent(accent, settings_copy.custom_accent_hex);
                ui.theme_follow_system = settings_copy.theme_follow_system;
                ui.theme = initial_theme;
                ui.row_density = settings_copy.row_density;
                ui.set_language(settings_copy.language, velt_core::i18n::current_lang());
                ui.sample_interval_ms = settings_copy.sample_interval_ms;
                ui.cpu_use_utility = settings_copy.cpu_use_utility;
                ui.leak_detection_enabled = settings_copy.leak_detection_enabled;
                ui.leak_ignored_processes = settings_copy.leak_ignored_processes.clone();
                ui.hover_pause_sort = settings_copy.hover_pause_sort;
                ui.byte_unit = settings_copy.byte_unit;
                ui.show_col_status = settings_copy.proc_col_status;
                ui.show_col_gpu = settings_copy.proc_col_gpu;
                ui.show_col_disk = settings_copy.proc_col_disk;
                ui.show_col_net = settings_copy.proc_col_net;
                ui.show_col_threads = settings_copy.proc_col_threads;
                ui.proc_extra_cols = settings_copy.proc_extra_cols;
                if let Some(collector) = &self.collector {
                    collector.set_extra_cols_mask(settings_copy.proc_extra_cols);
                }
                self.state
                    .leak_detector
                    .set_enabled(settings_copy.leak_detection_enabled);
                self.state
                    .leak_detector
                    .set_cpu_alert_threshold(settings_copy.cpu_alert_threshold);
                self.state
                    .leak_detector
                    .set_ignored_names(settings_copy.leak_ignored_processes.clone());
                self.state
                    .select_net_adapter(settings_copy.selected_net_adapter_luid);
                velt_ui::set_alert_thresholds(
                    settings_copy.cpu_alert_threshold,
                    settings_copy.mem_alert_threshold,
                );
                velt_win32::set_tray_cpu_alert_threshold(settings_copy.cpu_alert_threshold);
                ui.close_behavior = settings_copy.close_behavior;
                ui.esc_closes_window = settings_copy.esc_closes_window;
                ui.always_on_top = settings_copy.always_on_top;
                ui.default_run_as_admin = settings_copy.default_run_as_admin;
                ui.trim_on_tray_hide = settings_copy.trim_on_tray_hide;
                if !settings_copy.hardware_acceleration {
                    ui.set_render_preference(RenderPreference::Software);
                }
                ui.auto_check_update = settings_copy.auto_check_update;
                ui.auto_update = settings_copy.auto_update;
                ui.last_update_check = settings_copy.last_update_check;
                ui.default_tab = settings_copy.default_tab;
                ui.tray_icon_style = settings_copy.tray_icon_style;
                ui.is_maximized = is_window_maximized(hwnd);
                ui.floating_pill_enabled = settings_copy.floating_pill_enabled;
                ui.floating_pill_metrics = settings_copy.floating_pill_metrics;
                ui.floating_pill_style = settings_copy.floating_pill_style;
                ui.floating_pill_surface = settings_copy.floating_pill_surface;
                ui.floating_pill_opacity = settings_copy.floating_pill_opacity;
                ui.floating_pill_show_bars = settings_copy.floating_pill_show_bars;
                ui.floating_pill_dblclick = settings_copy.floating_pill_dblclick;
                ui.floating_pill_locked = settings_copy.floating_pill_locked;
                ui.floating_pill_snap_edge = settings_copy.floating_pill_snap_edge;
                ui.floating_pill_auto_hide_fullscreen =
                    settings_copy.floating_pill_auto_hide_fullscreen;
                ui.pill_click_through = settings_copy.pill_click_through;
                ui.taskbar_display_enabled = settings_copy.taskbar_display_enabled;
                ui.taskbar_display_metrics = settings_copy.taskbar_display_metrics;
                ui.taskbar_layout_mode = settings_copy.taskbar_layout_mode;
                ui.taskbar_font_scale_pct = settings_copy.taskbar_font_scale_pct;
                ui.taskbar_display_side = match settings_copy.taskbar_display_side {
                    TaskbarDockSide::Left => 0,
                    TaskbarDockSide::Center => 1,
                    TaskbarDockSide::Right => 2,
                };
                ui.taskbar_show_tray_preview = settings_copy.taskbar_show_tray_preview;
                ui.taskbar_display_auto_hide_fullscreen =
                    settings_copy.taskbar_display_auto_hide_fullscreen;
                ui.widget_net_speed_order = settings_copy.widget_net_speed_order;
                ui.widget_metric_order = settings_copy.widget_metric_order;
                ui.widget_density = settings_copy.widget_density;
                ui.widget_show_labels = settings_copy.widget_show_labels;
                ui.cpu_alert_threshold = settings_copy.cpu_alert_threshold;
                ui.mem_alert_threshold = settings_copy.mem_alert_threshold;
                ui.fullscreen_throttle_sampling = settings_copy.fullscreen_throttle_sampling;
                ui.fullscreen_silence_alerts = settings_copy.fullscreen_silence_alerts;
                ui.toggle_window_hotkey = settings_copy.toggle_window_hotkey;
                ui.toggle_pill_hotkey = settings_copy.toggle_pill_hotkey;
                ui.hunter_hotkey = settings_copy.hunter_hotkey;
                ui.mem_targets = settings_copy.mem_clean_targets;
                ui.auto_clean_mem_threshold = settings_copy.auto_clean_mem_threshold;
                ui.auto_clean_interval_mins = settings_copy.auto_clean_interval_mins;
                ui.active_tab = if let Some(tab_idx) = self.initial_tab {
                    ActiveTab::from_nav_index(tab_idx)
                } else {
                    ActiveTab::from_nav_index(settings_copy.default_tab)
                };
                ui.ifeo_enabled = is_taskmgr_replaced();
                ui.is_elevated = is_elevated();
                if self.pill_shared.borrow().should_open_onboarding() {
                    ui.open_onboarding();
                }
                if settings_copy.auto_clean_interval_mins.is_some() {
                    self.last_interval_clean = Some(std::time::Instant::now());
                }
                if let Some(issue) = self.state.process_watch.load_issue() {
                    ui.show_toast(format!(
                        "{issue}{}",
                        velt_core::i18n::strings()
                            .app
                            .watch_issue_memory_only_suffix
                    ));
                }
                if let Some(msg) = self.pill_shared.borrow().settings_warning() {
                    ui.queue_alert(format!(
                        "{msg}{}",
                        velt_core::i18n::strings()
                            .app
                            .settings_alert_retry_hint_suffix
                    ));
                }
                self.ui = Some(ui);
                self.refresh_autostart_settings();
            }
            Err(error) => {
                report_startup_error(error);
                force_close_window(hwnd);
                return;
            }
        }
        self.configure_global_hotkey(hwnd, 0, settings_copy.toggle_window_hotkey, false);
        self.configure_global_hotkey(hwnd, 1, settings_copy.toggle_pill_hotkey, false);
        self.configure_memory_hotkey(hwnd, settings_copy.memory_clean_hotkey, false);
        self.configure_global_hotkey(hwnd, 3, settings_copy.hunter_hotkey, false);
        self.start_workers(hwnd.0 as isize);
        self.refresh_tab_data();
        self.restart_collector(settings_copy.sample_interval_ms);
        if settings_copy.effective_update_policy() != UpdatePolicy::Manual {
            self.spawn_update_check(hwnd.0 as isize, 4, UpdateCheckReason::Startup);
        }
        let (tx, rx) = mpsc::channel::<String>();
        let ready = self.icon_ready.clone();
        let raw_hwnd = hwnd.0 as isize;
        std::thread::spawn(Box::new(move || {
            while let Ok(path) = rx.recv() {
                let pixels = extract_exe_icon(&path);
                ready
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((path, pixels));
                // Timer coalescing happens in the receiver. A dropped notification
                // cannot prevent later completions from waking it.
                if !post_icon_ready(raw_hwnd) {
                    post_snapshot_ready(raw_hwnd);
                }
            }
        }) as Box<dyn FnOnce() + Send>);
        self.icon_tx = Some(tx);
        if self.start_minimized {
            self.queue_initialization(hwnd);
        }
    }

    fn on_paint(&mut self, hwnd: HWND) {
        if let Some(ui) = &mut self.ui {
            let shared = self.pill_shared.borrow();
            ui.settings_warning = shared.settings_warning();
            let pill_settings = &shared.settings;
            ui.default_run_as_admin = pill_settings.default_run_as_admin;
            ui.default_permission_pending &= shared.settings_dirty;
            ui.floating_pill_enabled = pill_settings.floating_pill_enabled;
            ui.floating_pill_metrics = pill_settings.floating_pill_metrics;
            ui.floating_pill_style = pill_settings.floating_pill_style;
            ui.floating_pill_surface = pill_settings.floating_pill_surface;
            ui.floating_pill_opacity = pill_settings.floating_pill_opacity;
            ui.floating_pill_dblclick = pill_settings.floating_pill_dblclick;
            ui.floating_pill_locked = pill_settings.floating_pill_locked;
            ui.taskbar_display_enabled = pill_settings.taskbar_display_enabled;
            ui.taskbar_display_metrics = pill_settings.taskbar_display_metrics;
            ui.taskbar_layout_mode = pill_settings.taskbar_layout_mode;
            ui.taskbar_font_scale_pct = pill_settings.taskbar_font_scale_pct;
            ui.taskbar_show_tray_preview = pill_settings.taskbar_show_tray_preview;
            ui.taskbar_display_side = match pill_settings.taskbar_display_side {
                TaskbarDockSide::Left => 0,
                TaskbarDockSide::Center => 1,
                TaskbarDockSide::Right => 2,
            };
            ui.widget_net_speed_order = pill_settings.widget_net_speed_order;
            ui.widget_metric_order = pill_settings.widget_metric_order;
            ui.widget_density = pill_settings.widget_density;
            ui.widget_show_labels = pill_settings.widget_show_labels;
        }
        self.sync_port_collection();
        self.sync_caret_timer(hwnd, false);
        let missing = if let Some(ui) = &mut self.ui {
            ui.paint(hwnd, &self.state);
            ui.take_pending_icons()
        } else {
            Vec::new()
        };
        if let Some(tx) = &self.icon_tx {
            for path in missing {
                let key = path.to_ascii_lowercase();
                if self.icon_queued.insert(key.clone()) && tx.send(path).is_err() {
                    self.icon_queued.remove(&key);
                }
            }
        }
        self.queue_initialization(hwnd);
    }

    fn on_deferred_init(&mut self, hwnd: HWND) {
        if self.instance_guard.is_none() || !self.deferred_start.run_once() {
            return;
        }
        let pill_cfg = self.pill_shared.borrow().settings.clone();
        if let Some(ui) = &mut self.ui {
            refresh_memory_overview(ui, &self.state);
            ui.mem_clean_logs = load_clean_history();
            if let Some(latest) = ui.mem_clean_logs.first() {
                ui.mem_last_freed_bytes = Some(latest.freed_bytes);
            }
            ui.rules = self.rules.to_vec();
        }
        if pill_cfg.floating_pill_enabled {
            let _ = self.ensure_pill_created();
        }
        if pill_cfg.taskbar_display_enabled {
            let _ = self.ensure_taskbar_created();
        }
        if let Some(snap) = &self.state.latest
            && !self.rules.is_empty()
            && let Some(tx) = self.pill_shared.borrow().maintenance.as_ref()
        {
            tx.send(Maintenance::Snapshot(snap.clone(), self.rules.clone()));
        }
        velt_core::signal_update_ready();
        invalidate(hwnd);
    }

    fn on_resize(&mut self, hwnd: HWND, width: u32, height: u32) {
        if let Some(ui) = &mut self.ui {
            ui.is_maximized = is_window_maximized(hwnd);
            ui.resize(width, height, self.dpi);
        }
        invalidate(hwnd);
    }

    fn on_dpi_changed(&mut self, hwnd: HWND, dpi: u32) {
        self.dpi = dpi;
        if let Some(ui) = &mut self.ui {
            ui.set_dpi(dpi);
        }
        invalidate(hwnd);
    }

    fn on_tray_recreated(&mut self, hwnd: HWND) {
        let st = self.pill_shared.borrow();
        update_tray_icon_metrics(
            hwnd,
            st.cpu_pct,
            st.mem_pct,
            to_win32_tray_style(st.settings.tray_icon_style),
            &st.cpu_spark,
            self.state.leak_detector.active_process_count(),
        );
    }

    fn on_mouse_move(&mut self, hwnd: HWND, x: f32, y: f32) {
        if self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.update_search_drag(&self.state.search_query, x))
        {
            invalidate(hwnd);
            return;
        }
        if self.ui.as_mut().is_some_and(|ui| ui.update_resize_drag(x)) {
            invalidate(hwnd);
            return;
        }
        if self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.update_metric_order_drag(y))
        {
            invalidate(hwnd);
            return;
        }
        let dirty = self.ui.as_mut().is_some_and(|ui| ui.update_hover(x, y));
        if dirty {
            invalidate(hwnd);
        }
    }

    fn on_mouse_up(&mut self, hwnd: HWND, x: f32, y: f32) {
        if self.window_spy_active {
            self.window_spy_active = false;
            if let Some(ui) = &mut self.ui {
                ui.mouse_down = false;
                ui.window_spy_active = false;
            }
            self.pending_window_pick = None;
            if let Some(identity) = end_window_spy_instance_at_cursor(hwnd) {
                self.accept_window_pick(hwnd, identity, true);
            } else if let Some(ui) = &mut self.ui {
                ui.show_toast(velt_core::i18n::strings().app.spy_window_process_unknown);
            }
            invalidate(hwnd);
            return;
        }
        let mut reorder_action = UiAction::None;
        if let Some(ui) = &mut self.ui {
            ui.mouse_down = false;
            ui.stop_search_drag();
            ui.stop_scrollbar_drag();
            ui.stop_resize_drag();
            reorder_action = ui.finish_metric_order_drag(y);
        }
        let pressed = self.pressed_action.take();
        release_capture();
        if reorder_action != UiAction::None {
            actions::dispatch(self, hwnd, &reorder_action);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }
        if let Some((action, selection)) = pressed
            && selection == self.state.selected_process
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.hit_test(x, y) == action)
        {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
            }
            actions::dispatch(self, hwnd, &action);
            self.sync_caret_timer(hwnd, false);
            self.ensure_animating(hwnd);
        }
        invalidate(hwnd);
    }

    fn on_capture_lost(&mut self, hwnd: HWND) {
        self.pressed_action = None;
        self.window_spy_active = false;
        if let Some(ui) = &mut self.ui {
            ui.mouse_down = false;
            ui.window_spy_active = false;
            ui.stop_search_drag();
            ui.stop_scrollbar_drag();
            ui.stop_resize_drag();
            ui.cancel_metric_order_drag();
        }
        invalidate(hwnd);
    }

    fn on_focus_changed(&mut self, hwnd: HWND, focused: bool) {
        if let Some(ui) = &mut self.ui {
            ui.window_focused = focused;
            if !focused {
                ui.clear_permission_focus();
                ui.close_context_menu();
                ui.hotkey_recording = false;
                ui.cancel_metric_order_drag();
            }
        }
        if !focused {
            self.pressed_action = None;
            self.sync_ctrl_freeze(hwnd, false);
        }
        self.sync_caret_timer(hwnd, focused);
        invalidate(hwnd);
    }

    fn on_system_theme_changed(&mut self, hwnd: HWND) {
        if let Some(dark) = query_system_taskbar_dark_mode() {
            let th = {
                let mut st = self.pill_shared.borrow_mut();
                st.taskbar_dark = dark;
                st.taskbar_hwnd
            };
            if let Some(t) = th {
                invalidate(t);
            }
        }
        Theme::refresh_system_colors();
        self.sync_theme(hwnd);
    }

    fn on_key_up(&mut self, hwnd: HWND, _vk: u16, ctrl: bool) {
        self.sync_ctrl_freeze(hwnd, ctrl);
    }

    fn on_mouse_right_up(&mut self, hwnd: HWND, x: f32, y: f32) {
        if self
            .ui
            .as_mut()
            .is_some_and(VeltUi::cancel_metric_order_drag)
        {
            release_capture();
            invalidate(hwnd);
            return;
        }
        let opened = self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.open_context_menu_at(x, y));
        if opened {
            if let Some((pid, created)) = self
                .ui
                .as_ref()
                .and_then(|ui| ui.context_process_instance())
            {
                self.state.select_process_instance(pid, created);
                if self.state.mode == ViewMode::Pro {
                    self.refresh_selected_detail();
                }
            }
            self.ensure_animating(hwnd);
        }
        invalidate(hwnd);
    }

    #[inline(never)]
    fn on_mouse_down(&mut self, hwnd: HWND, x: f32, y: f32) {
        self.pressed_action = None;
        if let Some(ui) = &mut self.ui {
            ui.clear_permission_focus();
            ui.clear_onboarding_focus_ring();
            ui.mouse_down = true;
            ui.hotkey_recording = false;
            if ui.start_scrollbar_drag(x, y)
                || ui.start_resize_drag(x, y)
                || ui.start_metric_order_drag(x, y)
            {
                set_capture(hwnd);
                invalidate(hwnd);
                return;
            }
            if ui.start_search_drag(&self.state.search_query, x, y) {
                set_capture(hwnd);
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
                return;
            }
        }

        let action = match &self.ui {
            Some(ui) => ui.hit_test(x, y),
            None => UiAction::None,
        };

        // A press is not consent. Re-hit-test on release against the original
        // target, and drop the pending action on focus or capture loss.
        if matches!(
            action,
            UiAction::EndSelected
                | UiAction::EndTreeSelected
                | UiAction::EndProcessPid(..)
                | UiAction::KillProcessTreePid(..)
                | UiAction::KillPortPid(..)
                | UiAction::ConfirmEndProcess(_)
                | UiAction::ConfirmDeleteService(_)
                | UiAction::ConfirmDeleteStartup(_)
                | UiAction::ConfirmLogoffSession(_)
                | UiAction::ConfirmRestartExplorer
                | UiAction::CloseModalExit
                | UiAction::DisconnectSession(_)
                | UiAction::ToggleSuspendPid(..)
                | UiAction::ToggleSuspendSelected
                | UiAction::SuspendThread(_)
                | UiAction::ResumeThread(_)
                | UiAction::DeleteRule(_)
                | UiAction::RemoveWatchProgram(_)
                | UiAction::RestartService(_)
                | UiAction::ToggleStartup(_)
                | UiAction::SubmitRunModal
                | UiAction::RequestElevation
                | UiAction::SetDefaultRunAsAdmin(_)
        ) {
            self.pressed_action = Some((action, self.state.selected_process));
            set_capture(hwnd);
            invalidate(hwnd);
            return;
        }

        if self.ui.as_ref().is_some_and(|u| u.is_context_menu_open())
            && action == UiAction::CloseContextMenu
        {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
            }
            invalidate(hwnd);
            return;
        }

        if let UiAction::OpenContextSubmenu(idx) = action {
            if let Some(ui) = &mut self.ui {
                ui.open_context_submenu(idx);
            }
            invalidate(hwnd);
            return;
        }

        if let Some(ui) = &mut self.ui
            && ui.col_menu_open
            && !matches!(
                action,
                UiAction::ToggleColMenu | UiAction::ToggleProcCol(_) | UiAction::ToggleTreeView
            )
        {
            ui.col_menu_open = false;
        }

        if action == UiAction::StartWindowSpy {
            self.window_spy_active = true;
            if let Some(ui) = &mut self.ui {
                ui.window_spy_active = true;
                ui.close_context_menu();
                ui.show_toast(velt_core::i18n::strings().app.spy_drag_hint);
            }
            begin_window_spy(hwnd);
            invalidate(hwnd);
            return;
        }

        if let Some(ui) = &mut self.ui {
            if action != UiAction::None {
                ui.close_context_menu();
            }
            let next_focus = match action {
                UiAction::FocusSearch | UiAction::ClearSearch => FocusedInput::Search,
                UiAction::FocusRuleInput => FocusedInput::RuleInput,
                UiAction::FocusRuleMemory => FocusedInput::RuleMemory,
                UiAction::FocusCustomAccentInput => FocusedInput::CustomAccent,
                UiAction::FocusSettingsSearch | UiAction::ClearSettingsSearch => {
                    FocusedInput::SettingsSearch
                }
                UiAction::FocusHunterInput => ui.focused_input,
                UiAction::FocusRunInput if ui.run_modal_open => FocusedInput::RunInput,
                _ => FocusedInput::None,
            };
            ui.set_focused_input(next_focus);
        }

        if actions::dispatch(self, hwnd, &action) == actions::DispatchFlow::ReturnEarly {
            return;
        }

        let reset_caret = matches!(
            action,
            UiAction::FocusSearch
                | UiAction::FocusHunterInput
                | UiAction::FocusRuleInput
                | UiAction::FocusRuleMemory
                | UiAction::FocusRunInput
                | UiAction::OpenPalette
                | UiAction::OpenRunModal
        );
        self.sync_caret_timer(hwnd, reset_caret);

        self.ensure_animating(hwnd);
        invalidate(hwnd);
    }

    fn on_mouse_double_click(&mut self, hwnd: HWND, x: f32, y: f32) {
        if let Some(ui) = &mut self.ui
            && ui.start_search_drag(&self.state.search_query, x, y)
        {
            ui.stop_search_drag();
            ui.select_all_search(&self.state.search_query);
            self.sync_caret_timer(hwnd, true);
            invalidate(hwnd);
            return;
        }
        if self.ui.as_mut().is_some_and(|ui| ui.reset_divider_at(x, y)) {
            invalidate(hwnd);
            return;
        }
        let dbl = self.ui.as_ref().and_then(|ui| ui.double_click_at(x, y));
        let Some(action) = dbl else {
            return;
        };
        match action {
            DoubleClickAction::TogglePerfCompact => {
                if let Some(ui) = &mut self.ui {
                    ui.set_perf_compact(!ui.perf_compact());
                }
            }
            DoubleClickAction::ToggleExpandGroup(pid) => {
                if let Some(group_key) = self
                    .state
                    .latest
                    .as_ref()
                    .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
                    .map(|p| p.group_key())
                {
                    self.state.toggle_group_expanded(&group_key);
                }
            }
            DoubleClickAction::ToggleTreeNode(pid) => {
                self.state.toggle_tree_node(pid);
            }
            DoubleClickAction::OpenProInspector(pid) => actions::open_pro_inspector(self, pid),
            DoubleClickAction::OpenProInspectorInstance(pid, created) => {
                if self.state.is_process_live((pid, created)) {
                    actions::open_pro_inspector(self, pid)
                }
            }
        }
        self.ensure_animating(hwnd);
        invalidate(hwnd);
    }

    fn on_mouse_wheel(&mut self, hwnd: HWND, x: f32, y: f32, delta: f32) {
        if self.ui.as_ref().is_some_and(|ui| ui.close_modal_open) {
            return;
        }
        if let Some(ui) = &mut self.ui
            && ui.palette_open
        {
            let len = ui.palette_suggestions(&self.state).len();
            if len > 0 {
                if delta < 0.0 {
                    ui.palette_selected = (ui.palette_selected + 1).min(len - 1);
                } else {
                    ui.palette_selected = ui.palette_selected.saturating_sub(1);
                }
                invalidate(hwnd);
            }
            return;
        }
        let moved = self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.scroll_at(x, y, delta, 0));
        if moved {
            self.ensure_animating(hwnd);
            invalidate(hwnd);
        }
    }

    fn on_shortcut_key(&mut self, hwnd: HWND, vk: u16, modifiers: u8) -> bool {
        if self.ui.as_ref().is_some_and(|ui| ui.close_modal_open)
            && modifiers & velt_core::HotkeyConfig::CTRL == 0
            && matches!(vk, 9 | 13 | 32 | 0x25..=0x28)
        {
            return false;
        }
        if self.handle_close_key(hwnd, vk) {
            return true;
        }
        let Some(ui) = &mut self.ui else {
            return false;
        };
        if !ui.hotkey_recording {
            return false;
        }
        let slot = ui.hotkey_recording_slot.unwrap_or(2);
        if let Some(hotkey) = ui.record_hotkey(vk, modifiers) {
            self.configure_global_hotkey(hwnd, slot, Some(hotkey), true);
        }
        self.ensure_animating(hwnd);
        invalidate(hwnd);
        true
    }

    fn on_hotkey_overflow(&mut self, hwnd: HWND) {
        if let Some(ui) = &mut self.ui {
            ui.queue_alert(velt_core::i18n::strings().app.hotkey_queue_full.into());
        }
        self.ensure_animating(hwnd);
        invalidate(hwnd);
    }

    fn on_global_hotkey(&mut self, hwnd: HWND, id: i32, hotkey: velt_core::HotkeyConfig) {
        let slot = match id {
            velt_win32::HOTKEY_ID_TOGGLE_WINDOW => 0,
            velt_win32::HOTKEY_ID_TOGGLE_PILL => 1,
            velt_win32::HOTKEY_ID_HUNTER => 3,
            _ => return,
        };
        if self.registered_hotkeys[slot] != Some(hotkey) {
            return;
        }
        if self.ui.as_ref().is_some_and(|ui| ui.any_overlay_open()) {
            return;
        }
        if self.on_shortcut_key(hwnd, hotkey.key(), hotkey.modifiers()) {
            return;
        }
        match id {
            velt_win32::HOTKEY_ID_TOGGLE_WINDOW => toggle_main_window_visibility(hwnd),
            velt_win32::HOTKEY_ID_TOGGLE_PILL => {
                let next = !self.pill_shared.borrow().settings.floating_pill_enabled;
                self.set_floating_pill_enabled(next);
            }
            velt_win32::HOTKEY_ID_HUNTER => {
                self.window_spy_active = true;
                if let Some(ui) = &mut self.ui {
                    ui.window_spy_active = true;
                    ui.close_context_menu();
                    ui.show_toast(velt_core::i18n::strings().app.spy_drag_hint);
                }
                begin_window_spy(hwnd);
            }
            _ => {}
        }
        self.ensure_animating(hwnd);
        invalidate(hwnd);
    }

    fn on_memory_clean_hotkey(&mut self, hwnd: HWND, hotkey: velt_core::HotkeyConfig) {
        if self.ui.as_ref().is_some_and(|ui| ui.any_overlay_open())
            || self.registered_hotkeys[2] != Some(hotkey)
        {
            return;
        }
        if self.on_shortcut_key(hwnd, hotkey.key(), hotkey.modifiers()) {
            return;
        }
        let targets = self.pill_shared.borrow().settings.mem_clean_targets;
        self.run_memory_clean_targets_with_trigger(
            MemoryCleanMode::Gentle,
            targets,
            CleanTrigger::Hotkey,
        );
        self.ensure_animating(hwnd);
    }

    #[inline(never)]
    fn on_key_down(&mut self, hwnd: HWND, vk: u16, ctrl: bool) {
        if vk == 27
            && self
                .ui
                .as_mut()
                .is_some_and(VeltUi::cancel_metric_order_drag)
        {
            release_capture();
            invalidate(hwnd);
            return;
        }
        // Keyboard routing follows paint order. Never let overlay input
        // reach lower text fields or selected process actions.
        if ctrl
            && vk == b'C' as u16
            && let Some(text) = self
                .ui
                .as_ref()
                .and_then(VeltUi::visible_message)
                .map(str::to_owned)
        {
            let ok = self.write_input_clipboard(hwnd, &text);
            if let Some(ui) = &mut self.ui {
                ui.set_message_copy_result(ok);
            }
            invalidate(hwnd);
            return;
        }
        if ctrl
            && matches!(vk, 9 | 13 | 32)
            && self.ui.as_ref().is_some_and(|ui| {
                ui.close_modal_open
                    || ui.restart_explorer_modal_open
                    || (ui.any_overlay_open() && !ui.run_modal_open && !ui.palette_open)
                    || ui.is_context_menu_open()
                    || ui.wait_chain_modal.is_some()
                    || ui.col_picker_open
                    || ui.col_menu_open
                    || ui.update_popup_visible
            })
        {
            return;
        }
        if let Some(action) = self
            .ui
            .as_mut()
            .and_then(|ui| ui.overlay_key(vk, vk == 9 && is_shift_down()))
        {
            if action != UiAction::None {
                if let Some(ui) = &mut self.ui
                    && ui.is_context_menu_open()
                    && !matches!(action, UiAction::OpenContextSubmenu(_))
                {
                    ui.close_context_menu();
                }
                actions::dispatch(self, hwnd, &action);
            }
            self.sync_caret_timer(hwnd, true);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }
        if !ctrl
            && matches!(vk, 9 | 13 | 27 | 32 | 37 | 39)
            && let Some(action) = self.ui.as_mut().and_then(|ui| ui.permission_key(vk))
        {
            if action != UiAction::None {
                actions::dispatch(self, hwnd, &action);
            }
            invalidate(hwnd);
            return;
        }
        self.sync_ctrl_freeze(hwnd, ctrl);
        if vk == 0x1B && self.window_spy_active {
            self.on_capture_lost(hwnd);
            release_capture();
            return;
        }
        if ctrl && (vk == b'A' as u16) {
            if self.ui.as_ref().is_some_and(VeltUi::has_focused_text_input) {
                if !self.focused_text_is_empty()
                    && let Some(ui) = &mut self.ui
                {
                    if ui.is_input_focused(FocusedInput::Search) {
                        ui.select_all_search(&self.state.search_query);
                    } else {
                        ui.text_selected_all = true;
                    }
                }
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        if ctrl && (vk == b'C' as u16 || vk == b'X' as u16) {
            let cut = vk == b'X' as u16;
            if let Some(ui) = &mut self.ui
                && ui.is_input_focused(FocusedInput::Search)
            {
                ui.sync_search_caret_bounds(&self.state.search_query);
                if let Some((s0, s1)) = ui.search_selection_range(self.state.search_query.len()) {
                    let copied = self.state.search_query[s0..s1].to_owned();
                    let ok = self.write_input_clipboard(hwnd, &copied);
                    if let Some(ui) = &mut self.ui {
                        if !ok {
                            ui.show_toast(
                                velt_core::i18n::strings().app.clipboard_unavailable_kept,
                            );
                        } else if cut {
                            self.state.search_query.replace_range(s0..s1, "");
                            ui.search_caret = s0;
                            ui.search_sel_anchor = None;
                            ui.text_selected_all = false;
                            ui.reset_scroll();
                        }
                    }
                    if ok && cut {
                        self.clear_selection_if_hidden();
                    }
                    self.sync_caret_timer(hwnd, true);
                    invalidate(hwnd);
                }
                return;
            }
            if !cut
                && let Some(ui) = &self.ui
                && !ui.any_input_focused()
                && ui.active_tab == ActiveTab::Processes
                && let Some(pid) = self.state.selected_pid()
            {
                let action = if is_shift_down() {
                    UiAction::CopyProcessRowPid(pid)
                } else {
                    UiAction::CopyProcessNamePid(pid)
                };
                actions::dispatch(self, hwnd, &action);
                invalidate(hwnd);
                return;
            }
        }

        if ctrl && (vk == b'V' as u16) {
            if let Some(clip) = self.read_input_clipboard(hwnd) {
                let text = clip.lines().next().unwrap_or("").trim();
                if !text.is_empty() && self.insert_str_focused_text(text) {
                    self.sync_caret_timer(hwnd, true);
                    invalidate(hwnd);
                }
            }
            return;
        }

        if ctrl && vk == 0x08 {
            if self.pop_word_focused_text() {
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        if self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.cancel_confirmation_on_escape(vk))
        {
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }

        let col_picker_open = self.ui.as_ref().is_some_and(|u| u.col_picker_open);
        if col_picker_open {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.col_picker_open = false;
                }
                invalidate(hwnd);
            }
            return;
        }

        let restart_modal_open = self
            .ui
            .as_ref()
            .is_some_and(|u| u.restart_explorer_modal_open);
        if restart_modal_open {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.restart_explorer_modal_open = false;
                }
                invalidate(hwnd);
            } else if vk == 0x0D {
                actions::confirm_restart_explorer(self);
                invalidate(hwnd);
            }
            return;
        }

        let modal_open = self.ui.as_ref().is_some_and(|u| u.run_modal_open);
        if modal_open {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.run_modal_open = false;
                    ui.clear_text_focus();
                }
                self.sync_caret_timer(hwnd, false);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x0D {
                actions::submit_run_modal(self);
                self.sync_caret_timer(hwnd, false);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x2E && self.ui.as_ref().is_some_and(|u| u.text_selected_all) {
                self.clear_focused_text();
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            } else if matches!(vk, 0x23..=0x28)
                && let Some(ui) = &mut self.ui
                && ui.text_selected_all
            {
                ui.text_selected_all = false;
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        if self
            .ui
            .as_ref()
            .is_some_and(|u| u.wait_chain_modal.is_some())
        {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.wait_chain_modal = None;
                }
                if let Some(worker) = &self.wait_worker {
                    worker.cancel();
                }
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            }
            return;
        }

        if self.ui.as_ref().is_some_and(|u| u.is_context_menu_open()) {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.close_context_menu();
                }
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            }
            return;
        }

        if self.ui.as_ref().is_some_and(|u| u.col_menu_open) {
            if vk == 0x1B {
                if let Some(ui) = &mut self.ui {
                    ui.col_menu_open = false;
                }
                invalidate(hwnd);
            }
            return;
        }

        if ctrl && (vk == b'K' as u16) {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
                ui.palette_open = !ui.palette_open;
                if ui.palette_open {
                    ui.palette_input.clear();
                    ui.palette_selected = 0;
                    ui.clear_text_focus();
                }
            }
            self.sync_caret_timer(hwnd, true);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }

        if self.ui.as_ref().is_some_and(|u| u.palette_open) {
            match vk {
                0x1B => {
                    if let Some(ui) = &mut self.ui {
                        ui.palette_open = false;
                        ui.text_selected_all = false;
                    }
                }
                0x26 => {
                    if let Some(ui) = &mut self.ui {
                        ui.palette_selected = ui.palette_selected.saturating_sub(1);
                        ui.text_selected_all = false;
                    }
                }
                0x28 => {
                    if let Some(ui) = &mut self.ui {
                        let max_idx = ui.palette_suggestions(&self.state).len().saturating_sub(1);
                        ui.palette_selected = (ui.palette_selected + 1).min(max_idx);
                        ui.text_selected_all = false;
                    }
                }
                0x23..=0x25 | 0x27 => {
                    if let Some(ui) = &mut self.ui {
                        ui.text_selected_all = false;
                    }
                }
                0x2E => {
                    if self.ui.as_ref().is_some_and(|u| u.text_selected_all) {
                        self.clear_focused_text();
                    }
                }
                0x09 => {
                    if let Some(index) = self.ui.as_ref().map(|ui| ui.palette_selected) {
                        self.fill_palette_suggestion(index);
                    }
                }
                0x0D => {
                    let Some(ui) = &mut self.ui else { return };
                    let input = ui.palette_input.trim();
                    if input.is_empty() {
                        // Suggestions are examples, never an implicit command.
                        return;
                    }
                    let raw = input.to_owned();
                    let index = ui.palette_selected;
                    if !input.contains(char::is_whitespace)
                        && !input.starts_with(':')
                        && matches!(parse_palette_command(input), PaletteCommand::FuzzyJump(_))
                        && !ui.palette_suggestions(&self.state).is_empty()
                    {
                        self.fill_palette_suggestion(index);
                    } else if !input.eq_ignore_ascii_case("kill :") {
                        ui.palette_open = false;
                        ui.text_selected_all = false;
                        self.execute_palette_command(&raw);
                    }
                }
                _ => {}
            }
            let keep_caret = self.ui.as_ref().is_some_and(VeltUi::has_focused_text_input);
            self.sync_caret_timer(hwnd, keep_caret);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }

        if ctrl && (vk == b'F' as u16) {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
                if ui.perf_compact() {
                    ui.set_perf_compact(false);
                }
                ui.clear_text_focus();
                ui.select_all_search(&self.state.search_query);
            }
            self.sync_caret_timer(hwnd, true);
            invalidate(hwnd);
            return;
        }

        // Overlays above consume Esc before the drawer, compact view, and text inputs.
        if vk == 0x1B {
            let mut handled = false;
            if let Some(ui) = &mut self.ui {
                if ui.wait_chain_modal.is_some() {
                    ui.wait_chain_modal = None;
                    handled = true;
                } else if ui.is_context_menu_open() {
                    ui.close_context_menu();
                    handled = true;
                } else if ui.drawer_open {
                    ui.drawer_open = false;
                    self.detail_request = None;
                    handled = true;
                } else if ui.perf_compact() {
                    ui.set_perf_compact(false);
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::RuleMemory) {
                    ui.clear_text_focus();
                    ui.text_selected_all = false;
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::RuleInput) {
                    if !ui.rule_input.is_empty() {
                        ui.rule_input.clear();
                    } else {
                        ui.clear_text_focus();
                    }
                    ui.text_selected_all = false;
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::HunterFile) {
                    if !ui.hunter_file_input.is_empty() {
                        ui.hunter_file_input.clear();
                    } else {
                        ui.clear_text_focus();
                    }
                    ui.text_selected_all = false;
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::HunterPort) {
                    if !ui.hunter_port_input.is_empty() {
                        ui.hunter_port_input.clear();
                        ui.reset_scroll();
                    } else {
                        ui.clear_text_focus();
                    }
                    ui.text_selected_all = false;
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::Search) {
                    if !self.state.search_query.is_empty() {
                        self.state.search_query.clear();
                        ui.reset_scroll();
                    } else {
                        ui.clear_text_focus();
                    }
                    ui.text_selected_all = false;
                    handled = true;
                } else if !self.state.search_query.is_empty() {
                    self.state.search_query.clear();
                    ui.text_selected_all = false;
                    ui.reset_scroll();
                    handled = true;
                } else if ui.any_input_focused() {
                    ui.clear_text_focus();
                    handled = true;
                }
            }
            if !handled && self.pill_shared.borrow().settings.esc_closes_window {
                close_window(hwnd);
            }
            let keep_caret = self.ui.as_ref().is_some_and(VeltUi::has_focused_text_input);
            self.sync_caret_timer(hwnd, keep_caret);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }

        // F5: manual immediate refresh
        if vk == 0x74 {
            self.refresh_tab_data();
            self.sync_port_collection();
            if let Some(collector) = &self.collector {
                collector.refresh();
            }
            if let Some(ui) = &mut self.ui {
                ui.show_toast(velt_core::i18n::strings().app.refresh_requested);
            }
            self.detail_request = None;
            self.refresh_selected_detail();
            self.ensure_animating(hwnd);
            invalidate(hwnd);
            return;
        }

        let hunter_file_focused = self
            .ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::HunterFile));
        if hunter_file_focused {
            if vk == 0x0D {
                let path = self
                    .ui
                    .as_ref()
                    .map(|u| u.hunter_file_input.clone())
                    .unwrap_or_default();
                if !path.trim().is_empty() {
                    self.inspect_file_locks(&path);
                }
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x2E && self.ui.as_ref().is_some_and(|u| u.text_selected_all) {
                self.clear_focused_text();
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            } else if matches!(vk, 0x23..=0x28)
                && let Some(ui) = &mut self.ui
                && ui.text_selected_all
            {
                ui.text_selected_all = false;
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        let hunter_port_focused = self
            .ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::HunterPort));
        if hunter_port_focused {
            if vk == 0x0D {
                if let Some(ui) = &mut self.ui {
                    ui.clear_text_focus();
                }
                self.sync_caret_timer(hwnd, false);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x2E && self.ui.as_ref().is_some_and(|u| u.text_selected_all) {
                self.clear_focused_text();
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            } else if matches!(vk, 0x23..=0x28)
                && let Some(ui) = &mut self.ui
                && ui.text_selected_all
            {
                ui.text_selected_all = false;
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        if self.ui.as_ref().is_some_and(|u| {
            u.is_input_focused(FocusedInput::RuleInput)
                || u.is_input_focused(FocusedInput::RuleMemory)
        }) {
            if vk == 0x2E && self.ui.as_ref().is_some_and(|u| u.text_selected_all) {
                self.clear_focused_text();
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            } else if matches!(vk, 0x23..=0x28)
                && let Some(ui) = &mut self.ui
                && ui.text_selected_all
            {
                ui.text_selected_all = false;
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        let search_focused = self
            .ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::Search));
        if search_focused {
            if vk == 0x0D {
                let query = self.state.search_query.trim().to_owned();
                if query.starts_with(':') {
                    let matches = self.state.matching_process_instances();
                    self.state.mode = ViewMode::Pro;
                    self.state.selected_process = None;
                    let target = match matches.as_slice() {
                        [row]
                            if self.state.is_process_live((row.pid, row.create_time))
                                && self.state.reveal_process(row.pid) =>
                        {
                            Some(row.pid)
                        }
                        _ => None,
                    };
                    if let Some(ui) = &mut self.ui {
                        ui.set_active_tab(ActiveTab::Processes);
                        ui.clear_text_focus();
                        ui.drawer_open = target.is_some();
                        if let Some(pid) = target {
                            ui.scroll_to_pid(&self.state, pid);
                        } else if matches.len() > 1 {
                            for row in &matches {
                                self.state.collapsed_categories[row.category.index()] = false;
                            }
                            self.state.tree_view = false;
                            ui.reset_scroll();
                            ui.show_toast(velt_core::i18n::strings().app.port_multiple_matches);
                        } else {
                            ui.show_toast(velt_core::i18n::strings().app.port_no_matching_process);
                        }
                    }
                    self.refresh_selected_detail();
                } else if query.contains('\\') || query.contains('/') {
                    self.inspect_file_locks(&query);
                } else if !query.is_empty()
                    && let Some(ui) = &mut self.ui
                {
                    if !matches!(ui.active_tab, ActiveTab::Processes | ActiveTab::Services) {
                        ui.set_active_tab(ActiveTab::Processes);
                    }
                    ui.clear_text_focus();
                }
                self.sync_caret_timer(hwnd, false);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x2E {
                if let Some(ui) = &mut self.ui {
                    ui.delete_forward_search(&mut self.state.search_query);
                }
                self.clear_selection_if_hidden();
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            } else if matches!(vk, 0x23 | 0x24 | 0x25 | 0x27)
                && let Some(ui) = &mut self.ui
            {
                let shift = is_shift_down();
                ui.move_search_caret(&self.state.search_query, vk, ctrl, shift);
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        let active_tab = self.ui.as_ref().map(|u| u.active_tab);
        if matches!(vk, 0x21..=0x24) && !self.ui.as_ref().is_some_and(|u| u.any_overlay_open()) {
            let total = 0;
            let moved = self.ui.as_mut().is_some_and(|ui| match vk {
                0x21 => ui.scroll_by_page(-1.0, total),
                0x22 => ui.scroll_by_page(1.0, total),
                0x24 => ui.scroll_to_edge(false, total),
                _ => ui.scroll_to_edge(true, total),
            });
            if moved {
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            }
            return;
        }
        if active_tab == Some(ActiveTab::Processes) {
            match vk {
                // Up / Down arrow selection
                0x26 | 0x28 => {
                    if let Some((next_idx, (pid, created))) = self
                        .ui
                        .as_mut()
                        .and_then(|ui| ui.adjacent_process(&self.state, vk == 0x26))
                    {
                        self.state.select_process_instance(pid, created);
                        self.refresh_selected_detail();
                        if let Some(ui) = &mut self.ui {
                            ui.ensure_row_visible(next_idx);
                        }
                        self.ensure_animating(hwnd);
                        invalidate(hwnd);
                    }
                }
                // Enter: expand/collapse group or open Pro inspector
                0x0D => {
                    if let Some(identity @ (pid, _)) = self.state.selected_process {
                        if !self.is_pid_visible(pid) {
                            self.clear_selection_if_hidden();
                            return;
                        }
                        let items = self.state.visible_process_items();
                        if let Some(item) = items
                            .iter()
                            .find(|i| i.focus_key(self.state.mode) == Some(identity))
                            && item.has_children
                        {
                            if self.state.mode == ViewMode::Pro && self.state.tree_view {
                                self.state.toggle_tree_node(pid);
                            } else {
                                self.state.toggle_group_expanded(&item.row.group_key());
                            }
                            self.ensure_animating(hwnd);
                            invalidate(hwnd);
                            return;
                        }
                        self.state.mode = ViewMode::Pro;
                        if let Some(ui) = &mut self.ui {
                            ui.drawer_open = true;
                            ui.set_active_tab(ActiveTab::Processes);
                        }
                        self.refresh_selected_detail();
                        self.ensure_animating(hwnd);
                        invalidate(hwnd);
                    }
                }
                // Delete: terminate selected process
                0x2E => {
                    if let Some((pid, created)) = self.state.selected_process {
                        if self.is_pid_visible(pid) {
                            actions::dispatch(self, hwnd, &UiAction::EndProcessPid(pid, created));
                        } else {
                            self.clear_selection_if_hidden();
                        }
                        self.ensure_animating(hwnd);
                        invalidate(hwnd);
                    }
                }
                _ => {}
            }
        }
    }

    fn on_get_object(
        &mut self,
        hwnd: HWND,
        wp: windows::Win32::Foundation::WPARAM,
        lp: windows::Win32::Foundation::LPARAM,
    ) -> Option<windows::Win32::Foundation::LRESULT> {
        self.ui.as_mut()?.uia_object(hwnd, wp, lp, &self.state)
    }

    fn on_char(&mut self, hwnd: HWND, ch: char) {
        if self
            .ui
            .as_mut()
            .is_some_and(|ui| ui.swallow_overlay_char(ch))
        {
            return;
        }
        if self.ui.as_ref().is_some_and(|ui| ui.hotkey_recording) {
            return;
        }
        if ch.is_control() && ch != '\u{8}' {
            return;
        }
        if self.ui.as_ref().is_some_and(|u| {
            u.close_modal_open
                || u.visible_message().is_some()
                || u.wait_chain_modal.is_some()
                || u.is_context_menu_open()
                || u.col_menu_open
        }) {
            return;
        }
        let changed = if ch == '\u{8}' {
            self.pop_char_focused_text()
        } else if !ch.is_control() {
            self.insert_char_focused_text(ch)
        } else {
            false
        };
        if changed {
            if self
                .ui
                .as_ref()
                .is_some_and(|u| u.is_input_focused(FocusedInput::Search))
            {
                self.clear_selection_if_hidden();
            }
            self.sync_caret_timer(hwnd, true);
            invalidate(hwnd);
        }
    }

    fn on_timer(&mut self, hwnd: HWND) {
        let (keep_going, dirty) = self
            .ui
            .as_mut()
            .map_or((false, false), |ui| ui.tick_animations(&self.state));
        if !keep_going {
            self.animating = false;
            set_animation_timer(hwnd, false);
        }
        if dirty {
            invalidate(hwnd);
            let (ph, th) = {
                let st = self.pill_shared.borrow();
                (
                    st.settings
                        .floating_pill_enabled
                        .then_some(st.pill_hwnd)
                        .flatten(),
                    st.settings
                        .taskbar_display_enabled
                        .then_some(st.taskbar_hwnd)
                        .flatten(),
                )
            };
            if let Some(p) = ph {
                invalidate(p);
            }
            if let Some(t) = th {
                invalidate(t);
            }
        }
    }

    fn on_caret_timer(&mut self, hwnd: HWND) {
        let keep = self.ui.as_mut().is_some_and(|ui| ui.toggle_caret());
        if !keep {
            self.caret_timer_on = false;
            set_caret_timer(hwnd, false);
        }
        invalidate(hwnd);
    }

    fn on_files_dropped(&mut self, hwnd: HWND, paths: Vec<String>) {
        if !paths.is_empty() {
            self.inspect_lock_paths(&paths);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
        }
    }

    #[inline(never)]
    fn on_snapshot_ready(&mut self, hwnd: HWND) {
        if self.icon_ready.lock().is_ok_and(|icons| !icons.is_empty()) {
            self.on_icon_ready(hwnd);
        }
        let mut dirty = self.consume_update_messages(hwnd);
        if let Some(command) = self
            .launched_command
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            && let Some(ui) = &mut self.ui
            && ui.run_input == command
        {
            ui.run_input.clear();
        }
        let clean_reports = self
            .pending_clean
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        for (trigger, report) in clean_reports {
            self.record_memory_clean(trigger, &report);
            // SAFETY: hwnd is the live main window; these queries do not change visibility.
            let visible = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
            if trigger == CleanTrigger::Hotkey && !visible {
                velt_win32::show_tray_notification(hwnd, &report.message);
            }
            if trigger == CleanTrigger::Pill
                && let Some(ui) = &mut self.ui
            {
                ui.show_toast(report.message);
            }
            dirty = true;
        }
        let refresh = self
            .pending_services
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .is_some();
        if refresh {
            self.refresh_tab_data();
        }
        if let Some(pending) = self.locker_worker.as_ref().and_then(QueryWorker::take) {
            if let Some(ui) = &mut self.ui
                && ui.active_tab == ActiveTab::Hunter
                && ui.hunter_mode == HunterMode::File
                && ui.page_generation == pending.page
                && ui.hunter_file_input == pending.display_input
            {
                dirty = true;
                ui.hunter_selected_summary = pending.summary;
                ui.hunter_queried_path = Some(pending.display_input);
                match pending.result {
                    Ok(rows) => {
                        let cnt = rows.len();
                        let first_desc = rows
                            .first()
                            .map(|r| format!("{} (PID {})", r.process_name, r.pid))
                            .unwrap_or_default();
                        ui.hunter_lockers = rows;
                        ui.hunter_error = None;
                        let s = velt_core::i18n::strings();
                        if cnt == 0 {
                            ui.show_toast(actions::concat_str(
                                &pending.short_label,
                                s.app.hunter_no_lockers_suffix,
                                "",
                            ));
                        } else {
                            ui.show_toast(format!(
                                "{}{}{}{}{cnt}{}",
                                pending.short_label,
                                s.app.hunter_locked_by_mid,
                                first_desc,
                                s.app.hunter_locked_count_mid,
                                s.app.hunter_locked_count_suffix
                            ));
                        }
                    }
                    Err(err_msg) => {
                        ui.hunter_lockers.clear();
                        ui.hunter_error = Some(err_msg.clone());
                        ui.show_toast(err_msg);
                    }
                }
            }
            self.ensure_animating(hwnd);
        }
        let pending = self
            .pending_clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ready
            .take();
        if let Some((ticket, text)) = pending {
            dirty |= self.finish_copy(
                hwnd,
                ticket,
                &text,
                velt_core::i18n::strings().app.copied_file_sha256,
            );
        }
        if let Some(ui) = &mut self.ui
            && std::mem::take(&mut self.pill_shared.borrow_mut().settings_save_failed)
        {
            ui.queue_alert(
                velt_core::i18n::strings()
                    .app
                    .settings_save_failed_session_only
                    .to_owned(),
            );
            dirty = true;
        }
        if let Some(ui) = &mut self.ui {
            let mut results = std::mem::take(
                &mut self
                    .pending_toast
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .ready,
            );
            let n = results.len();
            let s = velt_core::i18n::strings();
            while let Some(mut msg) = results.pop_front() {
                if n > 1 && results.is_empty() {
                    msg.push_str(&format!(
                        "{}{n}{}",
                        s.app.alert_batch_prefix, s.app.alert_batch_suffix
                    ));
                }
                ui.show_toast(msg);
            }
            if n > 0 {
                dirty = true;
                self.ensure_animating(hwnd);
            }
        }
        let copy_path = self.copy_path_worker.as_ref().and_then(QueryWorker::take);
        if let Some((ticket, path)) = copy_path {
            dirty |= self.finish_copy(
                hwnd,
                ticket,
                &path,
                velt_core::i18n::strings().app.copied_process_path,
            );
        }
        if let Some((pid, created, page, trust)) =
            self.trust_worker.as_ref().and_then(QueryWorker::take)
            && self
                .detail_request
                .is_some_and(|key| (key.0, key.1, key.3) == (pid, created, page))
            && let Some(ui) = &mut self.ui
            && ui.active_tab == ActiveTab::Processes
            && ui.drawer_open
            && ui.page_generation == page
            && self.state.selected_process == Some((pid, created))
        {
            dirty = true;
            if let Some(trust) = trust {
                ui.selected_trust = Some((pid, trust));
            } else {
                ui.selected_trust = None;
            }
        }
        if let Some(result) = self.detail_worker.as_ref().and_then(QueryWorker::take) {
            let key = (result.pid, result.create_time, result.tab, result.page);
            if self.detail_request == Some(key)
                && self.state.selected_process == Some((result.pid, result.create_time))
                && self.state.mode == ViewMode::Pro
                && let Some(ui) = &mut self.ui
                && ui.active_tab == ActiveTab::Processes
                && ui.drawer_open
                && ui.page_generation == result.page
                && self.state.drawer_tab == result.tab
            {
                dirty = true;
                self.detail_in_flight = false;
                ui.detail_loading = false;
                ui.detail_notice = self.detail_retry.observed(result.issue);
                if result.exited {
                    let s = velt_core::i18n::strings();
                    ui.detail_notice = Some(s.app.detail_target_exited);
                    ui.handles_notice = None;
                    self.handles_in_flight = None;
                    self.detail_request = None;
                    ui.selected_detail = None;
                    ui.selected_env = None;
                    ui.selected_threads.clear();
                    ui.selected_handles.clear();
                    ui.selected_modules.clear();
                    ui.selected_trust = None;
                    ui.show_toast(s.app.detail_target_exited_toast);
                } else {
                    ui.selected_detail = result.detail;
                    ui.selected_env = result.env;
                    ui.selected_threads = result.threads;
                    ui.selected_modules = result.modules;
                }
            }
        }
        if let Some((pid, created, page, handles_res)) =
            self.handles_worker.as_ref().and_then(QueryWorker::take)
            && self
                .detail_request
                .is_some_and(|key| (key.0, key.1, key.3) == (pid, created, page))
            && self.handles_in_flight == Some((pid, created, page))
            && self.state.selected_process == Some((pid, created))
            && self.state.mode == ViewMode::Pro
            && let Some(ui) = &mut self.ui
            && ui.active_tab == ActiveTab::Processes
            && ui.drawer_open
            && ui.page_generation == page
            && self.state.drawer_tab == DrawerTab::ThreadsHandles
        {
            dirty = true;
            self.handles_in_flight = None;
            ui.handles_notice = self
                .handles_retry
                .observed(handles_res.as_ref().err().map(ReadIssue::from_error));
            match handles_res {
                Ok(handles) => {
                    ui.selected_handles = handles;
                }
                Err(CoreError::NotFound) => {
                    self.detail_request = None;
                    self.detail_in_flight = false;
                    ui.detail_loading = false;
                    ui.selected_detail = None;
                    ui.selected_env = None;
                    ui.selected_threads.clear();
                    ui.selected_handles.clear();
                    ui.selected_modules.clear();
                    ui.selected_trust = None;
                    let s = velt_core::i18n::strings();
                    ui.detail_notice = Some(s.app.detail_target_exited);
                    ui.handles_notice = None;
                    ui.show_toast(s.app.detail_target_exited_toast);
                }
                Err(_) => ui.selected_handles.clear(),
            }
        }
        if let Some((page, result)) = self.tab_worker.as_ref().and_then(QueryWorker::take)
            && let Some(ui) = &mut self.ui
            && page == ui.page_generation
        {
            dirty = true;
            match result {
                Ok(TabData::Startup(items)) if ui.active_tab == ActiveTab::Startup => {
                    ui.set_startups(items)
                }
                Ok(TabData::Users(items)) if ui.active_tab == ActiveTab::Users => {
                    ui.set_sessions(items)
                }
                Ok(TabData::Services(items)) if ui.active_tab == ActiveTab::Services => {
                    ui.set_services(items)
                }
                Err(e) => ui.show_toast(actions::fmt_err(
                    velt_core::i18n::strings().errors.read_page_failed,
                    &e,
                )),
                _ => {}
            }
        }
        while let Ok(result) = self.maintenance_ready.try_recv() {
            if let MaintenanceResult::Alert(alert, timestamp) = &result {
                self.state
                    .leak_detector
                    .observe_rule_alert(*alert, *timestamp);
            }
            if let MaintenanceResult::SettingsSaved(revision, ok) = &result {
                let mut shared = self.pill_shared.borrow_mut();
                shared.acknowledge_settings(*revision, *ok);
                if shared.settings_save_failed
                    && let Some(ui) = &mut self.ui
                {
                    shared.settings_save_failed = false;
                    ui.queue_alert(
                        velt_core::i18n::strings()
                            .app
                            .settings_save_failed_retry_hint
                            .to_owned(),
                    );
                }
                dirty = true;
            }
            if let MaintenanceResult::RulesSaved(rules, result) = &result {
                acknowledge_rules(&mut self.unsaved_rules, rules, result);
            }
            if let Some(ui) = &mut self.ui {
                match result {
                    MaintenanceResult::HistoryWarning(message) => {
                        dirty = true;
                        ui.show_toast(message);
                    }
                    MaintenanceResult::RulesSaved(_, Err(_)) => {
                        dirty = true;
                        ui.show_toast(velt_core::i18n::strings().app.rules_save_failed_retry_exit);
                    }
                    MaintenanceResult::History(page, points)
                        if ui.active_tab == ActiveTab::Performance
                            && ui.active_metric == velt_ui::PerfMetric::History
                            && page == ui.page_generation =>
                    {
                        dirty = true;
                        ui.set_history(points);
                    }
                    _ => {}
                }
            }
        }
        if let Some((req_id, mut results)) = self.smart_worker.as_ref().and_then(QueryWorker::take)
            && let Some(ui) = &mut self.ui
            && req_id == self.smart_request_seq
            && ui.page_generation == self.smart_request_page_gen
        {
            results.sort_unstable_by_key(|h| h.drive_index);
            dirty = true;
            ui.disk_smart_loading = false;
            ui.disk_smart_health = results;
        }

        if let Some(snap) = self.shared.take() {
            let cpu = snap.summary.cpu_rate();
            let mem_pct = if snap.summary.memory_total_bytes == 0 {
                0.0
            } else {
                (snap.summary.memory_used_bytes as f64 / snap.summary.memory_total_bytes as f64
                    * 100.0) as f32
            };
            self.state.leak_detector.set_rules(&self.rules);
            self.state.apply_snapshot(snap.clone());
            self.retry_window_pick(hwnd);
            dirty = true;
            if !self.state.paused && !self.state.ctrl_frozen {
                let previous = self.state.process_watch.omitted_instances;
                self.state.record_process_watch(now_unix_secs());
                let omitted = self.state.process_watch.omitted_instances;
                if omitted > 0
                    && previous != omitted
                    && let Some(ui) = &mut self.ui
                {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(format!(
                        "{}{omitted}{}",
                        s.app.watch_max_instances_prefix, s.app.watch_max_instances_suffix
                    ));
                }
            }
            if self
                .watch_writer
                .as_ref()
                .and_then(|w| w.take_error())
                .is_some()
            {
                self.state.process_watch.dirty = true;
                if let Some(ui) = &mut self.ui {
                    ui.show_toast(velt_core::i18n::strings().app.watch_save_failed);
                }
            }
            if self.state.process_watch.dirty
                && self
                    .last_watch_save
                    .is_none_or(|t| t.elapsed().as_secs() >= 30)
            {
                self.save_process_watch();
            }
            let mut spark_full = [0.0f32; 60];
            let vals = self.state.cpu_history.copy_values(&mut spark_full);
            let mut cpu_spark = [0.0f32; 16];
            let start = vals.len().saturating_sub(16);
            let slice = &vals[start..];
            let offset = 16 - slice.len();
            cpu_spark[offset..].copy_from_slice(slice);

            let tray_style = self.pill_shared.borrow().settings.tray_icon_style;
            update_tray_icon_metrics(
                hwnd,
                cpu,
                mem_pct,
                to_win32_tray_style(tray_style),
                &cpu_spark,
                self.state.leak_detector.active_process_count(),
            );
            if let Some(tx) = &self.maintenance {
                tx.send(Maintenance::Snapshot(snap.clone(), self.rules.clone()));
            }
            let (auto_thresh, auto_interval, mem_targets) = {
                let st = self.pill_shared.borrow();
                (
                    st.settings.auto_clean_mem_threshold,
                    st.settings.auto_clean_interval_mins,
                    st.settings.mem_clean_targets,
                )
            };
            if let Some(thresh) = auto_thresh
                && mem_pct >= f32::from(thresh)
                && self
                    .last_auto_clean
                    .is_none_or(|t| t.elapsed().as_secs() >= 300)
                && self.run_memory_clean_targets_with_trigger(
                    MemoryCleanMode::Gentle,
                    MemoryCleanTargets::gentle(),
                    CleanTrigger::Threshold,
                )
            {
                self.last_auto_clean = Some(std::time::Instant::now());
            }
            if let Some(mins) = auto_interval {
                let due = self
                    .last_interval_clean
                    .is_none_or(|t| t.elapsed().as_secs() >= u64::from(mins) * 60);
                if due
                    && self.run_memory_clean_targets_with_trigger(
                        MemoryCleanMode::Gentle,
                        mem_targets,
                        CleanTrigger::Scheduled,
                    )
                {
                    self.last_interval_clean = Some(std::time::Instant::now());
                }
            }
            if let Some(ui) = &mut self.ui
                && matches!(
                    ui.active_tab,
                    ActiveTab::MemoryCleaner | ActiveTab::Performance
                )
            {
                refresh_memory_overview(ui, &self.state);
            }
            {
                let mut st = self.pill_shared.borrow_mut();
                st.cpu_pct = cpu;
                st.mem_pct = mem_pct;
                st.mem_used_bytes = snap.summary.memory_used_bytes;
                st.apply_network_sample(&snap.summary);
                st.cpu_spark = cpu_spark;
                st.gpu_pct = if snap.summary.telemetry_pending || snap.summary.gpu_name.is_empty() {
                    None
                } else {
                    Some(snap.summary.gpu_utilization_percent)
                };
                st.npu_pct = snap.summary.npus.first().map(|n| n.utilization_percent);
                st.temp_celsius = snap.summary.gpus.first().and_then(|g| g.temp_celsius);
                st.disk_pct =
                    if snap.summary.telemetry_pending || !snap.summary.disk_active_available {
                        None
                    } else {
                        Some(snap.summary.disk_active_percent)
                    };
                if let Some(ui) = &self.ui {
                    st.theme = ui.theme;
                }
            }
            let (pill_enabled, taskbar_enabled, taskbar_side, pill_hwnd, taskbar_hwnd) = {
                let st = self.pill_shared.borrow();
                (
                    st.settings.floating_pill_enabled,
                    st.settings.taskbar_display_enabled,
                    st.settings.taskbar_display_side,
                    st.pill_hwnd,
                    st.taskbar_hwnd,
                )
            };
            if let Some(ui) = &mut self.ui {
                ui.floating_pill_enabled = pill_enabled;
                ui.taskbar_display_enabled = taskbar_enabled;
                ui.taskbar_display_side = match taskbar_side {
                    TaskbarDockSide::Left => 0,
                    TaskbarDockSide::Center => 1,
                    TaskbarDockSide::Right => 2,
                };
            }
            if (pill_enabled && pill_hwnd.is_some()) || (taskbar_enabled && taskbar_hwnd.is_some())
            {
                sync_pills_layout(&self.pill_shared);
            }
            if self.state.mode == ViewMode::Pro {
                self.refresh_selected_detail();
            }
        }
        if let Some(res) = self.wait_worker.as_ref().and_then(QueryWorker::take)
            && let Some(ui) = &mut self.ui
        {
            dirty = true;
            match res {
                Ok(report)
                    if self.state.selected_process.is_some_and(|(pid, created)| {
                        velt_core::ProcessKey::new(pid, created) == report.key
                    }) && self.state.contains_process_instance(report.key) =>
                {
                    ui.wait_chain_modal = Some(report)
                }
                Ok(_) => ui.show_toast(velt_core::i18n::strings().app.wait_chain_target_changed),
                Err(e) => ui.show_toast(actions::fmt_err(
                    velt_core::i18n::strings().errors.wait_chain_failed,
                    &e,
                )),
            }
        }
        let (fs_throttle, fs_silence, base_interval_ms, fs_active) = {
            let st = self.pill_shared.borrow();
            let peer = st.pill_hwnd.unwrap_or(hwnd);
            let fs = (st.settings.fullscreen_throttle_sampling
                || st.settings.fullscreen_silence_alerts)
                && is_foreground_fullscreen(hwnd, peer);
            (
                st.settings.fullscreen_throttle_sampling,
                st.settings.fullscreen_silence_alerts,
                st.settings.sample_interval_ms,
                fs,
            )
        };
        if fs_throttle && fs_active && !self.fullscreen_throttled {
            self.fullscreen_throttled = true;
            self.restart_collector(base_interval_ms.max(2000));
        } else if self.fullscreen_throttled && (!fs_throttle || !fs_active) {
            self.fullscreen_throttled = false;
            self.restart_collector(base_interval_ms);
        }
        if let Some(ui) = &mut self.ui {
            ui.sync_anomaly_notifications(&self.state.leak_detector);
        }
        while let Some(event) = self.state.leak_detector.pop_event() {
            if let Some(ui) = &mut self.ui {
                if event.transition == velt_state::AnomalyTransition::Activated
                    && !(fs_silence && fs_active)
                    && self
                        .state
                        .leak_detector
                        .alerts_for(event.anomaly.key)
                        .any(|a| {
                            a.kind == event.anomaly.kind
                                && a.since_ms == event.anomaly.since_ms
                                && !a.muted
                        })
                {
                    ui.queue_anomaly_alert(event);
                } else if !self
                    .state
                    .leak_detector
                    .alerts_for(event.anomaly.key)
                    .any(|a| !a.muted)
                {
                    ui.dismiss_anomaly_notifications(event.anomaly.key);
                }
            }
            dirty = true;
        }
        // SAFETY: visibility queries only inspect the live main window.
        if dirty && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() } {
            self.ensure_animating(hwnd);
            invalidate(hwnd);
        }
    }

    fn on_hidden_to_tray(&mut self) {
        self.animating = false;
        self.caret_timer_on = false;
        if let Some(hwnd) = self.hwnd {
            set_animation_timer(hwnd, false);
            set_caret_timer(hwnd, false);
        }
        if let Some(tx) = &self.maintenance {
            tx.send(Maintenance::History(None));
        }
        if self.pill_shared.borrow().settings.trim_on_tray_hide {
            if let Some(ui) = &mut self.ui {
                ui.trim_for_tray_hide();
            }
            std::thread::spawn(Box::new(|| {
                let _ = trim_current_working_set();
            }) as Box<dyn FnOnce() + Send>);
        } else if let Some(ui) = &mut self.ui {
            ui.clear_history();
        }
    }

    fn on_shown_from_tray(&mut self, hwnd: HWND) {
        self.sync_history_subscription();
        if let Some(pending_tag) = self.pending_update_popup_tag.clone()
            && let Some(ui) = &mut self.ui
            && matches!(
                &ui.update_status,
                UpdateStatus::Available {
                    latest_tag,
                    skipped: false,
                    ..
                } if latest_tag == &pending_tag
            )
        {
            ui.update_popup_visible = true;
            self.shown_update_popup_tag = Some(pending_tag);
            self.pending_update_popup_tag = None;
            if !hwnd.0.is_null() {
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            }
        }
    }

    fn on_update_check_requested(&mut self, hwnd: HWND) {
        if self.pill_shared.borrow().settings.effective_update_policy() != UpdatePolicy::Manual {
            self.spawn_update_check(hwnd.0 as isize, 0, UpdateCheckReason::Startup);
        }
    }

    fn on_window_destroying(&mut self) {
        if let Some(collector) = &self.collector {
            collector.request_stop();
        }
    }

    fn on_close_requested(&mut self, hwnd: HWND) -> bool {
        let behavior = self.pill_shared.borrow().settings.close_behavior;
        match behavior {
            CloseBehavior::Exit => true,
            CloseBehavior::MinimizeToTray => {
                hide_to_tray(hwnd);
                false
            }
            CloseBehavior::Ask => {
                if let Some(ui) = &mut self.ui {
                    restore_and_focus_window(hwnd);
                    ui.open_close_modal();
                    self.ensure_animating(hwnd);
                    invalidate(hwnd);
                    false
                } else {
                    true
                }
            }
        }
    }

    fn is_drag_region(&self, x: f32, y: f32) -> bool {
        self.ui.as_ref().is_some_and(|u| u.is_drag_region(x, y))
    }

    fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        if self.window_spy_active {
            return CursorKind::Cross;
        }
        let Some(ui) = &self.ui else {
            return CursorKind::Arrow;
        };
        if ui.is_metric_order_drag_active() {
            CursorKind::SizeNS
        } else if ui.is_resize_hover(x, y) {
            CursorKind::SizeWE
        } else if ui.is_text_input_at(x, y) {
            CursorKind::IBeam
        } else if ui.is_metric_order_row_hover(x, y) || ui.hit_test(x, y) != UiAction::None {
            CursorKind::Hand
        } else {
            CursorKind::Arrow
        }
    }

    fn on_icon_ready(&mut self, hwnd: HWND) {
        let ready: Vec<(String, Option<IconPixels>)> = self
            .icon_ready
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default();
        if ready.is_empty() {
            return;
        }
        if let Some(ui) = &mut self.ui {
            for (path, pixels) in ready {
                self.icon_queued.remove(&path.to_ascii_lowercase());
                ui.accept_icon(&path, pixels);
            }
        }
        invalidate(hwnd);
    }

    fn ime_position(&self) -> Option<(f32, f32)> {
        self.ui.as_ref().and_then(|u| u.ime_position())
    }

    fn tray_menu_state(&self) -> TrayMenuState {
        let st = self.pill_shared.borrow();
        TrayMenuState {
            pill_enabled: st.settings.floating_pill_enabled,
            always_on_top: st.settings.always_on_top,
            is_elevated: self.ui.as_ref().is_some_and(|u| u.is_elevated),
        }
    }

    #[inline(never)]
    fn on_tray_right_click(&mut self, hwnd: HWND) {
        let (theme, cpu, mem, pill_enabled, taskbar_enabled, always_on_top) = {
            let st = self.pill_shared.borrow();
            (
                st.theme,
                st.cpu_pct,
                st.mem_pct,
                st.settings.floating_pill_enabled,
                st.settings.taskbar_display_enabled,
                st.settings.always_on_top,
            )
        };
        let top_procs: Vec<(u32, String, f32)> = self
            .state
            .latest
            .as_ref()
            .map(|snap| {
                let mut list: Vec<(u32, String, f32)> = snap
                    .processes
                    .iter()
                    .filter(|p| p.pid != 0)
                    .map(|p| {
                        let raw = p.name.as_str();
                        let name = if raw.chars().count() > 14 {
                            let short: String = raw.chars().take(13).collect();
                            format!("{short}…")
                        } else {
                            raw.to_owned()
                        };
                        (p.pid, name, p.cpu_percent)
                    })
                    .collect();
                list.sort_unstable_by(|a, b| b.2.total_cmp(&a.2));
                list.truncate(3);
                list
            })
            .unwrap_or_default();

        let mut entries = vec![PopupMenuEntry::Header(format!(
            "Velt · CPU {cpu} · MEM {mem:.0}%",
            cpu = cpu_label(cpu),
            mem = Fixed::new(mem)
        ))];
        for (idx, (_, name, proc_cpu)) in top_procs.iter().enumerate() {
            entries.push(PopupMenuEntry::Action {
                id: 101 + idx,
                label: format!("{name}  {proc_cpu:.1}%", proc_cpu = Fixed::new(*proc_cpu)),
                checked: false,
                danger: false,
            });
        }
        if !top_procs.is_empty() {
            entries.push(PopupMenuEntry::Separator);
        }
        let t = &velt_core::i18n::strings().tray;
        entries.extend([
            PopupMenuEntry::Action {
                id: 1,
                label: t.open_hide_velt.to_owned(),
                checked: false,
                danger: false,
            },
            PopupMenuEntry::Action {
                id: 2,
                label: t.desktop_pill.to_owned(),
                checked: pill_enabled,
                danger: false,
            },
            PopupMenuEntry::Action {
                id: 9,
                label: t.taskbar_display.to_owned(),
                checked: taskbar_enabled,
                danger: false,
            },
            PopupMenuEntry::Separator,
            PopupMenuEntry::Action {
                id: 3,
                label: t.clean_memory_gentle.to_owned(),
                checked: false,
                danger: false,
            },
            PopupMenuEntry::Action {
                id: 4,
                label: t.clean_memory_deep.to_owned(),
                checked: false,
                danger: false,
            },
            PopupMenuEntry::Action {
                id: 5,
                label: t.flush_dns.to_owned(),
                checked: false,
                danger: false,
            },
            PopupMenuEntry::Separator,
            PopupMenuEntry::Action {
                id: 6,
                label: t.toggle_theme.to_owned(),
                checked: false,
                danger: false,
            },
            PopupMenuEntry::Action {
                id: 7,
                label: t.always_on_top.to_owned(),
                checked: always_on_top,
                danger: false,
            },
            PopupMenuEntry::Separator,
            PopupMenuEntry::Action {
                id: 8,
                label: t.exit_velt.to_owned(),
                checked: false,
                danger: true,
            },
        ]);
        let Ok(view) = PopupMenuView::new(self.dpi, theme, entries, RenderPreference::Auto) else {
            return;
        };
        let lh = view.layout.height;
        let handler = AppPopupMenuHandler { view };
        let Some(cmd) = velt_win32::show_tray_popup_menu(hwnd, POPUP_MENU_WIDTH, lh, handler)
        else {
            return;
        };
        match cmd {
            101..=103 => {
                if let Some((pid, _, _)) = top_procs.get(cmd - 101) {
                    let pid = *pid;
                    restore_and_focus_window(hwnd);
                    if !self.state.reveal_process(pid) {
                        if let Some(ui) = &mut self.ui {
                            ui.show_toast(
                                velt_core::i18n::strings()
                                    .app
                                    .target_process_exited_or_hidden,
                            );
                        }
                        invalidate(hwnd);
                        return;
                    }
                    if let Some(ui) = &mut self.ui {
                        ui.set_active_tab(ActiveTab::Processes);
                        ui.scroll_to_pid(&self.state, pid);
                    }
                    self.refresh_selected_detail();
                    invalidate(hwnd);
                }
            }
            1 => toggle_main_window_visibility(hwnd),
            2 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::ToggleFloatingPill),
            9 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::ToggleTaskbarDisplay),
            3 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::CleanMemoryGentle),
            4 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::CleanMemoryDeep),
            5 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::FlushDns),
            6 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::ToggleTheme),
            7 => self.on_tray_menu_cmd(hwnd, TrayMenuCmd::ToggleAlwaysOnTop),
            8 => force_close_window(hwnd),
            _ => {}
        }
    }

    fn on_tray_menu_cmd(&mut self, hwnd: HWND, cmd: TrayMenuCmd) {
        match cmd {
            TrayMenuCmd::ToggleFloatingPill => {
                let next = !self.pill_shared.borrow().settings.floating_pill_enabled;
                self.set_floating_pill_enabled(next);
            }
            TrayMenuCmd::ToggleTaskbarDisplay => {
                let next = !self.pill_shared.borrow().settings.taskbar_display_enabled;
                self.set_taskbar_display_enabled(next);
            }
            TrayMenuCmd::CleanMemoryGentle => {
                self.run_memory_clean_with_trigger(MemoryCleanMode::Gentle, CleanTrigger::Tray);
            }
            TrayMenuCmd::CleanMemoryDeep => {
                self.run_memory_clean_with_trigger(MemoryCleanMode::Deep, CleanTrigger::Tray);
            }
            TrayMenuCmd::FlushDns => self.run_flush_dns(),
            TrayMenuCmd::ToggleTheme => {
                {
                    let mut st = self.pill_shared.borrow_mut();
                    let next_dark = st.theme.mode != ThemeMode::Dark;
                    st.settings.theme_follow_system = false;
                    st.settings.theme_dark = next_dark;
                    st.save_settings();
                }
                self.sync_theme(hwnd);
            }
            TrayMenuCmd::ToggleAlwaysOnTop => {
                let next = {
                    let mut st = self.pill_shared.borrow_mut();
                    st.settings.always_on_top = !st.settings.always_on_top;
                    st.save_settings();
                    st.settings.always_on_top
                };
                set_window_topmost(hwnd, next);
                if let Some(ui) = &mut self.ui {
                    ui.always_on_top = next;
                }
                invalidate(hwnd);
            }
            TrayMenuCmd::RestartElevated => {
                if !self.request_elevated_takeover(Some(hwnd))
                    && let Some(ui) = &mut self.ui
                {
                    ui.show_toast(velt_core::i18n::strings().app.uac_cancelled_or_failed);
                    invalidate(hwnd);
                }
            }
            TrayMenuCmd::ToggleMainWindow | TrayMenuCmd::Exit => {}
        }
    }
}

fn resolve_process_path(pid: u32, cached_path: String) -> String {
    if cached_path.is_empty() {
        inspect_process(pid)
            .map(|detail| detail.exe_path)
            .unwrap_or_default()
    } else {
        cached_path
    }
}

pub(crate) const IFEO_HELPER_EXIT_OK: u32 = 0;
pub(crate) const IFEO_HELPER_EXIT_ERROR: u32 = 1;
pub(crate) const IFEO_HELPER_EXIT_FOREIGN: u32 = 3;
pub(crate) const IFEO_HELPER_EXIT_ACCESS_DENIED: u32 = 4;
pub(crate) const IFEO_HELPER_EXIT_VERIFY_FAILED: u32 = 5;

#[derive(Debug, Default, PartialEq, Eq)]
struct LaunchArgs {
    recover_taskmgr: bool,
    ifeo_taskmgr: bool,
    set_ifeo: Option<bool>,
    no_elevate: bool,
    from_installer: bool,
    start_minimized: bool,
    takeover_pid: Option<u32>,
    bounds: Option<WindowBounds>,
    tab: Option<u8>,
}

fn parse_bounds(spec: &str) -> Option<WindowBounds> {
    let mut parts = spec.split(',');
    let x = parts.next()?.trim().parse::<i32>().ok()?;
    let y = parts.next()?.trim().parse::<i32>().ok()?;
    let w = parts.next()?.trim().parse::<i32>().ok()?;
    let h = parts.next()?.trim().parse::<i32>().ok()?;
    let maximized = match parts.next()?.trim() {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let dpi = match parts.next() {
        Some(value) => value
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|value| (48..=960).contains(value))?,
        None => 0,
    };
    if parts.next().is_some() || w <= 0 || h <= 0 || w > 131072 || h > 131072 {
        return None;
    }
    Some(WindowBounds {
        dpi,
        x,
        y,
        w,
        h,
        maximized,
    })
}

fn parse_launch_args<I: IntoIterator<Item = String>>(args: I) -> Result<LaunchArgs, &'static str> {
    let s = velt_core::i18n::strings();
    let mut out = LaunchArgs::default();
    let mut seen = HashSet::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let flag = arg.to_ascii_lowercase();
        if !seen.insert(flag.clone()) {
            return Err(s.app.cli_duplicate_arg);
        }
        let mut value = || {
            iter.next()
                .filter(|v| !v.trim().is_empty() && !v.starts_with("--"))
                .ok_or(s.app.cli_missing_value)
        };
        match flag.as_str() {
            "--recover-taskmgr" => out.recover_taskmgr = true,
            "--set-ifeo" => {
                let raw = value()?;
                out.set_ifeo = Some(match raw.trim().to_ascii_lowercase().as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err(s.app.cli_taskmgr_invalid_arg),
                });
            }
            "--ifeo-taskmgr" => {
                if seen.len() != 1 {
                    return Err(s.app.cli_taskmgr_mix_error);
                }
                out.ifeo_taskmgr = true;
                // IFEO appends the native program and its own arguments. None of
                // those arguments may be interpreted as further Velt options.
                if let Some(native) = iter.next()
                    && !native
                        .rsplit(['\\', '/'])
                        .next()
                        .is_some_and(|name| name.eq_ignore_ascii_case("taskmgr.exe"))
                {
                    return Err(s.app.cli_taskmgr_invalid_arg);
                }
                break;
            }
            "--no-elevate" => out.no_elevate = true,
            "--from-installer" => out.from_installer = true,
            "--minimized" => out.start_minimized = true,
            "--takeover-pid" => {
                out.takeover_pid = Some(
                    value()?
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|pid| *pid > 0 && *pid != std::process::id())
                        .ok_or(s.app.cli_invalid_takeover_pid)?,
                )
            }
            "--bounds" => {
                out.bounds = Some(parse_bounds(&value()?).ok_or(s.app.cli_invalid_bounds)?)
            }
            "--tab" => {
                out.tab = Some(
                    value()?
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|idx| ActiveTab::from_nav_index(*idx).nav_index() == *idx as usize)
                        .ok_or(s.app.cli_invalid_tab)?,
                )
            }
            _ => return Err(s.app.cli_unsupported_option),
        }
    }
    if out.recover_taskmgr && seen.len() != 1 {
        return Err(s.app.cli_recover_must_be_alone);
    }
    if out.set_ifeo.is_some() && seen.len() != 1 {
        return Err(s.app.cli_taskmgr_mix_error);
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
enum LaunchUnavailable {
    LockFailed(String),
    AlreadyRunning,
    TakeoverFailed,
}

/// No persistent work, update requests or elevation before successful handoff.
/// Retain the guard until the initial process either continues or hands off.
fn with_start_guard<G, T>(
    launch: &LaunchArgs,
    acquire: impl FnOnce() -> Result<Option<G>, String>,
    takeover: impl FnOnce(u32) -> Option<G>,
    initialize: impl FnOnce(G) -> T,
) -> Result<T, LaunchUnavailable> {
    let guard = match launch.takeover_pid {
        Some(pid) => takeover(pid).ok_or(LaunchUnavailable::TakeoverFailed)?,
        None => acquire()
            .map_err(LaunchUnavailable::LockFailed)?
            .ok_or(LaunchUnavailable::AlreadyRunning)?,
    };
    Ok(initialize(guard))
}

/// Only an unadorned, interactive cold start is eligible. Called *inside*
/// with_start_guard: an existing instance never prompts, and the parent owns
/// the guard throughout the single UAC request. The child waits for this PID
/// using the same takeover path as a manual elevated restart.
fn handoff_default_permission(
    launch: &LaunchArgs,
    elevated: impl FnOnce() -> bool,
    opted_in: impl FnOnce() -> bool,
    login_entry_is_marked_or_absent: impl FnOnce() -> bool,
    request: impl FnOnce(&str) -> bool,
) -> bool {
    if launch != &LaunchArgs::default()
        || elevated()
        || !opted_in()
        || !login_entry_is_marked_or_absent()
    {
        return false;
    }
    // A cancelled or failed ShellExecute returns false. Continue in the same
    // process without retrying, closing a window, or changing the preference.
    let args = format!("--no-elevate --takeover-pid {}", std::process::id());
    request(&args)
}

fn startup_error_message(
    error: &str,
    owns_binding: bool,
    remove: impl FnOnce() -> Result<IfeoRemoveOutcome, String>,
    launch: impl FnOnce() -> bool,
) -> String {
    let s = velt_core::i18n::strings();
    let mut message = format!("{}{error}", s.app.startup_failed_prefix);
    if !owns_binding {
        return message;
    }
    match remove() {
        Ok(IfeoRemoveOutcome::Removed | IfeoRemoveOutcome::Missing) => {
            message.push_str(s.app.startup_taskmgr_not_owned);
            if !launch() {
                message.push_str(s.app.startup_taskmgr_open_failed);
            }
        }
        Ok(IfeoRemoveOutcome::Foreign) => message.push_str(s.app.startup_taskmgr_foreign),
        Err(reason) => message.push_str(&format!(
            "{}{reason}{}",
            s.app.startup_taskmgr_recover_failed_prefix,
            s.app.startup_taskmgr_recover_failed_suffix
        )),
    }
    message
}

fn report_startup_error(error: impl std::fmt::Display) {
    let message = startup_error_message(
        &error.to_string(),
        is_taskmgr_replaced(),
        || remove_taskmgr_replacement().map_err(|e| e.to_string()),
        launch_native_taskmgr,
    );
    show_message_box(
        velt_core::i18n::strings().app.startup_failed_title,
        &message,
        true,
    );
}

fn format_takeover_args(
    old_pid: u32,
    bounds: Option<WindowBounds>,
    tab: u8,
    minimized: bool,
) -> String {
    let mut args = actions::fmt_u64("--takeover-pid ", old_pid as u64, "");
    if let Some(b) = bounds {
        let max_flag = u8::from(b.maximized);
        args.push_str(&format!(
            " --bounds {},{},{},{},{}",
            b.x, b.y, b.w, b.h, max_flag
        ));
        if b.dpi > 0 {
            args.push_str(&format!(",{}", b.dpi));
        }
    }
    args.push_str(&actions::fmt_u64(
        " --tab ",
        ActiveTab::from_nav_index(tab).nav_index() as u64,
        "",
    ));
    if minimized {
        args.push_str(" --minimized");
    }
    args
}

fn run_set_ifeo_helper(enable: bool) -> u32 {
    if enable {
        match set_taskmgr_replacement(true) {
            Ok(()) if is_taskmgr_replaced() => IFEO_HELPER_EXIT_OK,
            Ok(()) => IFEO_HELPER_EXIT_VERIFY_FAILED,
            Err(CoreError::AccessDenied) => IFEO_HELPER_EXIT_ACCESS_DENIED,
            Err(CoreError::Win32(code))
                if code == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.0 =>
            {
                IFEO_HELPER_EXIT_FOREIGN
            }
            Err(CoreError::Win32(code)) if code == IFEO_VERIFY_FAILED_WIN32 => {
                IFEO_HELPER_EXIT_VERIFY_FAILED
            }
            Err(_) => IFEO_HELPER_EXIT_ERROR,
        }
    } else {
        match remove_taskmgr_replacement() {
            Ok(IfeoRemoveOutcome::Foreign) => IFEO_HELPER_EXIT_FOREIGN,
            Ok(IfeoRemoveOutcome::Removed | IfeoRemoveOutcome::Missing)
                if !is_taskmgr_replaced() =>
            {
                IFEO_HELPER_EXIT_OK
            }
            Ok(IfeoRemoveOutcome::Removed | IfeoRemoveOutcome::Missing) => {
                IFEO_HELPER_EXIT_VERIFY_FAILED
            }
            Err(CoreError::AccessDenied) => IFEO_HELPER_EXIT_ACCESS_DENIED,
            Err(CoreError::Win32(code)) if code == IFEO_VERIFY_FAILED_WIN32 => {
                IFEO_HELPER_EXIT_VERIFY_FAILED
            }
            Err(_) => IFEO_HELPER_EXIT_ERROR,
        }
    }
}

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let initial_settings = velt_core::load_settings();
    velt_core::i18n::apply_language_setting(initial_settings.language);
    let s = velt_core::i18n::strings();
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h" | "/?")) {
        show_message_box(s.app.cli_help_title, s.app.cli_help_body, false);
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|arg| arg == "--apply-update") {
        let parsed_pid = args
            .get(2)
            .and_then(|raw| raw.to_str())
            .and_then(|raw| raw.parse::<u32>().ok())
            .filter(|pid| *pid > 0);
        let (Some(target), Some(pid)) = (args.get(1).filter(|p| !p.is_empty()), parsed_pid) else {
            show_message_box("Velt", s.app.updater_helper_args_invalid, true);
            return ExitCode::from(2);
        };
        if args.len() != 3 {
            show_message_box("Velt", s.app.updater_helper_args_invalid, true);
            return ExitCode::from(2);
        }
        if let Err(err) = velt_core::run_update_helper(std::path::Path::new(target), pid) {
            show_message_box("Velt", &err.to_string(), true);
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    let Some(args) = args
        .into_iter()
        .map(|s| s.into_string().ok())
        .collect::<Option<Vec<_>>>()
    else {
        show_message_box("Velt", s.app.cli_invalid_chars, true);
        return ExitCode::from(2);
    };
    let launch = match parse_launch_args(args) {
        Ok(args) => args,
        Err(message) => {
            show_message_box(s.app.cli_arg_error_title, message, true);
            return ExitCode::from(2);
        }
    };
    init_dpi_awareness();
    if launch.recover_taskmgr {
        match remove_taskmgr_replacement() {
            Ok(IfeoRemoveOutcome::Removed) => {
                show_message_box(s.app.recover_title, s.app.recover_restored, false);
            }
            Ok(IfeoRemoveOutcome::Missing) => {
                show_message_box(s.app.recover_title, s.app.recover_not_needed, false);
                return ExitCode::from(3);
            }
            Ok(IfeoRemoveOutcome::Foreign) => {
                show_message_box(s.app.recover_title, s.app.recover_foreign, true);
                return ExitCode::FAILURE;
            }
            Err(e) => {
                show_message_box(
                    s.app.recover_failed_title,
                    &format!("{}{e}", s.app.recover_failed_prefix),
                    true,
                );
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    if let Some(enable) = launch.set_ifeo {
        let code = run_set_ifeo_helper(enable);
        return ExitCode::from(code as u8);
    }

    let start_minimized = launch.start_minimized && !launch.ifeo_taskmgr;
    let (instance_guard, start_minimized) = match with_start_guard(
        &launch,
        acquire_single_instance_checked,
        close_and_wait_takeover,
        |guard| {
            if handoff_default_permission(
                &launch,
                is_elevated,
                || initial_settings.default_run_as_admin,
                || matches!(velt_core::has_unmarked_login_command(), Ok(false)),
                relaunch_elevated_with_args,
            ) {
                return None;
            }
            let from_elevated_autostart = !start_minimized
                && !launch.ifeo_taskmgr
                && launch.no_elevate
                && launch.takeover_pid.is_none()
                && is_elevated()
                && std::env::current_exe().is_ok_and(|exe| {
                    velt_core::autostart_task::query(&exe)
                        == Ok(velt_core::autostart_task::TaskStatus::Enabled)
                });
            sync_taskmgr_replacement_if_needed();
            sync_run_at_startup_if_needed();
            Some((guard, start_minimized || from_elevated_autostart))
        },
    ) {
        Ok(Some(start)) => start,
        Ok(None) => return ExitCode::SUCCESS,
        Err(LaunchUnavailable::AlreadyRunning) => {
            if !start_minimized && !activate_existing_instance() {
                show_message_box("Velt", s.app.single_instance_not_activated, true);
                return ExitCode::FAILURE;
            }
            return ExitCode::SUCCESS;
        }
        Err(LaunchUnavailable::LockFailed(error)) => {
            show_message_box(
                "Velt",
                &format!(
                    "{}{error}{}",
                    s.app.single_instance_lock_failed_prefix,
                    s.app.single_instance_lock_failed_suffix
                ),
                true,
            );
            return ExitCode::FAILURE;
        }
        Err(LaunchUnavailable::TakeoverFailed) => {
            show_message_box("Velt", s.app.takeover_incomplete, true);
            return ExitCode::FAILURE;
        }
    };

    let mut config = WindowConfig {
        start_minimized,
        ..WindowConfig::default()
    };
    if let Some(b) = launch.bounds {
        config.x = Some(b.x);
        config.y = Some(b.y);
        config.source_dpi = Some(b.dpi);
        config.width = b.w;
        config.height = b.h;
        config.maximized = b.maximized;
    }

    let mut app = VeltApp::new(None, launch.tab, Some(instance_guard));
    app.start_minimized = start_minimized;
    if let Err(error) = run_window(config, app) {
        report_startup_error(error);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    // A hidden, test-owned HWND exercises production painting, hit-testing
    // and WindowHandler callbacks. No startup path, worker, single-instance
    // guard, preferences, system clipboard or external tasks are involved.
    struct InputWindow(HWND);

    impl Drop for InputWindow {
        fn drop(&mut self) {
            set_caret_timer(self.0, false);
            set_animation_timer(self.0, false);
            // SAFETY: Only the window created and owned by this test is closed.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
            }
        }
    }

    fn input_window() -> windows::core::Result<(VeltApp, InputWindow)> {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
        velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
        let mut app = VeltApp::new_with_environment(None, None, None, None, false);
        app.input_probe = Some(InputProbe::default());
        let mut ui = VeltUi::new(96)?;
        ui.resize(1000, 720, 96);
        app.ui = Some(ui);
        app.state
            .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
                timestamp_ms: 1000,
                summary: Default::default(),
                processes: vec![
                    make_proc(1001, "alpha.exe", velt_core::ProcessCategory::App),
                    make_proc(1002, "beta.exe", velt_core::ProcessCategory::App),
                ],
                ports: [1001, 1002]
                    .map(|pid| velt_core::ListeningPort {
                        protocol: velt_core::PortProtocol::Tcp,
                        local_addr: "127.0.0.1".to_owned(),
                        local_port: 8080,
                        pid,
                        process_name: format!("sample-{pid}"),
                        state: "LISTENING",
                    })
                    .into(),
            }));
        // SAFETY: STATIC is a system class. WS_POPUP without WS_VISIBLE;
        // no message loop, global registration or foreground activation.
        let window = InputWindow(unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("Velt isolated input checks"),
                WS_POPUP,
                0,
                0,
                1000,
                720,
                None,
                None,
                None,
                None,
            )?
        });
        Ok((app, window))
    }

    fn key(app: &mut VeltApp, hwnd: HWND, vk: u16, ctrl: bool) {
        let modifiers = if ctrl {
            velt_core::HotkeyConfig::CTRL
        } else {
            0
        };
        if !app.on_shortcut_key(hwnd, vk, modifiers) {
            app.on_key_down(hwnd, vk, ctrl);
        }
        app.on_key_up(hwnd, vk, false);
    }

    fn make_proc(
        pid: u32,
        name: &str,
        category: velt_core::ProcessCategory,
    ) -> velt_core::ProcessSample {
        use velt_core::{ProcessGroup, ProcessSample};
        ProcessSample {
            pid,
            ppid: 4,
            name: name.to_owned(),
            group: ProcessGroup::Background,
            cpu_percent: 1.0,
            private_working_set: 1024,
            working_set_size: 0,
            disk_bytes_per_sec: 0,
            net_bps: 0,
            threads: 1,
            handles: 10,
            priority_base: 8,
            is_suspended: false,
            session_id: 1,
            commit_bytes: 1024,
            kernel_percent: 0.5,
            user_percent: 0.5,
            read_total_bytes: 0,
            write_total_bytes: 0,
            create_time: 100,
            exe_path: Arc::<str>::from(""),
            file_description: Arc::<str>::from(""),
            window_title: String::new(),
            subprocess_role: None,
            semantic_tag: velt_core::SemanticTag::None,
            user: Arc::<str>::from("user"),
            arch: "x64".to_owned(),
            integrity: "Medium".to_owned(),
            is_efficiency_mode: false,
            is_hung: false,
            has_visible_window: false,
            category,
            gpu_percent: 0.0,
            context_switches: 0,
            hard_faults: 0,
            paged_pool_bytes: 0,
            non_paged_pool_bytes: 0,
            gpu_dedicated_bytes: 0,
            gpu_shared_bytes: 0,
            command_line: Arc::from(""),
            file_version: Arc::from(""),
            webview_host_name: Arc::from(""),
            webview_host_exe_path: Arc::from(""),
        }
    }

    #[test]
    fn isolated_input_settings_permission_requires_deliberate_activation()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        // Stand in for the initial tab switch so the fixture never queries
        // autostart. InputProbe stops commands before any real execution.
        let ui = app.ui.as_mut().unwrap();
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_render_preference(RenderPreference::Software);
        ui.paint(hwnd, &app.state);
        let point = |ui: &VeltUi, target: UiAction| {
            (0..720)
                .step_by(3)
                .find_map(|y| {
                    (0..1000).step_by(3).find_map(|x| {
                        let pos = (x as f32, y as f32);
                        (ui.hit_test(pos.0, pos.1) == target).then_some(pos)
                    })
                })
                .expect("missing visible settings control")
        };
        let (x, y) = point(ui, UiAction::JumpSettingsSection(5));
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        let ui = app.ui.as_mut().unwrap();
        assert_eq!(ui.settings_category, 5);
        ui.paint(hwnd, &app.state);
        let (x, y) = point(ui, UiAction::RequestElevation);
        key(&mut app, hwnd, 13, false);
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, 0.0, 0.0);
        app.on_mouse_down(hwnd, x, y);
        app.on_capture_lost(hwnd);
        app.on_mouse_up(hwnd, x, y);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        app.on_mouse_down(hwnd, x, y);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        app.on_mouse_up(hwnd, x, y);
        assert_eq!(app.input_probe.as_ref().unwrap().commands, ["elevate"]);
        key(&mut app, hwnd, 9, false);
        key(&mut app, hwnd, 27, false);
        key(&mut app, hwnd, 13, false);
        assert_eq!(app.input_probe.as_ref().unwrap().commands.len(), 1);
        for activate in [13, 32] {
            key(&mut app, hwnd, 9, false);
            key(&mut app, hwnd, activate, false);
            key(&mut app, hwnd, activate, false);
        }
        assert_eq!(app.input_probe.as_ref().unwrap().commands, ["elevate"; 3]);
        app.on_mouse_down(hwnd, x, y);
        app.ui.as_mut().unwrap().is_elevated = true;
        app.on_mouse_up(hwnd, x, y);
        app.execute_palette_command("elevate");
        let ui = app.ui.as_mut().unwrap();
        ui.paint(hwnd, &app.state);
        assert_ne!(ui.hit_test(x, y), UiAction::RequestElevation);
        assert_eq!(app.input_probe.as_ref().unwrap().commands.len(), 3);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    #[test]
    fn default_run_permission_input_persists_without_restarting()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.deferred_start = InitStage::Done;
        let dir = std::env::temp_dir().join(format!("velt-policy-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("settings.json");
        app.pill_shared.borrow_mut().data_dir = Some(dir.clone());
        let ui = app.ui.as_mut().unwrap();
        ui.set_render_preference(RenderPreference::Software);
        ui.set_active_tab(ActiveTab::Settings);
        ui.set_settings_category(5);
        ui.paint(hwnd, &app.state);
        let (x, y, _) = find_action(ui, 1000, 720, |a| {
            *a == UiAction::SetDefaultRunAsAdmin(true)
        })
        .unwrap();
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, 0.0, 0.0);
        assert!(!path.exists());
        app.on_mouse_down(hwnd, x, y);
        assert!(!path.exists());
        app.on_mouse_up(hwnd, x, y);
        assert!(velt_core::load_settings_from(&path).default_run_as_admin);
        assert!(!app.ui.as_ref().unwrap().is_elevated);
        let reloaded = VeltApp::new_with_environment(None, None, None, Some(&dir), false);
        assert!(reloaded.pill_shared.borrow().settings.default_run_as_admin);
        drop(reloaded);

        // Already elevated: no restart target. Tab enters the ordinary choice.
        let ui = app.ui.as_mut().unwrap();
        ui.is_elevated = true;
        ui.paint(hwnd, &app.state);
        key(&mut app, hwnd, 9, false);
        key(&mut app, hwnd, 13, false);
        assert!(!velt_core::load_settings_from(&path).default_run_as_admin);
        assert!(app.ui.as_ref().unwrap().is_elevated);
        assert!(!app.pill_shared.borrow().settings.launch_at_startup);

        // A blocked file destination mimics denied writes without altering ACLs.
        std::fs::remove_file(&path)?;
        std::fs::create_dir(&path)?;
        actions::dispatch(&mut app, hwnd, &UiAction::SetDefaultRunAsAdmin(true));
        assert!(app.ui.as_ref().unwrap().default_permission_pending);
        assert!(app.pill_shared.borrow().settings_unwritten);
        assert!(path.is_dir());
        std::fs::remove_dir(&path)?;
        app.pill_shared.borrow_mut().retry_settings();
        assert!(velt_core::load_settings_from(&path).default_run_as_admin);

        // Unreadable initial data remains protected; export is still possible.
        std::fs::write(&path, "{ broken")?;
        app.pill_shared
            .borrow_mut()
            .apply_loaded_settings(velt_core::load_settings_checked_from(&path));
        actions::dispatch(&mut app, hwnd, &UiAction::SetDefaultRunAsAdmin(true));
        assert!(app.ui.as_ref().unwrap().default_permission_pending);
        assert!(app.pill_shared.borrow().settings_warning().is_some());
        assert_eq!(std::fs::read_to_string(&path)?, "{ broken");
        assert!(!velt_core::load_settings_from(&path).default_run_as_admin);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn isolated_input_exact_port_shows_candidates_or_opens_the_only_owner()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let mut snap = app.state.latest.as_ref().unwrap().as_ref().clone();
        snap.processes[0].name = "worker.exe".into();
        snap.processes[1].name = "worker.exe".into();
        snap.processes[0].private_working_set = 9999;
        snap.ports[0].local_port = 80;
        let mut another = snap.ports[1].clone();
        another.local_port = 443;
        snap.ports.push(another);
        app.state.apply_snapshot(Arc::new(snap.clone()));
        for (query, expected) in [
            (":808", None),
            (":8080", Some((1002, 100))),
            (":80", Some((1001, 100))),
        ] {
            app.state.mode = ViewMode::Normal;
            key(&mut app, window.0, b'F' as u16, true);
            app.state.search_query = query.into();
            key(&mut app, window.0, 0x0D, false);
            assert_eq!(app.state.selected_process, expected);
            assert_eq!(app.ui.as_ref().unwrap().drawer_open, expected.is_some());
        }
        snap.ports[0].local_port = 8080;
        app.state.apply_snapshot(Arc::new(snap));
        key(&mut app, window.0, b'F' as u16, true);
        app.state.search_query = ":8080".into();
        key(&mut app, window.0, 0x0D, false);
        assert_eq!(app.state.selected_process, None);
        assert!(!app.ui.as_ref().unwrap().drawer_open);
        assert_eq!(app.state.matching_process_instances().len(), 2);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    #[test]
    fn isolated_input_process_export_uses_instances_not_display_folds() -> windows::core::Result<()>
    {
        let (mut app, window) = input_window()?;
        let mut snap = app.state.latest.as_ref().unwrap().as_ref().clone();
        snap.processes[1].name = snap.processes[0].name.clone();
        app.state.apply_snapshot(Arc::new(snap.clone()));
        app.state.mode = ViewMode::Normal;
        let export = |app: &mut VeltApp| {
            actions::dispatch(app, window.0, &UiAction::ExportCsv(ActiveTab::Processes));
            app.input_probe.as_mut().unwrap().csv.take().unwrap()
        };
        let grouped = export(&mut app);
        assert_eq!(grouped.lines().count(), 3);
        app.state.toggle_group_expanded("alpha.exe");
        assert_eq!(export(&mut app), grouped);
        snap.processes.clear();
        app.state.apply_snapshot(Arc::new(snap));
        assert!(!app.state.exited_rows.is_empty());
        assert_eq!(export(&mut app).lines().count(), 1);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    #[test]
    fn isolated_input_exited_rows_cannot_target_reused_or_hidden_instances()
    -> windows::core::Result<()> {
        use velt_core::ProcessCategory::App;
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        let mut replacement = make_proc(1001, "replacement.exe", App);
        replacement.create_time = 200;
        app.state
            .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
                timestamp_ms: 1500,
                summary: Default::default(),
                processes: vec![replacement],
                ports: Vec::new(),
            }));
        assert_eq!(app.state.exited_rows.len(), 2);
        app.ui
            .as_mut()
            .unwrap()
            .set_active_tab(ActiveTab::Processes);
        for query in ["alpha", "beta", "unrelated"] {
            app.state.search_query = query.into();
            for (mode, tree, leaks) in [
                (ViewMode::Normal, false, false),
                (ViewMode::Pro, false, false),
                (ViewMode::Pro, true, false),
                (ViewMode::Normal, false, true),
            ] {
                app.state.mode = mode;
                app.state.tree_view = tree;
                app.state.leak_filter_only = leaks;
                let rows = app.state.visible_process_items();
                let expect_exit = !tree && !leaks && query != "unrelated";
                assert_eq!(rows.len(), usize::from(expect_exit));
                assert!(
                    rows.iter()
                        .all(|i| i.focus_key(mode).is_none() && i.row.name.starts_with(query))
                );
                let ui = app.ui.as_mut().unwrap();
                ui.paint(hwnd, &app.state);
                for y in 0..720 {
                    assert!(!matches!(
                        ui.hit_test(300.0, y as f32),
                        UiAction::SelectProcess(..)
                    ));
                }
                for vk in [0x26, 0x28] {
                    key(&mut app, hwnd, vk, false);
                    assert_eq!(app.state.selected_process, None);
                }
                for target in [(1001, 100), (1001, 200), (1002, 100)] {
                    app.state.selected_process = Some(target);
                    key(&mut app, hwnd, 0x2E, false);
                    assert_eq!(app.state.selected_process, None);
                    assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
                }
            }
        }
        app.state.search_query.clear();
        app.state.leak_filter_only = false;
        key(&mut app, hwnd, 0x28, false);
        assert_eq!(app.state.selected_process, Some((1001, 200)));
        Ok(())
    }

    #[test]
    fn isolated_input_expanded_group_has_one_focus_stop_per_instance() -> windows::core::Result<()>
    {
        use velt_core::ProcessCategory::App;
        let (mut app, window) = input_window()?;
        app.ui
            .as_mut()
            .unwrap()
            .set_active_tab(ActiveTab::Processes);
        app.state.mode = ViewMode::Normal;
        app.state.sort = velt_state::SortColumn::Memory;
        app.state.sort_asc = false;
        app.state.toggle_group_expanded("worker.exe");
        for (first, second) in [(1001, 1002), (1002, 1001)] {
            let mut larger = make_proc(first, "worker.exe", App);
            larger.private_working_set = 4096;
            let mut smaller = make_proc(second, "worker.exe", App);
            smaller.private_working_set = 2048;
            app.state
                .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
                    timestamp_ms: u64::from(first) + 1000,
                    summary: Default::default(),
                    processes: vec![larger, smaller, make_proc(1003, "other.exe", App)],
                    ports: Vec::new(),
                }));
            let keys: Vec<_> = app
                .state
                .visible_process_items()
                .iter()
                .filter_map(|i| i.focus_key(app.state.mode))
                .collect();
            assert_eq!(keys, [(first, 100), (second, 100), (1003, 100)]);
            app.state.selected_process = None;
            app.ui.as_mut().unwrap().paint(window.0, &app.state);
            for (vk, pid) in [
                (0x28, first),
                (0x28, second),
                (0x28, 1003),
                (0x26, second),
                (0x26, first),
            ] {
                key(&mut app, window.0, vk, false);
                assert_eq!(app.state.selected_process, Some((pid, 100)));
            }
            assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        }
        Ok(())
    }

    #[test]
    fn isolated_input_palette_never_runs_a_suggestion_or_picks_a_port_owner()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        key(&mut app, hwnd, b'K' as u16, true);
        for input in ["", "  ", "\u{3000}", "ki", "kill"] {
            app.ui.as_mut().unwrap().palette_input = input.into();
            key(&mut app, hwnd, 0x0D, false);
            assert!(app.ui.as_ref().unwrap().palette_open);
            assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        }
        let ui = app.ui.as_mut().unwrap();
        ui.palette_input.clear();
        ui.paint(hwnd, &app.state);
        let y = (0..720)
            .find(|y| ui.hit_test(500.0, *y as f32) == UiAction::ExecutePaletteIdx(0))
            .expect("first suggestion must be painted and hit-testable") as f32;
        app.on_mouse_down(hwnd, 500.0, y);
        app.on_mouse_up(hwnd, 500.0, y);
        assert_eq!(app.ui.as_ref().unwrap().palette_input, "kill :");
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        key(&mut app, hwnd, 0x0D, false);
        assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        for ch in "8080".chars() {
            app.on_char(hwnd, ch);
        }
        key(&mut app, hwnd, 0x0D, false);
        let probe = app.input_probe.as_ref().unwrap();
        assert_eq!(probe.commands, ["kill :8080"]);
        assert_eq!(probe.tasks, 0);
        let ui = app.ui.as_ref().unwrap();
        assert_eq!(ui.active_tab, ActiveTab::Hunter);
        assert_eq!(ui.hunter_port_input, ":8080");
        assert_eq!(app.state.latest.as_ref().unwrap().ports.len(), 2);
        Ok(())
    }

    #[test]
    fn isolated_input_overlay_navigation_and_message_copy_are_scoped() -> windows::core::Result<()>
    {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.ui.as_mut().unwrap().open_close_modal();
        key(&mut app, hwnd, 0x0D, false);
        assert!(!app.ui.as_ref().unwrap().close_modal_remember);
        key(&mut app, hwnd, 0x28, false);
        key(&mut app, hwnd, 0x20, false);
        assert!(app.ui.as_ref().unwrap().close_modal_remember);
        key(&mut app, hwnd, 0x1b, false);
        let msg = "测试：一段原本无法在单行内显示的操作说明。".repeat(12);
        app.ui.as_mut().unwrap().show_toast(msg.clone());
        key(&mut app, hwnd, 0x77, false);
        assert_eq!(
            app.ui.as_ref().unwrap().visible_message(),
            Some(msg.as_str())
        );
        app.ui.as_mut().unwrap().paint(hwnd, &app.state);
        key(&mut app, hwnd, 0x22, false);
        app.input_probe.as_mut().unwrap().clipboard_writable = true;
        key(&mut app, hwnd, b'C' as u16, true);
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some(msg.as_str())
        );
        key(&mut app, hwnd, 0x1B, false);
        assert!(app.ui.as_ref().unwrap().visible_message().is_none());
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    fn find_action(
        ui: &VeltUi,
        width: i32,
        height: i32,
        matches: impl Fn(&UiAction) -> bool,
    ) -> Option<(f32, f32, UiAction)> {
        for y in (0..height).step_by(6) {
            for x in (0..width).step_by(8) {
                let action = ui.hit_test(x as f32, y as f32);
                if matches(&action) {
                    return Some((x as f32, y as f32, action));
                }
            }
        }
        None
    }

    #[test]
    fn isolated_input_port_scope_requires_verified_release_and_fresh_confirmation()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
        let mut extra = snapshot.ports[0].clone();
        extra.local_port = 443;
        snapshot.ports.push(extra);
        app.state.apply_snapshot(Arc::new(snapshot.clone()));
        let ui = app.ui.as_mut().unwrap();
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = velt_ui::HunterMode::Port;
        ui.hunter_port_input = ":8080".into();
        ui.paint(hwnd, &app.state);
        let (x, y, _) = find_action(
            ui,
            1000,
            720,
            |a| matches!(a,UiAction::KillPortPid(k,100) if k.pid==1001),
        )
        .expect("visible verified port owner");
        for cancel in 0..3 {
            app.on_mouse_down(hwnd, x, y);
            assert!(!app.ui.as_ref().unwrap().any_overlay_open());
            match cancel {
                0 => app.on_mouse_up(hwnd, -1.0, -1.0),
                1 => {
                    app.on_capture_lost(hwnd);
                    app.on_mouse_up(hwnd, x, y);
                }
                _ => {
                    app.on_focus_changed(hwnd, false);
                    app.on_mouse_up(hwnd, x, y);
                }
            }
            assert!(!app.ui.as_ref().unwrap().any_overlay_open());
            assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        }
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        let ui = app.ui.as_mut().unwrap();
        assert!(ui.any_overlay_open());
        ui.paint(hwnd, &app.state);
        let (cx, cy, confirm) = find_action(ui, 1000, 720, |a| {
            matches!(a, UiAction::ConfirmEndProcess(_))
        })
        .unwrap();
        let UiAction::ConfirmEndProcess(ref scope) = confirm else {
            unreachable!()
        };
        assert_eq!(scope.root, (1001, 100));
        assert_eq!(scope.name, "alpha.exe");
        assert_eq!(scope.ports.len(), 2);
        assert_eq!(scope.members, [(1001, 100)]);
        key(&mut app, hwnd, 13, false);
        assert!(app.ui.as_ref().unwrap().any_overlay_open());
        app.on_mouse_down(hwnd, cx, cy);
        app.on_mouse_up(hwnd, 0., 0.);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        // A refreshed endpoint set invalidates even an otherwise exact click.
        snapshot.ports.pop();
        app.state.apply_snapshot(Arc::new(snapshot.clone()));
        app.on_mouse_down(hwnd, cx, cy);
        app.on_mouse_up(hwnd, cx, cy);
        assert!(!app.ui.as_ref().unwrap().any_overlay_open());
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        snapshot.processes[0].create_time = 0;
        app.state.apply_snapshot(Arc::new(snapshot));
        let ui = app.ui.as_mut().unwrap();
        ui.resize(720, 480, 96);
        ui.paint(hwnd, &app.state);
        assert!(
            find_action(
                ui,
                720,
                480,
                |a| matches!(a,UiAction::KillPortPid(k,_) if k.pid==1001)
            )
            .is_none()
        );
        assert!(
            find_action(
                ui,
                720,
                480,
                |a| matches!(a,UiAction::KillPortPid(k,_) if k.pid==1002)
            )
            .is_some()
        );
        Ok(())
    }

    #[test]
    fn isolated_input_port_owner_below_first_screen_is_revealed() -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
        snapshot.processes = (1001..1100)
            .map(|pid| make_proc(pid, "row.exe", velt_core::ProcessCategory::App))
            .collect();
        snapshot.ports[0].pid = 1099;
        app.state.apply_snapshot(Arc::new(snapshot));
        app.state.sort = velt_state::SortColumn::Pid;
        app.state.sort_asc = true;
        app.state.tree_view = false;
        let ui = app.ui.as_mut().unwrap();
        ui.set_active_tab(ActiveTab::Hunter);
        ui.hunter_mode = HunterMode::Port;
        ui.paint(window.0, &app.state);
        actions::dispatch(&mut app, window.0, &UiAction::LocatePortPid(1099, 100));
        let ui = app.ui.as_mut().unwrap();
        ui.paint(window.0, &app.state);
        assert!(ui.list_scroll.offset > 0.0);
        assert!(
            find_action(ui, 1000, 720, |a| matches!(
                a,
                UiAction::SelectProcess(1099, 100)
            ))
            .is_some()
        );
        Ok(())
    }

    #[test]
    fn isolated_input_tree_delete_and_port_location_revalidate_exact_instances()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
        snapshot.processes[1].ppid = 1001;
        app.state.apply_snapshot(Arc::new(snapshot.clone()));
        app.state.leak_filter_only = true;
        app.state.search_query = "unrelated".into();
        app.state.tree_view = true;
        app.state.toggle_tree_node(1001);
        app.ui.as_mut().unwrap().set_active_tab(ActiveTab::Hunter);
        actions::dispatch(&mut app, hwnd, &UiAction::LocatePortPid(1002, 101));
        assert_eq!(app.ui.as_ref().unwrap().active_tab, ActiveTab::Hunter);
        actions::dispatch(&mut app, hwnd, &UiAction::LocatePortPid(1002, 100));
        assert_eq!(app.ui.as_ref().unwrap().active_tab, ActiveTab::Processes);
        assert_eq!(app.state.selected_process, Some((1002, 100)));
        assert!(app.is_pid_visible(1002));
        key(&mut app, hwnd, 0x2E, false);
        assert!(app.ui.as_ref().unwrap().any_overlay_open());
        key(&mut app, hwnd, 13, false);
        key(&mut app, hwnd, 27, false);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        actions::dispatch(&mut app, hwnd, &UiAction::KillProcessTreePid(1001, 100));
        let ui = app.ui.as_mut().unwrap();
        ui.paint(hwnd, &app.state);
        let (_, _, confirm) = find_action(ui, 1000, 720, |a| {
            matches!(a, UiAction::ConfirmEndProcess(_))
        })
        .unwrap();
        let UiAction::ConfirmEndProcess(ref scope) = confirm else {
            unreachable!()
        };
        assert_eq!(scope.members, [(1001, 100), (1002, 100)]);
        assert!(scope.tree);
        snapshot.processes[1].create_time = 200;
        app.state.apply_snapshot(Arc::new(snapshot));
        actions::dispatch(&mut app, hwnd, &confirm);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        app.state.select_process_instance(1002, 200);
        key(&mut app, hwnd, 0x2E, false);
        let ui = app.ui.as_mut().unwrap();
        ui.paint(hwnd, &app.state);
        let (_, _, confirm) = find_action(ui, 1000, 720, |a| {
            matches!(a, UiAction::ConfirmEndProcess(_))
        })
        .unwrap();
        actions::dispatch(&mut app, hwnd, &confirm);
        actions::dispatch(&mut app, hwnd, &confirm);
        // Probe counts the request and discards the closure, never runs it.
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
        Ok(())
    }

    #[test]
    fn isolated_input_listener_rows_never_request_a_bulk_disconnect() -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let key = velt_ui::PortKey {
            protocol: velt_core::PortProtocol::Tcp,
            local_addr: Arc::from("127.0.0.1"),
            local_port: 8080,
            pid: 1001,
        };
        actions::dispatch(
            &mut app,
            window.0,
            &UiAction::DisconnectHunterTcp(Arc::new(key)),
        );
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    #[test]
    fn isolated_input_exit_layer_owns_all_keys_before_lower_dialogs() -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        for layer in 0..3 {
            let ui = app.ui.as_mut().unwrap();
            ui.run_modal_open = layer == 0;
            ui.restart_explorer_modal_open = layer == 1;
            ui.palette_open = layer == 2;
            ui.run_input = "sample-only".into();
            ui.palette_input = "theme light".into();
            ui.open_close_modal();
            ui.paint(hwnd, &app.state);
            for (vk, ctrl) in [
                (0x0D, false),
                (0x2e, false),
                (0x08, true),
                (b'K' as u16, true),
                (b'V' as u16, true),
            ] {
                key(&mut app, hwnd, vk, ctrl);
            }
            app.on_key_down(hwnd, 0x0D, false);
            app.on_char(hwnd, 'x');
            app.on_mouse_wheel(hwnd, 500.0, 300.0, -120.0);
            let ui = app.ui.as_ref().unwrap();
            assert!(ui.close_modal_open);
            assert_eq!(ui.run_modal_open, layer == 0);
            assert_eq!(ui.restart_explorer_modal_open, layer == 1);
            assert_eq!(ui.palette_open, layer == 2);
            assert_eq!(ui.run_input, "sample-only");
            assert_eq!(ui.palette_input, "theme light");
            assert_eq!(ui.palette_selected, 0);
            key(&mut app, hwnd, 0x1B, false);
            let ui = app.ui.as_ref().unwrap();
            assert!(!ui.close_modal_open);
            assert_eq!(ui.run_modal_open, layer == 0);
            assert_eq!(ui.restart_explorer_modal_open, layer == 1);
            assert_eq!(ui.palette_open, layer == 2);
            assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
            assert!(app.input_probe.as_ref().unwrap().commands.is_empty());
        }
        Ok(())
    }

    #[test]
    fn isolated_input_paste_and_cut_preserve_selection_on_clipboard_failure()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.state.select_process(1001);
        key(&mut app, hwnd, b'F' as u16, true);
        app.input_probe.as_mut().unwrap().clipboard = Some("beta".into());
        key(&mut app, hwnd, b'V' as u16, true);
        assert_eq!(app.state.search_query, "beta");
        assert_eq!(app.state.selected_pid(), None);
        key(&mut app, hwnd, b'A' as u16, true);
        key(&mut app, hwnd, b'X' as u16, true);
        assert_eq!(app.state.search_query, "beta");
        assert_eq!(
            app.ui.as_ref().unwrap().search_selection_range(4),
            Some((0, 4))
        );
        app.input_probe.as_mut().unwrap().clipboard_writable = true;
        key(&mut app, hwnd, b'X' as u16, true);
        assert!(app.state.search_query.is_empty());
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some("beta")
        );
        Ok(())
    }

    #[test]
    fn missing_dock_plan_hides_both_pills_without_moving_and_recovers_when_ready()
    -> Result<(), Box<dyn std::error::Error>> {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        let shared = app.pill_shared.clone();
        let create = |role| {
            create_pill_window(
                160,
                38,
                Some((100, 100)),
                100,
                AppPillHandler {
                    shared: shared.clone(),
                    view: None,
                    last_dims: (160, 38, 19),
                    role,
                },
            )
        };
        let ph = create(PillRole::Floating)?;
        let sh = create(PillRole::Taskbar)?;
        let rect = |hwnd| -> windows::core::Result<windows::Win32::Foundation::RECT> {
            let mut rect = windows::Win32::Foundation::RECT::default();
            // SAFETY: both test-owned pill windows remain live until the final cleanup.
            unsafe {
                GetWindowRect(hwnd, &mut rect)?;
            }
            Ok(rect)
        };
        // SAFETY: visibility is queried only for the test's live windows.
        let visible = |hwnd| unsafe { IsWindowVisible(hwnd).as_bool() };
        {
            let mut st = shared.borrow_mut();
            st.pill_hwnd = Some(ph);
            st.taskbar_hwnd = Some(sh);
            st.settings.floating_pill_enabled = true;
            st.settings.taskbar_display_enabled = true;
            st.settings.floating_pill_pos = Some((100, 100));
        }
        sync_floating_pill_layout(&shared);
        assert!(visible(ph));
        for side in [TaskbarDockSide::Left, TaskbarDockSide::Right] {
            shared.borrow_mut().settings.taskbar_display_side = side;
            let single = Some(TaskbarDockLayout::Single {
                rect: (200, 100, 180, 36),
            });
            sync_taskbar_rect(&shared, single, false);
            assert!(visible(ph) && visible(sh));
            assert_eq!(rect(sh)?.left, 200);
            let before_tb = rect(sh)?;

            sync_taskbar_rect(&shared, None, false);
            assert!(visible(ph) && !visible(sh));
            assert_eq!(rect(sh)?, before_tb);
            assert_eq!(app.ensure_pill_created(), Some(ph));
            assert_eq!(app.ensure_taskbar_created(), Some(sh));

            sync_taskbar_rect(&shared, single, true);
            assert!(visible(ph) && !visible(sh));
            let st = shared.borrow();
            assert_eq!(st.settings.taskbar_display_side, side);
            assert_eq!(st.settings.floating_pill_pos, Some((100, 100)));
            assert!(st.settings.floating_pill_enabled && st.settings.taskbar_display_enabled);
        }
        shared.borrow_mut().settings.floating_pill_enabled = false;
        sync_floating_pill_layout(&shared);
        sync_taskbar_rect(
            &shared,
            Some(TaskbarDockLayout::Single {
                rect: (240, 100, 180, 36),
            }),
            false,
        );
        assert!(!visible(ph) && visible(sh));
        velt_win32::destroy_pill_window(ph);
        velt_win32::destroy_pill_window(sh);
        Ok(())
    }

    #[test]
    fn takeover_timeout_never_loads_watch_data_or_starts_workers() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("velt-takeover-{}", std::process::id()));
        let mut previous = velt_state::ProcessWatchStore::new();
        previous.toggle_watch("", "before.exe", None, 1000).unwrap();
        previous.save_to_path(&dir.join("process_watch.bin"))?;
        let mut app = VeltApp::new_with_data_dir(Some(42), None, None, Some(&dir));
        assert!(app.state.process_watch.programs.is_empty());
        assert!(!app.prepare_instance(|pid| {
            assert_eq!(pid, 42);
            previous
                .toggle_watch("", "last-save.exe", None, 1001)
                .unwrap();
            previous
                .save_to_path(&dir.join("process_watch.bin"))
                .unwrap();
            None
        }));
        assert!(app.state.process_watch.programs.is_empty());
        assert!(app.rules.is_empty());
        app.start_workers(0);
        assert!(app.watch_writer.is_none());
        assert!(app.maintenance_thread.is_none());
        drop(app);
        assert_eq!(
            velt_state::ProcessWatchStore::load_from_path(&dir.join("process_watch.bin"))
                .programs
                .len(),
            2
        );
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn settings_load_error_blocks_overwrite_and_cached_data_dir_persists() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("velt-settings-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("settings.json");
        std::fs::write(&path, "{ corrupt")?;

        let app = VeltApp::new_with_data_dir(None, None, None, Some(&dir));
        {
            let mut st = app.pill_shared.borrow_mut();
            assert!(st.settings_load_failed);
            st.settings.accent_color = 3;
            st.save_settings();
        }
        assert_eq!(std::fs::read_to_string(&path)?, "{ corrupt");

        let updated = VeltSettings {
            theme_dark: true,
            accent_color: 6,
            custom_accent_hex: Some(0x10B981),
            ..VeltSettings::default()
        };
        velt_core::save_settings_to(&path, &updated).unwrap();
        let outcome = velt_core::load_settings_checked_from(&path);
        {
            let mut st = app.pill_shared.borrow_mut();
            st.apply_loaded_settings(outcome);
            assert!(!st.settings_load_failed);
            assert_eq!(st.settings.accent_color, 6);
            assert_eq!(st.settings.custom_accent_hex, Some(0x10B981));
            st.settings.row_density = 2;
            st.save_settings();
        }
        let reloaded = velt_core::load_settings_from(&path);
        assert_eq!(reloaded.row_density, 2);
        assert_eq!(reloaded.custom_accent_hex, Some(0x10B981));
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn memory_overview_freezes_with_sampling_and_list_pause()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut ui = VeltUi::new(96)?;
        let mut state = AppState::new();
        let frozen = velt_core::MemoryOverview {
            phys_total_bytes: 123,
            ..Default::default()
        };
        ui.memory_overview = frozen;
        state.paused = true;
        refresh_memory_overview(&mut ui, &state);
        assert_eq!(ui.memory_overview, frozen);
        state.paused = false;
        state.ctrl_frozen = true;
        refresh_memory_overview(&mut ui, &state);
        assert_eq!(ui.memory_overview, frozen);
        state.ctrl_frozen = false;
        refresh_memory_overview(&mut ui, &state);
        assert!(ui.memory_overview.phys_total_bytes > 123);
        Ok(())
    }

    #[test]
    fn isolated_input_watch_rejects_stale_clicks_and_does_not_overwrite_failed_load()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let p = std::env::temp_dir().join(format!("velt-pending-watch-{}.bin", std::process::id()));
        let original = b"VLWT";
        std::fs::write(&p, original).unwrap();
        app.state.process_watch = velt_state::ProcessWatchStore::load_from_path(&p);
        assert!(app.state.process_watch.load_issue().is_some());
        actions::dispatch(
            &mut app,
            window.0,
            &UiAction::ToggleWatchProcessPid(1001, 200),
        );
        assert!(app.state.process_watch.programs.is_empty());
        actions::dispatch(
            &mut app,
            window.0,
            &UiAction::ToggleWatchProcessPid(1001, 100),
        );
        assert!(app.state.process_watch.is_watching_instance("", 1001, 100));
        assert!(!app.state.process_watch.is_watching_instance("", 1002, 100));
        app.watch_writer = Some(velt_state::ProcessWatchWriter::new(p.clone()).unwrap());
        drop(app);
        assert_eq!(std::fs::read(&p).unwrap(), original);
        std::fs::remove_file(p).unwrap();
        Ok(())
    }

    #[test]
    fn app_drop_flushes_watch_changes_inside_the_throttle_window() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("velt-watch-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("process_watch.bin");
        let mut app = VeltApp::new_with_environment(None, None, None, Some(&dir), false);
        app.state.process_watch = velt_state::ProcessWatchStore::new();
        app.state
            .process_watch
            .toggle_watch("", "test.exe", None, 1000)
            .unwrap();
        app.watch_writer = Some(velt_state::ProcessWatchWriter::new(path.clone())?);
        app.save_process_watch();
        assert!(!app.state.process_watch.dirty);
        app.state.process_watch.stop_watch_by_key("name:test.exe");
        assert!(
            app.last_watch_save
                .is_some_and(|t| t.elapsed().as_secs() < 30)
        );
        drop(app);
        let saved = velt_state::ProcessWatchStore::load_from_path(&path);
        assert_eq!(saved.programs.len(), 1);
        assert!(!saved.programs[0].watching);
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn losing_focus_closes_context_menu_and_releases_ctrl_freeze()
    -> Result<(), Box<dyn std::error::Error>> {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
        // SAFETY: STATIC is built in; this test owns the hidden window through all callbacks.
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("Velt focus test"),
                WS_POPUP,
                0,
                0,
                1000,
                480,
                None,
                None,
                None,
                None,
            )?
        };
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let mut app = VeltApp::new_with_data_dir(None, None, None, None);
            let mut ui = VeltUi::new(96)?;
            ui.set_render_preference(RenderPreference::Software);
            ui.resize(1000, 480, 96);
            ui.set_active_tab(ActiveTab::Processes);
            ui.paint(hwnd, &app.state);
            assert!((40..200).any(|y| ui.open_context_menu_at(400.0, y as f32)));
            app.ui = Some(ui);
            app.state.set_ctrl_frozen(true);
            app.on_focus_changed(hwnd, false);
            let ui = app.ui.as_ref().unwrap();
            assert!(!ui.window_focused);
            assert!(!ui.is_context_menu_open());
            assert!(!app.state.ctrl_frozen);
            Ok(())
        })();
        // SAFETY: the app and painter have been dropped; the test still owns hwnd.
        unsafe {
            DestroyWindow(hwnd)?;
        }
        result
    }

    #[test]
    fn history_sampling_uses_elapsed_time_not_wall_clock() {
        let start = std::time::Instant::now();
        let mut last = None;
        assert!(history_sample_due(&mut last, start));
        assert!(!history_sample_due(
            &mut last,
            start + Duration::from_secs(59)
        ));
        assert!(history_sample_due(
            &mut last,
            start + Duration::from_secs(60)
        ));
        assert!(history_sample_due(
            &mut last,
            start + Duration::from_secs(120)
        ));
    }

    #[test]
    fn isolated_input_copy_tickets_ignore_stale_hashes_and_external_changes()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        let probe = app.input_probe.as_mut().unwrap();
        probe.clipboard_sequence = 1;
        probe.clipboard_writable = true;
        let old = app.begin_copy();
        actions::dispatch(&mut app, hwnd, &UiAction::CopyProcessNamePid(1001));
        app.pending_clipboard
            .lock()
            .unwrap()
            .finish(old, "old".into());
        app.on_snapshot_ready(hwnd);
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some("alpha.exe")
        );

        let first = app.begin_copy();
        let last = app.begin_copy();
        app.pending_clipboard
            .lock()
            .unwrap()
            .finish(last, "latest".into());
        app.pending_clipboard
            .lock()
            .unwrap()
            .finish(first, "old".into());
        app.on_snapshot_ready(hwnd);
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some("latest")
        );
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .unwrap()
                .contains("已复制文件")
        );

        let before_external = app.begin_copy();
        let probe = app.input_probe.as_mut().unwrap();
        probe.clipboard_sequence += 1;
        probe.clipboard = Some("outside".into());
        app.pending_clipboard
            .lock()
            .unwrap()
            .finish(before_external, "late".into());
        app.on_snapshot_ready(hwnd);
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some("outside")
        );
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .unwrap()
                .contains("未覆盖")
        );

        let denied = app.begin_copy();
        app.input_probe.as_mut().unwrap().clipboard_writable = false;
        app.pending_clipboard
            .lock()
            .unwrap()
            .finish(denied, "denied".into());
        app.on_snapshot_ready(hwnd);
        assert_eq!(
            app.input_probe.as_ref().unwrap().clipboard.as_deref(),
            Some("outside")
        );
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .unwrap()
                .contains("复制失败")
        );
        assert!(!app.finish_copy(hwnd, old, "path", "success"));
        Ok(())
    }

    #[test]
    fn isolated_input_receipts_keep_both_results_before_a_single_wakeup()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_boxed_task(Box::new(move || {
            rx.recv().unwrap();
            "error:first".into()
        }));
        app.run_boxed_task(Box::new(|| "ok:second".into()));
        let wait_for = |n| {
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while app.pending_toast.lock().unwrap().ready.len() != n {
                assert!(std::time::Instant::now() < limit, "completion timeout");
                std::thread::yield_now();
            }
        };
        wait_for(1);
        tx.send(()).unwrap();
        wait_for(2);
        app.on_snapshot_ready(window.0);
        let ui = app.ui.as_mut().unwrap();
        ui.toggle_message_details();
        assert!(ui.visible_message().unwrap().contains("#1 · error:first"));
        ui.overlay_key(0x27, false);
        assert!(ui.visible_message().unwrap().contains("#2 · ok:second"));
        let mut q = ActionReceipts::default();
        for _ in 0..12 {
            let id = q.start().unwrap();
            q.finish(id, "error".into());
        }
        assert!(q.start().is_none());
        assert_eq!(q.ready.len(), 12);
        assert!(q.ready.pop_back().unwrap().contains("#12"));
        assert!(q.start().is_some());
        Ok(())
    }

    #[test]
    fn meter_fix_history_slot_and_menu_distinguish_unknown_from_idle() {
        velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
        let mut summary = velt_core::SystemSummary {
            telemetry_pending: true,
            ..Default::default()
        };
        let now = std::time::Instant::now();
        let mut last = None;
        assert_eq!(history_cpu_due(&summary, &mut last, now), None);
        summary.telemetry_pending = false;
        summary.cpu_pending = true;
        assert_eq!(history_cpu_due(&summary, &mut last, now), None);
        assert_eq!(last, None);
        assert_eq!(cpu_label(summary.cpu_rate()), "待采样");
        summary.cpu_pending = false;
        assert_eq!(cpu_label(summary.cpu_rate()), "0%");
        assert_eq!(history_cpu_due(&summary, &mut last, now), Some(0.0));
        assert_eq!(history_cpu_due(&summary, &mut last, now), None);
    }

    #[test]
    fn isolated_network_pill_drops_stale_values_then_accepts_real_zero() -> windows::core::Result<()>
    {
        use velt_core::{SampleStatus, SystemSummary};
        let (app, _window) = input_window()?;
        let mut pill = app.pill_shared.borrow_mut();
        let mut summary = SystemSummary {
            network_status: SampleStatus::Ready,
            net_rx_bytes_per_sec: 2048,
            net_tx_bytes_per_sec: 4096,
            ..Default::default()
        };
        pill.apply_network_sample(&summary);
        assert_eq!((pill.rx_bps, pill.tx_bps), (Some(2048), Some(4096)));
        summary.network_status = SampleStatus::Unavailable;
        pill.apply_network_sample(&summary);
        assert_eq!((pill.rx_bps, pill.tx_bps), (None, None));
        summary.network_status = SampleStatus::Ready;
        summary.net_rx_bytes_per_sec = 0;
        summary.net_tx_bytes_per_sec = 0;
        pill.apply_network_sample(&summary);
        assert_eq!((pill.rx_bps, pill.tx_bps), (Some(0), Some(0)));
        summary.active_net_adapter_luid = Some(7);
        pill.apply_network_sample(&summary);
        assert_eq!((pill.rx_bps, pill.tx_bps), (None, None));
        Ok(())
    }

    #[test]
    fn isolated_window_provider_bridge_and_keyboard_owner() -> windows::core::Result<()> {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.ui.as_mut().unwrap().paint(hwnd, &app.state);
        assert!(app.on_get_object(hwnd, WPARAM(0), LPARAM(0)).is_none());
        assert!(app.on_get_object(hwnd, WPARAM(0), LPARAM(-25)).is_some());
        actions::dispatch(&mut app, hwnd, &UiAction::RequestRestartExplorer);
        key(&mut app, hwnd, 13, true);
        assert!(app.ui.as_ref().unwrap().restart_explorer_modal_open);
        app.on_char(hwnd, 'x');
        assert!(app.state.search_query.is_empty());
        key(&mut app, hwnd, 27, false);
        assert!(!app.ui.as_ref().unwrap().restart_explorer_modal_open);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        Ok(())
    }

    #[test]
    fn isolated_window_shutdown_deadline_retains_one_writer_and_final_ack() {
        let caller = std::thread::current().id();
        let (release, gate) = mpsc::channel();
        let errors = drain_after_close(
            move || {
                assert_ne!(caller, std::thread::current().id());
                gate.recv_timeout(Duration::from_secs(3)).unwrap();
                vec!["single completion".into()]
            },
            Duration::from_millis(5),
            || {
                release.send(()).unwrap();
            },
        );
        assert_eq!(errors, ["single completion"]);
    }

    #[test]
    fn isolated_window_binding_restores_the_actual_slot_and_initializes_once() {
        let old = velt_core::HotkeyConfig::new(3, 0x4d);
        let next = velt_core::HotkeyConfig::new(3, 0x4e);
        let mut calls = vec![];
        let (current, error) = replace_binding(
            old,
            next,
            || Ok(()),
            |key| {
                calls.push(key);
                if key == next { Err("busy") } else { Ok(()) }
            },
        );
        assert_eq!(calls, [next, old]);
        assert_eq!((current, error), (old, Some("busy")));
        assert_eq!(
            replace_binding(old, next, || Err("held"), |_| panic!()),
            (old, Some("held"))
        );
        assert_eq!(
            replace_binding(old, next, || Ok(()), |_| Err("busy")).0,
            None
        );
        assert_eq!(
            replace_binding(old, None, || Ok(()), |_| panic!()),
            (None, None)
        );
        let mut init = InitStage::Pending;
        assert!(init.post(|| false));
        assert!(init.run_once());
        assert!(!init.run_once());
        let mut init = InitStage::Pending;
        assert!(!init.post(|| true));
        assert!(!init.post(|| panic!("startup event duplicated")));
        assert!(init.run_once());
        assert!(!init.post(|| panic!("already done")));
    }

    #[test]
    fn isolated_window_pick_waits_for_exact_instance_and_drains_orphaned_icons()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.state.selected_process = Some((1001, 100));
        app.accept_window_pick(hwnd, (1003, 100), true);
        assert_eq!(app.state.selected_process, Some((1001, 100)));
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .unwrap()
                .contains("尚未确认")
        );
        let mut snapshot = app.state.latest.as_ref().unwrap().as_ref().clone();
        snapshot.timestamp_ms += 1000;
        snapshot
            .processes
            .push(make_proc(1003, "new.exe", velt_core::ProcessCategory::App));
        app.state.apply_snapshot(Arc::new(snapshot));
        app.retry_window_pick(hwnd);
        assert_eq!(app.state.selected_process, Some((1003, 100)));
        app.accept_window_pick(hwnd, (1001, 999), true);
        app.retry_window_pick(hwnd);
        assert_eq!(app.state.selected_process, Some((1003, 100)));
        assert!(app.pending_window_pick.is_none());
        assert!(
            !app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .unwrap()
                .contains("已锁定")
        );
        for i in 0..3 {
            let key = format!("fake-{i}.exe");
            app.icon_queued.insert(key.clone());
            app.icon_ready.lock().unwrap().push((key, None));
        }
        app.on_snapshot_ready(hwnd);
        assert!(app.icon_ready.lock().unwrap().is_empty() && app.icon_queued.is_empty());
        Ok(())
    }

    #[test]
    fn isolated_settings_recovery_keeps_original_and_exposes_controls()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.deferred_start = InitStage::Done;
        app.ui.as_mut().unwrap().active_tab = ActiveTab::Settings;
        actions::dispatch(&mut app, hwnd, &UiAction::SetUpdateStrategy(1));
        assert_eq!(
            app.pill_shared.borrow().settings.effective_update_policy(),
            UpdatePolicy::Auto
        );
        assert!(app.pill_shared.borrow().settings_dirty);
        app.on_paint(hwnd);
        let ui = app.ui.as_ref().unwrap();
        assert!(
            ui.settings_warning
                .is_some_and(|msg| msg.contains("无数据目录"))
        );
        let (x, y, _) =
            find_action(ui, 1000, 720, |a| matches!(a, UiAction::RetrySettingsSave)).unwrap();
        assert!(
            find_action(ui, 1000, 720, |a| matches!(a, UiAction::ExportSettingsJson)).is_some()
        );
        app.on_mouse_down(hwnd, x, y);
        app.on_mouse_up(hwnd, x, y);
        assert!(
            app.ui
                .as_ref()
                .unwrap()
                .status_toast
                .as_ref()
                .is_some_and(|msg| msg.contains("请先导出"))
        );
        let dir =
            std::env::temp_dir().join(format!("velt-settings-synthetic-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("settings.json");
        std::fs::write(&path, "{ broken")?;
        {
            let mut st = app.pill_shared.borrow_mut();
            st.data_dir = Some(dir.clone());
            st.apply_loaded_settings(velt_core::load_settings_checked_from(&path));
            velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
            st.settings.accent_color = 3;
            st.save_settings();
            assert!(st.settings_dirty && st.settings_warning().is_some());
            assert!(st.retry_settings().contains("仍不可读"));
            assert_eq!(std::fs::read_to_string(&path)?, "{ broken");
            let fixed = VeltSettings {
                accent_color: 6,
                ..Default::default()
            };
            velt_core::save_settings_to(&path, &fixed).unwrap();
            assert!(st.retry_settings().contains("重启"));
            assert_eq!(st.settings.accent_color, 3);
            assert_eq!(velt_core::load_settings_from(&path).accent_color, 6);
        }
        drop(app);
        assert_eq!(velt_core::load_settings_from(&path).accent_color, 6);
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn isolated_settings_writes_coalesce_and_stale_ack_cannot_clear_last_failure()
    -> windows::core::Result<()> {
        let (app, _window) = input_window()?;
        let q = Arc::new(MaintenanceQueue::default());
        let mut st = app.pill_shared.borrow_mut();
        st.maintenance = Some(q.clone());
        st.data_dir = Some(std::env::temp_dir().join("synthetic-no-disk"));
        for n in 0..250 {
            st.settings.accent_color = (n % 6) as u8;
            st.save_settings();
        }
        st.settings.accent_color = 5;
        st.save_settings();
        q.send(Maintenance::Shutdown);
        let Maintenance::Settings(write) = q.recv() else {
            panic!("settings must drain first")
        };
        assert_eq!(write.value.accent_color, 5);
        assert_eq!(write.revision, 251);
        assert!(matches!(q.recv(), Maintenance::Shutdown));
        st.acknowledge_settings(write.revision, false);
        st.acknowledge_settings(write.revision - 1, true);
        assert!(st.settings_warning().unwrap().contains("写入失败"));
        assert!(st.settings_dirty);
        st.acknowledge_settings(write.revision, true);
        assert!(!st.settings_dirty && st.settings_warning().is_none());
        st.data_dir = None;
        Ok(())
    }

    #[test]
    fn isolated_startup_update_clock_checks_current_policy_and_supersession()
    -> windows::core::Result<()> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.spawn_update_check(0, 4, UpdateCheckReason::Startup);
        assert!(!app.update_in_flight);
        app.pill_shared
            .borrow_mut()
            .settings
            .set_update_policy(UpdatePolicy::Manual);
        assert!(!app.consume_update_messages(hwnd));
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 0);
        app.pill_shared
            .borrow_mut()
            .settings
            .set_update_policy(UpdatePolicy::Auto);
        app.spawn_update_check(0, 4, UpdateCheckReason::Startup);
        app.spawn_update_check(0, 0, UpdateCheckReason::Manual);
        assert!(!app.consume_update_messages(hwnd));
        assert!(app.update_in_flight);
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
        app.update_tx
            .send(UpdateWorkerMsg::Checked {
                reason: UpdateCheckReason::Manual,
                completed_at: 1234,
                result: Ok(ReleaseInfo {
                    tag_name: "v2".into(),
                    html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v2".into(),
                    body_summary: "demo".into(),
                    download_url: Some(
                        "https://github.com/XingLingQAQ/Velt/releases/download/v2/velt-v2-x64.exe"
                            .into(),
                    ),
                    sha256sums_url: Some(
                        "https://github.com/XingLingQAQ/Velt/releases/download/v2/SHA256SUMS.txt"
                            .into(),
                    ),
                    asset_size_bytes: None,
                    published_at: None,
                    prerelease: Some(false),
                    is_newer: true,
                }),
            })
            .unwrap();
        assert!(app.consume_update_messages(hwnd));
        assert!(matches!(
            app.ui.as_ref().unwrap().update_status,
            UpdateStatus::Available {
                download_url: Some(_),
                sha256sums_url: Some(_),
                ..
            }
        ));
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 1);
        app.update_tx
            .send(UpdateWorkerMsg::Checked {
                reason: UpdateCheckReason::Startup,
                completed_at: 2345,
                result: Ok(ReleaseInfo {
                    tag_name: "v2".into(),
                    html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v2".into(),
                    body_summary: "demo".into(),
                    download_url: Some(
                        "https://github.com/XingLingQAQ/Velt/releases/download/v2/velt-v2-x64.exe"
                            .into(),
                    ),
                    sha256sums_url: Some(
                        "https://github.com/XingLingQAQ/Velt/releases/download/v2/SHA256SUMS.txt"
                            .into(),
                    ),
                    asset_size_bytes: None,
                    published_at: None,
                    prerelease: Some(false),
                    is_newer: true,
                }),
            })
            .unwrap();
        assert!(app.consume_update_messages(hwnd));
        // Startup check under UpdatePolicy::Auto automatically kicks off the verified download.
        assert_eq!(app.input_probe.as_ref().unwrap().tasks, 2);
        app.update_in_flight = false;
        app.ui.as_mut().unwrap().update_status = UpdateStatus::Checking;
        app.pill_shared
            .borrow_mut()
            .settings
            .set_update_policy(UpdatePolicy::Manual);
        app.update_tx
            .send(UpdateWorkerMsg::Checked {
                reason: UpdateCheckReason::Startup,
                completed_at: 5678,
                result: Err("stale".into()),
            })
            .unwrap();
        assert!(app.consume_update_messages(hwnd));
        assert_eq!(app.ui.as_ref().unwrap().last_update_check, Some(2345));
        assert_eq!(app.ui.as_ref().unwrap().update_status, UpdateStatus::Idle);
        app.update_tx
            .send(UpdateWorkerMsg::Downloaded {
                tag_name: "v2".into(),
                result: Ok(()),
            })
            .unwrap();
        assert!(app.consume_update_messages(hwnd));
        assert_eq!(
            app.ui.as_ref().unwrap().update_status,
            UpdateStatus::ReadyToRestart {
                latest_tag: "v2".into()
            }
        );
        Ok(())
    }

    #[test]
    fn default_run_permission_only_prompts_once_after_ownership() {
        use std::cell::Cell;
        let requests = Cell::new(0);
        let start = |owns: bool, elevated: bool, admin: bool, ordinary: bool, accepted: bool| {
            let launch = LaunchArgs::default();
            with_start_guard(
                &launch,
                || Ok(owns.then_some(42)),
                |_| panic!("not a takeover"),
                |guard| {
                    let sent = handoff_default_permission(
                        &launch,
                        || elevated,
                        || admin,
                        || ordinary,
                        |args| {
                            requests.set(requests.get() + 1);
                            assert_eq!(
                                args,
                                format!("--no-elevate --takeover-pid {}", std::process::id())
                            );
                            accepted
                        },
                    );
                    (!sent).then_some(guard)
                },
            )
        };
        assert_eq!(
            start(false, false, true, true, true),
            Err(LaunchUnavailable::AlreadyRunning)
        );
        assert_eq!(start(true, true, true, true, true), Ok(Some(42)));
        assert_eq!(start(true, false, false, true, true), Ok(Some(42)));
        assert_eq!(start(true, false, true, false, true), Ok(Some(42)));
        assert_eq!(requests.get(), 0);
        // Cancel, denial and ShellExecute failure all return false; no loop.
        assert_eq!(start(true, false, true, true, false), Ok(Some(42)));
        assert_eq!(requests.get(), 1);
        assert_eq!(start(true, false, true, true, true), Ok(None));
        assert_eq!(requests.get(), 2);
    }

    #[test]
    fn default_run_permission_skips_special_paths_without_loading_preferences() {
        for args in [
            "--no-elevate",
            "--minimized",
            "--no-elevate --minimized",
            "--from-installer",
            "--recover-taskmgr",
            "--ifeo-taskmgr taskmgr.exe",
            "--tab 5",
            "--bounds 0,0,800,600,0",
            "--takeover-pid 42",
            "--no-elevate --takeover-pid 42",
        ] {
            let launch =
                parse_launch_args(args.split_ascii_whitespace().map(String::from)).unwrap();
            assert!(!handoff_default_permission(
                &launch,
                || panic!("unexpected token check"),
                || panic!("unexpected read"),
                || panic!("unexpected login query"),
                |_| panic!("unexpected request"),
            ));
        }
    }

    #[test]
    fn isolated_startup_claim_precedes_all_persistent_actions() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        for flags in [
            vec![],
            vec!["--minimized"],
            vec!["--no-elevate"],
            vec!["--ifeo-taskmgr"],
        ] {
            let launch = parse_launch_args(flags.into_iter().map(str::to_owned)).unwrap();
            let before = calls.get();
            assert_eq!(
                with_start_guard(
                    &launch,
                    || Ok(Some(7)),
                    |_| panic!("no takeover"),
                    |g| {
                        calls.set(calls.get() + 1);
                        g
                    }
                ),
                Ok(7)
            );
            assert_eq!(calls.get(), before + 1);
            assert_eq!(
                with_start_guard(
                    &launch,
                    || Ok(None::<u8>),
                    |_| panic!("no takeover"),
                    |_| panic!("must not initialize")
                ),
                Err(LaunchUnavailable::AlreadyRunning)
            );
        }
        let launch = parse_launch_args(["--takeover-pid".to_owned(), "42".to_owned()]).unwrap();
        assert_eq!(
            with_start_guard(
                &launch,
                || panic!("must wait for handoff"),
                |_| None::<u8>,
                |_| panic!("must not initialize")
            ),
            Err(LaunchUnavailable::TakeoverFailed)
        );
        assert_eq!(
            with_start_guard(&launch, || panic!("must wait for handoff"), Some, |g| g),
            Ok(42)
        );
    }

    #[test]
    fn isolated_startup_reports_failures_without_silent_recovery() {
        velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
        assert!(
            startup_error_message("example", false, || panic!(), || panic!()).contains("example")
        );
        assert!(
            startup_error_message(
                "example",
                true,
                || Ok(IfeoRemoveOutcome::Foreign),
                || panic!()
            )
            .contains("其他程序")
        );
        assert!(
            startup_error_message("example", true, || Err("sample error".into()), || panic!())
                .contains("sample error")
        );
        assert!(
            startup_error_message("example", true, || Ok(IfeoRemoveOutcome::Removed), || false)
                .contains("未能打开")
        );
        assert!(
            startup_error_message("example", true, || Ok(IfeoRemoveOutcome::Missing), || true)
                .contains("已确认")
        );
    }

    #[test]
    fn isolated_startup_parameter_errors_and_lock_failure_never_initialize() {
        for args in [
            vec!["--tab", "8"],
            vec!["--unknown"],
            vec!["--bounds", "--minimized"],
            vec!["--tab"],
            vec!["--no-elevate", "--no-elevATE"],
            vec!["--recover-taskmgr", "--tab", "0"],
            vec!["--takeover-pid", "0"],
            vec!["--bounds", "0,0,800,600,0,1"],
        ] {
            assert!(parse_launch_args(args.into_iter().map(str::to_owned)).is_err());
        }
        let launch = parse_launch_args(
            [
                "--ifeo-taskmgr",
                "taskmgr.exe",
                "--minimized",
                "--recover-taskmgr",
            ]
            .into_iter()
            .map(str::to_owned),
        )
        .unwrap();
        assert!(launch.ifeo_taskmgr && !launch.start_minimized && !launch.recover_taskmgr);
        let result: Result<(), _> = with_start_guard(
            &launch,
            || Err::<Option<()>, _>("sample".to_owned()),
            |_| panic!(),
            |_| panic!(),
        );
        assert_eq!(result, Err(LaunchUnavailable::LockFailed("sample".into())));
        assert_eq!(parse_bounds("-100,20,1100,750,0,144").unwrap().dpi, 144);
    }

    #[test]
    fn launch_args_parse_takeover_bounds_and_tab() {
        let parsed = parse_launch_args([
            "--takeover-pid".to_string(),
            "4242".to_string(),
            "--bounds".to_string(),
            "120,80,1280,820,0".to_string(),
            "--tab".to_string(),
            "4".to_string(),
        ])
        .unwrap();
        assert_eq!(
            parsed,
            LaunchArgs {
                recover_taskmgr: false,
                ifeo_taskmgr: false,
                set_ifeo: None,
                no_elevate: false,
                from_installer: false,
                start_minimized: false,
                takeover_pid: Some(4242),
                bounds: Some(WindowBounds {
                    dpi: 0,
                    x: 120,
                    y: 80,
                    w: 1280,
                    h: 820,
                    maximized: false,
                }),
                tab: Some(4),
            }
        );

        let autostart =
            parse_launch_args(["--no-elevate".to_string(), "--minimized".to_string()]).unwrap();
        assert_eq!(
            autostart,
            LaunchArgs {
                recover_taskmgr: false,
                ifeo_taskmgr: false,
                set_ifeo: None,
                no_elevate: true,
                from_installer: false,
                start_minimized: true,
                takeover_pid: None,
                bounds: None,
                tab: None,
            }
        );

        let set_ifeo_on = parse_launch_args(["--set-ifeo".to_string(), "on".to_string()]).unwrap();
        assert_eq!(set_ifeo_on.set_ifeo, Some(true));
        let set_ifeo_off =
            parse_launch_args(["--set-ifeo".to_string(), "OFF".to_string()]).unwrap();
        assert_eq!(set_ifeo_off.set_ifeo, Some(false));
        assert!(parse_launch_args(["--set-ifeo".to_string(), "maybe".to_string()]).is_err());
        assert!(
            parse_launch_args([
                "--set-ifeo".to_string(),
                "on".to_string(),
                "--minimized".to_string(),
            ])
            .is_err()
        );

        let ifeo = parse_launch_args([
            "--ifeo-taskmgr".to_string(),
            r"C:\Windows\system32\taskmgr.exe".to_string(),
        ])
        .unwrap();
        assert!(ifeo.ifeo_taskmgr);
        assert!(!ifeo.start_minimized);

        let max_multi_mon = parse_launch_args([
            "--bounds".to_string(),
            "-1920,0,1920,1080,1".to_string(),
            "--tab".to_string(),
            "7".to_string(),
        ])
        .unwrap();
        assert_eq!(
            max_multi_mon.bounds,
            Some(WindowBounds {
                dpi: 0,
                x: -1920,
                y: 0,
                w: 1920,
                h: 1080,
                maximized: true,
            })
        );
        assert_eq!(max_multi_mon.tab, Some(7));

        let invalid = parse_launch_args([
            "--takeover-pid".to_string(),
            "0".to_string(),
            "--bounds".to_string(),
            "10,20,0,500,2".to_string(),
            "--tab".to_string(),
            "99".to_string(),
        ]);
        assert!(invalid.is_err());

        let formatted = format_takeover_args(
            4242,
            Some(WindowBounds {
                dpi: 144,
                x: -100,
                y: 50,
                w: 1100,
                h: 700,
                maximized: true,
            }),
            5,
            false,
        );
        assert_eq!(
            formatted,
            "--takeover-pid 4242 --bounds -100,50,1100,700,1,144 --tab 5"
        );

        let formatted_minimized = format_takeover_args(4242, None, 0, true);
        assert_eq!(
            formatted_minimized,
            "--takeover-pid 4242 --tab 0 --minimized"
        );
    }

    use std::time::{Duration, Instant};

    fn synthetic_detail(pid: u32) -> velt_core::ProcessDetail {
        velt_core::ProcessDetail {
            pid,
            exe_path: "fake.exe".into(),
            command_line: "test".into(),
            affinity_mask: 1,
            system_affinity_mask: 1,
            priority_class: velt_core::PriorityClass::Normal,
            io_priority: None,
            memory_priority: None,
        }
    }

    #[test]
    fn isolated_detail_slow_handles_survive_fast_main_and_errors_clear_old_data()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut app, window) = input_window()?;
        let hwnd = window.0;
        app.state.mode = ViewMode::Pro;
        app.state.drawer_tab = DrawerTab::ThreadsHandles;
        app.state.selected_process = Some((1001, 100));
        app.ui.as_mut().unwrap().drawer_open = true;
        let (sent, done) = mpsc::channel();
        let mut first = true;
        app.detail_worker = Some(QueryWorker::start(
            move |(pid, create_time, tab, page)| {
                let fail = std::mem::take(&mut first);
                DetailData {
                    pid,
                    create_time,
                    tab,
                    page,
                    exited: false,
                    issue: fail.then_some(ReadIssue::Temporary),
                    detail: (!fail).then(|| synthetic_detail(pid)),
                    env: None,
                    threads: vec![],
                    modules: vec![],
                }
            },
            move || {
                let _ = sent.send(());
            },
        )?);
        let (start, running) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (notice, arrived) = mpsc::channel();
        app.handles_worker = Some(QueryWorker::start(
            move |(pid, created, page)| {
                let _ = start.send(pid);
                let result = if gate.recv_timeout(Duration::from_secs(3)).unwrap_or(false) {
                    Ok(vec![velt_core::ProcessHandleItem {
                        kind: "sample".into(),
                        target: format!("fake-{pid}"),
                        handle_value: 1,
                    }])
                } else {
                    Err(CoreError::AccessDenied)
                };
                (pid, created, page, result)
            },
            move || {
                let _ = notice.send(());
            },
        )?);
        let wait = Duration::from_secs(2);
        for n in 0..5 {
            app.refresh_selected_detail();
            done.recv_timeout(wait)?;
            app.on_snapshot_ready(hwnd);
            let ui = app.ui.as_ref().unwrap();
            assert_eq!(ui.selected_detail.is_some(), n > 0);
            assert_eq!(ui.detail_notice.is_some(), n == 0);
        }
        assert_eq!(running.recv_timeout(wait)?, 1001);
        release.send(true)?;
        arrived.recv_timeout(wait)?;
        app.on_snapshot_ready(hwnd);
        assert_eq!(
            app.ui.as_ref().unwrap().selected_handles[0].target,
            "fake-1001"
        );

        app.refresh_selected_detail();
        assert_eq!(running.recv_timeout(wait)?, 1001);
        release.send(false)?;
        arrived.recv_timeout(wait)?;
        app.on_snapshot_ready(hwnd);
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.selected_handles.is_empty() && ui.handles_notice.unwrap().contains("权限"));
        app.refresh_selected_detail();
        assert!(app.handles_in_flight.is_none());
        app.detail_request = None; // manual retry
        app.refresh_selected_detail();
        assert_eq!(running.recv_timeout(wait)?, 1001);
        app.state.selected_process = Some((1002, 100));
        app.refresh_selected_detail();
        release.send(true)?;
        assert_eq!(running.recv_timeout(wait)?, 1002);
        assert!(arrived.try_recv().is_err());
        release.send(true)?;
        arrived.recv_timeout(wait)?;
        app.on_snapshot_ready(hwnd);
        let ui = app.ui.as_ref().unwrap();
        assert_eq!(ui.selected_handles[0].target, "fake-1002");
        assert_eq!(ui.handles_notice, None);
        Ok(())
    }

    #[test]
    fn isolated_detail_retry_is_bounded_and_permission_errors_wait_for_manual_refresh() {
        let mut retry = ReadRetry::default();
        assert!(retry.can_start());
        for skipped in [0, 1, 3] {
            retry.observed(Some(ReadIssue::Temporary));
            for _ in 0..skipped {
                assert!(!retry.can_start());
            }
            assert!(retry.can_start());
        }
        assert!(
            retry
                .observed(Some(ReadIssue::Temporary))
                .unwrap()
                .contains("F5")
        );
        assert!(!retry.can_start());
        retry.observed(None);
        assert!(retry.can_start());
        retry.observed(Some(ReadIssue::Denied));
        assert!(!retry.can_start());
    }

    #[test]
    fn detail_refresh_keeps_visible_data_and_does_not_queue_behind_slow_queries()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut app, _window) = input_window()?;
        app.ui.as_mut().unwrap().drawer_open = true;
        app.state.mode = ViewMode::Pro;
        app.state.selected_process = Some((1001, 100));
        let detail = synthetic_detail(1001);
        let (started, running) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (notify, ready) = mpsc::channel();
        app.detail_worker = Some(QueryWorker::start(
            move |(pid, create_time, tab, page)| {
                let _ = started.send(());
                let _ = gate.recv();
                DetailData {
                    pid,
                    create_time,
                    tab,
                    page,
                    exited: false,
                    issue: None,
                    detail: Some(detail.clone()),
                    env: None,
                    threads: Vec::new(),
                    modules: Vec::new(),
                }
            },
            move || {
                let _ = notify.send(());
            },
        )?);
        app.refresh_selected_detail();
        running.recv_timeout(Duration::from_secs(2))?;
        app.refresh_selected_detail();
        app.refresh_selected_detail();
        release.send(())?;
        ready.recv_timeout(Duration::from_secs(2))?;
        app.on_snapshot_ready(HWND::default());
        assert!(!app.detail_in_flight);
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|ui| ui.selected_detail.is_some())
        );
        app.refresh_selected_detail();
        running.recv_timeout(Duration::from_secs(2))?;
        assert!(app.detail_in_flight);
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|ui| !ui.detail_loading && ui.selected_detail.is_some())
        );
        release.send(())?;
        ready.recv_timeout(Duration::from_secs(2))?;
        app.on_snapshot_ready(HWND::default());
        assert!(!app.detail_in_flight);
        Ok(())
    }

    #[test]
    fn app_drop_drains_queued_rules_and_joins_maintenance() {
        let mut app = VeltApp::new_with_environment(None, None, None, None, false);
        let tx = Arc::new(MaintenanceQueue::default());
        let rx = tx.clone();
        let (done, completed) = mpsc::channel();
        app.pill_shared.borrow_mut().maintenance = Some(tx.clone());
        app.maintenance = Some(tx.clone());
        app.maintenance_thread = Some(std::thread::spawn(Box::new(move || {
            let mut writes = 0;
            loop {
                match rx.recv() {
                    Maintenance::Rules(_) => writes += 1,
                    Maintenance::Shutdown => break,
                    _ => {}
                }
            }
            done.send(writes).unwrap();
        }) as Box<dyn FnOnce() + Send>));
        tx.send(Maintenance::Rules(Arc::from([])));
        drop(app);
        assert_eq!(completed.try_recv().unwrap(), 1);
    }

    #[test]
    fn collect_smart_drive_indices_queries_all_unique_disks_and_never_defaults_to_zero() {
        let mut state = AppState::new();
        assert!(collect_smart_drive_indices(&state).is_empty());

        let summary = velt_core::SystemSummary {
            disks: vec![
                velt_core::DiskSample {
                    instance: "1 D:".into(),
                    ..Default::default()
                },
                velt_core::DiskSample {
                    instance: "0 C:".into(),
                    ..Default::default()
                },
                velt_core::DiskSample {
                    instance: "0 E:".into(),
                    ..Default::default()
                },
                velt_core::DiskSample {
                    instance: "_Total".into(),
                    ..Default::default()
                },
                velt_core::DiskSample {
                    instance: "99999999999999999999 X:".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        state.latest = Some(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1,
            summary,
            processes: Vec::new(),
            ports: Vec::new(),
        }));
        assert_eq!(collect_smart_drive_indices(&state), vec![0, 1]);

        state.select_disk(Some("1 D:".into()));
        assert_eq!(collect_smart_drive_indices(&state), vec![1]);

        state.select_disk(Some("_Total".into()));
        assert!(collect_smart_drive_indices(&state).is_empty());
    }

    #[test]
    fn missing_smart_worker_clears_loading() -> windows::core::Result<()> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        let mut ui = VeltUi::new(96)?;
        ui.disk_smart_loading = true;
        app.ui = Some(ui);
        app.request_disk_smart();
        assert!(app.ui.as_ref().is_some_and(|ui| !ui.disk_smart_loading));
        Ok(())
    }

    #[test]
    fn missing_cached_process_path_is_resolved() {
        assert!(!resolve_process_path(std::process::id(), String::new()).is_empty());
        assert_eq!(resolve_process_path(0, "cached.exe".into()), "cached.exe");
    }

    #[test]
    fn page_switches_return_while_enumeration_is_blocked() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let (started, running) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (notify, ready) = mpsc::channel();
        app.tab_worker = Some(QueryWorker::start(
            move |(_, page)| {
                let _ = started.send(());
                let _ = gate.recv();
                (page, Ok(TabData::Services(Vec::new())))
            },
            move || {
                let _ = notify.send(());
            },
        )?);
        app.select_tab(ActiveTab::Services);
        running.recv_timeout(Duration::from_secs(2))?;
        let start = Instant::now();
        app.select_tab(ActiveTab::Startup);
        app.select_tab(ActiveTab::Users);
        app.select_tab(ActiveTab::Services);
        let elapsed = start.elapsed();
        release.send(())?;
        running.recv_timeout(Duration::from_secs(2))?;
        release.send(())?;
        ready.recv_timeout(Duration::from_secs(2))?;
        assert!(
            elapsed < Duration::from_millis(20),
            "UI waited for enumeration: {elapsed:?}"
        );
        let current_page = app.ui.as_ref().map(|ui| ui.page_generation);
        let completed_page = app
            .tab_worker
            .as_ref()
            .and_then(QueryWorker::take)
            .map(|(page, _)| page);
        assert_eq!(completed_page, current_page);
        eprintln!("3 page switches with blocked enumeration: {elapsed:?}");
        Ok(())
    }

    #[test]
    fn search_box_ctrl_a_select_all_delete_backspace_and_replace()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();

        // Ctrl+F focuses search box
        app.on_key_down(hwnd, b'F' as u16, true);
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|u| u.is_input_focused(FocusedInput::Search))
        );

        for ch in "chrome".chars() {
            app.on_char(hwnd, ch);
        }
        assert_eq!(app.state.search_query, "chrome");

        // Ctrl+A + Backspace clears all
        app.on_key_down(hwnd, b'A' as u16, true);
        assert!(app.ui.as_ref().is_some_and(|u| u.text_selected_all));
        app.on_char(hwnd, '\u{8}');
        assert_eq!(app.state.search_query, "");
        assert!(app.ui.as_ref().is_some_and(|u| !u.text_selected_all));

        // Ctrl+A + Delete clears all
        for ch in "edge".chars() {
            app.on_char(hwnd, ch);
        }
        app.on_key_down(hwnd, b'A' as u16, true);
        assert!(app.ui.as_ref().is_some_and(|u| u.text_selected_all));
        app.on_key_down(hwnd, 0x2E, false);
        assert_eq!(app.state.search_query, "");
        assert!(app.ui.as_ref().is_some_and(|u| !u.text_selected_all));

        // Ctrl+A + typing replaces all
        for ch in "firefox".chars() {
            app.on_char(hwnd, ch);
        }
        app.on_key_down(hwnd, b'A' as u16, true);
        app.on_char(hwnd, 'p');
        assert_eq!(app.state.search_query, "p");
        assert!(app.ui.as_ref().is_some_and(|u| !u.text_selected_all));

        // Arrow key cancels selection without deleting text
        app.on_key_down(hwnd, b'A' as u16, true);
        assert!(app.ui.as_ref().is_some_and(|u| u.text_selected_all));
        app.on_key_down(hwnd, 0x25, false);
        assert_eq!(app.state.search_query, "p");
        assert!(app.ui.as_ref().is_some_and(|u| !u.text_selected_all));
        Ok(())
    }

    #[test]
    fn search_box_caret_navigation_partial_selection_and_mouse_hit_test()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();

        app.on_key_down(hwnd, b'F' as u16, true);
        for ch in "hello world".chars() {
            app.on_char(hwnd, ch);
        }
        assert_eq!(app.state.search_query, "hello world");
        assert_eq!(app.ui.as_ref().map(|u| u.search_caret), Some(11));

        // Home -> Right x2 -> insert 'X' at index 2
        app.on_key_down(hwnd, 0x24, false);
        assert_eq!(app.ui.as_ref().map(|u| u.search_caret), Some(0));
        app.on_key_down(hwnd, 0x27, false);
        app.on_key_down(hwnd, 0x27, false);
        app.on_char(hwnd, 'X');
        assert_eq!(app.state.search_query, "heXllo world");
        assert_eq!(app.ui.as_ref().map(|u| u.search_caret), Some(3));

        // Backspace removes 'X', Delete removes 'l'
        app.on_char(hwnd, '\u{8}');
        assert_eq!(app.state.search_query, "hello world");
        app.on_key_down(hwnd, 0x2E, false);
        assert_eq!(app.state.search_query, "helo world");

        // Programmatic partial selection replacement
        if let Some(ui) = &mut app.ui {
            ui.search_sel_anchor = Some(0);
            ui.search_caret = 4;
            assert_eq!(
                ui.search_selection_range(app.state.search_query.len()),
                Some((0, 4))
            );
        }
        app.on_char(hwnd, 'H');
        app.on_char(hwnd, 'i');
        assert_eq!(app.state.search_query, "Hi world");
        assert_eq!(app.ui.as_ref().map(|u| u.search_caret), Some(2));
        Ok(())
    }

    #[test]
    fn performance_compact_double_click_button_escape_and_navigation()
    -> Result<(), Box<dyn std::error::Error>> {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
        // SAFETY: STATIC is built in; this test owns the hidden window until the closure finishes.
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!("Velt compact regression"),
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
            let mut app = VeltApp::new_with_data_dir(None, None, None, None);
            let mut ui = VeltUi::new(96)?;
            ui.resize(1240, 780, 96);
            ui.set_active_tab(ActiveTab::Performance);
            ui.cpu_grid_mode = true;
            app.ui = Some(ui);
            app.ui.as_mut().unwrap().paint(hwnd, &app.state);
            assert_eq!(
                app.ui.as_ref().unwrap().double_click_at(600.0, 250.0),
                Some(DoubleClickAction::TogglePerfCompact)
            );
            app.on_mouse_down(hwnd, 600.0, 250.0);
            app.on_mouse_up(hwnd, 600.0, 250.0);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            app.on_mouse_double_click(hwnd, 600.0, 250.0);
            assert!(app.ui.as_ref().unwrap().perf_compact());
            app.ui.as_mut().unwrap().paint(hwnd, &app.state);
            app.on_mouse_double_click(hwnd, 600.0, 250.0);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
            app.on_key_down(hwnd, 0x1B, false);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            assert!(app.ui.as_ref().unwrap().cpu_grid_mode);
            actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
            app.on_key_down(hwnd, b'F' as u16, true);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            assert!(
                app.ui
                    .as_ref()
                    .unwrap()
                    .is_input_focused(FocusedInput::Search)
            );
            actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
            app.ui.as_mut().unwrap().paint(hwnd, &app.state);
            app.on_mouse_down(hwnd, 1000.0, 20.0);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
            actions::dispatch(
                &mut app,
                hwnd,
                &UiAction::JumpPerfMetric(velt_ui::PerfMetric::Memory),
            );
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            actions::dispatch(&mut app, hwnd, &UiAction::TogglePerfCompact);
            app.select_tab(ActiveTab::Processes);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            Ok(())
        })();
        // SAFETY: rendering and event dispatch have finished using the owned window.
        unsafe {
            DestroyWindow(hwnd)?;
        }
        result
    }

    #[test]
    fn escape_layers_precede_the_configurable_window_close()
    -> Result<(), Box<dyn std::error::Error>> {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WM_CLOSE, WS_POPUP,
        };
        // SAFETY: STATIC is built in; only this test owns and destroys the hidden window.
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                None,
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
        let pending_close = || {
            let mut msg = MSG::default();
            // SAFETY: Reads only WM_CLOSE messages for the test-owned window.
            unsafe { PeekMessageW(&mut msg, Some(hwnd), WM_CLOSE, WM_CLOSE, PM_REMOVE).as_bool() }
        };
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        for enabled in [false, true] {
            app.pill_shared.borrow_mut().settings.esc_closes_window = enabled;
            for overlay in 0..7 {
                let ui = app.ui.as_mut().unwrap();
                ui.drawer_open = true;
                app.state.search_query = "node".into();
                match overlay {
                    0 => ui.run_modal_open = true,
                    1 => ui.restart_explorer_modal_open = true,
                    2 => ui.col_picker_open = true,
                    3 => ui.open_close_modal(),
                    4 => {
                        ui.palette_open = true;
                        ui.palette_input = "node".into();
                    }
                    5 => ui.open_delete_service_confirm("test".into()),
                    _ => ui.col_menu_open = true,
                }
                app.on_key_down(hwnd, 0x1B, false);
                let ui = app.ui.as_ref().unwrap();
                assert!(!ui.any_overlay_open() && !ui.col_menu_open);
                assert!(ui.drawer_open);
                assert_eq!(app.state.search_query, "node");
                assert!(!pending_close());
            }
            let ui = app.ui.as_mut().unwrap();
            ui.set_active_tab(ActiveTab::Performance);
            ui.set_perf_compact(true);
            ui.drawer_open = true;
            app.on_key_down(hwnd, 0x1B, false);
            assert!(!app.ui.as_ref().unwrap().drawer_open);
            assert!(app.ui.as_ref().unwrap().perf_compact());
            assert_eq!(app.state.search_query, "node");
            app.on_key_down(hwnd, 0x1B, false);
            assert!(!app.ui.as_ref().unwrap().perf_compact());
            assert_eq!(app.state.search_query, "node");
            app.ui
                .as_mut()
                .unwrap()
                .set_focused_input(FocusedInput::Search);
            app.on_key_down(hwnd, 0x1B, false);
            assert!(app.state.search_query.is_empty());
            assert!(app.ui.as_ref().unwrap().any_input_focused());
            app.on_key_down(hwnd, 0x1B, false);
            assert!(!app.ui.as_ref().unwrap().any_input_focused());
            assert!(!pending_close());
            app.on_key_down(hwnd, 0x1B, false);
            assert_eq!(pending_close(), enabled);
            actions::dispatch(&mut app, hwnd, &UiAction::WinClose);
            assert!(pending_close());
        }
        app.ui.as_mut().unwrap().drawer_open = true;
        actions::dispatch(&mut app, hwnd, &UiAction::RecordMemoryHotkey);
        assert!(app.on_shortcut_key(hwnd, 0x1B, 0));
        assert!(!app.ui.as_ref().unwrap().hotkey_recording);
        assert!(app.ui.as_ref().unwrap().drawer_open);
        assert!(!pending_close());
        app.ui.as_mut().unwrap().begin_hotkey_recording();
        app.on_focus_changed(hwnd, false);
        assert!(!app.ui.as_ref().unwrap().hotkey_recording);
        app.ui.as_mut().unwrap().drawer_open = false;
        for behavior in [
            CloseBehavior::Ask,
            CloseBehavior::MinimizeToTray,
            CloseBehavior::Exit,
        ] {
            app.pill_shared.borrow_mut().settings.close_behavior = behavior;
            assert_eq!(
                app.on_close_requested(hwnd),
                behavior == CloseBehavior::Exit
            );
            assert_eq!(
                app.ui.as_ref().unwrap().close_modal_open,
                behavior == CloseBehavior::Ask
            );
            app.ui.as_mut().unwrap().dismiss_close_modal();
        }
        set_animation_timer(hwnd, false);
        set_caret_timer(hwnd, false);
        // SAFETY: Event dispatch has finished using the owned window.
        unsafe {
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }

    #[test]
    fn ctrl_backspace_esc_and_secondary_inputs_clear_cleanly()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();

        // Ctrl+Backspace deletes by word/segment
        app.on_key_down(hwnd, b'F' as u16, true);
        for ch in "foo bar".chars() {
            app.on_char(hwnd, ch);
        }
        app.on_key_down(hwnd, 0x08, true);
        assert_eq!(app.state.search_query, "foo ");
        app.on_key_down(hwnd, 0x08, true);
        assert_eq!(app.state.search_query, "");

        // First Esc clears non-empty search while keeping focus; second Esc unfocuses
        for ch in "node".chars() {
            app.on_char(hwnd, ch);
        }
        app.on_key_down(hwnd, 0x1B, false);
        assert_eq!(app.state.search_query, "");
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|u| u.is_input_focused(FocusedInput::Search))
        );
        app.on_key_down(hwnd, 0x1B, false);
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|u| !u.is_input_focused(FocusedInput::Search))
        );

        // Hunter file input: Ctrl+Backspace on path + Ctrl+A + Delete
        if let Some(ui) = &mut app.ui {
            ui.set_focused_input(FocusedInput::HunterFile);
            ui.hunter_file_input = r"D:\logs\app.log".to_owned();
        }
        app.on_key_down(hwnd, 0x08, true);
        assert_eq!(
            app.ui.as_ref().map(|u| u.hunter_file_input.as_str()),
            Some(r"D:\logs\app.")
        );
        app.on_key_down(hwnd, b'A' as u16, true);
        app.on_key_down(hwnd, 0x2E, false);
        assert_eq!(
            app.ui.as_ref().map(|u| u.hunter_file_input.as_str()),
            Some("")
        );

        // Ctrl+K command palette: Ctrl+A + typing replaces all
        app.on_key_down(hwnd, b'K' as u16, true);
        assert!(app.ui.as_ref().is_some_and(|u| u.palette_open));
        for ch in "kill :8080".chars() {
            app.on_char(hwnd, ch);
        }
        app.on_key_down(hwnd, b'A' as u16, true);
        app.on_char(hwnd, 'e');
        assert_eq!(app.ui.as_ref().map(|u| u.palette_input.as_str()), Some("e"));
        Ok(())
    }

    #[test]
    fn filter_and_search_clear_hidden_selection_and_block_delete()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::Arc;
        use velt_core::{ProcessCategory, SystemSnapshot, SystemSummary};
        use velt_state::ProcessFilter;

        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();

        let snap = Arc::new(SystemSnapshot {
            timestamp_ms: 1,
            processes: vec![
                make_proc(1001, "alpha.exe", ProcessCategory::App),
                make_proc(1002, "svchost.exe", ProcessCategory::Windows),
            ],
            summary: SystemSummary::default(),
            ports: Vec::new(),
        });
        app.state.apply_snapshot(snap);

        // Selecting a visible process and switching filter hides it and clears selection.
        app.state.select_process(1001);
        assert!(app.is_pid_visible(1001));
        app.state.filter = ProcessFilter::System;
        app.clear_selection_if_hidden();
        assert_eq!(app.state.selected_pid(), None);

        // Searching for another process hides a stale selected_pid and Del refuses to act on it.
        app.state.filter = ProcessFilter::All;
        app.state.select_process(1001);
        app.on_key_down(hwnd, b'F' as u16, true);
        for ch in "svchost".chars() {
            app.on_char(hwnd, ch);
        }
        assert_eq!(app.state.selected_pid(), None);

        // Even if selected_pid were manually set to a hidden PID, pressing Del clears it safely.
        if let Some(ui) = &mut app.ui {
            ui.clear_text_focus();
            ui.set_active_tab(ActiveTab::Processes);
        }
        app.state.select_process(1001);
        assert!(!app.is_pid_visible(1001));
        app.on_key_down(hwnd, 0x2E, false);
        assert_eq!(app.state.selected_pid(), None);

        let old = velt_core::ProcessKey::new(1001, 100);
        let mut reused = make_proc(1001, "replacement.exe", ProcessCategory::App);
        reused.create_time += 1;
        let key = velt_core::ProcessKey::from(&reused);
        app.state.paused = true;
        app.state.apply_snapshot(Arc::new(SystemSnapshot {
            timestamp_ms: 1000,
            processes: vec![reused],
            summary: Default::default(),
            ports: Vec::new(),
        }));
        actions::dispatch(&mut app, hwnd, &UiAction::RevealAnomaly(old));
        assert_eq!(app.state.selected_pid(), None);
        assert!(app.state.paused);
        actions::dispatch(&mut app, hwnd, &UiAction::RevealAnomaly(key));
        assert_eq!(
            app.state.selected_process,
            Some((key.pid, key.create_time as i64))
        );
        assert!(!app.state.paused);
        assert_eq!(app.state.mode, ViewMode::Pro);
        assert!(
            app.ui
                .as_ref()
                .is_some_and(|ui| ui.drawer_open && ui.active_tab == ActiveTab::Processes)
        );
        assert!(app.state.visible_rows().iter().any(|r| r.pid == key.pid));
        Ok(())
    }

    #[test]
    fn rule_memory_escape_keeps_search_and_save_errors_survive_other_toasts()
    -> windows::core::Result<()> {
        velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        app.state.search_query = "worker".into();
        app.ui
            .as_mut()
            .unwrap()
            .set_focused_input(FocusedInput::RuleMemory);
        app.on_key_down(HWND::default(), 0x1B, false);
        assert_eq!(app.state.search_query, "worker");
        assert!(!app.ui.as_ref().unwrap().has_focused_text_input());
        app.pill_shared.borrow_mut().settings_save_failed = true;
        app.pending_toast
            .lock()
            .unwrap()
            .ready
            .push_back("已完成".into());
        app.on_snapshot_ready(HWND::default());
        let ui = app.ui.as_mut().unwrap();
        assert_eq!(ui.status_toast.as_deref(), Some("已完成"));
        ui.clear_toast();
        ui.tick_animations(&app.state);
        assert!(
            ui.status_toast
                .as_deref()
                .is_some_and(|s| s.contains("设置未能保存"))
        );
        Ok(())
    }

    #[test]
    fn memory_clean_in_flight_guard_and_queue_prevent_concurrent_overwrite() {
        let flag = Arc::new(AtomicBool::new(false));
        let guard = CleanInFlightGuard::try_acquire(&flag);
        assert!(guard.is_some());
        assert!(CleanInFlightGuard::try_acquire(&flag).is_none());
        drop(guard);
        assert!(CleanInFlightGuard::try_acquire(&flag).is_some());

        let gentle = MemoryCleanTargets::gentle();
        assert!(gentle.working_sets);
        assert!(!gentle.modified_page_list);
        assert!(!gentle.standby_list);
    }

    #[test]
    fn custom_accent_persists_across_theme_toggles_and_follow_system() -> windows::core::Result<()>
    {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();
        let hex = 0xE11D48u32;
        {
            let mut st = app.pill_shared.borrow_mut();
            st.settings.accent_color = AccentColor::Custom as u8;
            st.settings.custom_accent_hex = Some(hex);
            st.settings.theme_dark = false;
            st.settings.theme_follow_system = false;
        }
        app.sync_theme(hwnd);
        let expected_light =
            Theme::with_custom_accent(ThemeMode::Light, AccentColor::Custom, Some(hex));
        let expected_dark =
            Theme::with_custom_accent(ThemeMode::Dark, AccentColor::Custom, Some(hex));
        assert_eq!(
            app.ui.as_ref().unwrap().theme.accent.r,
            expected_light.accent.r
        );

        actions::dispatch(&mut app, hwnd, &UiAction::SetThemeDark(true));
        let ui = app.ui.as_ref().unwrap();
        assert_eq!(ui.theme.mode, ThemeMode::Dark);
        assert!(!ui.theme_follow_system);
        assert_eq!(ui.theme.accent.r, expected_dark.accent.r);
        assert_eq!(ui.theme.accent.g, expected_dark.accent.g);
        assert_eq!(ui.theme.accent.b, expected_dark.accent.b);

        app.execute_palette_command("theme light");
        let ui = app.ui.as_ref().unwrap();
        assert_eq!(ui.theme.mode, ThemeMode::Light);
        assert_eq!(ui.theme.accent.r, expected_light.accent.r);

        actions::dispatch(&mut app, hwnd, &UiAction::SetThemeFollowSystem);
        app.sync_theme_with_system_override(hwnd, Some(Some(true)));
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.theme_follow_system);
        assert_eq!(ui.theme.mode, ThemeMode::Dark);
        assert_eq!(ui.theme.accent.r, expected_dark.accent.r);
        assert!(!app.pill_shared.borrow().settings.theme_dark);

        app.sync_theme_with_system_override(hwnd, Some(Some(false)));
        let ui = app.ui.as_ref().unwrap();
        assert!(ui.theme_follow_system);
        assert_eq!(ui.theme.mode, ThemeMode::Light);
        assert_eq!(ui.theme.accent.r, expected_light.accent.r);
        Ok(())
    }

    #[test]
    fn history_subscription_publishes_only_when_history_view_is_visible()
    -> windows::core::Result<()> {
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        app.ui = Some(VeltUi::new(96)?);
        let queue = Arc::new(MaintenanceQueue::default());
        app.maintenance = Some(queue.clone());
        let hwnd = HWND::default();

        // Switching to Performance (default CPU sub-view) must not request history.
        app.select_tab(ActiveTab::Performance);
        assert!(matches!(queue.recv(), Maintenance::History(None)));

        // Switching to Performance -> History subscribes for the current page generation.
        actions::dispatch(
            &mut app,
            hwnd,
            &UiAction::SelectMetric(velt_ui::PerfMetric::History),
        );
        let page = app.ui.as_ref().unwrap().page_generation;
        assert!(matches!(queue.recv(), Maintenance::History(Some(p)) if p == page));

        // Hiding to tray unsubscribes and clears UI history points.
        app.ui
            .as_mut()
            .unwrap()
            .set_history(Arc::from([HistoryPoint {
                timestamp_secs: 1_700_000_000,
                cpu_percent: 12.0,
                memory_percent: 34.0,
                disk_kbps: 0,
                net_kbps: Some(0),
                top_processes: Default::default(),
            }]));
        app.on_hidden_to_tray();
        assert!(matches!(queue.recv(), Maintenance::History(None)));
        assert!(app.ui.as_ref().unwrap().history_points.is_empty());

        // Restoring from tray re-subscribes because Performance -> History is still selected.
        app.on_shown_from_tray(hwnd);
        assert!(matches!(queue.recv(), Maintenance::History(Some(p)) if p == page));

        // Leaving History sub-view unsubscribes again.
        actions::dispatch(
            &mut app,
            hwnd,
            &UiAction::SelectMetric(velt_ui::PerfMetric::Cpu),
        );
        assert!(matches!(queue.recv(), Maintenance::History(None)));
        Ok(())
    }

    #[test]
    fn update_check_records_timestamp_defers_popup_when_hidden_and_respects_skip()
    -> windows::core::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "velt_update_flow_test_{}_{}",
            std::process::id(),
            now_unix_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut app = VeltApp::new_with_data_dir(None, None, None, Some(&dir));
        app.ui = Some(VeltUi::new(96)?);
        let hwnd = HWND::default();

        let info = ReleaseInfo {
            tag_name: "v0.2.9".to_owned(),
            html_url: "https://github.com/XingLingQAQ/Velt/releases/tag/v0.2.9".to_owned(),
            body_summary: "优化更新中心与图标".to_owned(),
            download_url: Some(
                "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/velt-v0.2.9-x64.exe"
                    .to_owned(),
            ),
            sha256sums_url: Some(
                "https://github.com/XingLingQAQ/Velt/releases/download/v0.2.9/SHA256SUMS.txt"
                    .to_owned(),
            ),
            asset_size_bytes: Some(5_033_164),
            published_at: Some("2026-12-12T01:40:00Z".to_owned()),
            prerelease: Some(false),
            is_newer: true,
        };
        app.update_tx
            .send(UpdateWorkerMsg::Checked {
                reason: UpdateCheckReason::Startup,
                completed_at: 1_765_504_242,
                result: Ok(info.clone()),
            })
            .unwrap();
        app.on_snapshot_ready(hwnd);

        // Timestamp persisted & synced, popup deferred because HWND is null (hidden).
        assert_eq!(
            app.ui.as_ref().unwrap().last_update_check,
            Some(1_765_504_242)
        );
        assert!(!app.ui.as_ref().unwrap().update_popup_visible);
        assert_eq!(app.pending_update_popup_tag.as_deref(), Some("v0.2.9"));
        let saved = velt_core::load_settings_from(&dir.join("settings.json"));
        assert_eq!(saved.last_update_check, Some(1_765_504_242));

        // Showing from tray pops up the pending notification.
        app.on_shown_from_tray(hwnd);
        assert!(app.ui.as_ref().unwrap().update_popup_visible);
        assert_eq!(app.pending_update_popup_tag, None);

        // Skipping version persists skipped_version and closes popup.
        actions::dispatch(&mut app, hwnd, &UiAction::SkipUpdateVersion);
        assert!(!app.ui.as_ref().unwrap().update_popup_visible);
        let saved = velt_core::load_settings_from(&dir.join("settings.json"));
        assert_eq!(saved.skipped_version.as_deref(), Some("v0.2.9"));

        // Re-checking a skipped version suppresses auto popup while keeping Available status.
        app.update_tx
            .send(UpdateWorkerMsg::Checked {
                reason: UpdateCheckReason::Startup,
                completed_at: 1_765_504_300,
                result: Ok(info),
            })
            .unwrap();
        app.on_snapshot_ready(hwnd);
        assert!(!app.ui.as_ref().unwrap().update_popup_visible);
        assert_eq!(app.pending_update_popup_tag, None);
        assert!(matches!(
            &app.ui.as_ref().unwrap().update_status,
            UpdateStatus::Available { skipped: true, .. }
        ));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn onboarding_startup_trigger_and_completion_persistence() -> windows::core::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "velt_onboarding_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let settings_path = dir.join("settings.json");

        // 1. Fresh install (Missing settings.json) -> should open onboarding.
        let mut app = VeltApp::new(None, None, None);
        app.data_dir = Some(dir.clone());
        app.pill_shared.borrow_mut().data_dir = Some(dir.clone());
        let missing = velt_core::load_settings_checked_from(&settings_path);
        assert!(matches!(
            missing,
            velt_core::SettingsLoadOutcome::Missing(_)
        ));
        app.pill_shared.borrow_mut().apply_loaded_settings(missing);
        assert!(app.pill_shared.borrow().should_open_onboarding());

        // 2. Legacy upgrade (existing settings.json without onboarding_completed) -> must NOT open.
        std::fs::write(&settings_path, r#"{"sample_interval_ms": 1000}"#).unwrap();
        let legacy = velt_core::load_settings_checked_from(&settings_path);
        assert!(matches!(legacy, velt_core::SettingsLoadOutcome::Loaded(_)));
        app.pill_shared.borrow_mut().apply_loaded_settings(legacy);
        assert!(!app.pill_shared.borrow().should_open_onboarding());

        // 3. Explicit onboarding_completed: false -> opens, and CompleteOnboarding / SkipOnboarding persists true.
        std::fs::write(&settings_path, r#"{"onboarding_completed": false}"#).unwrap();
        let explicit = velt_core::load_settings_checked_from(&settings_path);
        app.pill_shared.borrow_mut().apply_loaded_settings(explicit);
        assert!(app.pill_shared.borrow().should_open_onboarding());

        let mut ui = VeltUi::new(96)?;
        ui.open_onboarding();
        app.ui = Some(ui);
        let hwnd = HWND::default();

        actions::dispatch(&mut app, hwnd, &UiAction::OnboardingNextStep);
        assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 1);
        assert!(app.ui.as_ref().unwrap().onboarding_open);

        actions::dispatch(&mut app, hwnd, &UiAction::OnboardingPrevStep);
        assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 0);

        actions::dispatch(&mut app, hwnd, &UiAction::SkipOnboarding);
        assert!(!app.ui.as_ref().unwrap().onboarding_open);
        assert!(app.pill_shared.borrow().settings.onboarding_completed);
        let reloaded = velt_core::load_settings_checked_from(&settings_path);
        assert!(reloaded.into_settings().onboarding_completed);

        // 4. Re-running from Settings re-opens onboarding, and CompleteOnboarding closes cleanly.
        actions::dispatch(&mut app, hwnd, &UiAction::OpenOnboarding);
        assert!(app.ui.as_ref().unwrap().onboarding_open);
        assert_eq!(app.ui.as_ref().unwrap().onboarding_step, 0);
        actions::dispatch(&mut app, hwnd, &UiAction::CompleteOnboarding);
        assert!(!app.ui.as_ref().unwrap().onboarding_open);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
