//! `WindowHandler` implementation for `VeltApp` (window lifecycle, input and
//! painting callbacks), extracted from `main.rs`.

use super::*;

const USER_SESSION_REFRESH: std::time::Duration = std::time::Duration::from_secs(5);

fn session_action_id(action: &UiAction) -> Option<u32> {
    match *action {
        UiAction::DisconnectSession(id) | UiAction::ConfirmLogoffSession(id) => Some(id),
        _ => None,
    }
}

impl PressedAction {
    fn still_targets(&self, ui: &VeltUi, process: Option<(u32, i64)>, x: f32, y: f32) -> bool {
        self.page == ui.page_generation
            && self.process == process
            && ui.hit_test(x, y) == self.action
            && self.matches_session(&ui.sessions)
    }

    fn matches_session(&self, sessions: &[velt_core::UserSession]) -> bool {
        session_action_id(&self.action).is_none_or(|id| {
            self.session.as_ref().is_some_and(|pressed| {
                sessions
                    .iter()
                    .any(|current| current.session_id == id && pressed.same_login(current))
            })
        })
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
            let theme_id = ThemeId::resolve_or_default(&st.settings.theme_id);
            let accent = AccentColor::from_u8(st.settings.accent_color);
            let custom_hex = st.settings.custom_accent_hex;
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
            st.theme = Theme::with_theme_custom_accent(theme_id, mode, accent, custom_hex);
            set_window_dark_mode(hwnd, effective_dark);
            st.settings.clone()
        };
        if settings_copy.always_on_top {
            set_window_topmost(hwnd, true);
        }
        match VeltUi::new_with_font_scale(dpi, settings_copy.font_scale_pct) {
            Ok(mut ui) => {
                let accent = AccentColor::from_u8(settings_copy.accent_color);
                let custom_hex = settings_copy.custom_accent_hex;
                let theme_id = ThemeId::resolve_or_default(&settings_copy.theme_id);
                let initial_theme = self.pill_shared.borrow().theme;
                ui.set_custom_accent(accent, custom_hex);
                ui.theme_follow_system = settings_copy.theme_follow_system;
                ui.set_theme_id(theme_id);
                ui.theme = initial_theme;
                ui.set_sidebar_state(settings_copy.sidebar_state);
                ui.row_density = settings_copy.row_density;
                ui.set_language(settings_copy.language, velt_core::i18n::current_lang());
                ui.sample_interval_ms = settings_copy.sample_interval_ms;
                ui.cpu_use_utility = settings_copy.cpu_use_utility;
                ui.leak_detection_enabled = settings_copy.leak_detection_enabled;
                ui.leak_ignored_processes = settings_copy.leak_ignored_processes.clone();
                ui.hover_pause_sort = settings_copy.hover_pause_sort;
                ui.byte_unit = settings_copy.byte_unit;
                ui.apply_process_columns(&settings_copy);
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
                ui.taskbar_display_monitor = settings_copy.taskbar_display_monitor;
                ui.taskbar_monitor_count = taskbar_monitor_count();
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
                if !ui.uses_left_nav() && !self.start_minimized {
                    ui.trigger_tab_fade();
                }
                ui.set_ifeo_registration(query_taskmgr_replacement().ok());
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
        #[cfg(feature = "plus")]
        {
            actions::plus::load_plus_alerts_config(self);
            if self.ui.as_ref().is_some_and(|u| {
                matches!(
                    u.active_tab,
                    ActiveTab::Kernel | ActiveTab::Performance | ActiveTab::Settings
                )
            }) {
                actions::plus::on_enter_plus_tab(self);
            }
        }
        self.refresh_tab_data();
        self.restart_collector(settings_copy.sample_interval_ms);
        velt_win32::start_health_timer(hwnd);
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
            // A disconnected taskbar falls back to the primary until it returns.
            // Keep the user's preferred monitor in settings, not the fallback.
            ui.taskbar_display_monitor =
                if pill_settings.taskbar_display_monitor < ui.taskbar_monitor_count {
                    pill_settings.taskbar_display_monitor
                } else {
                    0
                };
            ui.widget_net_speed_order = pill_settings.widget_net_speed_order;
            ui.widget_metric_order = pill_settings.widget_metric_order;
            ui.widget_density = pill_settings.widget_density;
            ui.widget_show_labels = pill_settings.widget_show_labels;
        }
        self.sync_port_collection();
        self.sync_caret_timer(hwnd, false);
        let (missing, needs_anim) = if let Some(ui) = &mut self.ui {
            ui.paint(hwnd, &self.state);
            (ui.take_pending_icons(), ui.has_pending_animation())
        } else {
            (Vec::new(), false)
        };
        #[cfg(feature = "plus")]
        actions::plus::request_visible_driver_digest(self);
        if needs_anim {
            self.ensure_animating(hwnd);
        }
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

    fn take_retry_paint(&mut self) -> bool {
        self.ui.as_ref().is_some_and(VeltUi::take_retry_paint)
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

    fn on_display_changed(&mut self, hwnd: HWND) {
        if let Some(ui) = &mut self.ui {
            ui.taskbar_monitor_count = taskbar_monitor_count();
            invalidate(hwnd);
        }
        // A style transition may have cached an anchor on a disconnected screen.
        self.pill_shared.borrow_mut().pill_placement = None;
        sync_pills_layout(&self.pill_shared);
    }

    fn on_tray_recreated(&mut self, hwnd: HWND) {
        self.on_display_changed(hwnd);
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
            .is_some_and(|ui| ui.update_text_input_drag(&self.state.search_query, x))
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
            if self.ui.as_ref().is_some_and(VeltUi::title_tooltip_pending) {
                self.ensure_animating(hwnd);
            }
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
            ui.stop_text_input_drag();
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
        if let Some(pressed) = pressed
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| pressed.still_targets(ui, self.state.selected_process, x, y))
        {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
            }
            actions::dispatch(self, hwnd, &pressed.action);
            self.sync_caret_timer(hwnd, false);
            self.ensure_animating(hwnd);
        }
        invalidate(hwnd);
    }

    fn on_mouse_leave(&mut self, hwnd: HWND) {
        if let Some(ui) = &mut self.ui {
            ui.pointer_left();
            invalidate(hwnd);
        }
    }

    fn on_capture_lost(&mut self, hwnd: HWND) {
        self.pressed_action = None;
        self.window_spy_active = false;
        if let Some(ui) = &mut self.ui {
            ui.mouse_down = false;
            ui.window_spy_active = false;
            ui.stop_text_input_drag();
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
                self.refresh_selected_detail();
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
            if ui.start_text_input_drag(&self.state.search_query, x, y) {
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
        #[cfg(feature = "theme-neutral")]
        let batch_confirm = matches!(action, UiAction::ConfirmNeutralBatchEnd(_));
        #[cfg(not(feature = "theme-neutral"))]
        let batch_confirm = false;
        if batch_confirm
            || matches!(
                action,
                UiAction::EndSelected
                    | UiAction::EndTreeSelected
                    | UiAction::NeutralBatchEnd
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
                    | UiAction::SetIfeo(_)
            )
        {
            if let Some(ui) = &self.ui {
                let session = session_action_id(&action)
                    .and_then(|id| ui.sessions.iter().find(|s| s.session_id == id))
                    .cloned();
                self.pressed_action = Some(PressedAction {
                    action,
                    process: self.state.selected_process,
                    page: ui.page_generation,
                    session,
                });
            }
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

        if let Some(key) = self.ui.as_ref().and_then(VeltUi::context_process_instance)
            && !self.state.is_process_live(key)
        {
            if let Some(ui) = &mut self.ui {
                ui.close_context_menu();
            }
            invalidate(hwnd);
            return;
        }
        if action == UiAction::OpenUserSessionMenu {
            self.on_mouse_right_up(hwnd, x, y);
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

        #[cfg(feature = "plus")]
        let had_webhook_focus = self
            .ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::PlusWebhookUrl));
        #[cfg(feature = "plus")]
        let mut left_webhook_focus = false;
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
                #[cfg(feature = "plus")]
                UiAction::PlusFocusWebhookUrl => FocusedInput::PlusWebhookUrl,
                #[cfg(feature = "plus")]
                UiAction::PlusFocusRuleTarget => FocusedInput::PlusRuleTarget,
                #[cfg(feature = "plus")]
                UiAction::PlusFocusDriverSearch => FocusedInput::PlusDriverSearch,
                _ => FocusedInput::None,
            };
            #[cfg(feature = "plus")]
            {
                left_webhook_focus =
                    had_webhook_focus && next_focus != FocusedInput::PlusWebhookUrl;
            }
            ui.set_focused_input(next_focus);
        }
        #[cfg(feature = "plus")]
        if left_webhook_focus {
            actions::plus::save_plus_alerts_config(self);
        }

        if actions::dispatch(self, hwnd, &action) == actions::DispatchFlow::ReturnEarly {
            return;
        }

        let base_reset_caret = matches!(
            action,
            UiAction::FocusSearch
                | UiAction::FocusHunterInput
                | UiAction::FocusRuleInput
                | UiAction::FocusRuleMemory
                | UiAction::FocusRunInput
                | UiAction::OpenPalette
                | UiAction::OpenRunModal
        );
        #[cfg(feature = "plus")]
        let plus_reset_caret = matches!(
            action,
            UiAction::PlusFocusWebhookUrl | UiAction::PlusFocusRuleTarget
        );
        #[cfg(not(feature = "plus"))]
        let plus_reset_caret = false;
        let reset_caret = base_reset_caret || plus_reset_caret;
        self.sync_caret_timer(hwnd, reset_caret);

        self.ensure_animating(hwnd);
        invalidate(hwnd);
    }

    fn on_mouse_double_click(&mut self, hwnd: HWND, x: f32, y: f32) {
        if let Some(ui) = &mut self.ui
            && ui.double_click_text_input(&self.state.search_query, x, y)
        {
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
                    if let Some(ui) = &mut self.ui {
                        ui.trigger_proc_group_expand(pid);
                    }
                    self.state.toggle_group_expanded(&group_key);
                }
            }
            DoubleClickAction::ToggleTreeNode(pid) => {
                if let Some(ui) = &mut self.ui {
                    ui.trigger_proc_group_expand(pid);
                }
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
        if ctrl && vk == b'C' as u16 && self.ui.as_ref().and_then(VeltUi::visible_message).is_some()
        {
            actions::dispatch(self, hwnd, &UiAction::CopyMessageDetails);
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
                    ui.select_all_focused_text(&self.state.search_query);
                }
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
            }
            return;
        }

        if ctrl && (vk == b'C' as u16 || vk == b'X' as u16) {
            let cut = vk == b'X' as u16;
            if self.ui.as_ref().is_some_and(VeltUi::has_focused_text_input) {
                let selected = self
                    .ui
                    .as_ref()
                    .and_then(|ui| ui.focused_text_selection(&self.state.search_query));
                if let Some(copied) = selected {
                    let ok = self.write_input_clipboard(hwnd, &copied);
                    if let Some(ui) = &mut self.ui {
                        if !ok {
                            ui.show_toast(
                                velt_core::i18n::strings().app.clipboard_unavailable_kept,
                            );
                        } else if cut {
                            ui.cut_focused_selection(&mut self.state.search_query);
                            if ui.is_input_focused(FocusedInput::Search) {
                                self.clear_selection_if_hidden();
                            }
                        }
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
            } else {
                self.handle_text_caret_key(hwnd, vk, ctrl);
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

        if vk == 0x5D
            && self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.active_tab == ActiveTab::Processes && !ui.any_overlay_open())
            && let Some((pid, created)) = self.state.selected_process
        {
            actions::dispatch(self, hwnd, &UiAction::OpenProcessMenu(pid, created));
            invalidate(hwnd);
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
                    ui.reset_palette_input_state();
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
                        ui.reset_palette_input_state();
                    }
                }
                0x26 => {
                    if let Some(ui) = &mut self.ui {
                        ui.palette_selected = ui.palette_selected.saturating_sub(1);
                        ui.clear_focused_selection();
                    }
                }
                0x28 => {
                    if let Some(ui) = &mut self.ui {
                        let max_idx = ui.palette_suggestions(&self.state).len().saturating_sub(1);
                        ui.palette_selected = (ui.palette_selected + 1).min(max_idx);
                        ui.clear_focused_selection();
                    }
                }
                0x23..=0x25 | 0x27 => {
                    let shift = is_shift_down();
                    if let Some(ui) = &mut self.ui {
                        ui.move_focused_caret(&self.state.search_query, vk, ctrl, shift);
                    }
                }
                0x2E => {
                    if let Some(ui) = &mut self.ui {
                        ui.delete_forward_focused_text(&mut self.state.search_query);
                    }
                }
                0x09 => {
                    if let Some(index) = self.ui.as_ref().map(|ui| ui.palette_selected) {
                        self.fill_palette_suggestion(index);
                    }
                }
                0x0D => {
                    let Some(ui) = &mut self.ui else { return };
                    use velt_ui::PaletteEnter;
                    match ui.palette_enter(&self.state) {
                        PaletteEnter::Idle | PaletteEnter::Incomplete(_) => return,
                        PaletteEnter::Fill => {
                            let index = ui.palette_selected;
                            self.fill_palette_suggestion(index);
                        }
                        PaletteEnter::Submit(_) => {
                            let raw = ui.palette_input.trim().to_owned();
                            ui.palette_open = false;
                            ui.reset_palette_input_state();
                            self.execute_palette_command(&raw);
                        }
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
            #[cfg(feature = "plus")]
            if let Some(ui) = &mut self.ui
                && ui.active_tab == ActiveTab::Kernel
                && ui.plus.kernel_tab == velt_ui::PlusKernelTab::Drivers
            {
                ui.close_context_menu();
                ui.close_kernel_driver_detail();
                ui.set_focused_input(FocusedInput::PlusDriverSearch);
                ui.select_all_focused_text(&self.state.search_query);
                self.sync_caret_timer(hwnd, true);
                invalidate(hwnd);
                return;
            }
            if let Some(ui) = &mut self.ui {
                if ui.uses_left_nav() {
                    ui.set_perf_compact(false);
                    let input = match ui.active_tab {
                        ActiveTab::Processes | ActiveTab::Users | ActiveTab::Services => {
                            FocusedInput::Search
                        }
                        ActiveTab::Hunter if ui.hunter_mode == HunterMode::Port => {
                            FocusedInput::HunterPort
                        }
                        ActiveTab::Hunter => FocusedInput::HunterFile,
                        ActiveTab::Settings => FocusedInput::SettingsSearch,
                        _ if ui.is_fluent() && !ui.is_neutral() => FocusedInput::Search,
                        _ => {
                            ui.close_context_menu();
                            actions::dispatch(self, hwnd, &UiAction::OpenPalette);
                            invalidate(hwnd);
                            return;
                        }
                    };
                    ui.close_context_menu();
                    ui.set_focused_input(input);
                    ui.select_all_focused_text(&self.state.search_query);
                    self.sync_caret_timer(hwnd, true);
                    invalidate(hwnd);
                    return;
                }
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
        #[cfg(feature = "plus")]
        if vk == 0x1B && self.ui.as_mut().is_some_and(VeltUi::escape_kernel_page) {
            self.sync_caret_timer(hwnd, false);
            invalidate(hwnd);
            return;
        }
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
                    ui.selected_working_directory = None;
                    self.detail_request = None;
                    handled = true;
                } else if ui.perf_compact() {
                    ui.set_perf_compact(false);
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::RuleMemory) {
                    ui.clear_text_focus();
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::RuleInput) {
                    if !ui.rule_input.is_empty() {
                        ui.rule_input.clear();
                        ui.reset_input_state(FocusedInput::RuleInput);
                    } else {
                        ui.clear_text_focus();
                    }
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::HunterFile) {
                    if !ui.hunter_file_input.is_empty() {
                        ui.hunter_file_input.clear();
                        ui.reset_input_state(FocusedInput::HunterFile);
                    } else {
                        ui.clear_text_focus();
                    }
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::HunterPort) {
                    if !ui.hunter_port_input.is_empty() {
                        ui.hunter_port_input.clear();
                        ui.reset_input_state(FocusedInput::HunterPort);
                        ui.reset_scroll();
                    } else {
                        ui.clear_text_focus();
                    }
                    handled = true;
                } else if ui.is_input_focused(FocusedInput::Search) {
                    if !self.state.search_query.is_empty() {
                        self.state.search_query.clear();
                        ui.reset_input_state(FocusedInput::Search);
                        ui.reset_scroll();
                    } else {
                        ui.clear_text_focus();
                    }
                    handled = true;
                } else if !self.state.search_query.is_empty() {
                    self.state.search_query.clear();
                    ui.reset_input_state(FocusedInput::Search);
                    ui.reset_scroll();
                    handled = true;
                } else if ui.any_input_focused() {
                    ui.clear_text_focus();
                    handled = true;
                } else if ui.has_error_toast() {
                    ui.dismiss_error_toast();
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
            if self
                .collector
                .as_ref()
                .is_none_or(CollectorLoop::is_finished)
            {
                let interval = self.pill_shared.borrow().settings.sample_interval_ms;
                self.restart_collector(interval);
            } else if let Some(collector) = &self.collector {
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
            } else {
                self.handle_text_caret_key(hwnd, vk, ctrl);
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
            } else {
                self.handle_text_caret_key(hwnd, vk, ctrl);
            }
            return;
        }

        if self.ui.as_ref().is_some_and(|u| {
            u.is_input_focused(FocusedInput::RuleInput)
                || u.is_input_focused(FocusedInput::RuleMemory)
        }) {
            self.handle_text_caret_key(hwnd, vk, ctrl);
            return;
        }

        #[cfg(feature = "plus")]
        if let Some(plus_input) = self.ui.as_ref().and_then(|u| {
            if u.is_input_focused(FocusedInput::PlusWebhookUrl) {
                Some(FocusedInput::PlusWebhookUrl)
            } else if u.is_input_focused(FocusedInput::PlusRuleTarget) {
                Some(FocusedInput::PlusRuleTarget)
            } else {
                None
            }
        }) {
            if vk == 0x1B {
                if plus_input == FocusedInput::PlusWebhookUrl {
                    actions::plus::save_plus_alerts_config(self);
                }
                if let Some(ui) = &mut self.ui {
                    ui.clear_text_focus();
                }
                self.sync_caret_timer(hwnd, false);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else if vk == 0x0D {
                let action = match plus_input {
                    FocusedInput::PlusWebhookUrl => UiAction::PlusTestWebhook,
                    _ => UiAction::PlusAddAlertRule,
                };
                let _ = actions::dispatch(self, hwnd, &action);
                self.sync_caret_timer(hwnd, true);
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            } else {
                self.handle_text_caret_key(hwnd, vk, ctrl);
            }
            return;
        }

        let search_focused = self
            .ui
            .as_ref()
            .is_some_and(|u| u.is_input_focused(FocusedInput::Search));
        if search_focused {
            if vk == 0x0D {
                if let Some(ui) = &mut self.ui
                    && ui.active_tab == ActiveTab::Users
                {
                    // This is a list filter; account paths are not file commands.
                    ui.clear_text_focus();
                    self.sync_caret_timer(hwnd, false);
                    invalidate(hwnd);
                    return;
                }
                let query = self.state.search_query.trim().to_owned();
                if query.starts_with(':') {
                    let matches = self.state.matching_process_instances();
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
            } else {
                self.handle_text_caret_key(hwnd, vk, ctrl);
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
                            if let Some(ui) = &mut self.ui {
                                ui.trigger_proc_group_expand(pid);
                            }
                            if self.state.mode == ViewMode::Pro && self.state.tree_view {
                                self.state.toggle_tree_node(pid);
                            } else {
                                self.state.toggle_group_expanded(&item.row.group_key());
                            }
                            self.ensure_animating(hwnd);
                            invalidate(hwnd);
                            return;
                        }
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
            return;
        }
        // Type-to-locate in the Processes list, mirroring Windows Task Manager:
        // typing while no text field is focused jumps to a process whose image
        // name starts with the typed prefix.
        let type_select = self.ui.as_ref().is_some_and(|u| {
            u.active_tab == ActiveTab::Processes
                && u.focused_input == FocusedInput::None
                && !u.any_overlay_open()
                && !u.is_context_menu_open()
        });
        if type_select && type_select_process(self, hwnd, ch) {
            invalidate(hwnd);
        }
    }

    fn on_timer(&mut self, hwnd: HWND) {
        let (ui_keep, dirty) = self
            .ui
            .as_mut()
            .map_or((false, false), |ui| ui.tick_animations(&self.state));
        let now = std::time::Instant::now();
        // SAFETY: visibility is queried on the live main window on the UI thread.
        let main_visible = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
        let (keep, pill, pill_done, taskbar, taskbar_done) = {
            let mut st = self.pill_shared.borrow_mut();
            if !main_visible {
                if let Some(tr) = &mut st.pill_transition {
                    tr.start_without_curtain(now);
                }
                if let Some(tr) = &mut st.taskbar_transition {
                    tr.start_without_curtain(now);
                }
            }
            let pill_done = st.pill_transition.is_some_and(|t| !t.is_active(now));
            let taskbar_done = st.taskbar_transition.is_some_and(|t| !t.is_active(now));
            if pill_done {
                st.pill_transition = None;
            }
            if taskbar_done {
                st.taskbar_transition = None;
                st.taskbar_frame = None;
            }
            let pill = (pill_done || st.pill_transition.is_some_and(|t| t.is_running(now)))
                .then_some(st.pill_hwnd)
                .flatten();
            let taskbar = st
                .taskbar_transition
                .is_some_and(|t| t.is_running(now))
                .then_some(st.taskbar_hwnd)
                .flatten();
            (
                st.pill_transition.is_some() || st.taskbar_transition.is_some(),
                pill,
                pill_done,
                taskbar,
                taskbar_done,
            )
        };
        if !ui_keep && !keep {
            self.animating = false;
            set_animation_timer(hwnd, false);
        }
        if dirty && main_visible {
            invalidate(hwnd);
        }
        if let Some(p) = pill {
            if pill_done {
                layout_floating_pill(&self.pill_shared, p, now);
            } else {
                advance_floating_pill_frame(&self.pill_shared, p, now);
            }
            invalidate(p);
        }
        if taskbar_done {
            sync_taskbar_display_layout(&self.pill_shared);
        } else if let Some(t) = taskbar {
            invalidate(t);
        }
    }
    fn on_health_timer(&mut self, hwnd: HWND) {
        // Page workers can recover independently even if the sampler stopped notifying us.
        if self.tab_poll_due.is_some() {
            // SAFETY: only query visibility of the timer's live main window.
            self.poll_tab_data(std::time::Instant::now(), unsafe {
                IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
            });
        }
        let interval = self
            .pill_shared
            .borrow()
            .settings
            .sample_interval_ms
            .max(if self.fullscreen_throttled { 2000 } else { 0 });
        let since = self
            .last_sample_success
            .unwrap_or(self.collector_started)
            .max(self.collector_started);
        if since.elapsed().as_millis() >= u128::from(interval.saturating_mul(3).max(6000)) {
            let stopped = self
                .collector
                .as_ref()
                .is_none_or(CollectorLoop::is_finished);
            if self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.sample_failure.is_none())
            {
                let reason = if stopped {
                    velt_core::i18n::choose("采集线程已退出", "Collector stopped")
                } else {
                    velt_core::i18n::choose("采集超时", "Collector timed out")
                };
                self.report_sampling_failure(reason.into());
                invalidate(hwnd);
            }
            if stopped {
                self.restart_collector(interval);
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
        let clean_reports = self.pending_clean.lock().map_or_else(
            |err| std::mem::take(&mut *err.into_inner()),
            |mut q| std::mem::take(&mut *q),
        );
        for (trigger, report, ok) in clean_reports {
            self.complete_automatic_clean(trigger, ok, std::time::Instant::now());
            if ok {
                self.record_memory_clean(trigger, &report);
            } else if let Some(ui) = &mut self.ui {
                ui.cancel_memory_clean_animation();
                ui.last_mem_clean_summary = Some(report.message.clone());
                refresh_memory_overview(ui, &self.state);
            }
            // SAFETY: hwnd is the live main window; these queries do not change visibility.
            let visible = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
            if trigger == CleanTrigger::Hotkey && !visible {
                velt_win32::show_tray_notification(hwnd, &report.message);
            }
            if matches!(trigger, CleanTrigger::Pill | CleanTrigger::Taskbar)
                && let Some(ui) = &mut self.ui
            {
                ui.show_toast_with_tone(
                    if ok {
                        ToastTone::Info
                    } else {
                        ToastTone::Error
                    },
                    report.message,
                );
            }
            self.ensure_animating(hwnd);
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
            if let Some(ui) = &mut self.ui {
                dirty |= std::mem::take(&mut ui.hunter_query_pending);
            }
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
            while let Some((tone, mut msg)) = results.pop_front() {
                if n > 1 && results.is_empty() {
                    msg.push_str(&format!(
                        "{}{n}{}",
                        s.app.alert_batch_prefix, s.app.alert_batch_suffix
                    ));
                }
                ui.show_toast_with_tone(tone, msg);
            }
            if n > 0 {
                dirty = true;
                self.ensure_animating(hwnd);
            }
        }
        if let Some(ui) = &mut self.ui
            && std::mem::take(&mut self.pill_shared.borrow_mut().settings_save_failed)
        {
            ui.queue_error_alert(
                velt_core::i18n::strings()
                    .app
                    .settings_save_failed_session_only
                    .to_owned(),
            );
            dirty = true;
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
                    ui.selected_working_directory = None;
                    ui.selected_threads.clear();
                    ui.selected_handles.clear();
                    ui.selected_modules.clear();
                    ui.selected_trust = None;
                    #[cfg(feature = "plus")]
                    {
                        ui.selected_protection = None;
                        ui.selected_privileges = None;
                    }
                    ui.show_toast(s.app.detail_target_exited_toast);
                } else {
                    ui.selected_detail = result.detail;
                    ui.selected_env = None;
                    ui.selected_working_directory = result.working_directory.map(|directory| {
                        (
                            velt_core::ProcessKey::new(result.pid, result.create_time),
                            directory,
                        )
                    });
                    ui.selected_threads = result.threads;
                    ui.selected_modules = result.modules;
                    #[cfg(feature = "plus")]
                    {
                        ui.selected_protection = result
                            .protection
                            .map(|p| (result.pid, result.create_time, p));
                        if result.tab == DrawerTab::Privileges {
                            ui.selected_privileges = Some((
                                result.pid,
                                result.create_time,
                                result
                                    .privileges
                                    .into_iter()
                                    .map(|p| (Arc::<str>::from(p.name), p.enabled))
                                    .collect(),
                            ));
                        }
                    }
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
                    ui.selected_working_directory = None;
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
            match result {
                Ok(TabData::Startup(items)) if ui.active_tab == ActiveTab::Startup => {
                    ui.set_startups(items);
                    dirty = true;
                }
                Ok(TabData::Users(items)) if ui.active_tab == ActiveTab::Users => {
                    self.tab_poll_due =
                        Some((page, std::time::Instant::now() + USER_SESSION_REFRESH));
                    dirty |= ui.set_sessions(items);
                }
                Err(_) if ui.active_tab == ActiveTab::Users => {
                    self.tab_poll_due =
                        Some((page, std::time::Instant::now() + USER_SESSION_REFRESH));
                    dirty |= ui.set_session_read_failed();
                }
                Ok(TabData::Services(items)) if ui.active_tab == ActiveTab::Services => {
                    use velt_core::ServiceStatus::{StartPending, StopPending};
                    self.tab_poll_due = items
                        .iter()
                        .any(|s| matches!(s.status, StartPending | StopPending))
                        .then(|| {
                            (
                                page,
                                std::time::Instant::now() + std::time::Duration::from_secs(2),
                            )
                        });
                    self.tab_poll_due.get_or_insert_with(|| {
                        (
                            page,
                            std::time::Instant::now() + std::time::Duration::from_secs(10),
                        )
                    });
                    ui.set_services(items);
                    dirty = true;
                }
                Err(e) => {
                    ui.report_page_failure(&e);
                    self.tab_poll_due = Some((
                        page,
                        std::time::Instant::now() + std::time::Duration::from_secs(5),
                    ));
                    dirty = true;
                }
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
                    ui.queue_error_alert(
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
        #[cfg(feature = "plus")]
        if actions::plus::poll_plus_workers(self) {
            dirty = true;
        }

        let event = self.shared.take_event();
        if let Some(velt_state::CollectorEvent::Failed(reason)) = &event {
            self.report_sampling_failure(reason.clone());
            dirty = true;
        }
        if let Some(velt_state::CollectorEvent::Snapshot(snap)) = event {
            if !snap.summary.telemetry_pending {
                self.last_sample_success = Some(std::time::Instant::now());
                if let Some(ui) = &mut self.ui {
                    ui.sample_recovered();
                }
            }
            let cpu = snap.summary.cpu_rate();
            let mem_pct = if snap.summary.memory_total_bytes == 0 {
                0.0
            } else {
                (snap.summary.memory_used_bytes as f64 / snap.summary.memory_total_bytes as f64
                    * 100.0) as f32
            };
            self.state.leak_detector.set_rules(&self.rules);
            self.state.apply_snapshot(snap.clone());
            #[cfg(feature = "plus")]
            let plus_gpu_sensor = {
                let vendor_gpus = self
                    .ui
                    .as_ref()
                    .and_then(|u| u.plus.hardware_sensors.as_ref())
                    .map_or(&[][..], |hw| hw.vendor_gpus.as_slice());
                let summary = velt_core::plus::GpuSensorSummary::resolve(
                    snap.summary.gpus.first(),
                    vendor_gpus,
                );
                if let Some(ui) = &mut self.ui {
                    ui.plus.gpu_sensor = summary;
                }
                summary
            };
            #[cfg(feature = "plus")]
            {
                actions::plus::tick_plus(self, &snap, cpu, mem_pct);
            }
            self.retry_window_pick(hwnd);
            dirty = true;
            {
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
            let mut spark_full = [0.0f32; 16];
            let vals = self.state.live_cpu_history.copy_values(&mut spark_full);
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
            let now = std::time::Instant::now();
            if !snap.summary.telemetry_pending
                && self.automatic_clean_retry.is_none_or(|t| now >= t)
                && !self.clean_in_flight.load(Ordering::Acquire)
            {
                let threshold_due = auto_thresh.is_some_and(|thresh| mem_pct >= f32::from(thresh))
                    && self
                        .last_auto_clean
                        .is_none_or(|t| t.elapsed().as_secs() >= 300);
                let scheduled_due = auto_interval.is_some_and(|mins| {
                    self.last_interval_clean
                        .is_none_or(|t| t.elapsed().as_secs() >= u64::from(mins) * 60)
                }) && !mem_targets.is_empty();
                let request = if threshold_due {
                    Some((MemoryCleanTargets::gentle(), CleanTrigger::Threshold))
                } else if scheduled_due {
                    Some((mem_targets, CleanTrigger::Scheduled))
                } else {
                    None
                };
                if let Some((targets, trigger)) = request {
                    // Also cover a full queue, a failed spawn or a completion waiting in the mailbox.
                    self.automatic_clean_retry = Some(now + std::time::Duration::from_secs(60));
                    self.run_memory_clean_targets_with_trigger(
                        MemoryCleanMode::Gentle,
                        targets,
                        trigger,
                    );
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
                st.gpu_pct = snap.summary.widget_gpu_rate();
                st.npu_pct = snap.summary.npus.first().map(|n| n.utilization_percent);
                let primary_gpu = snap.summary.gpus.first();
                #[cfg(not(feature = "plus"))]
                {
                    st.temp_celsius = primary_gpu.and_then(|g| g.temp_celsius);
                }
                #[cfg(feature = "plus")]
                {
                    let _ = primary_gpu;
                    st.temp_celsius = plus_gpu_sensor
                        .temperature_celsius
                        .and_then(|t| u32::try_from(t).ok());
                    st.power_watts = plus_gpu_sensor.power_watts;
                    st.fan_rpm = plus_gpu_sensor.fan_rpm;
                    st.fan_percent = plus_gpu_sensor.fan_percent;
                }
                st.disk_pct = snap.summary.widget_disk_rate();
                if let Some(ui) = &self.ui {
                    st.theme = ui.theme;
                }
            }
            let (
                pill_enabled,
                taskbar_enabled,
                taskbar_side,
                taskbar_monitor,
                pill_hwnd,
                taskbar_hwnd,
            ) = {
                let st = self.pill_shared.borrow();
                (
                    st.settings.floating_pill_enabled,
                    st.settings.taskbar_display_enabled,
                    st.settings.taskbar_display_side,
                    st.settings.taskbar_display_monitor,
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
                ui.taskbar_display_monitor = taskbar_monitor;
            }
            if (pill_enabled && pill_hwnd.is_some()) || (taskbar_enabled && taskbar_hwnd.is_some())
            {
                sync_pills_layout(&self.pill_shared);
            }
            self.refresh_selected_detail();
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
            let excluded = [
                hwnd,
                st.pill_hwnd.unwrap_or(hwnd),
                st.taskbar_hwnd.unwrap_or(hwnd),
            ];
            let fs = (st.settings.fullscreen_throttle_sampling
                || st.settings.fullscreen_silence_alerts)
                && is_foreground_fullscreen_any(&excluded);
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
        if (dirty || self.tab_poll_due.is_some())
            // SAFETY: visibility queries only inspect the live main window.
            && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
        {
            self.poll_tab_data(std::time::Instant::now(), true);
            if dirty {
                self.ensure_animating(hwnd);
                invalidate(hwnd);
            }
        }
    }

    fn on_hidden_to_tray(&mut self) {
        // Recheck both independent widgets after the foreground app changes.
        sync_pills_layout(&self.pill_shared);
        self.caret_timer_on = false;
        let moving = {
            let st = self.pill_shared.borrow();
            st.pill_transition.is_some() || st.taskbar_transition.is_some()
        };
        self.animating = moving;
        if let Some(hwnd) = self.hwnd {
            set_animation_timer(hwnd, moving);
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
        sync_pills_layout(&self.pill_shared);
        // The restore notification is deferred and can arrive after another minimize.
        // SAFETY: only queries the live main window.
        self.poll_tab_data(std::time::Instant::now(), unsafe {
            IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
        });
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
        #[cfg(feature = "plus")]
        actions::plus::save_plus_alerts_config(self);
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

#[cfg(test)]
mod session_tests {
    use super::*;
    use velt_core::{SessionState, UserSession};

    #[test]
    fn a_session_action_pressed_before_a_new_login_cannot_target_it() {
        let session = UserSession {
            session_id: 7,
            username: "Alex".into(),
            domain: "HOST".into(),
            session_name: "Console".into(),
            state: SessionState::Active,
            logon_time: 100,
        };
        for action in [
            UiAction::DisconnectSession(7),
            UiAction::ConfirmLogoffSession(7),
        ] {
            let pressed = PressedAction {
                action,
                process: None,
                page: 1,
                session: Some(session.clone()),
            };
            assert!(pressed.matches_session(std::slice::from_ref(&session)));
            assert!(!pressed.matches_session(&[]));
            assert!(!pressed.matches_session(&[UserSession {
                logon_time: 200,
                ..session.clone()
            }]));
            assert!(!pressed.matches_session(&[UserSession {
                username: "Other".into(),
                ..session.clone()
            }]));
        }
    }
}
