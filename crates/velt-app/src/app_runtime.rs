//! Runtime refresh, collectors, tab changes, detail/lock inspection and theme sync for `VeltApp`.

use super::*;

impl VeltApp {
    pub(crate) fn sync_caret_timer(&mut self, hwnd: HWND, reset: bool) {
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

    pub(crate) fn ensure_animating(&mut self, hwnd: HWND) {
        // SAFETY: hwnd is the live main window; both calls only inspect its visibility.
        if unsafe { !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() } {
            return;
        }
        if !self.animating {
            self.animating = true;
            set_animation_timer(hwnd, true);
        }
    }

    /// Keeps the animation timer alive for pill/taskbar theme reveals even
    /// when the main window has no UI animation running (e.g. tray dark toggle).
    pub(crate) fn ensure_widget_animating(&mut self, hwnd: HWND) {
        if hwnd.0.is_null() {
            return;
        }
        if !self.animating {
            self.animating = true;
            set_animation_timer(hwnd, true);
        }
    }

    pub(crate) fn restart_collector(&mut self, interval_ms: u64) {
        if let Some(collector) = &self.collector
            && !collector.is_finished()
        {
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
        self.collector_started = std::time::Instant::now();
        match CollectorLoop::start_with_ports(
            shared,
            interval_ms,
            include_ports,
            Box::new(move || post_snapshot_ready(raw_hwnd)),
        ) {
            Err(e) => {
                self.shared.publish_result(Err(e));
                post_snapshot_ready(raw_hwnd);
            }
            Ok(loop_handle) => {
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
    }

    pub(crate) fn sync_port_collection(&mut self) {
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

    pub(crate) fn select_tab(&mut self, tab: ActiveTab) {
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
                ui.set_ifeo_registration(query_taskmgr_replacement().ok());
                ui.is_elevated = is_elevated();
                ui.taskbar_monitor_count = taskbar_monitor_count();
            }
        }
        #[cfg(feature = "plus")]
        if matches!(
            tab,
            ActiveTab::Kernel | ActiveTab::Performance | ActiveTab::Settings
        ) {
            actions::plus::on_enter_plus_tab(self);
        }
        self.refresh_tab_data();
        self.sync_port_collection();
        self.refresh_selected_detail();
    }

    pub(crate) fn sync_ctrl_freeze(&mut self, hwnd: HWND, ctrl_down: bool) {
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

    pub(crate) fn refresh_tab_data(&mut self) {
        // Only completed list queries schedule a follow-up, so a slow query
        // cannot be superseded by the polling interval itself.
        self.tab_poll_due = None;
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

    pub(crate) fn poll_tab_data(&mut self, now: std::time::Instant, visible: bool) {
        let Some((page, due)) = self.tab_poll_due else {
            return;
        };
        if !self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.page_generation == page)
        {
            self.tab_poll_due = None;
        } else if visible && now >= due {
            self.refresh_tab_data();
        }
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

    pub(crate) fn queue_initialization(&mut self, hwnd: HWND) {
        if self.instance_guard.is_some()
            && self
                .deferred_start
                .post(|| post_deferred_init(hwnd.0 as isize))
        {
            // A full message queue must not silently skip initialization.
            self.on_deferred_init(hwnd);
        }
    }

    pub(crate) fn accept_window_pick(&mut self, hwnd: HWND, identity: (u32, i64), retry: bool) {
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

    pub(crate) fn retry_window_pick(&mut self, hwnd: HWND) {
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

    pub(crate) fn refresh_selected_detail(&mut self) {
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
                ui.selected_working_directory = None;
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
            ui.selected_working_directory = None;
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

    pub(crate) fn is_pid_visible(&self, pid: u32) -> bool {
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

    pub(crate) fn clear_selection_if_hidden(&mut self) {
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
                ui.selected_working_directory = None;
                ui.selected_threads.clear();
                ui.selected_handles.clear();
                ui.selected_modules.clear();
                ui.selected_trust = None;
            }
        }
    }

    pub(crate) fn process_exe_path(&self, pid: u32) -> String {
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

    pub(crate) fn terminate_pid_with_toast(&mut self, pid: u32, created: i64) {
        self.run_task(move || {
            let s = velt_core::i18n::strings();
            match terminate_process_for_instance(pid, Some(created)) {
                Ok(()) => actions::fmt_u64(s.app.pid_terminated_prefix, pid as u64, ""),
                Err(e) => actions::fmt_err(s.errors.terminate_failed, &e),
            }
        });
    }

    pub(crate) fn toggle_suspend_pid(&mut self, pid: u32, created: i64) {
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

    pub(crate) fn inspect_file_locks(&mut self, path: &str) {
        let paths = parse_lock_paths(path);
        self.inspect_lock_paths(&paths);
    }

    pub(crate) fn inspect_lock_paths(&mut self, raw_paths: &[String]) {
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
            ui.hunter_queried_path = None;
            ui.hunter_query_pending = self.locker_worker.is_some();
            ui.hunter_selected_summary = None;
            ui.hunter_lockers.clear();
            ui.hunter_error =
                (!ui.hunter_query_pending).then(|| s.app.hunter_query_unavailable.to_owned());
            ui.clear_text_focus();
            ui.trigger_tab_fade();
            ui.reset_scroll();
            if ui.hunter_query_pending {
                ui.show_toast(actions::concat_str(
                    s.app.hunter_scanning_prefix,
                    &short_label,
                    s.app.hunter_scanning_suffix,
                ));
            }
        }
        if let (Some(worker), Some(ui)) = (&self.locker_worker, &self.ui) {
            worker.request((paths, self.state.latest.clone(), ui.page_generation));
        }
    }

    pub(crate) fn resolve_target_instances(&self, target: &str) -> Vec<(u32, i64)> {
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
        let motion_enabled = self.ui.as_ref().is_none_or(VeltUi::motion_enabled);
        #[cfg(feature = "theme-switcher")]
        // SAFETY: hwnd is the main window on this thread, queried without changing it.
        let widget_delay = std::time::Duration::from_secs_f32(
            if unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() } {
                self.ui
                    .as_ref()
                    .and_then(VeltUi::theme_switch_remaining_to_switch)
                    .unwrap_or(0.0)
                    .max(0.0)
            } else {
                0.0
            },
        );
        #[cfg(not(feature = "theme-switcher"))]
        let widget_delay = std::time::Duration::ZERO;
        let now = std::time::Instant::now();
        let (effective_dark, follow_system, theme_id, accent, custom_hex, pill_hwnd, taskbar_hwnd) = {
            let mut st = self.pill_shared.borrow_mut();
            let follow_system = st.settings.theme_follow_system;
            let system_dark = if follow_system {
                system_dark_override.unwrap_or_else(query_system_dark_mode)
            } else {
                None
            };
            let effective_dark = st.settings.effective_theme_dark(system_dark);
            let theme_id = ThemeId::resolve_or_default(&st.settings.theme_id);
            let accent = AccentColor::from_u8(st.settings.accent_color);
            let custom_hex = st.settings.custom_accent_hex;
            let mode = if effective_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let theme = Theme::with_theme_custom_accent(theme_id, mode, accent, custom_hex);
            let taskbar_dark = query_system_taskbar_dark_mode().unwrap_or(effective_dark);
            let skin_changed = st.theme.style() != theme.style();
            let theme_changed = theme_identity_changed(&st.theme, &theme);
            let widget_motion = motion_enabled && !theme.high_contrast && !st.theme.high_contrast;
            st.widget_motion_enabled = motion_enabled && !theme.high_contrast;
            if !widget_motion {
                st.pill_transition = None;
                st.taskbar_transition = None;
                st.taskbar_frame = None;
            } else {
                let delay = if skin_changed {
                    widget_delay
                } else {
                    std::time::Duration::ZERO
                };
                if theme_changed {
                    let from = st.pill_face(st.theme);
                    let to = st.pill_face(theme);
                    st.begin_pill_motion(from, to, now, delay);
                }
                let taskbar_changed = skin_changed
                    || st.theme.accent_color != theme.accent_color
                    || st.theme.custom_accent_hex != theme.custom_accent_hex
                    || st.taskbar_dark != taskbar_dark;
                if taskbar_changed && st.settings.taskbar_display_enabled
                    // SAFETY: the widget handles are owned by the app on this thread.
                    && st.taskbar_hwnd.is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
                {
                    let from = TaskbarFace {
                        theme: st.theme,
                        dark: st.taskbar_dark,
                    };
                    let to = TaskbarFace {
                        theme,
                        dark: taskbar_dark,
                    };
                    let offset = if skin_changed {
                        std::time::Duration::from_millis(60)
                    } else {
                        std::time::Duration::ZERO
                    };
                    st.taskbar_transition = Some(TaskbarTransition::new(
                        from,
                        to,
                        st.taskbar_frame.or_else(|| {
                            st.taskbar_transition.map(TaskbarTransition::starting_frame)
                        }),
                        now + delay + offset,
                    ));
                }
            }
            st.theme = theme;
            st.taskbar_dark = taskbar_dark;
            (
                effective_dark,
                follow_system,
                theme_id,
                accent,
                custom_hex,
                st.pill_hwnd,
                st.taskbar_hwnd,
            )
        };
        let widget_transitioning = {
            let st = self.pill_shared.borrow();
            st.pill_transition.is_some() || st.taskbar_transition.is_some()
        };
        if widget_transitioning {
            self.ensure_widget_animating(hwnd);
        }
        if pill_hwnd.is_some() {
            sync_floating_pill_layout(&self.pill_shared);
        }
        if taskbar_hwnd.is_some() {
            sync_taskbar_display_layout(&self.pill_shared);
        }
        if let Some(ui) = &mut self.ui {
            ui.apply_theme(effective_dark, follow_system, accent, custom_hex);
            #[cfg(feature = "theme-switcher")]
            if ui.theme_switch_active() {
                // Deferred until the switch curtain covers the frame.
            } else {
                ui.set_theme_id(theme_id);
            }
            #[cfg(not(feature = "theme-switcher"))]
            ui.set_theme_id(theme_id);
            // Note: during a Velt+ theme switch the visible theme intentionally
            // stays on the outgoing skin until the curtain covers the frame, so
            // `ui.theme` may legitimately differ from the freshly resolved
            // `theme` here (different accent tokens per skin).
        }
        if !hwnd.0.is_null() {
            set_window_dark_mode(hwnd, effective_dark);
            invalidate(hwnd);
        }
    }
}

impl VeltApp {
    pub(crate) fn report_sampling_failure(&mut self, reason: Arc<str>) {
        let Some(ui) = &mut self.ui else {
            return;
        };
        if ui.sample_failure.as_deref() != Some(reason.as_ref()) {
            let detail = if let Some(last) = self.last_sample_success {
                let seconds = last.elapsed().as_secs();
                if velt_core::i18n::is_en() {
                    format!("{reason} · Last successful sample {seconds}s before failure")
                } else {
                    format!("{reason} · 出错时距上次成功采样 {seconds} 秒")
                }
            } else {
                reason.to_string()
            };
            ui.report_sample_failure(reason, &detail);
        }
    }
}
