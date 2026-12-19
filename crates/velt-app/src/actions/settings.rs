use velt_core::autostart_task::{RemoveOutcome, TaskStatus};
use velt_core::{
    CloseBehavior, CoreError, FLOATING_SUPPORTED_METRICS, IFEO_VERIFY_FAILED_WIN32,
    IfeoRemoveOutcome, TASKBAR_SUPPORTED_METRICS, TaskbarDockSide, VeltSettings, WatchdogRule,
    is_elevated, is_run_at_startup, is_taskmgr_replaced, parse_settings_json,
    remove_taskmgr_replacement, serialize_settings_json, set_run_at_startup,
    set_taskmgr_replacement,
};
use velt_ui::theme::AccentColor;
use velt_ui::{AutostartState, UiAction, UpdateStatus, VeltUi};
use velt_win32::ElevatedHelperResult;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

use super::DispatchFlow;
use crate::{
    IFEO_HELPER_EXIT_ACCESS_DENIED, IFEO_HELPER_EXIT_FOREIGN, IFEO_HELPER_EXIT_OK,
    IFEO_HELPER_EXIT_VERIFY_FAILED, Maintenance, VeltApp, close_window, force_close_window,
    hide_to_tray, invalidate, pick_open_json_dialog, pick_save_json_dialog,
    run_elevated_helper_and_wait, set_pill_opacity, set_window_topmost, sync_floating_pill_layout,
    sync_taskbar_display_layout, to_win32_tray_style, toggle_maximize_window,
    update_tray_icon_metrics,
};

fn complete_onboarding(app: &mut VeltApp) {
    let mut st = app.pill_shared.borrow_mut();
    if !st.settings.onboarding_completed {
        st.settings.onboarding_completed = true;
        st.save_settings();
    }
}

fn apply_autostart_toggle<E>(
    enable: bool,
    other_enabled: bool,
    mut set_target: impl FnMut(bool) -> Result<(), E>,
    mut set_other: impl FnMut(bool) -> Result<(), E>,
) -> Result<(), E> {
    if enable && other_enabled {
        set_other(false)?;
    }
    if let Err(error) = set_target(enable) {
        if enable && other_enabled {
            set_other(true)?;
        }
        return Err(error);
    }
    Ok(())
}

fn normal_startup_error(action: &str, error: CoreError) -> String {
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_NOT_FOUND, WIN32_ERROR,
    };
    let code = match error {
        CoreError::Win32(code) => WIN32_ERROR(code).to_hresult(),
        CoreError::AccessDenied => ERROR_ACCESS_DENIED.to_hresult(),
        CoreError::NotFound => ERROR_NOT_FOUND.to_hresult(),
        CoreError::NtStatus(code) => windows::core::HRESULT(code),
    };
    let s = velt_core::i18n::strings();
    let hint = if code == ERROR_ALREADY_EXISTS.to_hresult() {
        s.app.settings_hint_other_location
    } else if code == ERROR_ACCESS_DENIED.to_hresult() {
        s.app.settings_hint_check_perms
    } else {
        s.app.settings_hint_reopen
    };
    format!(
        "{action}{}(0x{:08X}){}{hint}",
        s.app.settings_action_failed_mid, code.0 as u32, s.app.settings_action_failed_sep
    )
}

fn elevated_startup_error(error: velt_core::autostart_task::TaskQueryError) -> String {
    let s = velt_core::i18n::strings();
    let hint = if error.code == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.to_hresult() {
        s.app.settings_hint_other_location_or_acct
    } else if error.code == windows::Win32::Foundation::ERROR_ACCESS_DENIED.to_hresult() {
        s.app.settings_hint_restart_admin
    } else {
        s.app.settings_hint_reopen
    };
    format!("{error}{}{hint}", s.app.settings_action_failed_sep)
}

#[inline(never)]
fn current_exe_path() -> Result<std::path::PathBuf, String> {
    let s = velt_core::i18n::strings();
    std::env::current_exe().map_err(|e| {
        format!(
            "{}{e}{}",
            s.app.settings_exe_path_failed_prefix, s.app.settings_exe_path_failed_suffix
        )
    })
}

fn query_elevated_startup() -> Result<TaskStatus, String> {
    let exe = current_exe_path()?;
    velt_core::autostart_task::query(&exe).map_err(elevated_startup_error)
}

impl VeltApp {
    pub(crate) fn refresh_autostart_settings(&mut self) {
        let normal = is_run_at_startup();
        let high = query_elevated_startup();
        if let Ok(enabled) = &normal {
            self.pill_shared.borrow_mut().settings.launch_at_startup = *enabled;
        }
        if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            ui.launch_at_startup = match normal {
                Ok(true) => AutostartState::Enabled,
                Ok(false) => AutostartState::Disabled,
                Err(error) => AutostartState::Unknown(normal_startup_error(
                    s.app.settings_read_normal_autostart,
                    error,
                )),
            };
            ui.elevated_autostart = match high {
                Ok(TaskStatus::Enabled) => AutostartState::Enabled,
                Ok(TaskStatus::Missing | TaskStatus::Disabled) => AutostartState::Disabled,
                Ok(TaskStatus::Foreign) => AutostartState::Foreign,
                Ok(TaskStatus::InvalidConfiguration) => AutostartState::InvalidConfiguration,
                Err(error) => AutostartState::Unknown(error),
            };
        }
    }
}

fn apply_widget_net_speed_order(
    settings: &mut VeltSettings,
    ui: Option<&mut VeltUi>,
    order: velt_core::NetSpeedOrder,
) {
    settings.widget_net_speed_order = order;
    if let Some(ui) = ui {
        ui.widget_net_speed_order = order;
    }
}

fn autostart_toggle_plan(
    elevated: bool,
    normal: impl FnOnce() -> Result<bool, String>,
    high: impl FnOnce() -> Result<TaskStatus, String>,
) -> Result<(bool, bool), String> {
    let s = velt_core::i18n::strings();
    if !elevated {
        if normal()? {
            return Ok((false, false));
        }
        return match high()? {
            TaskStatus::Enabled => Ok((true, true)),
            TaskStatus::Missing | TaskStatus::Disabled => Ok((true, false)),
            TaskStatus::Foreign => Err(s.app.settings_elevated_autostart_foreign.into()),
            TaskStatus::InvalidConfiguration => {
                Err(s.app.settings_elevated_autostart_invalid.into())
            }
        };
    }
    match high()? {
        TaskStatus::Enabled => Ok((false, false)),
        TaskStatus::Foreign => Err(s.app.settings_elevated_autostart_foreign.into()),
        TaskStatus::Missing | TaskStatus::Disabled | TaskStatus::InvalidConfiguration => {
            Ok((true, normal()?))
        }
    }
}

fn change_autostart(app: &mut VeltApp, elevated: bool) {
    let s = velt_core::i18n::strings();
    let message = (|| -> Result<String, String> {
        let (enable, other_enabled) = autostart_toggle_plan(
            elevated,
            || {
                is_run_at_startup()
                    .map_err(|e| normal_startup_error(s.app.settings_read_normal_autostart, e))
            },
            query_elevated_startup,
        )?;
        if (elevated || enable && other_enabled) && !velt_core::is_elevated() {
            return Err(s.app.settings_elevated_autostart_need_admin.into());
        }
        let set_normal = |enabled| {
            set_run_at_startup(enabled)
                .map_err(|e| normal_startup_error(s.app.settings_change_normal_autostart, e))
        };
        let set_high = |enabled| {
            let exe = current_exe_path()?;
            if enabled {
                velt_core::autostart_task::enable(&exe).map_err(elevated_startup_error)
            } else {
                match velt_core::autostart_task::remove(&exe).map_err(elevated_startup_error)? {
                    RemoveOutcome::Removed | RemoveOutcome::Missing => Ok(()),
                    RemoveOutcome::Foreign => {
                        Err(s.app.settings_autostart_foreign_unchanged.into())
                    }
                }
            }
        };
        if elevated {
            apply_autostart_toggle(enable, other_enabled, set_high, set_normal)?;
        } else {
            apply_autostart_toggle(enable, other_enabled, set_normal, set_high)?;
        }
        Ok(match (elevated, enable) {
            (true, true) => s.app.settings_elevated_autostart_on,
            (true, false) => s.app.settings_elevated_autostart_off,
            (false, true) => s.app.settings_normal_autostart_on,
            (false, false) => s.app.settings_normal_autostart_off,
        }
        .into())
    })();
    app.refresh_autostart_settings();
    if let Some(ui) = &mut app.ui {
        ui.show_toast(message.unwrap_or_else(|message| message));
    }
}

/// A configuration file is not consent to ask Windows for elevation.
fn imported_permission(
    requested: bool,
    already_opted_in: bool,
    confirm: impl FnOnce() -> bool,
) -> bool {
    requested && (already_opted_in || confirm())
}

fn confirm_import_permission(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };
    let s = velt_core::i18n::strings();
    let body: Vec<u16> = s
        .app
        .settings_import_admin_confirm_body
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = s
        .app
        .settings_import_admin_confirm_title
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: The dialog is modal to the live window and both UTF-16 buffers are NUL-terminated.
    unsafe {
        MessageBoxW(
            Some(hwnd),
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDYES
    }
}

fn apply_full_settings(app: &mut VeltApp, hwnd: HWND, next: VeltSettings, toast_msg: &'static str) {
    let resolved_lang = velt_core::i18n::apply_language_setting(next.language);
    let prev_auto_clean_interval = app.pill_shared.borrow().settings.auto_clean_interval_mins;
    app.pill_shared.borrow_mut().settings = next.clone();
    if next.auto_clean_interval_mins.is_none_or(|mins| mins == 0) {
        app.last_interval_clean = None;
    } else if prev_auto_clean_interval != next.auto_clean_interval_mins
        || app.last_interval_clean.is_none()
    {
        app.last_interval_clean = Some(std::time::Instant::now());
    }
    app.sync_theme(hwnd);
    set_window_topmost(hwnd, next.always_on_top);
    app.restart_collector(next.sample_interval_ms);
    if let Some(collector) = &app.collector {
        collector.set_cpu_use_utility(next.cpu_use_utility);
        collector.set_extra_cols_mask(next.proc_extra_cols);
        collector.set_net_adapter(next.selected_net_adapter_luid);
    }
    app.state.select_net_adapter(next.selected_net_adapter_luid);
    app.state
        .leak_detector
        .set_enabled(next.leak_detection_enabled);
    app.state
        .leak_detector
        .set_cpu_alert_threshold(next.cpu_alert_threshold);
    app.state
        .leak_detector
        .set_ignored_names(next.leak_ignored_processes.clone());
    velt_ui::set_alert_thresholds(next.cpu_alert_threshold, next.mem_alert_threshold);
    velt_win32::set_tray_cpu_alert_threshold(next.cpu_alert_threshold);
    app.configure_global_hotkey(hwnd, 0, next.toggle_window_hotkey, false);
    app.configure_global_hotkey(hwnd, 1, next.toggle_pill_hotkey, false);
    app.configure_memory_hotkey(hwnd, next.memory_clean_hotkey, false);
    app.configure_global_hotkey(hwnd, 3, next.hunter_hotkey, false);
    app.pill_shared.borrow_mut().save_settings();
    app.set_floating_pill_enabled(next.floating_pill_enabled);
    app.set_taskbar_display_enabled(next.taskbar_display_enabled);
    sync_floating_pill_layout(&app.pill_shared);
    sync_taskbar_display_layout(&app.pill_shared);
    if let Some(p) = app.pill_shared.borrow().pill_hwnd {
        set_pill_opacity(p, next.floating_pill_opacity);
    }
    if let Some(ui) = &mut app.ui {
        ui.set_custom_accent(
            AccentColor::from_u8(next.accent_color),
            next.custom_accent_hex,
        );
        ui.row_density = next.row_density;
        ui.set_font_scale_pct(next.font_scale_pct);
        ui.set_language(next.language, resolved_lang);
        ui.byte_unit = next.byte_unit;
        ui.sample_interval_ms = next.sample_interval_ms;
        ui.cpu_use_utility = next.cpu_use_utility;
        ui.leak_detection_enabled = next.leak_detection_enabled;
        ui.leak_ignored_processes = next.leak_ignored_processes.clone();
        ui.proc_extra_cols = next.proc_extra_cols;
        ui.mem_targets = next.mem_clean_targets;
        ui.auto_clean_mem_threshold = next.auto_clean_mem_threshold;
        ui.auto_clean_interval_mins = next.auto_clean_interval_mins;
        ui.cpu_alert_threshold = next.cpu_alert_threshold;
        ui.mem_alert_threshold = next.mem_alert_threshold;
        ui.fullscreen_throttle_sampling = next.fullscreen_throttle_sampling;
        ui.fullscreen_silence_alerts = next.fullscreen_silence_alerts;
        ui.hover_pause_sort = next.hover_pause_sort;
        ui.close_behavior = next.close_behavior;
        ui.esc_closes_window = next.esc_closes_window;
        ui.always_on_top = next.always_on_top;
        ui.default_permission_pending = app.pill_shared.borrow().settings_dirty
            && (ui.default_permission_pending
                || ui.default_run_as_admin != next.default_run_as_admin);
        ui.default_run_as_admin = next.default_run_as_admin;
        ui.trim_on_tray_hide = next.trim_on_tray_hide;
        ui.set_render_preference(if next.hardware_acceleration {
            velt_ui::painter::RenderPreference::Auto
        } else {
            velt_ui::painter::RenderPreference::Software
        });
        ui.auto_check_update = next.auto_check_update;
        ui.auto_update = next.auto_update;
        ui.last_update_check = next.last_update_check;
        ui.default_tab = next.default_tab;
        ui.tray_icon_style = next.tray_icon_style;
        ui.floating_pill_enabled = next.floating_pill_enabled;
        ui.floating_pill_metrics = next.floating_pill_metrics;
        ui.floating_pill_style = next.floating_pill_style;
        ui.floating_pill_surface = next.floating_pill_surface;
        ui.floating_pill_opacity = next.floating_pill_opacity;
        ui.floating_pill_show_bars = next.floating_pill_show_bars;
        ui.floating_pill_dblclick = next.floating_pill_dblclick;
        ui.floating_pill_locked = next.floating_pill_locked;
        ui.floating_pill_snap_edge = next.floating_pill_snap_edge;
        ui.floating_pill_auto_hide_fullscreen = next.floating_pill_auto_hide_fullscreen;
        ui.pill_click_through = next.pill_click_through;
        ui.taskbar_display_enabled = next.taskbar_display_enabled;
        ui.taskbar_display_metrics = next.taskbar_display_metrics;
        ui.taskbar_layout_mode = next.taskbar_layout_mode;
        ui.taskbar_font_scale_pct = next.taskbar_font_scale_pct;
        ui.taskbar_display_side = match next.taskbar_display_side {
            TaskbarDockSide::Left => 0,
            TaskbarDockSide::Center => 1,
            TaskbarDockSide::Right => 2,
        };
        ui.taskbar_show_tray_preview = next.taskbar_show_tray_preview;
        ui.taskbar_display_auto_hide_fullscreen = next.taskbar_display_auto_hide_fullscreen;
        ui.widget_net_speed_order = next.widget_net_speed_order;
        ui.widget_metric_order = next.widget_metric_order;
        ui.widget_density = next.widget_density;
        ui.widget_show_labels = next.widget_show_labels;

        ui.sync_anomaly_notifications(&app.state.leak_detector);
        ui.show_toast(
            if ui.default_permission_pending
                && app.pill_shared.borrow().settings_warning().is_some()
            {
                velt_core::i18n::strings()
                    .app
                    .settings_admin_default_unsaved
            } else {
                toast_msg
            },
        );
    }
}

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match *action {
        UiAction::FocusCustomAccentInput => {}
        UiAction::ApplyCustomAccent => {
            let raw = app
                .ui
                .as_ref()
                .map(|u| {
                    u.custom_accent_input
                        .trim()
                        .trim_start_matches('#')
                        .to_owned()
                })
                .unwrap_or_default();
            if raw.len() == 6
                && let Ok(hex) = u32::from_str_radix(&raw, 16)
            {
                {
                    let mut st = app.pill_shared.borrow_mut();
                    st.settings.accent_color = AccentColor::Custom as u8;
                    st.settings.custom_accent_hex = Some(hex);
                    st.save_settings();
                }
                if let Some(ui) = &mut app.ui {
                    ui.set_custom_accent(AccentColor::Custom, Some(hex));
                    ui.clear_text_focus();
                    ui.show_toast(format!(
                        "{}#{hex:06X}",
                        velt_core::i18n::strings()
                            .app
                            .settings_custom_accent_applied_prefix
                    ));
                }
                app.sync_theme(hwnd);
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(
                    velt_core::i18n::strings()
                        .app
                        .settings_custom_accent_invalid,
                );
            }
        }
        UiAction::SetThemeDark(dark) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.theme_follow_system = false;
                st.settings.theme_dark = dark;
                st.save_settings();
            }
            app.sync_theme(hwnd);
        }
        UiAction::SetThemeFollowSystem => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.theme_follow_system = true;
                st.save_settings();
            }
            app.sync_theme(hwnd);
        }
        UiAction::SetAccentColor(v) => {
            let accent = AccentColor::from_u8(v);
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.accent_color = v;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.set_accent_color(accent);
            }
            app.sync_theme(hwnd);
        }
        UiAction::SetRowDensity(v) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.row_density = v;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.row_density = v;
            }
        }
        UiAction::SetFontScalePct(pct) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.font_scale_pct = pct;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.set_font_scale_pct(pct);
            }
        }
        UiAction::SetLanguage(lang) => {
            let resolved = velt_core::i18n::apply_language_setting(lang);
            let (cpu_pct, mem_pct, tray_style, cpu_spark) = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.language = lang;
                st.save_settings();
                (
                    st.cpu_pct,
                    st.mem_pct,
                    to_win32_tray_style(st.settings.tray_icon_style),
                    st.cpu_spark,
                )
            };
            if let Some(ui) = &mut app.ui {
                ui.set_language(lang, resolved);
            }
            sync_floating_pill_layout(&app.pill_shared);
            sync_taskbar_display_layout(&app.pill_shared);
            if !hwnd.0.is_null() {
                update_tray_icon_metrics(
                    hwnd,
                    cpu_pct,
                    mem_pct,
                    tray_style,
                    &cpu_spark,
                    app.state.leak_detector.active_process_count(),
                );
                invalidate(hwnd);
            }
        }
        UiAction::SetSampleInterval(ms) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.sample_interval_ms = ms;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.sample_interval_ms = ms;
                ui.show_toast(super::fmt_u64(
                    s.app.settings_refresh_rate_prefix,
                    ms,
                    s.app.settings_refresh_rate_suffix,
                ));
            }
            app.restart_collector(ms);
        }
        UiAction::RecordMemoryHotkey => {
            if let Some(ui) = &mut app.ui {
                ui.begin_hotkey_recording();
            }
        }
        UiAction::ClearMemoryHotkey => app.configure_memory_hotkey(hwnd, None, true),
        UiAction::RecordGlobalHotkey(slot) => {
            if let Some(ui) = &mut app.ui {
                ui.begin_hotkey_recording_slot(slot);
            }
        }
        UiAction::ClearGlobalHotkey(slot) => {
            if slot == 2 {
                app.configure_memory_hotkey(hwnd, None, true);
            } else {
                app.configure_global_hotkey(hwnd, slot, None, true);
            }
        }
        UiAction::FocusSettingsSearch => {}
        UiAction::ClearSettingsSearch => {
            if let Some(ui) = &mut app.ui {
                ui.settings_search.clear();
            }
        }
        UiAction::ToggleEscClosesWindow => {
            let mut st = app.pill_shared.borrow_mut();
            st.settings.esc_closes_window = !st.settings.esc_closes_window;
            if let Some(ui) = &mut app.ui {
                ui.esc_closes_window = st.settings.esc_closes_window;
            }
            st.save_settings();
        }
        UiAction::SetCloseBehavior(behavior) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.close_behavior = behavior;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.close_behavior = behavior;
            }
        }
        UiAction::CloseModalCancel => {
            if let Some(ui) = &mut app.ui {
                ui.dismiss_close_modal();
            }
        }
        UiAction::CloseModalToggleRemember => {
            if let Some(ui) = &mut app.ui {
                ui.toggle_close_modal_remember();
            }
        }
        UiAction::CloseModalMinimizeToTray => {
            let remember = app.ui.as_ref().is_some_and(|u| u.close_modal_remember);
            if remember {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.close_behavior = CloseBehavior::MinimizeToTray;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                if remember {
                    ui.close_behavior = CloseBehavior::MinimizeToTray;
                }
                ui.dismiss_close_modal();
            }
            hide_to_tray(hwnd);
            return Some(DispatchFlow::ReturnEarly);
        }
        UiAction::CloseModalExit => {
            let remember = app.ui.as_ref().is_some_and(|u| u.close_modal_remember);
            if remember {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.close_behavior = CloseBehavior::Exit;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                if remember {
                    ui.close_behavior = CloseBehavior::Exit;
                }
                ui.dismiss_close_modal();
            }
            force_close_window(hwnd);
            return Some(DispatchFlow::ReturnEarly);
        }
        UiAction::OpenOnboarding => {
            if let Some(ui) = &mut app.ui {
                ui.ifeo_enabled = is_taskmgr_replaced();
                ui.is_elevated = is_elevated();
                ui.open_onboarding();
            }
        }
        UiAction::OnboardingNextStep => {
            let completed = app.ui.as_mut().is_some_and(VeltUi::onboarding_next_step);
            if completed {
                complete_onboarding(app);
            }
        }
        UiAction::OnboardingPrevStep => {
            if let Some(ui) = &mut app.ui {
                ui.onboarding_prev_step();
            }
        }
        UiAction::SkipOnboarding | UiAction::CompleteOnboarding => {
            if let Some(ui) = &mut app.ui {
                ui.close_onboarding();
            }
            complete_onboarding(app);
        }
        UiAction::ToggleAlwaysOnTop => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.always_on_top = !st.settings.always_on_top;
                st.save_settings();
                st.settings.always_on_top
            };
            set_window_topmost(hwnd, next);
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.always_on_top = next;
                ui.show_toast(if next {
                    s.app.settings_always_on_top_on
                } else {
                    s.app.settings_always_on_top_off
                });
            }
        }
        UiAction::ToggleTrimOnTrayHide => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.trim_on_tray_hide = !st.settings.trim_on_tray_hide;
                st.save_settings();
                st.settings.trim_on_tray_hide
            };
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.trim_on_tray_hide = next;
                ui.show_toast(if next {
                    s.app.settings_trim_on_hide_on
                } else {
                    s.app.settings_trim_on_hide_off
                });
            }
        }
        UiAction::ToggleHardwareAcceleration => {
            let (next, pill_hwnd, taskbar_hwnd) = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.hardware_acceleration = !st.settings.hardware_acceleration;
                st.save_settings();
                (
                    st.settings.hardware_acceleration,
                    st.pill_hwnd,
                    st.taskbar_hwnd,
                )
            };
            let pref = if next {
                velt_ui::painter::RenderPreference::Auto
            } else {
                velt_ui::painter::RenderPreference::Software
            };
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.set_render_preference(pref);
                ui.show_toast(if next {
                    s.app.settings_hw_accel_on
                } else {
                    s.app.settings_hw_accel_off
                });
            }
            if let Some(p) = pill_hwnd {
                invalidate(p);
            }
            if let Some(th) = taskbar_hwnd {
                invalidate(th);
            }
        }
        UiAction::ToggleAutoCheckUpdate => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.auto_check_update = !st.settings.auto_check_update;
                st.save_settings();
                st.settings.auto_check_update
            };
            if let Some(ui) = &mut app.ui {
                ui.auto_check_update = next;
            }
        }
        UiAction::ToggleAutoUpdate => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.auto_update = !st.settings.auto_update;
                st.save_settings();
                st.settings.auto_update
            };
            if let Some(ui) = &mut app.ui {
                ui.auto_update = next;
            }
        }
        UiAction::CheckForUpdates => {
            app.spawn_update_check(hwnd.0 as isize, 0, crate::UpdateCheckReason::Manual);
        }
        UiAction::InstallUpdate => {
            let target = app.ui.as_ref().and_then(|ui| match &ui.update_status {
                UpdateStatus::Available {
                    latest_tag,
                    html_url,
                    download_url,
                    sha256sums_url,
                    ..
                } => Some((
                    latest_tag.clone(),
                    html_url.clone(),
                    download_url.clone(),
                    sha256sums_url.clone(),
                )),
                _ => None,
            });
            if let Some((tag, html_url, download_url, sha256sums_url)) = target {
                if let (Some(url), Some(sums_url)) = (download_url, sha256sums_url) {
                    if let Some(ui) = &mut app.ui {
                        ui.update_popup_visible = false;
                    }
                    app.pending_update_popup_tag = None;
                    app.spawn_update_download(hwnd.0 as isize, tag, url, Some(sums_url));
                } else {
                    let _ = velt_win32::open_url(&html_url);
                }
            }
        }
        UiAction::OpenReleasePage => {
            let url = app
                .ui
                .as_ref()
                .and_then(|ui| match &ui.update_status {
                    UpdateStatus::Available { html_url, .. } => Some(html_url.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "https://github.com/XingLingQAQ/Velt/releases".to_owned());
            let _ = velt_win32::open_url(&url);
        }
        UiAction::SkipUpdateVersion => {
            let skipped_tag = app.ui.as_mut().and_then(|ui| {
                if let UpdateStatus::Available {
                    latest_tag,
                    skipped,
                    ..
                } = &mut ui.update_status
                {
                    *skipped = true;
                    ui.update_popup_visible = false;
                    Some(latest_tag.clone())
                } else {
                    None
                }
            });
            if let Some(tag) = skipped_tag {
                app.pending_update_popup_tag = None;
                let mut st = app.pill_shared.borrow_mut();
                st.settings.skipped_version = Some(tag);
                st.save_settings();
            }
        }
        UiAction::DismissUpdatePopup => {
            if let Some(ui) = &mut app.ui {
                ui.update_popup_visible = false;
            }
            app.pending_update_popup_tag = None;
        }
        UiAction::CycleDefaultTab => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.default_tab = (st.settings.default_tab + 1) % 8;
                st.save_settings();
                st.settings.default_tab
            };
            if let Some(ui) = &mut app.ui {
                ui.default_tab = next;
            }
        }
        UiAction::SetTrayIconStyle(style) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.tray_icon_style = style;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.tray_icon_style = style;
            }
            let (cpu, mem, spark) = {
                let st = app.pill_shared.borrow();
                (st.cpu_pct, st.mem_pct, st.cpu_spark)
            };
            update_tray_icon_metrics(
                hwnd,
                cpu,
                mem,
                to_win32_tray_style(style),
                &spark,
                app.state.leak_detector.active_process_count(),
            );
        }
        UiAction::TogglePillClickThrough => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.pill_click_through = !st.settings.pill_click_through;
                st.save_settings();
                st.settings.pill_click_through
            };
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.pill_click_through = next;
                ui.show_toast(if next {
                    s.app.settings_pill_click_through_on
                } else {
                    s.app.settings_pill_click_through_off
                });
            }
            sync_floating_pill_layout(&app.pill_shared);
        }
        UiAction::SetFloatingPillStyle(style) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_style = style.min(3);
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_style = style.min(3);
            }
            sync_floating_pill_layout(&app.pill_shared);
        }
        UiAction::SetFloatingPillSurface(surface) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_surface = surface;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_surface = surface;
            }
            if let Some(p) = app.pill_shared.borrow().pill_hwnd {
                invalidate(p);
            }
        }
        UiAction::SetFloatingPillDblClick(action_cfg) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_dblclick = action_cfg;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_dblclick = action_cfg;
            }
        }
        UiAction::SetPillPreviewDark(dark) => {
            if let Some(ui) = &mut app.ui {
                ui.pill_preview_dark = dark;
            }
        }
        UiAction::SetFloatingPillOpacity(op) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_opacity = op;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_opacity = op;
            }
            if let Some(p) = app.pill_shared.borrow().pill_hwnd {
                set_pill_opacity(p, op);
                invalidate(p);
            }
            if let Some(th) = app.pill_shared.borrow().taskbar_hwnd {
                invalidate(th);
            }
        }
        UiAction::ToggleFloatingPillMetric(bit) => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                if st
                    .settings
                    .floating_pill_metrics
                    .toggle_non_empty(bit, FLOATING_SUPPORTED_METRICS)
                {
                    st.save_settings();
                }
                st.settings.floating_pill_metrics
            };
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_metrics = next;
            }
            sync_floating_pill_layout(&app.pill_shared);
        }
        UiAction::ToggleFloatingPillShowBars => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_show_bars = !st.settings.floating_pill_show_bars;
                st.save_settings();
                st.settings.floating_pill_show_bars
            };
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_show_bars = next;
            }
            if let Some(p) = app.pill_shared.borrow().pill_hwnd {
                invalidate(p);
            }
        }
        UiAction::ToggleFloatingPillLocked => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_locked = !st.settings.floating_pill_locked;
                st.save_settings();
                st.settings.floating_pill_locked
            };
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_locked = next;
            }
        }
        UiAction::ToggleFloatingPillSnapEdge => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_snap_edge = !st.settings.floating_pill_snap_edge;
                st.save_settings();
                st.settings.floating_pill_snap_edge
            };
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_snap_edge = next;
            }
        }
        UiAction::ToggleFloatingPillAutoHide => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.floating_pill_auto_hide_fullscreen =
                    !st.settings.floating_pill_auto_hide_fullscreen;
                st.save_settings();
                st.settings.floating_pill_auto_hide_fullscreen
            };
            if let Some(ui) = &mut app.ui {
                ui.floating_pill_auto_hide_fullscreen = next;
            }
            sync_floating_pill_layout(&app.pill_shared);
        }
        UiAction::ToggleTaskbarDisplay => {
            let next = !app.pill_shared.borrow().settings.taskbar_display_enabled;
            app.set_taskbar_display_enabled(next);
        }
        UiAction::ToggleTaskbarDisplayMetric(bit) => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                if st
                    .settings
                    .taskbar_display_metrics
                    .toggle_non_empty(bit, TASKBAR_SUPPORTED_METRICS)
                {
                    st.save_settings();
                }
                st.settings.taskbar_display_metrics
            };
            if let Some(ui) = &mut app.ui {
                ui.taskbar_display_metrics = next;
            }
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::SetWidgetNetSpeedOrder(order) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                apply_widget_net_speed_order(&mut st.settings, app.ui.as_mut(), order);
                st.save_settings();
            }
            sync_floating_pill_layout(&app.pill_shared);
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::SetWidgetDensity(density) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.widget_density = density;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.widget_density = density;
            }
            sync_floating_pill_layout(&app.pill_shared);
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::ToggleWidgetShowLabels => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.widget_show_labels = !st.settings.widget_show_labels;
                st.save_settings();
                st.settings.widget_show_labels
            };
            if let Some(ui) = &mut app.ui {
                ui.widget_show_labels = next;
            }
            sync_floating_pill_layout(&app.pill_shared);
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::ReorderWidgetMetric {
            metric,
            target_visible_idx,
            is_taskbar,
        } => {
            let mask = if is_taskbar {
                velt_core::TASKBAR_SUPPORTED_METRICS
            } else {
                velt_core::FLOATING_SUPPORTED_METRICS
            };
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                if st.settings.widget_metric_order.move_to_visible_slot_mask(
                    metric,
                    target_visible_idx,
                    mask,
                ) {
                    st.save_settings();
                }
                st.settings.widget_metric_order
            };
            if let Some(ui) = &mut app.ui {
                ui.widget_metric_order = next;
            }
            sync_floating_pill_layout(&app.pill_shared);
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::SetTaskbarLayoutMode(layout_mode) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.taskbar_layout_mode = layout_mode;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.taskbar_layout_mode = layout_mode;
            }
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::SetTaskbarFontScale(pct) => {
            let clamped = pct.clamp(85, 160);
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.taskbar_font_scale_pct = clamped;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.taskbar_font_scale_pct = clamped;
            }
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::ToggleTaskbarShowTrayPreview => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.taskbar_show_tray_preview = !st.settings.taskbar_show_tray_preview;
                st.save_settings();
                st.settings.taskbar_show_tray_preview
            };
            if let Some(ui) = &mut app.ui {
                ui.taskbar_show_tray_preview = next;
            }
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::SetTaskbarDisplaySide(side) => {
            let next_side = match side {
                1 => TaskbarDockSide::Center,
                2 => TaskbarDockSide::Right,
                _ => TaskbarDockSide::Left,
            };
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.taskbar_display_side = next_side;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.taskbar_display_side = match next_side {
                    TaskbarDockSide::Left => 0,
                    TaskbarDockSide::Center => 1,
                    TaskbarDockSide::Right => 2,
                };
                let s = velt_core::i18n::strings();
                ui.show_toast(match next_side {
                    TaskbarDockSide::Left => s.app.settings_taskbar_side_left,
                    TaskbarDockSide::Center => s.app.settings_taskbar_side_center,
                    TaskbarDockSide::Right => s.app.settings_taskbar_side_right,
                });
            }
            sync_taskbar_display_layout(&app.pill_shared);
            app.ensure_animating(hwnd);
        }
        UiAction::ToggleTaskbarDisplayAutoHide => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.taskbar_display_auto_hide_fullscreen =
                    !st.settings.taskbar_display_auto_hide_fullscreen;
                st.save_settings();
                st.settings.taskbar_display_auto_hide_fullscreen
            };
            if let Some(ui) = &mut app.ui {
                ui.taskbar_display_auto_hide_fullscreen = next;
            }
            sync_taskbar_display_layout(&app.pill_shared);
        }
        UiAction::ToggleFloatingPill => {
            let next = !app.pill_shared.borrow().settings.floating_pill_enabled;
            app.set_floating_pill_enabled(next);
        }
        UiAction::ToggleLaunchAtStartup | UiAction::ToggleElevatedAutostart => {
            change_autostart(app, matches!(action, UiAction::ToggleElevatedAutostart));
        }
        UiAction::SetAutostartStrategy(strategy) => {
            let normal_on = is_run_at_startup().unwrap_or(false);
            let high_on = matches!(query_elevated_startup(), Ok(TaskStatus::Enabled));
            match strategy {
                0 => {
                    if normal_on {
                        change_autostart(app, false);
                    }
                    if high_on {
                        change_autostart(app, true);
                    }
                    if !normal_on && !high_on {
                        app.refresh_autostart_settings();
                    }
                }
                1 if !normal_on => change_autostart(app, false),
                2 if !high_on => change_autostart(app, true),
                _ => {}
            }
        }
        UiAction::ApplyMonitorPreset(preset) => {
            let s = velt_core::i18n::strings();
            let (ms, cpu_th, mem_th, leak, fs_hide, fs_throttle, fs_silence, label) = match preset {
                1 => (
                    500u64,
                    70u8,
                    75u8,
                    true,
                    false,
                    false,
                    false,
                    s.app.settings_preset_dev,
                ),
                2 => (
                    2000u64,
                    95u8,
                    90u8,
                    false,
                    true,
                    true,
                    true,
                    s.app.settings_preset_gaming,
                ),
                _ => (
                    1000u64,
                    85u8,
                    85u8,
                    true,
                    true,
                    true,
                    true,
                    s.app.settings_preset_balanced,
                ),
            };
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.sample_interval_ms = ms;
                st.settings.cpu_alert_threshold = cpu_th;
                st.settings.mem_alert_threshold = mem_th;
                st.settings.leak_detection_enabled = leak;
                st.settings.floating_pill_auto_hide_fullscreen = fs_hide;
                st.settings.fullscreen_throttle_sampling = fs_throttle;
                st.settings.fullscreen_silence_alerts = fs_silence;
                st.save_settings();
            }
            app.state.leak_detector.set_enabled(leak);
            app.state.leak_detector.set_cpu_alert_threshold(cpu_th);
            velt_ui::set_alert_thresholds(cpu_th, mem_th);
            velt_win32::set_tray_cpu_alert_threshold(cpu_th);
            app.restart_collector(ms);
            sync_floating_pill_layout(&app.pill_shared);
            if let Some(ui) = &mut app.ui {
                ui.sample_interval_ms = ms;
                ui.cpu_alert_threshold = cpu_th;
                ui.mem_alert_threshold = mem_th;
                ui.leak_detection_enabled = leak;
                ui.floating_pill_auto_hide_fullscreen = fs_hide;
                ui.fullscreen_throttle_sampling = fs_throttle;
                ui.fullscreen_silence_alerts = fs_silence;
                ui.sync_anomaly_notifications(&app.state.leak_detector);
                ui.show_toast(super::concat_str(
                    s.app.settings_preset_applied_prefix,
                    label,
                    "",
                ));
            }
        }
        UiAction::SetCpuAlertThreshold(pct) => {
            let clamped = pct.clamp(50, 99);
            let mem_th = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.cpu_alert_threshold = clamped;
                st.save_settings();
                st.settings.mem_alert_threshold
            };
            app.state.leak_detector.set_cpu_alert_threshold(clamped);
            velt_ui::set_alert_thresholds(clamped, mem_th);
            velt_win32::set_tray_cpu_alert_threshold(clamped);
            if let Some(ui) = &mut app.ui {
                ui.cpu_alert_threshold = clamped;
            }
        }
        UiAction::SetMemAlertThreshold(pct) => {
            let clamped = pct.clamp(50, 99);
            let cpu_th = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.mem_alert_threshold = clamped;
                st.save_settings();
                st.settings.cpu_alert_threshold
            };
            velt_ui::set_alert_thresholds(cpu_th, clamped);
            if let Some(ui) = &mut app.ui {
                ui.mem_alert_threshold = clamped;
            }
        }
        UiAction::ToggleFullscreenThrottleSampling => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.fullscreen_throttle_sampling =
                    !st.settings.fullscreen_throttle_sampling;
                st.save_settings();
                st.settings.fullscreen_throttle_sampling
            };
            if !next && app.fullscreen_throttled {
                app.fullscreen_throttled = false;
                let base_ms = app.pill_shared.borrow().settings.sample_interval_ms;
                app.restart_collector(base_ms);
            }
            if let Some(ui) = &mut app.ui {
                ui.fullscreen_throttle_sampling = next;
            }
        }
        UiAction::ToggleFullscreenSilenceAlerts => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.fullscreen_silence_alerts = !st.settings.fullscreen_silence_alerts;
                st.save_settings();
                st.settings.fullscreen_silence_alerts
            };
            if let Some(ui) = &mut app.ui {
                ui.fullscreen_silence_alerts = next;
            }
        }
        UiAction::SetUpdateStrategy(strategy) => {
            let policy = match strategy {
                1 => velt_core::UpdatePolicy::Auto,
                2 => velt_core::UpdatePolicy::Manual,
                _ => velt_core::UpdatePolicy::Notify,
            };
            let (auto_check, auto_upd) = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.set_update_policy(policy);
                st.save_settings();
                (st.settings.auto_check_update, st.settings.auto_update)
            };
            if let Some(ui) = &mut app.ui {
                ui.auto_check_update = auto_check;
                ui.auto_update = auto_upd;
            }
        }
        UiAction::RetrySettingsSave => {
            let msg = app.pill_shared.borrow_mut().retry_settings();
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
        }
        UiAction::ExportSettingsJson => {
            if let Some(path) = pick_save_json_dialog(hwnd, "velt-settings.json") {
                let json = serialize_settings_json(&app.pill_shared.borrow().settings);
                let result = if app.pill_shared.borrow().settings_warning().is_some() {
                    // In recovery mode a backup must never replace the protected original.
                    use std::io::Write;
                    std::fs::File::create_new(&path).and_then(|mut out| {
                        out.write_all(json.as_bytes())?;
                        out.sync_all()
                    })
                } else {
                    std::fs::write(&path, json)
                };
                let s = velt_core::i18n::strings();
                let msg = match result {
                    Ok(()) => s.app.settings_exported_json,
                    Err(ref err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        s.app.settings_export_exists
                    }
                    Err(_) => s.app.settings_export_failed,
                };
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(msg);
                }
            }
        }
        UiAction::ImportSettingsJson => {
            if let Some(path) = pick_open_json_dialog(hwnd) {
                let s = velt_core::i18n::strings();
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        if let Some(mut imported) = parse_settings_json(&text) {
                            let current = app.pill_shared.borrow().settings.default_run_as_admin;
                            imported.default_run_as_admin =
                                imported_permission(imported.default_run_as_admin, current, || {
                                    confirm_import_permission(hwnd)
                                });
                            apply_full_settings(
                                app,
                                hwnd,
                                imported,
                                velt_core::i18n::strings()
                                    .app
                                    .settings_imported_admin_next_launch,
                            );
                        } else if let Some(ui) = &mut app.ui {
                            ui.show_toast(s.app.settings_import_invalid_format);
                        }
                    }
                    Err(_) => {
                        if let Some(ui) = &mut app.ui {
                            ui.show_toast(s.app.settings_import_read_failed);
                        }
                    }
                }
            }
        }
        UiAction::ResetSettingsDefault => {
            let defaults = VeltSettings::default();
            apply_full_settings(
                app,
                hwnd,
                defaults,
                velt_core::i18n::strings().app.settings_reset_defaults,
            );
        }
        UiAction::RepairElevatedAutostartAccess => {
            let s = velt_core::i18n::strings();
            let result = (|| -> Result<&'static str, String> {
                let exe = current_exe_path()?;
                match velt_core::autostart_task::repair_security(&exe)
                    .map_err(elevated_startup_error)?
                {
                    TaskStatus::Enabled | TaskStatus::Disabled => {
                        Ok(s.app.settings_autostart_acl_repaired)
                    }
                    TaskStatus::Missing => Ok(s.app.settings_autostart_acl_not_needed),
                    TaskStatus::Foreign => Err(s.app.settings_autostart_acl_foreign.into()),
                    TaskStatus::InvalidConfiguration => Ok(s.app.settings_autostart_acl_partial),
                }
            })();
            app.refresh_autostart_settings();
            if let Some(ui) = &mut app.ui {
                match result {
                    Ok(message) => ui.show_toast(message),
                    Err(error) => ui.show_toast(error),
                }
            }
        }
        UiAction::ToggleCpuUseUtility => {
            let next = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.cpu_use_utility = !st.settings.cpu_use_utility;
                st.save_settings();
                st.settings.cpu_use_utility
            };
            if let Some(collector) = &app.collector {
                collector.set_cpu_use_utility(next);
            }
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.cpu_use_utility = next;
                ui.show_toast(if next {
                    s.app.settings_cpu_utility_on
                } else {
                    s.app.settings_cpu_utility_off
                });
            }
        }
        UiAction::ToggleIfeo => {
            let target = app.ui.as_ref().is_some_and(|u| !u.ifeo_enabled);
            let direct = if target {
                set_taskmgr_replacement(true).map(|()| IfeoRemoveOutcome::Removed)
            } else {
                remove_taskmgr_replacement()
            };
            let (actual, msg) = reconcile_ifeo_toggle(
                target,
                direct,
                |enable| {
                    let args = if enable {
                        "--set-ifeo on"
                    } else {
                        "--set-ifeo off"
                    };
                    run_elevated_helper_and_wait(Some(hwnd), args, 15_000)
                },
                is_taskmgr_replaced,
            );
            if let Some(ui) = &mut app.ui {
                ui.ifeo_enabled = actual;
                ui.show_toast(msg);
            }
        }
        UiAction::SetDefaultRunAsAdmin(admin) => {
            let (pending, warning) = {
                let mut st = app.pill_shared.borrow_mut();
                if st.settings.default_run_as_admin != admin {
                    st.settings.default_run_as_admin = admin;
                    st.save_settings();
                }
                (st.settings_dirty, st.settings_warning())
            };
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.default_run_as_admin = admin;
                ui.default_permission_pending = pending;
                ui.settings_warning = warning;
                ui.show_toast(if warning.is_some() {
                    s.app.settings_admin_default_unsaved
                } else if admin {
                    s.app.settings_admin_default_on_saved
                } else {
                    s.app.settings_admin_default_off_saved
                });
            }
        }
        // The settings button and the command palette share one explicit
        // restart path, including the already-elevated guard and UAC result.
        UiAction::RequestElevation => app.execute_palette_command("elevate"),
        UiAction::CycleRuleAction => {
            if let Some(ui) = &mut app.ui {
                ui.rule_action_idx = (ui.rule_action_idx + 1) % 3;
            }
        }
        UiAction::AddRule => {
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                let pat = ui.rule_input.trim().to_owned();
                if pat.is_empty() {
                    ui.show_toast(s.app.settings_rule_enter_name);
                } else {
                    let Some(next_id) = velt_core::allocate_rule_id(&ui.rules) else {
                        ui.show_toast(s.app.settings_rule_limit_reached);
                        return Some(DispatchFlow::Continue);
                    };
                    if ui.rule_action_idx % 3 == 2 && ui.rule_memory_threshold().is_none() {
                        ui.show_toast(s.app.settings_rule_invalid_mem_mb);
                        return Some(DispatchFlow::Continue);
                    }
                    let action = ui.current_rule_action();
                    ui.rules.push(WatchdogRule {
                        id: next_id,
                        process_pattern: pat.clone(),
                        action,
                        enabled: true,
                    });
                    ui.rule_input.clear();
                    app.rules = ui.rules.clone().into();
                    app.unsaved_rules = Some(app.rules.clone());
                    if let Some(tx) = &app.maintenance {
                        tx.send(Maintenance::Rules(app.rules.clone()));
                    }
                    ui.show_toast(super::concat_str(
                        s.app.settings_rule_added_prefix,
                        &pat,
                        "",
                    ));
                }
            }
        }
        UiAction::ToggleRule(idx) => {
            if let Some(ui) = &mut app.ui
                && let Some(rule) = ui.rules.get_mut(idx)
            {
                rule.enabled = !rule.enabled;
                app.rules = ui.rules.clone().into();
                app.unsaved_rules = Some(app.rules.clone());
                if let Some(tx) = &app.maintenance {
                    tx.send(Maintenance::Rules(app.rules.clone()));
                }
            }
        }
        UiAction::DeleteRule(idx) => {
            if let Some(ui) = &mut app.ui
                && idx < ui.rules.len()
            {
                let removed = ui.rules.remove(idx);
                app.rules = ui.rules.clone().into();
                app.unsaved_rules = Some(app.rules.clone());
                if let Some(tx) = &app.maintenance {
                    tx.send(Maintenance::Rules(app.rules.clone()));
                }
                ui.show_toast(super::concat_str(
                    velt_core::i18n::strings().app.settings_rule_deleted_prefix,
                    &removed.process_pattern,
                    "",
                ));
            }
        }
        UiAction::ToggleLeakDetection => {
            let enabled = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.leak_detection_enabled = !st.settings.leak_detection_enabled;
                st.save_settings();
                st.settings.leak_detection_enabled
            };
            app.state.leak_detector.set_enabled(enabled);
            app.state.view_rev = app.state.view_rev.wrapping_add(1);
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.leak_detection_enabled = enabled;
                ui.sync_anomaly_notifications(&app.state.leak_detector);
                ui.show_toast(if enabled {
                    s.app.settings_anomaly_detection_on
                } else {
                    s.app.settings_anomaly_detection_off
                });
            }
        }
        UiAction::ToggleHoverPauseSort => {
            let enabled = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.hover_pause_sort = !st.settings.hover_pause_sort;
                st.save_settings();
                st.settings.hover_pause_sort
            };
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.hover_pause_sort = enabled;
                ui.show_toast(if enabled {
                    s.app.settings_hover_pause_sort_on
                } else {
                    s.app.settings_hover_pause_sort_off
                });
            }
        }
        UiAction::SetByteUnit(unit) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.byte_unit = unit;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.byte_unit = unit;
                let label = match unit {
                    velt_core::ByteUnit::Legacy => s.app.settings_byte_unit_legacy,
                    velt_core::ByteUnit::BinaryIec => s.app.settings_byte_unit_iec,
                    velt_core::ByteUnit::DecimalSi => s.app.settings_byte_unit_si,
                };
                ui.show_toast(super::concat_str(
                    s.app.settings_byte_unit_switched_prefix,
                    label,
                    "",
                ));
            }
        }
        UiAction::OpenColPicker => {
            if let Some(ui) = &mut app.ui {
                ui.col_menu_open = false;
                ui.close_context_menu();
                ui.col_picker_open = true;
            }
        }
        UiAction::CloseColPicker => {
            if let Some(ui) = &mut app.ui {
                ui.col_picker_open = false;
            }
        }
        UiAction::ToggleExtraProcCol(bit) => {
            let next_mask = {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.proc_extra_cols ^= bit;
                st.save_settings();
                st.settings.proc_extra_cols
            };
            if let Some(collector) = &app.collector {
                collector.set_extra_cols_mask(next_mask);
            }
            if let Some(ui) = &mut app.ui {
                ui.proc_extra_cols = next_mask;
            }
        }
        UiAction::ResetProcCols => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.reset_proc_columns();
                st.save_settings();
            }
            if let Some(collector) = &app.collector {
                collector.set_extra_cols_mask(0);
            }
            if let Some(ui) = &mut app.ui {
                let defaults = velt_core::VeltSettings::default();
                ui.show_col_status = defaults.proc_col_status;
                ui.show_col_gpu = defaults.proc_col_gpu;
                ui.show_col_disk = defaults.proc_col_disk;
                ui.show_col_net = defaults.proc_col_net;
                ui.show_col_threads = defaults.proc_col_threads;
                ui.proc_extra_cols = defaults.proc_extra_cols;
                ui.show_toast(velt_core::i18n::strings().app.settings_proc_cols_reset);
            }
        }
        UiAction::RestoreLeakIgnored(idx) => {
            let removed = {
                let mut st = app.pill_shared.borrow_mut();
                if idx < st.settings.leak_ignored_processes.len() {
                    let name = st.settings.leak_ignored_processes.remove(idx);
                    st.save_settings();
                    Some(name)
                } else {
                    None
                }
            };
            if let Some(name) = removed {
                app.state.leak_detector.unignore_process(&name);
                app.state.view_rev = app.state.view_rev.wrapping_add(1);
                if let Some(ui) = &mut app.ui {
                    if idx < ui.leak_ignored_processes.len() {
                        ui.leak_ignored_processes.remove(idx);
                    }
                    ui.show_toast(super::concat_str(
                        velt_core::i18n::strings().app.settings_leak_restored_prefix,
                        &name,
                        "",
                    ));
                }
            }
        }
        UiAction::RestoreAllLeakIgnored => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.leak_ignored_processes.clear();
                st.save_settings();
            }
            app.state.leak_detector.set_ignored_names(Vec::new());
            app.state.view_rev = app.state.view_rev.wrapping_add(1);
            if let Some(ui) = &mut app.ui {
                ui.leak_ignored_processes.clear();
                ui.show_toast(velt_core::i18n::strings().app.settings_leak_ignored_cleared);
            }
        }
        UiAction::WinMinimize => {
            // SAFETY: hwnd is the live main window; SW_MINIMIZE preserves its state.
            unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            return Some(DispatchFlow::ReturnEarly);
        }
        UiAction::WinMaximize => toggle_maximize_window(hwnd),
        UiAction::WinClose => {
            close_window(hwnd);
            return Some(DispatchFlow::ReturnEarly);
        }
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}

fn reconcile_ifeo_toggle(
    target: bool,
    direct: Result<IfeoRemoveOutcome, CoreError>,
    run_elevated: impl FnOnce(bool) -> ElevatedHelperResult,
    verify_replaced: impl FnOnce() -> bool,
) -> (bool, String) {
    let s = velt_core::i18n::strings();
    match direct {
        Ok(outcome) => {
            let actual = verify_replaced();
            let msg = if target {
                if actual {
                    s.app.settings_taskmgr_replaced.to_string()
                } else {
                    s.app.settings_taskmgr_verify_failed.to_string()
                }
            } else if outcome == IfeoRemoveOutcome::Foreign {
                s.app.settings_taskmgr_foreign_unchanged.to_string()
            } else if !actual {
                s.app.settings_taskmgr_restored.to_string()
            } else {
                s.app.settings_taskmgr_verify_failed.to_string()
            };
            (actual, msg)
        }
        Err(CoreError::AccessDenied) => {
            let helper = run_elevated(target);
            let actual = verify_replaced();
            let msg = match helper {
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK) => {
                    if actual == target {
                        if target {
                            s.app.settings_taskmgr_replaced.to_string()
                        } else {
                            s.app.settings_taskmgr_restored.to_string()
                        }
                    } else {
                        s.app.settings_taskmgr_verify_failed.to_string()
                    }
                }
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_FOREIGN) => {
                    if target {
                        s.app.settings_taskmgr_foreign_close_first.to_string()
                    } else {
                        s.app.settings_taskmgr_foreign_unchanged.to_string()
                    }
                }
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_VERIFY_FAILED) => {
                    s.app.settings_taskmgr_verify_failed.to_string()
                }
                ElevatedHelperResult::Cancelled => s.app.settings_taskmgr_uac_cancelled.to_string(),
                ElevatedHelperResult::TimedOut => s.app.settings_taskmgr_timed_out.to_string(),
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_ACCESS_DENIED)
                | ElevatedHelperResult::LaunchFailed(_)
                | ElevatedHelperResult::Exited(_) => s.app.settings_taskmgr_need_admin.to_string(),
            };
            (actual, msg)
        }
        Err(CoreError::Win32(code))
            if code == windows::Win32::Foundation::ERROR_ALREADY_EXISTS.0 =>
        {
            (
                verify_replaced(),
                s.app.settings_taskmgr_foreign_close_first.to_string(),
            )
        }
        Err(CoreError::Win32(code)) if code == IFEO_VERIFY_FAILED_WIN32 => (
            verify_replaced(),
            s.app.settings_taskmgr_verify_failed.to_string(),
        ),
        Err(e) => (
            verify_replaced(),
            super::fmt_err(s.errors.change_taskmgr_failed, &e),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ElevatedHelperResult, IFEO_HELPER_EXIT_FOREIGN, IFEO_HELPER_EXIT_OK,
        IFEO_VERIFY_FAILED_WIN32, IfeoRemoveOutcome, apply_autostart_toggle, autostart_toggle_plan,
        normal_startup_error, reconcile_ifeo_toggle,
    };
    use std::cell::RefCell;
    use velt_core::{CoreError, autostart_task::TaskStatus};

    #[test]
    fn default_run_permission_import_is_opt_in_and_reset_is_plain() {
        use velt_core::{VeltSettings, parse_settings_json, serialize_settings_json};
        let source = VeltSettings {
            default_run_as_admin: true,
            ..Default::default()
        };
        let imported = parse_settings_json(&serialize_settings_json(&source)).unwrap();
        assert!(!super::imported_permission(
            imported.default_run_as_admin,
            false,
            || false
        ));
        assert!(super::imported_permission(
            imported.default_run_as_admin,
            false,
            || true
        ));
        assert!(super::imported_permission(true, true, || panic!(
            "already opted in"
        )));
        let old = parse_settings_json("{}").unwrap();
        assert!(!super::imported_permission(
            old.default_run_as_admin,
            true,
            || panic!("old file")
        ));
        assert!(!VeltSettings::default().default_run_as_admin);
    }

    #[test]
    fn disabling_normal_startup_never_queries_elevated_startup() {
        assert_eq!(
            autostart_toggle_plan(false, || Ok(true), || panic!("must not query scheduler")),
            Ok((false, false)),
        );
    }

    #[test]
    fn enabling_normal_startup_requires_a_known_nonconflicting_elevated_state() {
        assert_eq!(
            autostart_toggle_plan(
                false,
                || Ok(false),
                || Err("query failed 0x80070005".into())
            ),
            Err("query failed 0x80070005".into()),
        );
        for status in [TaskStatus::Foreign, TaskStatus::InvalidConfiguration] {
            assert!(autostart_toggle_plan(false, || Ok(false), || Ok(status)).is_err());
        }
        for status in [TaskStatus::Missing, TaskStatus::Disabled] {
            assert_eq!(
                autostart_toggle_plan(false, || Ok(false), || Ok(status)),
                Ok((true, false))
            );
        }
        assert_eq!(
            autostart_toggle_plan(false, || Ok(false), || Ok(TaskStatus::Enabled)),
            Ok((true, true)),
        );
    }

    #[test]
    fn elevated_toggle_reads_normal_state_only_before_enabling_or_repairing() {
        assert_eq!(
            autostart_toggle_plan(
                true,
                || panic!("must not query registry"),
                || Ok(TaskStatus::Enabled)
            ),
            Ok((false, false)),
        );
        for status in [
            TaskStatus::Missing,
            TaskStatus::Disabled,
            TaskStatus::InvalidConfiguration,
        ] {
            assert_eq!(
                autostart_toggle_plan(true, || Ok(true), || Ok(status)),
                Ok((true, true))
            );
            assert_eq!(
                autostart_toggle_plan(true, || Err("registry denied".into()), || Ok(status)),
                Err("registry denied".into()),
            );
        }
        assert!(autostart_toggle_plan(true, || Ok(false), || Ok(TaskStatus::Foreign)).is_err());
    }

    #[test]
    fn startup_diagnostics_retain_registry_error_codes() {
        assert!(
            normal_startup_error("读取普通自启", CoreError::AccessDenied).contains("0x80070005")
        );
        assert!(normal_startup_error("读取普通自启", CoreError::Win32(87)).contains("0x80070057"));
    }

    #[test]
    fn autostart_switch_disables_other_before_enabling_target() {
        let calls = RefCell::new(Vec::new());
        let result: Result<(), ()> = apply_autostart_toggle(
            true,
            true,
            |value| {
                calls.borrow_mut().push(("target", value));
                Ok(())
            },
            |value| {
                calls.borrow_mut().push(("other", value));
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(*calls.borrow(), [("other", false), ("target", true)]);
    }

    #[test]
    fn autostart_disable_does_not_enable_the_other_mode() {
        let calls = RefCell::new(Vec::new());
        let result: Result<(), ()> = apply_autostart_toggle(
            false,
            false,
            |value| {
                calls.borrow_mut().push(value);
                Ok(())
            },
            |_| panic!("unrelated startup mode must not change"),
        );
        assert!(result.is_ok());
        assert_eq!(*calls.borrow(), [false]);
    }

    #[test]
    fn autostart_failure_restores_the_previous_mode() {
        let calls = RefCell::new(Vec::new());
        let result = apply_autostart_toggle(
            true,
            true,
            |_| Err("create failed"),
            |value| {
                calls.borrow_mut().push(value);
                Ok(())
            },
        );
        assert_eq!(result, Err("create failed"));
        assert_eq!(*calls.borrow(), [false, true]);
    }

    #[test]
    fn autostart_cannot_create_a_duplicate_when_other_removal_is_denied() {
        let result = apply_autostart_toggle(
            true,
            true,
            |_| panic!("must not enable a second startup entry"),
            |_| Err("access denied"),
        );
        assert_eq!(result, Err("access denied"));
    }

    #[test]
    fn ifeo_toggle_reconciles_direct_write_and_verification_failure() {
        let s = velt_core::i18n::strings();
        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Ok(IfeoRemoveOutcome::Removed),
            |_| panic!("direct write succeeded"),
            || true,
        );
        assert!(enabled);
        assert_eq!(msg, s.app.settings_taskmgr_replaced);

        // Write returned Ok, but HKLM readback shows it did not persist (e.g. AV/policy blocked).
        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Ok(IfeoRemoveOutcome::Removed),
            |_| panic!("direct write succeeded"),
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_verify_failed);

        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::Win32(IFEO_VERIFY_FAILED_WIN32)),
            |_| panic!("verify failure should not re-prompt UAC"),
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_verify_failed);
    }

    #[test]
    fn ifeo_toggle_reconciles_elevated_helper_outcomes() {
        let s = velt_core::i18n::strings();
        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::AccessDenied),
            |enable| {
                assert!(enable);
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK)
            },
            || true,
        );
        assert!(enabled);
        assert_eq!(msg, s.app.settings_taskmgr_replaced);

        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::AccessDenied),
            |_| ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK),
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_verify_failed);

        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::AccessDenied),
            |_| ElevatedHelperResult::Cancelled,
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_uac_cancelled);

        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::AccessDenied),
            |_| ElevatedHelperResult::TimedOut,
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_timed_out);

        let (enabled, msg) = reconcile_ifeo_toggle(
            true,
            Err(CoreError::AccessDenied),
            |_| ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_FOREIGN),
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_foreign_close_first);

        let (enabled, msg) = reconcile_ifeo_toggle(
            false,
            Err(CoreError::AccessDenied),
            |enable| {
                assert!(!enable);
                ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK)
            },
            || false,
        );
        assert!(!enabled);
        assert_eq!(msg, s.app.settings_taskmgr_restored);
    }

    #[test]
    fn set_widget_net_speed_order_propagates_to_settings_ui_and_widget_configs() {
        use super::apply_widget_net_speed_order;
        use crate::{pill_cfg_from_settings, taskbar_cfg_from_settings};
        use velt_core::{NetSpeedOrder, VeltSettings};
        use velt_ui::VeltUi;

        let mut settings = VeltSettings::default();
        let mut ui = VeltUi::new(96).expect("ui init");

        apply_widget_net_speed_order(&mut settings, Some(&mut ui), NetSpeedOrder::DownloadTop);
        assert_eq!(settings.widget_net_speed_order, NetSpeedOrder::DownloadTop);
        assert_eq!(ui.widget_net_speed_order, NetSpeedOrder::DownloadTop);
        assert_eq!(
            pill_cfg_from_settings(&settings).net_speed_order,
            NetSpeedOrder::DownloadTop
        );
        assert_eq!(
            taskbar_cfg_from_settings(&settings, false, true).net_speed_order,
            NetSpeedOrder::DownloadTop
        );

        apply_widget_net_speed_order(&mut settings, Some(&mut ui), NetSpeedOrder::UploadTop);
        assert_eq!(settings.widget_net_speed_order, NetSpeedOrder::UploadTop);
        assert_eq!(ui.widget_net_speed_order, NetSpeedOrder::UploadTop);
        assert_eq!(
            pill_cfg_from_settings(&settings).net_speed_order,
            NetSpeedOrder::UploadTop
        );
        assert_eq!(
            taskbar_cfg_from_settings(&settings, true, false).net_speed_order,
            NetSpeedOrder::UploadTop
        );
    }
}
