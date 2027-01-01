//! Velt Task Manager desktop binary wiring `velt-core`, `velt-state`, `velt-win32`, and `velt-ui`.

#![windows_subsystem = "windows"]

mod actions;
mod app_ctor;
mod app_input;
mod app_runtime;
mod app_tasks;
mod app_widgets;
mod maintenance;
mod pill_handler;
#[cfg(feature = "plus")]
mod service;
mod window_handler;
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
    CloseBehavior, CoreError, DiskSmartHealth, HistoryPoint, HistoryStore, IconPixels,
    IfeoChangeError, IfeoRegistration, IfeoRemoveOutcome, MAX_CLEAN_LOG_ENTRIES,
    MemoryCleanLogEntry, MemoryCleanMode, MemoryCleanReport, MemoryCleanTargets, PaletteCommand,
    ReleaseInfo, RuleEvaluator, ServiceInfo, ServiceOp, TaskbarDockSide, TrustReport, UpdatePolicy,
    VeltSettings, WaitChainReport, WatchdogRule, analyze_process_wait_chain,
    check_latest_release_for, download_and_apply_update, extract_exe_icon, find_lockers_for_paths,
    flush_dns_cache, inspect_process, inspect_process_for_instance,
    inspect_process_handles_for_instance, inspect_process_modules_for_instance,
    inspect_process_threads_for_instance, is_elevated, is_taskmgr_replaced, list_listening_ports,
    list_services, list_startup_items, list_user_sessions, load_clean_history, load_rules,
    normalize_lock_path, now_unix_secs, parse_lock_paths, parse_palette_command,
    parse_physical_drive_index, query_memory_overview, query_system_dark_mode,
    query_system_taskbar_dark_mode, query_taskmgr_replacement, remove_taskmgr_replacement,
    restart_service, resume_process_for_instance, save_clean_history, save_rules,
    set_taskmgr_replacement, start_service, stop_service, suspend_process_for_instance,
    sync_run_at_startup_if_needed, sync_taskmgr_replacement_if_needed,
    terminate_process_for_instance, top5_from_processes, trim_current_working_set,
    verify_process_trust,
};
use velt_state::{AppState, CollectorLoop, DrawerTab, SharedSnapshot, ViewMode};
use velt_ui::menu::{POPUP_MENU_WIDTH, PopupMenuEntry, PopupMenuView};
use velt_ui::painter::RenderPreference;
use velt_ui::pill::{
    FloatingPillView, PillAnchor, PillDisplayConfig, PillFace, PillStyle, PillTransition,
    TaskbarDisplayConfig, TaskbarFace, TaskbarFrame, TaskbarTransition, pill_dimensions_for_theme,
    pill_window_radius, taskbar_dimensions_for_theme,
};
use velt_ui::theme::{AccentColor, Theme, ThemeId, ThemeMode};
use velt_ui::{
    ActiveTab, DoubleClickAction, FocusedInput, HunterLockRow, HunterMode, ToastTone, UiAction,
    UpdateStatus, VeltUi,
};
use velt_win32::{
    CursorKind, PillHandler, PopupMenuHandler, SingleInstanceGuard, TaskbarDockLayout,
    TaskbarDockSide as Win32DockSide, TaskbarTarget, TaskbarTopmostGuard, TrayIconStyle,
    TrayMenuCmd, TrayMenuState, WindowBounds, WindowConfig, WindowHandler,
    acquire_single_instance_checked, activate_existing_instance, apply_pill_region,
    begin_window_spy, close_and_wait_takeover, close_window, compute_taskbar_dock_layout,
    copy_to_clipboard_if_current, create_pill_window, end_window_spy_instance_at_cursor,
    ensure_above_taskbar, existing_instance_pid, force_close_window, get_window_bounds,
    hide_to_tray, init_dpi_awareness, invalidate, is_foreground_fullscreen_any, is_shift_down,
    is_window_maximized, launch_native_taskmgr, open_file_location, pick_files_dialog,
    pick_folder_dialog, pick_open_json_dialog, pick_save_csv_dialog, pick_save_json_dialog,
    pick_startup_file_dialog, post_deferred_init, post_icon_ready, post_snapshot_ready,
    read_from_clipboard_checked, relaunch_elevated_with_args, release_capture,
    restore_and_focus_window, run_elevated_helper_and_wait, run_window, set_animation_timer,
    set_capture, set_caret_timer, set_pill_click_through, set_pill_opacity, set_pill_visible,
    set_window_dark_mode, set_window_topmost, show_message_box, show_popup_menu,
    sync_floating_pill_position, sync_pill_exact_rect, sync_taskbar_pill_rect,
    taskbar_monitor_count, toggle_main_window_visibility, toggle_maximize_window,
    update_tray_icon_metrics,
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

type PendingCleanQueue = Arc<Mutex<Vec<(CleanTrigger, MemoryCleanReport, bool)>>>;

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
    pill_transition: Option<PillTransition>,
    taskbar_transition: Option<TaskbarTransition>,
    taskbar_frame: Option<TaskbarFrame>,
    pill_placement: Option<FloatingPlacement>,
    pill_frame_at: Option<std::time::Instant>,
    widget_motion_enabled: bool,
    cpu_pct: Option<f32>,
    mem_pct: f32,
    mem_used_bytes: u64,
    rx_bps: Option<u64>,
    tx_bps: Option<u64>,
    gpu_pct: Option<f32>,
    npu_pct: Option<f32>,
    disk_pct: Option<f32>,
    temp_celsius: Option<u32>,
    #[cfg(feature = "plus")]
    power_watts: Option<f32>,
    #[cfg(feature = "plus")]
    fan_rpm: Option<u32>,
    #[cfg(feature = "plus")]
    fan_percent: Option<u8>,
    cpu_spark: [f32; 16],
    pill_hwnd: Option<HWND>,
    taskbar_hwnd: Option<HWND>,
    taskbar_topmost_guard: TaskbarTopmostGuard,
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
        self.replace_settings(outcome.into_settings());
        velt_core::i18n::apply_language_setting(self.settings.language);
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.settings_dirty = false;
        self.settings_unwritten = false;
        self.settings_save_failed = false;
    }

    fn replace_settings(&mut self, settings: VeltSettings) {
        self.settings = settings;
        self.pill_transition = None;
        self.taskbar_transition = None;
        self.taskbar_frame = None;
        self.pill_placement = None;
        self.pill_frame_at = None;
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
        let post = move |queue: &PendingCleanQueue, result| {
            queue.lock().unwrap_or_else(|e| e.into_inner()).push(result);
            if raw_main != 0 {
                post_snapshot_ready(raw_main);
            }
        };
        let failed = move |message: String| {
            (
                source,
                MemoryCleanReport {
                    mode: MemoryCleanMode::Gentle,
                    before_used: 0,
                    after_used: 0,
                    freed_bytes: 0,
                    before_pct: 0,
                    after_pct: 0,
                    elevated_needed: false,
                    message,
                },
                false,
            )
        };
        let queue = pending_clean.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("velt-widget-clean".into())
            .spawn(move || {
                let _guard = guard;
                let outcome = std::panic::catch_unwind(|| {
                    velt_core::clean_system_memory_with_targets_status(
                        MemoryCleanMode::Gentle,
                        MemoryCleanTargets::gentle(),
                    )
                });
                let receipt = match outcome {
                    Ok((report, ok)) => (source, report, ok),
                    Err(_) => failed(
                        velt_core::i18n::strings()
                            .app
                            .bg_task_interrupted
                            .to_owned(),
                    ),
                };
                post(&queue, receipt);
            })
        {
            post(
                &pending_clean,
                failed(format!(
                    "{}: {error}",
                    velt_core::i18n::strings().app.bg_task_interrupted
                )),
            );
        }
    }
}

fn sync_pills_layout(shared: &Rc<RefCell<PillShared>>) {
    sync_floating_pill_layout(shared);
    sync_taskbar_display_layout(shared);
}

#[derive(Clone, Copy)]
struct FloatingPlacement {
    anchor: PillAnchor,
    origin: (i32, i32),
}

impl FloatingPlacement {
    fn capture(hwnd: HWND, snap: bool, default_pos: bool) -> Option<Self> {
        let b = get_window_bounds(hwnd)?;
        let work = velt_win32::pill_work_area(hwnd)?;
        let near = |gap: i32| (0..=18).contains(&gap);
        let anchor = PillAnchor {
            right: default_pos || snap && near(work.right - (b.x + b.w)) && !near(b.x - work.left),
            bottom: default_pos || snap && near(work.bottom - (b.y + b.h)) && !near(b.y - work.top),
        };
        Some(Self {
            origin: (
                b.x + if anchor.right { b.w } else { 0 },
                b.y + if anchor.bottom { b.h } else { 0 },
            ),
            anchor,
        })
    }

    fn window_origin(self, width: i32, height: i32) -> (i32, i32) {
        (
            self.origin.0 - if self.anchor.right { width } else { 0 },
            self.origin.1 - if self.anchor.bottom { height } else { 0 },
        )
    }
}

impl PillShared {
    fn pill_face(&self, theme: Theme) -> PillFace {
        PillFace::new(
            theme,
            pill_cfg_from_settings(&self.settings),
            self.gpu_pct.is_some(),
            self.disk_pct.is_some(),
        )
    }

    fn begin_pill_motion(
        &mut self,
        from: PillFace,
        to: PillFace,
        now: std::time::Instant,
        delay: std::time::Duration,
    ) {
        if let Some(hwnd) = self.pill_hwnd
            && self.settings.floating_pill_enabled
            // SAFETY: The handle belongs to the app and is queried on the UI thread.
            && unsafe { IsWindowVisible(hwnd).as_bool() }
            && self.widget_motion_enabled
            && !velt_win32::pill_is_dragging(hwnd)
        {
            if self.pill_placement.is_none() {
                self.pill_placement = FloatingPlacement::capture(
                    hwnd,
                    self.settings.floating_pill_snap_edge,
                    self.settings.floating_pill_pos.is_none(),
                );
            }
            self.pill_transition = Some(PillTransition::new(
                from,
                to,
                self.pill_transition.zip(self.pill_frame_at),
                now,
                delay,
            ));
        } else {
            self.pill_transition = None;
        }
    }
}

fn set_floating_style(shared: &Rc<RefCell<PillShared>>, style: u8) {
    let (main, moving) = {
        let mut st = shared.borrow_mut();
        let style = style.min(3);
        if st.settings.floating_pill_style == style {
            return;
        }
        let from = st.pill_face(st.theme);
        st.settings.floating_pill_style = style;
        let to = st.pill_face(st.theme);
        st.begin_pill_motion(
            from,
            to,
            std::time::Instant::now(),
            std::time::Duration::ZERO,
        );
        st.save_settings();
        (st.main_hwnd, st.pill_transition.is_some())
    };
    if let Some(main) = main {
        if moving {
            set_animation_timer(main, true);
        }
        invalidate(main);
    }
    sync_floating_pill_layout(shared);
}

/// Only called for enabled widgets with a valid layout. Windows discards moves
/// made while minimized when it restores the previous normal rectangle.
fn sync_widget_window(
    hwnd: HWND,
    layout: impl FnOnce(),
    fullscreen_covers: impl FnOnce(HWND) -> bool,
) -> bool {
    // SAFETY: the widget is owned by this UI thread. Leave ordinary hidden
    // windows hidden until the destination monitor has been checked.
    if unsafe { IsIconic(hwnd).as_bool() } {
        set_pill_visible(hwnd, true);
    }
    layout();
    let visible = !fullscreen_covers(hwnd);
    set_pill_visible(hwnd, visible);
    if visible {
        invalidate(hwnd);
    }
    visible
}

fn sync_floating_pill_layout(shared: &Rc<RefCell<PillShared>>) {
    let (enabled, auto_hide, click_through, main_hwnd, ph) = {
        let st = shared.borrow();
        (
            st.settings.floating_pill_enabled,
            st.settings.floating_pill_auto_hide_fullscreen,
            st.settings.pill_click_through,
            st.main_hwnd,
            st.pill_hwnd,
        )
    };
    let Some(ph) = ph else {
        return;
    };
    if !enabled {
        let mut st = shared.borrow_mut();
        st.pill_transition = None;
        st.pill_frame_at = None;
        drop(st);
        set_pill_visible(ph, false);
        return;
    }
    set_pill_click_through(ph, click_through);
    sync_widget_window(
        ph,
        || layout_floating_pill(shared, ph, std::time::Instant::now()),
        |widget| {
            auto_hide && main_hwnd.is_some_and(|mh| velt_win32::fullscreen_covers_pill(mh, widget))
        },
    );
}

/// Resize only on layout changes. WM_PAINT never moves a window under the pointer.
fn layout_floating_pill(shared: &Rc<RefCell<PillShared>>, hwnd: HWND, now: std::time::Instant) {
    if velt_win32::pill_is_dragging(hwnd) {
        return;
    }
    let (face, saved, placement, transition) = {
        let st = shared.borrow();
        (
            st.pill_face(st.theme),
            st.settings.floating_pill_pos,
            st.pill_placement,
            st.pill_transition.filter(|t| t.is_active(now)),
        )
    };
    let scale = window_scale(hwnd);
    let pixels = |v: f32| (v * scale).round() as i32;
    let canvas = transition.map_or(face.size, |t| t.canvas_size());
    let (w, h) = (pixels(canvas.0), pixels(canvas.1));
    if let Some(place) = placement.filter(|_| saved.is_some() || transition.is_some()) {
        let (mut x, mut y) = place.window_origin(w, h);
        if let Some(work) = velt_win32::pill_work_area(hwnd) {
            x = x.clamp(work.left, (work.right - w).max(work.left));
            y = y.clamp(work.top, (work.bottom - h).max(work.top));
        }
        sync_pill_exact_rect(hwnd, x, y, w, h, false);
    } else {
        sync_floating_pill_position(hwnd, w, h, saved);
    }
    if transition.is_some() {
        advance_floating_pill_frame(shared, hwnd, now);
    } else {
        {
            let mut st = shared.borrow_mut();
            st.pill_frame_at = None;
            if saved.is_none() {
                // The default edge is relative to the current work area, not a
                // permanent screen coordinate captured by the last animation.
                st.pill_placement = None;
            }
        }
        apply_pill_region(
            hwnd,
            w,
            h,
            pixels(pill_window_radius(&face.cfg, &face.theme, face.size.1)),
        );
    }
}

/// Update the clip and the painter's timestamp together, before invalidating the widget.
fn advance_floating_pill_frame(
    shared: &Rc<RefCell<PillShared>>,
    hwnd: HWND,
    now: std::time::Instant,
) {
    let (tr, anchor) = {
        let st = shared.borrow();
        let Some(tr) = st.pill_transition else { return };
        (
            tr,
            st.pill_placement
                .map_or_else(PillAnchor::default, |p| p.anchor),
        )
    };
    let Some(bounds) = get_window_bounds(hwnd) else {
        return;
    };
    let scale = window_scale(hwnd);
    let pixels = |v: f32| (v * scale).round() as i32;
    let (size, radius) = tr.shell_geometry(now);
    let (w, h) = (pixels(size.0).min(bounds.w), pixels(size.1).min(bounds.h));
    let (x, y) = (
        if anchor.right { bounds.w - w } else { 0 },
        if anchor.bottom { bounds.h - h } else { 0 },
    );
    shared.borrow_mut().pill_frame_at = Some(now);
    velt_win32::apply_animated_pill_region(hwnd, x, y, w, h, pixels(radius));
}
fn sync_taskbar_display_layout(shared: &Rc<RefCell<PillShared>>) {
    let (enabled, auto_hide, dock_side, has_gpu, has_disk, theme, monitor, main_hwnd, th) = {
        let st = shared.borrow();
        (
            st.settings.taskbar_display_enabled,
            st.settings.taskbar_display_auto_hide_fullscreen,
            st.settings.taskbar_display_side,
            st.gpu_pct.is_some(),
            st.disk_pct.is_some(),
            st.theme,
            st.settings.taskbar_display_monitor,
            st.main_hwnd,
            st.taskbar_hwnd,
        )
    };
    let Some(th) = th else {
        shared.borrow_mut().taskbar_topmost_guard.clear();
        return;
    };
    if !enabled {
        let mut st = shared.borrow_mut();
        st.taskbar_vertical = false;
        st.taskbar_transition = None;
        st.taskbar_frame = None;
        st.taskbar_topmost_guard.clear();
        drop(st);
        set_pill_visible(th, false);
        return;
    }
    let Some(tray) = TaskbarTarget::resolve(monitor) else {
        shared.borrow_mut().taskbar_topmost_guard.clear();
        set_pill_visible(th, false);
        return;
    };
    let is_vertical = tray.geometry.is_vertical();
    let tb_cfg = {
        let mut st = shared.borrow_mut();
        st.taskbar_vertical = is_vertical;
        taskbar_cfg_from_settings(&st.settings, is_vertical, st.taskbar_dark)
    };
    set_pill_click_through(th, false);
    let scale = tray.dpi as f32 / 96.0;
    // The widget asks Explorer's dock planner for room for both readout layouts.
    // Constrained slots still use the regular fit-to-slot layout.
    let target = taskbar_dimensions_for_theme(&theme, &tb_cfg, has_gpu, has_disk);
    let (tw_f, th_f) = shared.borrow().taskbar_transition.map_or(target, |tr| {
        tr.include_dock_sizes(target, &tb_cfg, has_gpu, has_disk)
    });
    let tw = (tw_f * scale).round() as i32;
    let th_px = (th_f * scale).round() as i32;
    let win32_side = match dock_side {
        TaskbarDockSide::Left => Win32DockSide::Left,
        TaskbarDockSide::Center => Win32DockSide::Center,
        TaskbarDockSide::Right => Win32DockSide::Right,
    };
    let plan = compute_taskbar_dock_layout(&tray.geometry, tw, th_px, None, win32_side);
    let visible = sync_taskbar_rect(shared, plan, scale, |widget| {
        auto_hide && main_hwnd.is_some_and(|mh| velt_win32::fullscreen_covers_pill(mh, widget))
    });
    if visible {
        shared
            .borrow_mut()
            .taskbar_topmost_guard
            .sync(th, tray.hwnd);
        ensure_above_taskbar(th, tray.hwnd);
    } else {
        shared.borrow_mut().taskbar_topmost_guard.clear();
    }
}

fn sync_taskbar_rect(
    shared: &Rc<RefCell<PillShared>>,
    plan: Option<TaskbarDockLayout>,
    scale: f32,
    fullscreen_covers: impl FnOnce(HWND) -> bool,
) -> bool {
    let (th, vertical) = {
        let st = shared.borrow();
        (st.taskbar_hwnd, st.taskbar_vertical)
    };
    let Some(th) = th else {
        return false;
    };
    match plan {
        Some(TaskbarDockLayout::Single { rect: (x, y, w, h) })
        | Some(TaskbarDockLayout::Split {
            left: (x, y, w, h), ..
        }) => {
            let radius = if vertical {
                (10.0 * scale).round() as i32
            } else {
                h / 2
            };
            sync_widget_window(
                th,
                || {
                    sync_taskbar_pill_rect(th, x, y, w, h);
                    apply_pill_region(th, w, h, radius);
                },
                fullscreen_covers,
            )
        }
        None => {
            set_pill_visible(th, false);
            false
        }
    }
}

fn theme_identity_changed(a: &Theme, b: &Theme) -> bool {
    a.id != b.id
        || a.mode != b.mode
        || a.accent_color != b.accent_color
        || a.custom_accent_hex != b.custom_accent_hex
}

struct AppPillHandler {
    shared: Rc<RefCell<PillShared>>,
    view: Option<FloatingPillView>,

    role: PillRole,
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

struct PressedAction {
    action: UiAction,
    process: Option<(u32, i64)>,
    page: u64,
    session: Option<velt_core::UserSession>,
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
    working_directory: Option<velt_core::WorkingDirectory>,
    threads: Vec<velt_core::ThreadInfo>,
    modules: Vec<velt_core::ModuleInfo>,
    #[cfg(feature = "plus")]
    protection: Option<velt_core::plus::ProcessProtectionInfo>,
    #[cfg(feature = "plus")]
    privileges: Vec<velt_core::plus::ProcessPrivilegeInfo>,
}

impl DetailData {
    fn query((pid, create_time, tab, page): (u32, i64, DrawerTab, u64)) -> Self {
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
            working_directory: None,
            threads: Vec::new(),
            modules: Vec::new(),
            #[cfg(feature = "plus")]
            protection: None,
            #[cfg(feature = "plus")]
            privileges: Vec::new(),
        };
        if !exited {
            #[cfg(feature = "plus")]
            let expected_ct_u64 = expected_create_time.map(|ct| ct as u64);
            #[cfg(feature = "plus")]
            {
                result.protection =
                    actions::plus::query_process_protection_prefer_service(pid, expected_ct_u64);
            }
            match tab {
                DrawerTab::Overview => {
                    // This optional field needs more rights than basic process details.
                    // A denial must not hide the executable or block future detail refreshes.
                    result.working_directory = Some(match result.issue {
                        Some(ReadIssue::Denied) => velt_core::WorkingDirectory::AccessDenied,
                        Some(ReadIssue::Temporary) => velt_core::WorkingDirectory::Unavailable,
                        None => velt_core::inspect_working_directory(velt_core::ProcessKey::new(
                            pid,
                            create_time,
                        )),
                    });
                }
                #[cfg(feature = "plus")]
                DrawerTab::Privileges => {
                    result.privileges =
                        actions::plus::list_process_privileges_prefer_service(pid, expected_ct_u64);
                }
                #[cfg(not(feature = "plus"))]
                DrawerTab::Privileges => {}
                DrawerTab::Scheduling => {}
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
    }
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
#[cfg(feature = "plus")]
type ProtectionWorker =
    QueryWorker<Vec<(u32, i64)>, Vec<(u32, i64, velt_core::plus::ProcessProtectionInfo)>>;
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
    ready: VecDeque<(ToastTone, String)>,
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
    fn finish(&mut self, id: u64, (tone, message): (ToastTone, String)) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if !message.is_empty() {
            self.ready.push_back((tone, format!("#{id} · {message}")));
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
    #[cfg(feature = "plus")]
    plus_etw_worker: Option<QueryWorker<actions::plus::PlusEtwCmd, actions::plus::PlusEtwResult>>,
    #[cfg(feature = "plus")]
    plus_etw_backend: Option<actions::plus::EtwBackend>,
    #[cfg(feature = "plus")]
    plus_audit_worker: Option<QueryWorker<velt_ui::PlusAuditView, actions::plus::PlusAuditResult>>,
    #[cfg(feature = "plus")]
    plus_driver_digest_worker: Option<QueryWorker<String, actions::plus::DriverDigestResult>>,
    #[cfg(feature = "plus")]
    plus_driver_digest_pending: Option<String>,
    #[cfg(feature = "plus")]
    plus_sensor_worker: Option<QueryWorker<(), actions::plus::PlusSensorResult>>,
    #[cfg(feature = "plus")]
    plus_service_update_worker: Option<QueryWorker<(), actions::plus::PlusServiceUpdateResult>>,
    #[cfg(feature = "plus")]
    plus_delivery_queue: Option<actions::plus::PlusDeliveryQueue>,
    #[cfg(feature = "plus")]
    plus_pending_deliveries: std::collections::VecDeque<actions::plus::PlusDeliveryJob>,
    #[cfg(feature = "plus")]
    plus_next_delivery_id: u64,
    #[cfg(feature = "plus")]
    plus_pending_test_job_id: Option<u64>,
    #[cfg(feature = "plus")]
    plus_alert_engine: velt_core::plus::AlertEngine,
    #[cfg(feature = "plus")]
    plus_next_rule_id: u64,
    #[cfg(feature = "plus")]
    plus_start_instant: std::time::Instant,
    #[cfg(feature = "plus")]
    plus_detail_dirty: Arc<AtomicBool>,
    #[cfg(feature = "plus")]
    plus_service_accelerated: Arc<std::sync::atomic::AtomicU8>,
    #[cfg(feature = "plus")]
    plus_service_refresh: Arc<AtomicBool>,
    #[cfg(feature = "plus")]
    plus_pawnio_refresh: Arc<AtomicBool>,
    #[cfg(feature = "plus")]
    plus_memory_done: Arc<std::sync::atomic::AtomicU8>,
    #[cfg(feature = "plus")]
    plus_last_sensor_refresh: Option<std::time::Instant>,
    #[cfg(feature = "plus")]
    plus_last_pool_refresh: Option<std::time::Instant>,
    #[cfg(feature = "plus")]
    protection_worker: Option<ProtectionWorker>,
    #[cfg(feature = "plus")]
    plus_last_protection_scan: Option<std::time::Instant>,
    smart_request_seq: u64,
    smart_request_page_gen: u64,
    pending_toast: Arc<Mutex<ActionReceipts>>,
    pending_clipboard: Arc<Mutex<PendingCopy>>,
    pending_clean: PendingCleanQueue,
    clean_in_flight: Arc<AtomicBool>,
    launched_command: Arc<Mutex<Option<String>>>,
    pending_services: Arc<Mutex<Option<()>>>,
    tab_poll_due: Option<(u64, std::time::Instant)>,
    locker_worker: Option<LockerWorker>,
    icon_tx: Option<mpsc::Sender<String>>,
    icon_ready: IconReadyQueue,
    icon_queued: HashSet<String>,
    pill_shared: Rc<RefCell<PillShared>>,
    last_auto_clean: Option<std::time::Instant>,
    // A rejected or failed automatic request gets a short retry delay, never a success timestamp.
    automatic_clean_retry: Option<std::time::Instant>,
    last_watch_save: Option<std::time::Instant>,
    watch_writer: Option<velt_state::ProcessWatchWriter>,
    last_interval_clean: Option<std::time::Instant>,
    fullscreen_throttled: bool,
    collector: Option<CollectorLoop>,
    collector_started: std::time::Instant,
    last_sample_success: Option<std::time::Instant>,
    ui: Option<VeltUi>,
    hwnd: Option<HWND>,
    dpi: u32,
    animating: bool,
    caret_timer_on: bool,
    deferred_start: InitStage,
    start_minimized: bool,
    pressed_action: Option<PressedAction>,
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
    /// Type-to-locate prefix in the Processes list (no search box focus required).
    proc_type_buf: String,
    proc_type_at: Option<std::time::Instant>,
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
        self.pill_shared.borrow_mut().taskbar_topmost_guard.clear();
        #[cfg(feature = "plus")]
        {
            if let Some(queue) = &self.plus_delivery_queue {
                queue.shutdown();
            }
            self.plus_pending_deliveries.clear();
        }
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
        self.detail_worker =
            QueryWorker::start(DetailData::query, move || post_snapshot_ready(raw_hwnd)).ok();
        self.handles_worker = QueryWorker::start(
            |(pid, create_time, page)| {
                let expected_create_time = (create_time > 0).then_some(create_time);
                let res = if let Some(expected) = expected_create_time {
                    velt_core::verify_process_instance(pid, expected)
                        .and_then(|()| list_listening_ports(&[]))
                        .and_then(|ports| {
                            inspect_process_handles_for_instance(pid, Some(expected), &ports)
                        })
                } else {
                    list_listening_ports(&[])
                        .and_then(|ports| inspect_process_handles_for_instance(pid, None, &ports))
                };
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
                    #[cfg(feature = "plus")]
                    {
                        results.push(actions::plus::query_smart_prefer_service(idx));
                    }
                    #[cfg(not(feature = "plus"))]
                    {
                        results.push(velt_core::query_disk_smart_health(idx));
                    }
                }
                (req_id, results)
            },
            move || post_snapshot_ready(raw_hwnd),
        )
        .ok();
        #[cfg(feature = "plus")]
        {
            self.plus_etw_worker = QueryWorker::start(actions::plus::run_etw_command, move || {
                post_snapshot_ready(raw_hwnd)
            })
            .ok();
            self.plus_audit_worker =
                QueryWorker::start(actions::plus::run_audit_query, move || {
                    post_snapshot_ready(raw_hwnd)
                })
                .ok();
            self.plus_driver_digest_worker =
                QueryWorker::start(actions::plus::read_driver_file_digest, move || {
                    post_snapshot_ready(raw_hwnd)
                })
                .ok();
            self.plus_sensor_worker = QueryWorker::start(
                |()| actions::plus::run_sensor_probe(),
                move || post_snapshot_ready(raw_hwnd),
            )
            .ok();
            self.plus_service_update_worker = QueryWorker::start(
                move |()| actions::plus::run_startup_service_update(raw_hwnd),
                move || post_snapshot_ready(raw_hwnd),
            )
            .ok();
            if let Some(worker) = &self.plus_service_update_worker {
                worker.request(());
            }
            self.plus_delivery_queue =
                actions::plus::PlusDeliveryQueue::start(move || post_snapshot_ready(raw_hwnd)).ok();
            self.protection_worker =
                QueryWorker::start(actions::plus::scan_process_protections, move || {
                    post_snapshot_ready(raw_hwnd)
                })
                .ok();
        }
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
                                disk_kbps: s.disk_throughput_available.then_some(
                                    (s.disk_total_bytes_per_sec / 1024).min(u32::MAX as u64) as u32,
                                ),
                                cpu_source: s.cpu_source,
                                net_adapter_luid: s.active_net_adapter_luid,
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
}

fn type_select_process(app: &mut VeltApp, hwnd: HWND, ch: char) -> bool {
    let now = std::time::Instant::now();
    let mut cycle_single = false;
    if ch == '\u{8}' {
        if app.proc_type_buf.pop().is_none() {
            return false;
        }
    } else if !ch.is_control() {
        let fresh = app.proc_type_at.is_none_or(|at| {
            now.saturating_duration_since(at) > std::time::Duration::from_millis(1200)
        });
        cycle_single =
            !fresh && app.proc_type_buf.chars().count() == 1 && app.proc_type_buf.starts_with(ch);
        if fresh || cycle_single {
            app.proc_type_buf.clear();
        }
        app.proc_type_buf.push(ch);
        app.proc_type_at = Some(now);
    } else {
        return false;
    }
    if app.proc_type_buf.is_empty() {
        app.proc_type_at = None;
        return false;
    }
    let prefix = velt_core::to_lowercase_unicode(&app.proc_type_buf);
    let items = app.state.visible_process_items();
    if items.is_empty() {
        return false;
    }
    let selected = app.state.selected_process;
    let current_idx = selected.and_then(|identity| {
        items
            .iter()
            .position(|item| item.focus_key(app.state.mode) == Some(identity))
    });
    let start = if cycle_single {
        current_idx.map_or(0, |idx| idx + 1)
    } else {
        0
    };
    let len = items.len();
    let target = (0..len).find_map(|offset| {
        let idx = (start + offset) % len;
        let item = &items[idx];
        let identity = item.focus_key(app.state.mode)?;
        if !app.state.is_process_live(identity) {
            return None;
        }
        let name = velt_core::to_lowercase_unicode(&item.row.name);
        name.starts_with(&prefix).then_some((idx, identity))
    });
    let Some((idx, identity)) = target else {
        return false;
    };
    app.state.select_process_instance(identity.0, identity.1);
    app.refresh_selected_detail();
    if let Some(ui) = &mut app.ui {
        ui.ensure_row_visible(idx);
    }
    app.ensure_animating(hwnd);
    true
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
// Preserve native Win32 errors without aliasing the helper's small protocol values.
pub(crate) const IFEO_HELPER_WIN32_PREFIX: u32 = 0x8007_0000;
pub(crate) const IFEO_HELPER_VERIFY_WIN32_PREFIX: u32 = 0x8007_0000 | 0x2000_0000;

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

fn should_takeover_elevated_manual_start(
    launch: &LaunchArgs,
    elevated: bool,
    start_minimized: bool,
) -> bool {
    launch == &LaunchArgs::default() && elevated && !start_minimized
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
    let result = if enable {
        set_taskmgr_replacement(true).map(|()| IfeoRemoveOutcome::Removed)
    } else {
        remove_taskmgr_replacement()
    };
    ifeo_helper_exit(enable, result, query_taskmgr_replacement)
}

fn ifeo_helper_exit(
    enable: bool,
    result: Result<IfeoRemoveOutcome, IfeoChangeError>,
    verify: impl FnOnce() -> Result<IfeoRegistration, CoreError>,
) -> u32 {
    let native_code = |error| match error {
        CoreError::AccessDenied => Some(windows::Win32::Foundation::ERROR_ACCESS_DENIED.0),
        CoreError::Win32(code) if (1..=0xffff).contains(&code) => Some(code),
        _ => None,
    };
    let verify_error = |error| {
        native_code(error).map_or(IFEO_HELPER_EXIT_VERIFY_FAILED, |code| {
            IFEO_HELPER_VERIFY_WIN32_PREFIX | code
        })
    };
    match result {
        Ok(IfeoRemoveOutcome::Foreign) => IFEO_HELPER_EXIT_FOREIGN,
        Ok(_) => match verify() {
            Ok(state) if (state == IfeoRegistration::CurrentVelt) == enable => IFEO_HELPER_EXIT_OK,
            Ok(_) => IFEO_HELPER_EXIT_VERIFY_FAILED,
            Err(error) => verify_error(error),
        },
        Err(IfeoChangeError::Write(CoreError::AccessDenied)) => IFEO_HELPER_EXIT_ACCESS_DENIED,
        Err(IfeoChangeError::Write(CoreError::Win32(code)))
            if code == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.0 =>
        {
            IFEO_HELPER_EXIT_FOREIGN
        }
        Err(IfeoChangeError::Verify(Some(error))) => verify_error(error),
        Err(IfeoChangeError::Verify(None)) => IFEO_HELPER_EXIT_VERIFY_FAILED,
        Err(IfeoChangeError::Write(error)) => native_code(error)
            .map_or(IFEO_HELPER_EXIT_ERROR, |code| {
                IFEO_HELPER_WIN32_PREFIX | code
            }),
    }
}

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let raw_args = std::env::args_os().skip(1).collect::<Vec<_>>();
    #[cfg(feature = "plus")]
    if let Some(code) = service::dispatch_cli(&raw_args) {
        return code;
    }
    let initial_settings = velt_core::load_settings();
    velt_core::i18n::apply_language_setting(initial_settings.language);
    let s = velt_core::i18n::strings();
    let args = raw_args;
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
        // This helper owns no live app state; retain all 32 bits for the parent.
        std::process::exit(code as i32);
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
        Err(LaunchUnavailable::AlreadyRunning)
            if should_takeover_elevated_manual_start(&launch, is_elevated(), start_minimized) =>
        {
            // Windows' "Run as administrator" starts a second process without
            // our takeover arguments. If a normal Velt instance is already
            // running, the mutex path below would otherwise activate that old
            // instance and discard the elevated process. Hand the same
            // instance over explicitly so the settings page reflects the
            // process the user actually launched.
            let Some(old_pid) = existing_instance_pid() else {
                if activate_existing_instance() {
                    return ExitCode::SUCCESS;
                }
                show_message_box("Velt", s.app.single_instance_not_activated, true);
                return ExitCode::FAILURE;
            };
            let Some(guard) = close_and_wait_takeover(old_pid) else {
                show_message_box("Velt", s.app.takeover_incomplete, true);
                return ExitCode::FAILURE;
            };
            sync_taskmgr_replacement_if_needed();
            sync_run_at_startup_if_needed();
            (guard, false)
        }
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
        title: velt_core::app_brand_name().to_owned(),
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
mod tests;
